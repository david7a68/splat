//! The canvases of a campaign, on World and beside a session draft. A card owns its place and
//! its arrows. World owns the words of the note.
mod actions;
mod controls;
mod note;
mod properties;
#[cfg(test)]
mod tests;
mod viewport;
pub(crate) use viewport::key_section;

use crate::canvas::{self, Board};
use crate::design::acts::Acts;
use crate::design::memo::{Revised, Revision};
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::{Item, NoteFile};
use crate::persistence::Campaign;
use crate::places::{CanvasTarget, CardVisit};
use crate::sessions::page::Panel;
use crate::world::files::Note;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
};
use splat_campaign::file_batch::FileAct;
use splat_content::matching::choices::ChoiceList;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use uuid::Uuid;

type Owner = (Uuid, PathBuf);

/// What stays with a campaign while another one is open.
#[derive(Default)]
struct Workspace {
    open: HashMap<String, Tab>,
    current: Option<String>,
    /// One result for each canvas, under the key of its tab.
    acts: Acts<State>,
    editors: super::world::reader::visits::Visits<(Revision, String, Uuid)>,
    properties: properties::State,
}

#[derive(Default)]
pub(crate) struct State {
    owner: Option<Owner>,
    active: Workspace,
    parked: HashMap<Owner, Workspace>,
    names: Vec<String>,
    name_choices: Revised<ChoiceList<String>>,
    follow: crate::screen::Follow,
    history: Option<(Revision, Option<u64>, bool)>,
    cards: controls::Cards,
    copied: Option<kit::Copied<Subject>>,
    read_error: Option<String>,
    error: Option<String>,
    mode: Mode,
    reconnect: actions::State,
    /// The view while no canvas is open.
    blank: viewport::State,
}

struct Tab {
    /// The first revision names this tab through a rename and its Undo.
    opened: Revision,
    board: Board,
    /// The layout that its last act left. The result ends when the layout changes again.
    acted: Option<Revision>,
    selection: Option<String>,
    unreadable: bool,
    view: viewport::State,
    search: actions::State,
}

impl Tab {
    fn new(board: Board) -> Self {
        Self {
            opened: board.revision(),
            board,
            acted: None,
            selection: None,
            unreadable: false,
            view: Default::default(),
            search: Default::default(),
        }
    }

    fn key(&self) -> String {
        format!("{:?}", self.opened)
    }

    /// Read the file when it can have changed. The answer is the fault of the read.
    fn refresh(&mut self, outside: bool) -> Option<String> {
        let read = if outside {
            self.board.refresh()
        } else {
            self.board.follow_write()
        };
        if let Ok(false) = read
            && !outside
        {
            return None;
        }
        self.unreadable = read.is_err();
        let gone = |id: &String| self.board.card(id).is_none();
        if self.selection.as_ref().is_some_and(gone) {
            self.selection = None;
        }
        read.err()
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Editing(note::State),
    /// A search or an overview has its own view, so the reading place stays.
    Search(Placement, Box<viewport::State>),
    Overview(Box<viewport::State>),
    Target,
    Destination {
        note: Box<Note>,
        focus: bool,
    },
    Form(Form),
}

#[derive(Clone)]
enum Placement {
    Add(Option<(i32, i32)>),
    Reconnect(String),
}

/// One short value on the open canvas. It ends with the form.
struct Form {
    field: Field,
    words: String,
    /// The value on disk that the DM saw.
    was: String,
    focus: bool,
}

#[derive(Clone)]
enum Field {
    /// A new canvas, and the note that it starts with.
    Name(Option<Box<Note>>),
    Rename,
    Arrow {
        from: String,
        to: String,
        edge: Option<String>,
    },
}

impl State {
    /// The view on screen.
    fn viewport(&mut self) -> &mut viewport::State {
        if !matches!(self.mode, Mode::Search(..) | Mode::Overview(_)) {
            return self.reading();
        }
        match &mut self.mode {
            Mode::Search(_, view) | Mode::Overview(view) => view,
            _ => &mut self.blank,
        }
    }

    /// The view that a card is read in.
    fn reading(&mut self) -> &mut viewport::State {
        match self
            .active
            .current
            .as_ref()
            .and_then(|name| self.active.open.get_mut(name))
        {
            Some(tab) => &mut tab.view,
            None => &mut self.blank,
        }
    }

    fn adding(&self) -> bool {
        matches!(self.mode, Mode::Search(Placement::Add(_), _))
    }

    /// Each canvas keeps the words of its Add search.
    fn search(&mut self) -> &mut actions::State {
        if self.adding()
            && let Some(name) = &self.active.current
            && let Some(tab) = self.active.open.get_mut(name)
        {
            return &mut tab.search;
        }
        &mut self.reconnect
    }

    fn open_form(&mut self, field: Field, was: String) {
        self.reset();
        let words = was.clone();
        self.mode = Mode::Form(Form {
            field,
            words,
            was,
            focus: true,
        });
    }

    fn visit(&mut self, owner: Option<Owner>) {
        if self.owner == owner {
            return;
        }
        let mut parked = std::mem::take(&mut self.parked);
        if let Some(previous) = self.owner.take() {
            parked.insert(previous, std::mem::take(&mut self.active));
        }
        let active = owner
            .as_ref()
            .and_then(|owner| parked.remove(owner))
            .unwrap_or_default();
        *self = Self {
            active,
            owner,
            parked,
            ..Default::default()
        };
        self.reload();
    }

    fn tab(&self) -> Option<&Tab> {
        self.active.open.get(self.active.current.as_ref()?)
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.active.open.get_mut(self.active.current.as_ref()?)
    }

    fn reset(&mut self) {
        self.reading().cancel_nudge();
        self.mode = Mode::Browse;
        self.error = None;
    }

    fn switch(&mut self, name: Option<String>) {
        self.reset();
        self.history = None;
        self.read_error = None;
        self.active.current = name;
    }

    fn load(&mut self, name: String) {
        let mut fault = None;
        if let Some(tab) = self.active.open.get_mut(&name) {
            fault = tab.refresh(true);
        } else if let Some((_, folder)) = &self.owner {
            match Board::open(folder, &name) {
                Ok(board) => {
                    self.active.open.insert(name.clone(), Tab::new(board));
                }
                Err(why) => fault = Some(why),
            }
        }
        self.switch(Some(name));
        self.read_error = fault;
    }

    fn set_names(&mut self, mut names: Vec<String>) {
        names.sort();
        let rows = names.iter().map(|name| (name.clone(), name.clone(), None));
        self.name_choices = Revised::new(ChoiceList::new(rows));
        self.names = names;
    }

    fn reload(&mut self) {
        let Some((_, folder)) = &self.owner else {
            return;
        };
        match canvas::list(folder) {
            Ok(names) => self.set_names(names),
            Err(why) => {
                self.read_error = Some(why);
                return;
            }
        }
        let names = &self.names;
        self.active.open.retain(|name, _| names.contains(name));
        let current = self
            .active
            .current
            .clone()
            .filter(|name| names.contains(name));
        match current.or_else(|| names.first().cloned()) {
            Some(name) => self.load(name),
            None => self.switch(None),
        }
    }

    /// The tab keeps its view and its selection under the new name of its file.
    fn renamed(&mut self, old: &str) {
        let Some(tab) = self.active.open.remove(old) else {
            return;
        };
        let name = tab.board.name().to_owned();
        self.active.open.insert(name.clone(), tab);
        let mut names = std::mem::take(&mut self.names);
        names.retain(|other| other != old);
        names.push(name.clone());
        self.set_names(names);
        self.switch(Some(name));
    }

    #[cfg(test)]
    fn finding(&self) -> &str {
        self.tab().map_or("", |tab| tab.search.words())
    }

    /// Show what the last write did, with its Undo.
    fn wrote(&mut self) {
        let Some(tab) = self.tab_mut() else { return };
        let Some(wrote) = tab.board.wrote.take() else {
            return;
        };
        tab.acted = Some(tab.board.revision());
        let (key, opened) = (tab.key(), tab.opened);
        self.active
            .acts
            .done(key, wrote.words, wrote.undo, move |state| {
                state.undo(opened, &wrote.act)
            });
    }

    /// Change the canvas on screen. A file that changed outside refuses, and is read again.
    fn change<T>(&mut self, write: impl FnOnce(&mut Board) -> Result<T, String>) -> Option<T> {
        match write(&mut self.tab_mut()?.board) {
            Ok(did) => {
                self.error = None;
                self.wrote();
                Some(did)
            }
            Err(why) => {
                self.refresh(true);
                self.error = Some(why);
                None
            }
        }
    }

    fn undo(&mut self, opened: Revision, act: &FileAct) -> Result<(), String> {
        let tab = self
            .active
            .open
            .iter()
            .find(|(_, tab)| tab.opened == opened);
        let name = tab
            .map(|(name, _)| name.clone())
            .ok_or("The canvas is not open.")?;
        act.undo()?;
        let Some(path) = act.files().iter().find(|file| file.before.is_some()) else {
            self.reload();
            return Ok(());
        };
        let path = path.path.clone();
        if self.active.current.as_ref() != Some(&name) {
            self.switch(Some(name.clone()));
        }
        let Some(tab) = self.tab_mut() else {
            return Ok(());
        };
        let selected = tab.selection.clone();
        let next = selected
            .as_ref()
            .and_then(|id| viewport::neighbour(&tab.board, id, None));
        let fault = tab.board.put_back(&path).err();
        let gone = selected.is_some_and(|id| tab.board.card(&id).is_none());
        if tab.board.name() != name {
            self.renamed(&name);
        } else if gone {
            self.select(next);
        } else {
            self.reset();
        }
        self.read_error = fault;
        Ok(())
    }

    /// The selected card went away: the next one takes the keyboard.
    fn select(&mut self, next: Option<String>) {
        self.reset();
        let Some(tab) = self.tab_mut() else { return };
        match &next {
            Some(id) => tab.view.return_to(id),
            None => tab.view.focus_add(),
        }
        tab.selection = next;
    }

    fn remove_board(&mut self) -> Result<(), String> {
        let Some(tab) = self.tab_mut() else {
            return Ok(());
        };
        tab.board.remove()?;
        let name = tab.board.name().to_owned();
        self.switch(None);
        if let Some(mut tab) = self.active.open.remove(&name)
            && let Some(wrote) = tab.board.wrote.take()
        {
            let key = tab.key();
            let kept = Cell::new(Some(tab));
            self.active
                .acts
                .done(key, wrote.words, wrote.undo, move |state| {
                    wrote.act.undo()?;
                    if let Some(tab) = kept.take() {
                        state.active.open.insert(name.clone(), tab);
                    }
                    state.switch(Some(name.clone()));
                    state.reload();
                    Ok(())
                });
        }
        self.reload();
        Ok(())
    }

    /// Save the open form. A refusal keeps it open with the DM's words.
    fn submit(&mut self) -> Result<Option<Box<Note>>, String> {
        let Mode::Form(form) = &mut self.mode else {
            return Ok(None);
        };
        let (field, words) = (form.field.clone(), form.words.clone());
        let current = self.active.current.as_ref();
        let tab = current.and_then(|name| self.active.open.get_mut(name));
        match (field, tab) {
            (Field::Name(note), _) => {
                let Some((_, folder)) = &self.owner else {
                    return Ok(None);
                };
                let board = Board::create(folder, &words)?;
                let name = board.name().to_owned();
                let mut names = std::mem::take(&mut self.names);
                names.push(name.clone());
                self.set_names(names);
                self.active.open.insert(name.clone(), Tab::new(board));
                self.switch(Some(name));
                self.reading().focus_add();
                self.wrote();
                return Ok(note);
            }
            (_, None) => return Err("Open the canvas again.".into()),
            (Field::Rename, Some(tab)) => {
                let old = tab.board.name().to_owned();
                tab.board.rename(&words)?;
                self.renamed(&old);
            }
            (Field::Arrow { from, to, edge }, Some(tab)) => {
                if let Some(why) = tab.refresh(true) {
                    return Err(why);
                }
                if let Some(id) = &edge {
                    let edge = tab.board.edge(id).filter(|e| e.from == from && e.to == to);
                    let now = &edge.ok_or("The arrow is no longer on this canvas.")?.label;
                    if *now != form.was && *now != words {
                        form.was.clone_from(now);
                        return Err(format!(
                            "The label changed to “{now}”. Save again to use your words."
                        ));
                    }
                    tab.board.label(id, &words)?;
                } else {
                    tab.board.connect(&from, &to, &words)?;
                }
                self.select(Some(from));
            }
        }
        self.wrote();
        Ok(None)
    }

    fn refresh(&mut self, outside: bool) -> bool {
        let Some(tab) = self.tab_mut() else {
            return false;
        };
        let (before, selected) = (tab.board.revision(), tab.selection.is_some());
        let unreadable = tab.unreadable;
        let error = tab.refresh(outside);
        let changed = before != tab.board.revision();
        if !outside && !changed && error.is_none() && unreadable == tab.unreadable {
            return false;
        }
        if selected && tab.selection.is_none() {
            tab.view.focus_add();
            if matches!(self.mode, Mode::Editing(_) | Mode::Target) {
                self.reset();
            }
        }
        let previous = std::mem::replace(&mut self.read_error, error);
        changed || previous != self.read_error
    }
}

fn board(root: &SplatRoot) -> Option<&Board> {
    root.pages.canvas.tab().map(|tab| &tab.board)
}

fn at_revision(root: &SplatRoot, revision: Revision) -> bool {
    board(root).is_some_and(|board| board.revision() == revision)
}

fn selected(root: &SplatRoot) -> Option<&str> {
    root.pages.canvas.tab()?.selection.as_deref()
}

/// Never resolve a card by its title. Two files can share a name, and another note can take
/// the old path of a renamed note.
fn resolved(root: &SplatRoot, id: &str) -> Option<usize> {
    resolve(&root.app, board(root)?.card(id)?)
}

fn resolve(app: &crate::Splat, card: &canvas::Card) -> Option<usize> {
    let index = app.lookup.index()?;
    let at = index.campaign_file(app.campaigns.active_id()?, &card.file)?;
    let item = &index.items[at];
    let same = card.note_id.is_none_or(|note| item.entry.id == note);
    (crate::world::is_world(item) && same).then_some(at)
}

fn card_title(app: &crate::Splat, card: &canvas::Card) -> String {
    let name = resolve(app, card).and_then(|at| Some(app.lookup.index()?.shown_name(at)));
    name.unwrap_or_else(|| card.file.clone())
}

fn title(root: &SplatRoot, id: &str) -> String {
    let card = board(root).and_then(|board| board.card(id));
    card.map_or_else(|| "Missing card".into(), |card| card_title(&root.app, card))
}

/// A card and the file that it showed when it was drawn.
#[derive(Clone, PartialEq)]
struct Subject {
    board: String,
    card: String,
    campaign: Uuid,
    file: NoteFile,
}

impl Subject {
    fn new(root: &SplatRoot, card: &str, campaign: &Campaign, item: &Item) -> Self {
        Self {
            board: root.pages.canvas.active.current.clone().unwrap_or_default(),
            card: card.to_owned(),
            campaign: campaign.id,
            file: NoteFile::of(&item.entry),
        }
    }

    fn current(root: &SplatRoot, card: &str) -> Option<Self> {
        let (campaign, index) = super::world::world(root)?;
        let item = &index.items[resolved(root, card)?];
        Some(Self::new(root, card, &campaign, item))
    }

    fn open(&self, root: &mut SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) {
        // World opens a note by its ID. A second file with that ID must not take its place.
        let index = root.app.lookup.index();
        let at = index.and_then(|index| index.position(self.file.id()));
        if Self::current(root, &self.card).as_ref() != Some(self)
            || at != resolved(root, &self.card)
        {
            root.pages.canvas.error = Some(format!(
                "Check {}. The note changed or shares its ID with another file.",
                self.file.path()
            ));
        } else {
            go_to(root, &self.card);
            history(root, false);
            root.app.world_page.reveal(self.campaign, self.file.id());
            root.show_page(crate::Page::World, cx);
            window.focus(&root.focus, cx);
        }
        cx.notify();
    }
}

fn error(root: &mut SplatRoot, reason: String) {
    root.pages.canvas.error = Some(reason);
}

/// Escape and Cancel end the mode, write nothing and give the keyboard back.
fn cancel(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    let temporary = matches!(state.mode, Mode::Search(..) | Mode::Overview(_));
    if matches!(state.mode, Mode::Search(..)) {
        *state.search() = Default::default();
    }
    if let Some(tab) = state.tab_mut() {
        let card = tab.selection.as_ref().and_then(|id| tab.board.card(id));
        match card {
            Some(card) if !temporary => tab.view.return_to(&card.id),
            Some(card) if tab.view.title_visible(card) => tab.view.resume(&card.id),
            _ => tab.view.focus_add(),
        }
    }
    state.reset();
}

fn connect_mode(root: &SplatRoot) -> bool {
    matches!(root.pages.canvas.mode, Mode::Target)
}

fn editing(root: &SplatRoot, id: &str) -> bool {
    matches!(root.pages.canvas.mode, Mode::Editing(_)) && selected(root) == Some(id)
}

fn choose_card(root: &mut SplatRoot, id: &str) {
    let state = &mut root.pages.canvas;
    let target = matches!(state.mode, Mode::Target);
    let preview = matches!(state.mode, Mode::Search(..));
    let Some(tab) = state.tab_mut().filter(|tab| tab.board.card(id).is_some()) else {
        return;
    };
    match tab.selection.clone().filter(|_| target) {
        Some(from) if from == id => {
            state.error = Some("Choose another card for this arrow.".into());
        }
        Some(from) => {
            let field = Field::Arrow {
                from,
                to: id.to_owned(),
                edge: None,
            };
            state.open_form(field, String::new());
        }
        None => {
            tab.selection = Some(id.to_owned());
            state.reset();
            if preview {
                state.reading().reveal(id);
            }
        }
    }
}

/// Select the card, show it and give it the keyboard.
fn go_to(root: &mut SplatRoot, id: &str) {
    choose_card(root, id);
    if matches!(root.pages.canvas.mode, Mode::Browse) && selected(root) == Some(id) {
        root.pages.canvas.reading().return_to(id);
    }
}

fn card_visit(root: &SplatRoot, tab: &Tab, id: Option<&str>) -> CardVisit {
    CardVisit {
        opened: tab.opened,
        board: tab.board.name().to_owned(),
        target: match id {
            Some(id) => CanvasTarget::Card(id.to_owned()),
            None => CanvasTarget::View(tab.view.scroll.offset()),
        },
        title: id.map_or_else(|| "Canvas".to_owned(), |id| title(root, id)),
    }
}

/// `go_to`, and Alt+Left goes back.
fn jump(root: &mut SplatRoot, from: Option<&str>, to: &str) {
    let from = from.or_else(|| selected(root));
    if !connect_mode(root)
        && from != Some(to)
        && let Some(tab) = root.pages.canvas.tab()
        && from
            .into_iter()
            .chain([to])
            .all(|id| tab.board.card(id).is_some())
    {
        let source = card_visit(root, tab, from);
        let destination = card_visit(root, tab, Some(to));
        root.places.visit_card(Some(source), destination);
    }
    go_to(root, to);
}

pub(crate) fn return_to(root: &mut SplatRoot, visit: CardVisit) {
    if root.app.page == crate::Page::Sessions && !beside_draft(root) {
        root.app.sessions.gv_choose_panel(Panel::Canvas);
    }
    let state = &mut root.pages.canvas;
    state.switch(Some(visit.board));
    match visit.target {
        CanvasTarget::Card(id) => go_to(root, &id),
        CanvasTarget::View(offset) => {
            if let Some(tab) = state.tab_mut() {
                tab.selection = None;
                tab.view.scroll.set_offset(offset);
                tab.view.focus_add();
            }
        }
    }
}

fn edit_card(root: &mut SplatRoot, id: &str, at: Option<usize>) {
    let target = connect_mode(root);
    if editing(root, id) {
        return;
    }
    choose_card(root, id);
    if !target && selected(root) == Some(id) && resolved(root, id).is_some() {
        root.pages.canvas.mode = Mode::Editing(note::State::Existing(at));
    }
}

/// Ctrl+N on World and the Add note button.
pub(super) fn add_note(root: &mut SplatRoot) {
    visit(root);
    let state = &mut root.pages.canvas;
    if state.adding() {
        state.search().refocus();
    } else if let Some(tab) = state.tab() {
        let at = viewport::next_position(&tab.board, tab.view.width());
        search(root, Placement::Add(Some(at)));
    } else if !matches!(state.mode, Mode::Form(_)) {
        state.open_form(Field::Name(None), String::new());
    }
}

fn search(root: &mut SplatRoot, placement: Placement) {
    let state = &mut root.pages.canvas;
    match &mut state.mode {
        Mode::Search(old @ Placement::Add(_), _) if matches!(placement, Placement::Add(_)) => {
            *old = placement;
        }
        _ => {
            state.reset();
            state.reconnect = Default::default();
            let view = Box::new(state.reading().preview());
            state.mode = Mode::Search(placement, view);
        }
    }
    state.search().refocus();
}

fn reconnect(root: &mut SplatRoot, id: &str) {
    if connect_mode(root) {
        return choose_card(root, id);
    }
    // A note that moved outside Splat is only a suggestion.
    let suggestion = board(root).and_then(|board| {
        let note = board.card(id)?.note_id?;
        let (campaign, index) = super::world::world(root)?;
        let at = index.position(note)?;
        let item = &index.items[at];
        (index.campaign_file(campaign.id, &item.entry.path) == Some(at)
            && crate::world::is_world(item)
            && index.duplicate_copies(item).is_none())
        .then(|| item.entry.name.clone())
    });
    search(root, Placement::Reconnect(id.to_owned()));
    root.pages
        .canvas
        .search()
        .set(suggestion.unwrap_or_default());
}

/// The menu command that puts a World note on the canvas that it named.
#[derive(Clone)]
pub(super) struct Add {
    campaign: Uuid,
    canvas: Option<String>,
    note: Note,
}

impl Add {
    pub(super) fn new(root: &SplatRoot, campaign: Uuid, note: &Note) -> Self {
        let canvas = root.pages.canvas.active.current.clone();
        Self {
            campaign,
            canvas,
            note: note.clone(),
        }
    }

    pub(super) fn destination(&self) -> &str {
        self.canvas.as_deref().unwrap_or("New canvas…")
    }

    pub(super) fn can_choose(&self) -> bool {
        self.canvas.is_some()
    }

    fn show(&self, root: &mut SplatRoot) -> bool {
        let here = root.app.page == crate::Page::World
            && root.app.campaigns.active_id() == Some(self.campaign);
        if here {
            root.app.world_page.show_canvases();
            root.pages.canvas.reset();
        }
        here
    }

    pub(super) fn choose(&self, root: &mut SplatRoot) {
        if self.show(root) {
            let note = Box::new(self.note.clone());
            root.pages.canvas.mode = Mode::Destination { note, focus: true };
        }
    }

    pub(super) fn press(&self, root: &mut SplatRoot) {
        if root.pages.canvas.active.current != self.canvas || !self.show(root) {
            return;
        }
        if self.canvas.is_some() {
            from_world(root, &self.note);
        } else {
            let field = Field::Name(Some(Box::new(self.note.clone())));
            root.pages.canvas.open_form(field, String::new());
        }
    }
}

fn from_world(root: &mut SplatRoot, note: &Note) {
    let Some((campaign, index)) = super::world::world(root) else {
        return;
    };
    let item = index
        .campaign_file(campaign.id, &note.path)
        .map(|at| &index.items[at]);
    match item.filter(|item| item.entry.id == note.id && crate::world::is_world(item)) {
        Some(item) => place_note(root, item, Placement::Add(None)),
        None => {
            let why = format!("{} changed or moved. Choose the note again.", note.path);
            error(root, why);
        }
    }
}

/// Add a note, or show the card that it already has. Reconnect always changes its own card.
fn place_note(root: &mut SplatRoot, item: &Item, placement: Placement) {
    let entry = &item.entry;
    let typed = (entry.kind == "world").then_some(entry.id);
    let placed = board(root).and_then(|board| board.placement(&entry.path, entry.id));
    let id = match placed.filter(|_| matches!(placement, Placement::Add(_))) {
        Some(card) => Ok(card.id.clone()),
        None => put(root, &entry.path, typed, placement).map(|(id, _)| id),
    };
    match id {
        Ok(id) => {
            root.pages.canvas.search().placed();
            go_to(root, &id);
        }
        Err(why) => error(root, why),
    }
}

/// Write the card for a note.
fn put(
    root: &mut SplatRoot,
    file: &str,
    note: Option<Uuid>,
    placement: Placement,
) -> Result<(String, Option<canvas::Placement>), String> {
    let state = &mut root.pages.canvas;
    let tab = state.tab_mut().ok_or("Open a canvas first.")?;
    let room = tab.view.width();
    let done = match placement {
        Placement::Reconnect(id) => tab.board.reconnect(&id, file, note).map(|()| id),
        Placement::Add(at) => {
            let (x, y) = at.unwrap_or_else(|| viewport::next_position(&tab.board, room));
            tab.board.add(
                file,
                note,
                x,
                y,
                viewport::CARD_WIDTH,
                viewport::CARD_HEIGHT,
            )
        }
    };
    let undo = tab.board.placement_undo();
    match done {
        Ok(id) => {
            state.wrote();
            Ok((id, undo))
        }
        Err(why) => {
            state.refresh(true);
            Err(why)
        }
    }
}

fn beside_draft(root: &SplatRoot) -> bool {
    root.app.page == crate::Page::Sessions
        && root.app.sessions.gv_left_panel() == (Panel::Canvas, true)
}

fn shown(root: &SplatRoot) -> bool {
    beside_draft(root)
        || root.app.page == crate::Page::World
            && root.app.world_page.view() == crate::world::page::View::Canvases
}

pub(crate) fn save_key(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    shown(root) && note::save_key(root, window, cx)
}

pub(super) fn visit(root: &mut SplatRoot) {
    let owner = root.app.campaigns.active_campaign().map(|c| (c.id, c.path));
    let state = &mut root.pages.canvas;
    state.visit(owner);
    state.refresh(false);
}

/// Check the file of the canvas on screen. An open form ends when its canvas leaves the screen.
pub(crate) fn poll(root: &mut SplatRoot, activated: bool) {
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if !visible {
        state.follow = Default::default();
        if matches!(state.mode, Mode::Form(_)) {
            state.reset();
        }
    } else if state.follow.due(true, activated, &root.ctx) && state.refresh(true) {
        root.ctx.request_repaint();
    }
}

/// Keep the places of Back and Forward in step with the canvases. A tab's first revision follows
/// a rename: its name alone can be used again. A step reads each canvas that it can reach.
pub(crate) fn history(root: &mut SplatRoot, navigating: bool) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if state.owner.as_ref().is_none_or(|owner| owner.0 != campaign) {
        return;
    }
    if navigating {
        state.refresh(true);
    }
    let generation = root.app.lookup.index().map(|index| index.generation());
    let key = state
        .tab()
        .map(|tab| (tab.board.revision(), generation, tab.unreadable));
    if navigating || key != state.history || state.history.is_none() && visible {
        state.history = key;
        let current = state
            .tab()
            .map(|tab| (tab.opened, tab.board.name().to_owned()));
        let mut checked: HashSet<_> =
            HashSet::from_iter(current.as_ref().map(|(opened, _)| *opened));
        root.places.refresh_cards(campaign, |visit| {
            if let Some((_, name)) = current.as_ref().filter(|(at, _)| *at == visit.opened) {
                visit.board.clone_from(name);
            }
            let tab = state.active.open.get_mut(&visit.board);
            let Some(tab) = tab.filter(|tab| tab.opened == visit.opened) else {
                return false;
            };
            if navigating && checked.insert(tab.opened) {
                tab.refresh(true);
            }
            if let CanvasTarget::Card(id) = &visit.target {
                let Some(card) = tab.board.card(id) else {
                    return false;
                };
                visit.title = card_title(&root.app, card);
            }
            !tab.unreadable
        });
    }
    if visible && root.places.card().is_some() {
        let tab = root.pages.canvas.tab().filter(|tab| !tab.unreadable);
        let current = tab.map(|tab| card_visit(root, tab, tab.selection.as_deref()));
        root.places.follow_selection(current);
    }
}

pub(super) fn render(
    root: &mut SplatRoot,
    width: Pixels,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    visit(root);
    let scope = kit::UndoScope::new("campaign-canvas");
    let mut panel = kit::v_flex()
        .size_full()
        .gap(theme::XS)
        .child(controls::render(root, width, window, cx));
    if board(root).is_some() {
        panel = panel.child(viewport::render(root, window, cx));
    } else if root.pages.canvas.names.is_empty() {
        let words = "Create a canvas to arrange notes and connect ideas.";
        panel = panel.child(kit::secondary_text(words));
    }
    let panel = panel
        .children(controls::footer(root, &scope, cx))
        .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
            let plain = !event.keystroke.modifiers.modified();
            let mode = &root.pages.canvas.mode;
            if event.keystroke.key == "escape"
                && plain
                && !matches!(mode, Mode::Browse | Mode::Editing(_) | Mode::Form(_))
            {
                cancel(root);
                cx.stop_propagation();
                cx.notify();
            }
        }));
    let surface = scope.surface(kit::layer::scroll_room(panel, theme::FOCUS_WIDTH));
    kit::tabs::scope(kit::v_flex().size_full().child(surface), controls::TABS).into_any_element()
}
