//! World and Session share the same campaign canvases. Cards own their
//! positions and visual arrows. World owns the note's words and fields.
mod actions;
mod controls;
mod note;
mod properties;
#[cfg(test)]
mod tests;
mod viewport;
pub(crate) use viewport::key_section;

use crate::canvas::{self, Board};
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
use serde::{Deserialize, Serialize};
use splat_content::matching::choices::ChoiceList;
use splat_content::recovery::{Drafts, Editor, Kind};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

type Owner = (Uuid, PathBuf);

/// A board and the World reader each own an Undo. Keep them with the
/// campaign until their files change, even while another campaign is open.
#[derive(Default)]
struct Workspace {
    open: HashMap<String, Tab>,
    removed: Vec<Tab>,
    discarded: crate::design::Results<Input, Discarded>,
    current: Option<String>,
    editors: super::world::reader::visits::Visits<(Revision, String, Uuid)>,
    viewport: viewport::State,
    properties: properties::State,
}

#[derive(Default)]
pub(crate) struct State {
    owner: Option<Owner>,
    active: Workspace,
    parked: HashMap<Owner, Workspace>,
    names: Vec<String>,
    follow: crate::screen::Follow,
    history: Option<(Revision, Option<u64>, bool)>,
    name_choices: Revised<ChoiceList<String>>,
    cards: controls::Cards,
    copied: Option<kit::Copied<Subject>>,
    read_error: Option<String>,
    actions: actions::State,
    mode: Mode,
    error: Option<String>,
    editor: Editor,
    pending: Rc<BTreeMap<Input, Proposal>>,
}

struct Tab {
    // The opening revision identifies this tab through a rename and its Undo.
    opened: Revision,
    board: Board,
    selection: Option<String>,
    unreadable: bool,
    parked: viewport::State,
    /// A detour to a card or another board keeps the search words. A point
    /// on the old board never determines the next placement.
    search: (String, Option<crate::world::SuggestedPlace>),
    removed_name: Option<Uuid>,
}

impl Tab {
    fn new(board: Board) -> Self {
        Self {
            opened: board.revision(),
            board,
            search: Default::default(),
            removed_name: None,
            selection: None,
            unreadable: false,
            parked: Default::default(),
        }
    }

    fn keep_selection(&mut self) {
        self.selection = self
            .selection
            .take()
            .filter(|id| self.board.card(id).is_some());
    }

    fn refresh(&mut self) -> Result<(), String> {
        let change = self.board.refresh();
        self.unreadable = change.is_err();
        if change? {
            self.keep_selection();
        }
        Ok(())
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Editing(note::State),
    Search {
        placement: Placement,
        preview: Box<viewport::State>,
    },
    Overview(Box<viewport::State>),
    Target,
    Destination {
        note: Box<Note>,
        focus: bool,
    },
    Form {
        purpose: Purpose,
        focus: bool,
    },
}

/// The destination lasts for one search. Discarding the search also
/// discards the point chosen on the board.
#[derive(Clone)]
enum Placement {
    Add(Option<(i32, i32)>),
    Reconnect(String),
}

/// The draft holds only the words. A note selected in World is part of
/// this command, so recovering a name never adds a card.
enum Purpose {
    Field(Input),
    WithNote(Box<Note>),
}

impl Purpose {
    fn field(&self) -> &Input {
        match self {
            Self::Field(field) => field,
            Self::WithNote(_) => &Input::Name,
        }
    }
}

/// The label belongs to one directed pair on one board. A dismissed input
/// waits for the same command. Only submission or clearing the field ends it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Input {
    Name,
    Rename(String),
    Arrow {
        board: String,
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<String>,
    },
    RemovedName(String, Uuid),
}

crate::design::results::result_scope!(Input, ());

/// Only an edit to an existing arrow has a label to compare with disk.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Proposal {
    Words(String),
    Label { words: String, base: String },
}

#[derive(Deserialize)]
#[serde(try_from = "(Input, Proposal)")]
struct SavedInput(Input, Proposal);

impl TryFrom<(Input, Proposal)> for SavedInput {
    type Error = &'static str;

    fn try_from((field, proposal): (Input, Proposal)) -> Result<Self, Self::Error> {
        if field.edits_label() != matches!(proposal, Proposal::Label { .. }) {
            return Err("The canvas draft does not match its field.");
        }
        Ok(Self(field, proposal))
    }
}

impl Proposal {
    fn words(&self) -> &str {
        match self {
            Self::Words(words) | Self::Label { words, .. } => words,
        }
    }
}

struct Discarded {
    field: Input,
    proposal: Proposal,
    name: String,
}

impl crate::design::results::Kept for Discarded {
    type Owner = Input;
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Input {
        self.field.clone()
    }
}

impl Input {
    fn edits_label(&self) -> bool {
        matches!(self, Self::Arrow { edge: Some(_), .. })
    }

    fn missing(&self, state: &State) -> bool {
        let Self::Arrow {
            board,
            from,
            to,
            edge,
        } = self
        else {
            return matches!(self, Self::RemovedName(..));
        };
        let Some(tab) = state.active.open.get(board).filter(|tab| !tab.unreadable) else {
            return true;
        };
        let board = &tab.board;
        board.card(from).is_none()
            || board.card(to).is_none()
            || edge.as_ref().is_some_and(|id| {
                board
                    .edge(id)
                    .is_none_or(|e| &e.from != from || &e.to != to)
            })
    }

    fn words(&self, state: &State) -> String {
        if let Some(words) = state.pending.get(self) {
            return words.words().to_owned();
        }
        self.saved(state)
    }

    fn conflict(&self, state: &State) -> Option<String> {
        let Proposal::Label { words, base } = state.pending.get(self)? else {
            return None;
        };
        if self.missing(state) {
            return None;
        }
        let saved = self.saved(state);
        (*words != saved && *base != saved).then_some(saved)
    }

    fn saved(&self, state: &State) -> String {
        match self {
            Self::Rename(name) => name.clone(),
            Self::Arrow {
                board,
                edge: Some(id),
                ..
            } => state
                .active
                .open
                .get(board)
                .and_then(|tab| tab.board.edge(id))
                .map(|edge| edge.label.clone())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

impl State {
    /// A temporary view can pan to show the selected card without changing
    /// the reading position or the room used for the next placement.
    fn viewport(&mut self) -> &mut viewport::State {
        match &mut self.mode {
            Mode::Search { preview, .. } | Mode::Overview(preview) => preview,
            _ => &mut self.active.viewport,
        }
    }

    pub(crate) fn recover(&mut self, drafts: &mut Drafts) {
        let Some((campaign, _)) = &self.owner else {
            return;
        };
        if Some(*campaign) != drafts.campaign() {
            return;
        }
        let (draft, saved) = drafts.claim::<Vec<SavedInput>>(&self.editor, Kind::CANVAS);
        for SavedInput(key, words) in saved.into_iter().flatten() {
            if let Input::Arrow { board, .. } = &key
                && !self.active.open.contains_key(board)
                && let Some((_, folder)) = &self.owner
                && let Ok(loaded) = Board::open(folder, board)
            {
                self.active.open.insert(board.clone(), Tab::new(loaded));
            }
            Rc::make_mut(&mut self.pending).entry(key).or_insert(words);
        }
        let mut labels = self
            .pending
            .iter()
            .filter(|(field, _)| matches!(field, Input::Arrow { .. }))
            .peekable();
        draft.changes(drafts, labels.peek().is_some(), || {
            labels.collect::<Vec<_>>()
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
        *self = Self {
            active: owner
                .as_ref()
                .and_then(|id| parked.remove(id))
                .unwrap_or_default(),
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
        self.active.viewport.cancel_nudge();
        if matches!(
            self.mode,
            Mode::Search {
                placement: Placement::Add(_),
                ..
            }
        ) {
            let search = (self.actions.words().to_owned(), self.actions.place.take());
            if let Some(tab) = self.tab_mut() {
                tab.search = search;
            }
        }
        self.mode = Mode::Browse;
        self.actions = actions::State::default();
        self.error = None;
    }

    fn switch(&mut self, name: Option<String>) {
        self.history = None;
        self.reset();
        self.read_error = None;
        let previous = std::mem::take(&mut self.active.viewport);
        if let Some(tab) = self.tab_mut() {
            tab.parked = previous;
        }
        self.active.current = name;
        if let Some(tab) = self.tab_mut() {
            self.active.viewport = std::mem::take(&mut tab.parked);
        }
    }

    fn install(&mut self, board: Board) {
        let name = board.name().to_owned();
        self.active.open.insert(name.clone(), Tab::new(board));
        self.switch(Some(name));
    }

    fn load(&mut self, name: String) {
        if let Some(tab) = self.active.open.get_mut(&name) {
            let refresh = tab.refresh();
            self.switch(Some(name));
            self.read_error = refresh.err();
        } else if let Some((_, folder)) = &self.owner {
            match Board::open(folder, &name) {
                Ok(board) => self.install(board),
                Err(why) => {
                    self.switch(Some(name));
                    self.read_error = Some(why);
                }
            }
        }
    }

    fn index_names(&mut self) {
        self.active.removed.retain(|tab| {
            self.names
                .binary_search_by(|name| name.as_str().cmp(tab.board.name()))
                .is_err()
        });
        self.name_choices = Revised::new(ChoiceList::new(
            self.names
                .iter()
                .map(|name| (name.clone(), name.clone(), None)),
        ));
    }

    fn reload(&mut self) {
        let Some((_, folder)) = &self.owner else {
            return;
        };
        self.names = match canvas::list(folder) {
            Ok(names) => names,
            Err(why) => {
                self.read_error = Some(why);
                return;
            }
        };
        self.index_names();
        self.active
            .open
            .retain(|key, _| self.names.binary_search(key).is_ok());
        let next = self
            .active
            .current
            .clone()
            .filter(|name| self.names.binary_search(name).is_ok())
            .or_else(|| self.names.first().cloned());
        if let Some(name) = next {
            self.load(name);
        } else {
            self.switch(None);
        }
    }

    /// Keep the viewport, selection and unfinished drafts with a renamed board, also on Undo.
    fn renamed(&mut self, old: String) {
        self.history = None;
        let Some(tab) = self.active.open.remove(&old) else {
            return;
        };
        let name = tab.board.name().to_owned();
        self.active.current = Some(name.clone());
        self.active.open.insert(name.clone(), tab);
        self.pending = Rc::new(
            Rc::unwrap_or_clone(std::mem::take(&mut self.pending))
                .into_iter()
                .map(|(mut key, words)| {
                    if let Input::Rename(board) | Input::Arrow { board, .. } = &mut key
                        && *board == old
                    {
                        board.clone_from(&name);
                    }
                    (key, words)
                })
                .collect(),
        );
        self.names.retain(|s| *s != old);
        self.names.push(name);
        self.names.sort();
        self.index_names();
        self.reset();
    }

    fn resume(&mut self, field: Input) {
        if let Input::Arrow { board, .. } = &field
            && self.names.binary_search(board).is_ok()
        {
            self.load(board.clone());
        } else {
            self.reset();
        }
        self.mode = Mode::Form {
            purpose: Purpose::Field(field),
            focus: true,
        };
    }

    fn park_name(&mut self, name: &str) -> Option<Uuid> {
        let pending = Rc::make_mut(&mut self.pending);
        let proposal = pending.remove(&Input::Rename(name.to_owned()))?;
        let token = crate::hermetic::new_uuid();
        pending.insert(Input::RemovedName(name.to_owned(), token), proposal);
        Some(token)
    }

    fn remove_board(&mut self) -> Result<(), String> {
        let Some(tab) = self.tab_mut() else {
            return Ok(());
        };
        tab.board.remove()?;
        let name = tab.board.name().to_owned();
        self.switch(None);
        if let Some(mut tab) = self.active.open.remove(&name) {
            tab.removed_name = self.park_name(&name);
            self.active.removed.push(tab);
        }
        self.reload();
        Ok(())
    }

    fn submit(&mut self, reviewed: Option<&str>) -> Result<(), String> {
        let Mode::Form { ref purpose, .. } = self.mode else {
            return Ok(());
        };
        let field = purpose.field().clone();
        if field.missing(self) {
            return Err("Copy or discard this draft. Its canvas or arrow is missing.".into());
        }
        if field.conflict(self).as_deref() != reviewed {
            return Err("The label changed. Choose which version to use.".into());
        }
        let words = field.words(self);
        let words = words.as_str();
        match &field {
            Input::RemovedName(..) => return Ok(()),
            Input::Name => {
                let Some((_, folder)) = &self.owner else {
                    return Ok(());
                };
                let board = Board::create(folder, words)?;
                self.names.push(board.name().to_owned());
                self.names.sort();
                self.index_names();
                self.install(board);
                self.active.viewport.focus_add();
            }
            Input::Rename(name) => {
                let Some(tab) = self.tab_mut().filter(|tab| tab.board.name() == name) else {
                    return Err("Choose the canvas to rename again.".into());
                };
                tab.board.rename(words)?;
            }
            Input::Arrow {
                board,
                from,
                to,
                edge,
            } => {
                let tab = self
                    .active
                    .open
                    .get_mut(board)
                    .ok_or("Open the canvas before adding this arrow.")?;
                match edge {
                    Some(id) => tab.board.label(id, from, to, words)?,
                    None => tab.board.connect(from, to, words)?,
                }
                tab.selection = Some(from.clone());
                self.reset();
                self.active.viewport.return_to(from);
            }
        }
        // Retire this command before moving any other drafts to the new name.
        Rc::make_mut(&mut self.pending).remove(&field);
        if let Input::Rename(name) = field {
            self.renamed(name);
        }
        Ok(())
    }
}

fn board(root: &SplatRoot) -> Option<&Board> {
    root.pages.canvas.tab().map(|tab| &tab.board)
}

fn selected(root: &SplatRoot) -> Option<&str> {
    root.pages.canvas.tab()?.selection.as_deref()
}

/// Never resolve a card by its title. Two files can share a name, and
/// a different note can take a typed note's former path after a rename.
fn resolved(root: &SplatRoot, id: &str) -> Option<usize> {
    resolve(&root.app, board(root)?.card(id)?)
}

fn resolve(app: &crate::Splat, card: &canvas::Card) -> Option<usize> {
    let campaign = app.campaigns.active_id()?;
    let index = app.lookup.index()?;
    let at = index.campaign_file(campaign, &card.file)?;
    let item = &index.items[at];
    (crate::world::is_world(item) && card.note_id.is_none_or(|note| item.entry.id == note))
        .then_some(at)
}

fn title(root: &SplatRoot, id: &str) -> String {
    if let Some(at) = resolved(root, id)
        && let Some(index) = root.app.lookup.index()
    {
        return index.shown_name(at);
    }
    board(root)
        .and_then(|b| b.card(id))
        .map(|c| c.file.clone())
        .unwrap_or_default()
}

/// Identify both the placement and the file it showed when pressed.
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
        // The World reader navigates by ID. A sync copy with that same ID
        // must never take this card to the other file.
        if Self::current(root, &self.card).as_ref() != Some(self)
            || !root
                .app
                .lookup
                .index()
                .is_some_and(|index| index.position(self.file.id()) == resolved(root, &self.card))
        {
            error(
                root,
                format!(
                    "Check {}. The note changed or shares its ID with another file.",
                    self.file.path()
                ),
            );
            cx.notify();
            return;
        }
        go_to(root, &self.card);
        history(root, false);
        root.app.world_page.reveal(self.campaign, self.file.id());
        root.show_page(crate::Page::World, cx);
        window.focus(&root.focus, cx);
    }
}

fn error(root: &mut SplatRoot, reason: String) {
    root.pages.canvas.error = Some(reason);
}

fn finish_editing(root: &mut SplatRoot) {
    if matches!(root.pages.canvas.mode, Mode::Editing(_)) {
        cancel(root);
    }
}

fn cancel(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    // Cancel explicitly dismisses the search. A click on a card only parks it.
    if matches!(state.mode, Mode::Search { .. }) {
        state.actions = actions::State::default();
    }
    if let Some(id) = state.tab().and_then(|tab| tab.selection.clone()) {
        if !matches!(state.mode, Mode::Search { .. } | Mode::Overview(_)) {
            state.active.viewport.return_to(&id);
        } else if let Some(card) = state.tab().and_then(|tab| tab.board.card(&id))
            && state.active.viewport.title_visible(card)
        {
            state.active.viewport.resume(&id);
        } else {
            state.active.viewport.focus_add();
        }
    } else if state.tab().is_some() {
        state.active.viewport.focus_add();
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
    let preview = matches!(state.mode, Mode::Search { .. });
    let Some(tab) = state.tab_mut() else { return };
    if tab.board.card(id).is_none() {
        return;
    }
    if target && let Some(from) = &tab.selection {
        if from == id {
            state.error = Some("Choose another card for this arrow.".into());
            return;
        }
        let field = Input::Arrow {
            board: tab.board.name().to_owned(),
            from: from.clone(),
            to: id.to_owned(),
            edge: None,
        };
        state.mode = Mode::Form {
            purpose: Purpose::Field(field),
            focus: true,
        };
        state.error = None;
    } else {
        tab.selection = Some(id.to_owned());
        state.reset();
        // The temporary view can be looking at a different part of the
        // board. A press on the preview's title or text leaves that view.
        if preview {
            viewport::reveal(root, id);
        }
    }
}

/// Navigation lands on the actual placement, ready for the next keystroke.
/// An arrow target instead gives the keyboard to the label field.
fn go_to(root: &mut SplatRoot, id: &str) {
    choose_card(root, id);
    if matches!(root.pages.canvas.mode, Mode::Browse) && selected(root) == Some(id) {
        root.pages.canvas.active.viewport.return_to(id);
    }
}

fn card_visit(root: &SplatRoot, tab: &Tab, id: Option<&str>) -> CardVisit {
    CardVisit {
        opened: tab.opened,
        board: tab.board.name().to_owned(),
        target: match id {
            Some(id) => CanvasTarget::Card(id.to_owned()),
            None => CanvasTarget::View(root.pages.canvas.active.viewport.scroll.offset()),
        },
        title: id.map_or_else(|| "Canvas".to_owned(), |id| title(root, id)),
    }
}

fn jump(root: &mut SplatRoot, from: Option<&str>, to: &str) {
    let from = from.or_else(|| selected(root));
    if !connect_mode(root)
        && from != Some(to)
        && let Some(tab) = root.pages.canvas.tab()
        && from.is_none_or(|id| tab.board.card(id).is_some())
        && tab.board.card(to).is_some()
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
            }
            state.active.viewport.scroll.set_offset(offset);
            state.active.viewport.focus_add();
        }
    }
}

fn edit_card(root: &mut SplatRoot, id: &str, at: Option<usize>) {
    if editing(root, id) {
        return;
    }
    let target = connect_mode(root);
    choose_card(root, id);
    if !target && selected(root) == Some(id) && resolved(root, id).is_some() {
        root.pages.canvas.mode = Mode::Editing(note::State::Existing(at));
    }
}

/// Ctrl+N on World and the Add note button share their placement rule.
pub(super) fn add_note(root: &mut SplatRoot) {
    visit(root);
    if matches!(
        root.pages.canvas.mode,
        Mode::Search {
            placement: Placement::Add(_),
            ..
        }
    ) {
        root.pages.canvas.actions.refocus();
    } else if let Some(board) = board(root) {
        let room = root.pages.canvas.active.viewport.width();
        let at = viewport::next_position(board, room);
        search(root, Placement::Add(Some(at)));
    } else if !matches!(root.pages.canvas.mode, Mode::Form { .. }) {
        controls::name(root);
    }
}

fn search(root: &mut SplatRoot, placement: Placement) {
    let state = &mut root.pages.canvas;
    if let Mode::Search {
        placement: Placement::Add(current),
        ..
    } = &mut state.mode
        && let Placement::Add(point) = &placement
    {
        *current = *point;
        state.actions.refocus();
        return;
    }
    state.reset();
    if matches!(placement, Placement::Add(_))
        && let Some(tab) = state.tab_mut()
    {
        let (words, place) = std::mem::take(&mut tab.search);
        state.actions.resume(words);
        state.actions.place = place;
    }
    state.mode = Mode::Search {
        placement,
        preview: Box::new(state.active.viewport.preview()),
    };
}

fn reconnect(root: &mut SplatRoot, id: &str) {
    if connect_mode(root) {
        choose_card(root, id);
    } else {
        // An outside move is a suggestion only. Never use the old title
        // or a borrowed path as proof of the note's identity.
        let suggestion = board(root)
            .and_then(|b| b.card(id)?.note_id)
            .and_then(|note| {
                let (campaign, index) = super::world::world(root)?;
                let item = &index.items[index.position(note)?];
                (item.entry.id == note
                    && index.campaign_file(campaign.id, &item.entry.path) == index.position(note)
                    && crate::world::is_world(item)
                    && index.duplicate_copies(item).is_none())
                .then(|| item.entry.name.clone())
            });
        search(root, Placement::Reconnect(id.to_owned()));
        if let Some(name) = suggestion {
            root.pages.canvas.actions.resume(name);
        }
    }
}

enum Source<'a> {
    Existing(&'a Item),
    Created(&'a str, Option<Uuid>),
}

fn place(root: &mut SplatRoot, source: Source<'_>) -> Option<canvas::Placement> {
    let Mode::Search { placement, .. } = &root.pages.canvas.mode else {
        return None;
    };
    place_on_board(root, source, placement.clone())
}

/// Both World menus name the destination shown at the time of the press.
/// A campaign or board switch invalidates the command.
#[derive(Clone)]
pub(super) struct Add {
    campaign: Uuid,
    canvas: Option<String>,
    note: Note,
}

impl Add {
    pub(super) fn new(root: &SplatRoot, campaign: Uuid, note: &Note) -> Self {
        Self {
            campaign,
            canvas: root.pages.canvas.active.current.clone(),
            note: note.clone(),
        }
    }

    pub(super) fn destination(&self) -> &str {
        self.canvas.as_deref().unwrap_or("New canvas…")
    }

    pub(super) fn can_choose(&self) -> bool {
        self.canvas.is_some()
    }

    pub(super) fn choose(&self, root: &mut SplatRoot) {
        if root.app.campaigns.active_id() == Some(self.campaign)
            && root.app.page == crate::Page::World
        {
            root.app.world_page.show_canvases();
            let state = &mut root.pages.canvas;
            state.reset();
            state.mode = Mode::Destination {
                note: Box::new(self.note.clone()),
                focus: true,
            };
        }
    }

    pub(super) fn press(&self, root: &mut SplatRoot) {
        if root.app.page != crate::Page::World
            || root.app.campaigns.active_id() != Some(self.campaign)
            || root.pages.canvas.active.current != self.canvas
        {
            return;
        }
        root.app.world_page.show_canvases();
        let state = &mut root.pages.canvas;
        state.reset();
        if self.canvas.is_none() {
            state.mode = Mode::Form {
                purpose: Purpose::WithNote(Box::new(self.note.clone())),
                focus: true,
            };
        } else {
            from_world(root, &self.note);
        }
    }
}

/// Opening a note already placed on this canvas reveals that card and keeps
/// the previous board action available for Undo.
fn from_world(root: &mut SplatRoot, note: &Note) {
    let Some((campaign, index)) = super::world::world(root) else {
        return;
    };
    let Some(at) = index.campaign_file(campaign.id, &note.path).filter(|&at| {
        let item = &index.items[at];
        item.entry.id == note.id && crate::world::is_world(item)
    }) else {
        error(
            root,
            format!("{} changed or moved. Choose the note again.", note.path),
        );
        return;
    };
    place_on_board(
        root,
        Source::Existing(&index.items[at]),
        Placement::Add(None),
    );
}

fn place_on_board(
    root: &mut SplatRoot,
    source: Source<'_>,
    placement: Placement,
) -> Option<canvas::Placement> {
    // The outline, reader and Add note all find the same placement. A
    // reconnect is an explicit edit to a particular card, even for a file
    // that already appears elsewhere on this board.
    let (file, note_id) = match source {
        Source::Existing(item) => {
            let entry = &item.entry;
            if matches!(placement, Placement::Add(_))
                && let Some(card) = board(root).and_then(|b| b.placement(&entry.path, entry.id))
            {
                let id = card.id.clone();
                root.pages.canvas.actions.placed();
                go_to(root, &id);
                return None;
            }
            (
                entry.path.as_str(),
                (entry.kind == "world").then_some(entry.id),
            )
        }
        Source::Created(path, id) => (path, id),
    };
    let room = root.pages.canvas.active.viewport.width();
    let state = &mut root.pages.canvas;
    let tab = state.tab_mut()?;
    let result = match placement {
        Placement::Reconnect(id) => tab.board.reconnect(&id, file, note_id).map(|()| id),
        Placement::Add(at) => {
            let (x, y) = at.unwrap_or_else(|| viewport::next_position(&tab.board, room));
            tab.board.add(
                file,
                note_id,
                x,
                y,
                viewport::CARD_WIDTH,
                viewport::CARD_HEIGHT,
            )
        }
    };
    match result {
        Ok(id) => {
            root.pages.canvas.actions.placed();
            if matches!(source, Source::Created(..)) {
                choose_card(root, &id);
                root.pages.canvas.mode = Mode::Editing(note::State::New);
                return board(root)?.placement_undo();
            } else {
                go_to(root, &id);
            }
        }
        Err(reason) if matches!(source, Source::Created(..)) => error(
            root,
            format!("Created {file}. Could not add its card. {reason}"),
        ),
        Err(reason) => error(root, reason),
    }
    None
}

fn change(root: &mut SplatRoot, write: impl FnOnce(&mut Board) -> Result<(), String>) {
    let state = &mut root.pages.canvas;
    if let Some(tab) = state.tab_mut() {
        state.error = write(&mut tab.board).err();
    }
}

fn move_card(root: &mut SplatRoot, id: &str, x: i32, y: i32) {
    change(root, |b| b.move_card(id, x, y));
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

impl State {
    fn refresh(&mut self, outside: bool) -> bool {
        let Some(tab) = self.tab_mut() else {
            return false;
        };
        let before = tab.board.revision();
        let selected = tab.selection.is_some();
        let error = if outside {
            tab.refresh().err()
        } else {
            match tab.board.follow_write() {
                Ok(false) => return false,
                Ok(true) => {
                    tab.keep_selection();
                    tab.unreadable = false;
                    None
                }
                Err(why) => {
                    tab.unreadable = true;
                    Some(why)
                }
            }
        };
        let changed = before != tab.board.revision();
        if selected && tab.selection.is_none() {
            if matches!(self.mode, Mode::Editing(_) | Mode::Target) {
                self.reset();
            }
            self.active.viewport.focus_add();
        }
        let previous = std::mem::replace(&mut self.read_error, error);
        changed || previous != self.read_error
    }
}

/// Check just the visible board, including when returning from another editor.
pub(crate) fn poll(root: &mut SplatRoot, activated: bool) {
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if !visible {
        state.follow = Default::default();
    } else if state.follow.due(true, activated, &root.ctx) && state.refresh(true) {
        root.ctx.request_repaint();
    }
}

/// A tab's opening revision follows rename and Undo. Its name alone can
/// be reused. Recheck inactive destinations before the window takes a step.
pub(crate) fn history(root: &mut SplatRoot, navigating: bool) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if state.owner.as_ref().map(|owner| owner.0) != Some(campaign) {
        return;
    }
    if navigating {
        state.refresh(true);
    }
    let key = state.tab().map(|tab| {
        (
            tab.board.revision(),
            root.app.lookup.index().map(|i| i.generation()),
            tab.unreadable,
        )
    });
    if navigating || key != state.history || state.history.is_none() && visible {
        state.history = key;
        let mut checked = std::collections::HashSet::new();
        let current = state
            .tab()
            .map(|tab| (tab.opened, tab.board.name().to_owned()));
        root.places.refresh_cards(campaign, |visit| {
            if let Some((opened, name)) = &current
                && visit.opened == *opened
            {
                visit.board.clone_from(name);
            }
            let Some(tab) = state
                .active
                .open
                .get_mut(&visit.board)
                .filter(|tab| tab.opened == visit.opened)
            else {
                return false;
            };
            if navigating
                && state.active.current.as_ref() != Some(&visit.board)
                && checked.insert(tab.opened)
            {
                let _ = tab.refresh();
            }
            if tab.unreadable {
                return false;
            }
            if let CanvasTarget::Card(id) = &visit.target {
                let Some(card) = tab.board.card(id) else {
                    return false;
                };
                visit.title = resolve(&root.app, card)
                    .and_then(|at| root.app.lookup.index().map(|index| index.shown_name(at)))
                    .unwrap_or_else(|| card.file.clone());
            }
            true
        });
    }
    if visible && root.places.card().is_some() {
        let current = root
            .pages
            .canvas
            .tab()
            .filter(|tab| !tab.unreadable)
            .map(|tab| card_visit(root, tab, tab.selection.as_deref()));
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
        panel = panel.child(kit::secondary_text(
            "Create a canvas to arrange notes and connect ideas.",
        ));
    }
    panel = panel.children(controls::footer(root, &scope, cx));
    let panel = panel.on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, cx| {
        if event.keystroke.key == "escape"
            && !event.keystroke.modifiers.modified()
            && matches!(
                root.pages.canvas.mode,
                Mode::Target | Mode::Overview(_) | Mode::Search { .. } | Mode::Destination { .. }
            )
        {
            cancel(root);
            cx.stop_propagation();
            cx.notify();
        }
    }));
    let surface = scope.surface(kit::layer::scroll_room(panel, theme::FOCUS_WIDTH));
    kit::tabs::scope(kit::v_flex().size_full().child(surface), controls::TABS).into_any_element()
}
