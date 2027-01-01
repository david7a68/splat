//! The canvases of a campaign, on World and beside a session draft. A card owns its place and
//! its arrows. World owns the words of the note.
mod actions;
mod controls;
mod note;
mod properties;
#[cfg(test)]
pub(crate) mod tests;
mod text;
mod viewport;
pub(crate) use viewport::{drag_modifiers, key_sections, note_input, takes_zoom_keys, zoom_key};

use crate::canvas::{self, Board};
use crate::design::acts::{Acts, Redo, RedoWords};
use crate::design::memo::{Revised, Revision};
use crate::design::{HasUndo, ResultOrder};
use crate::gui::{SplatRoot, kit, theme};
use crate::lookup::{Item, NoteFile};
use crate::persistence::Campaign;
use crate::places::{CanvasTarget, CardVisit};
use crate::sessions::page::Panel;
use crate::world::{
    files::Note,
    texts::{DraftPart, DraftUse},
};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, Window,
};
use splat_campaign::file_batch::FileAct;
use splat_content::matching::choices::ChoiceList;
use splat_content_ui::link_rename::kept_links;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

type Owner = (Uuid, PathBuf);

#[derive(Default)]
pub(crate) struct Workspace {
    text: text::Drafts,
    open: HashMap<String, Tab>,
    current: Option<String>,
    pub(crate) acts: Acts<SplatRoot>,
    editors: super::world::reader::visits::Visits<(Revision, String, Uuid)>,
    properties: properties::State,
}

#[derive(Default)]
pub(crate) struct State {
    owner: Option<Owner>,
    pub(crate) active: Workspace,
    parked: HashMap<Uuid, Workspace>,
    names: Vec<String>,
    names_changed: bool,
    name_choices: Revised<ChoiceList<String>>,
    follow: crate::screen::Follow,
    history: Option<(Revision, Option<u64>, bool)>,
    // The open picker borrows its list from the snapshot that supplied its rows.
    cards: Rc<controls::Cards>,
    copied: Option<kit::Copied<Subject>>,
    read_error: Option<String>,
    error: Option<String>,
    mode: Mode,
    reconnect: actions::State,
    blank: viewport::State,
    board_focus: Option<gpui::FocusHandle>,
    /// The place on the board survives a trip to the toolbar or a menu.
    /// It belongs to this visit, never to a selection or a keyboard action.
    visit_group: Option<(Revision, String)>,
}

struct Selection {
    id: String,
    mode: Selected,
}

enum Selected {
    Arrow(Ends),
    Cards(HashSet<String>),
    Editing(note::State),
}

impl Selection {
    fn new(id: String) -> Self {
        Self {
            id,
            mode: Selected::Cards(HashSet::new()),
        }
    }

    fn cards(&self) -> splat_canvas_layout::Selection<'_> {
        let others = match &self.mode {
            Selected::Cards(others) => Some(others),
            _ => None,
        };
        splat_canvas_layout::Selection {
            primary: &self.id,
            others,
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.cards().contains(id)
    }

    fn single(&self) -> bool {
        !matches!(&self.mode, Selected::Cards(ids) if !ids.is_empty())
    }

    fn pair(&self) -> bool {
        matches!(&self.mode, Selected::Cards(ids) if ids.len() == 1)
    }

    /// The card is selected, and no other one is.
    fn only(&self, id: &str) -> bool {
        self.id == id && self.single()
    }

    fn members(&self) -> HashSet<String> {
        self.cards().ids().cloned().collect()
    }
}

enum Compact {
    Move,
    /// A discarded draft belongs to a card, even when the canvas file changes.
    Discard(String),
    Created(String, ResultOrder),
}

impl Compact {
    fn object(&self, tab: &Tab) -> String {
        match self {
            Self::Discard(key) => key.clone(),
            Self::Move | Self::Created(..) => tab.key(),
        }
    }
}

struct Tab {
    /// The first revision names this tab through a rename and its Undo.
    opened: Revision,
    /// Undo of creation can own this tab until Redo restores it or gives it up.
    alive: Rc<()>,
    board: Board,
    names: std::cell::RefCell<Rc<controls::Cards>>,
    labels: Vec<Form>,
    /// The layout that its last act left. The result ends when the layout changes again.
    acted: Option<Revision>,
    compact: Option<(ResultOrder, Compact)>,
    selection: Option<Selection>,
    /// The text card that the DM made last. With no selection, the next card stands beside it.
    made: Option<String>,
    unreadable: bool,
    view: viewport::State,
    search: actions::State,
}

const BESIDE: &str = "beside ";

impl Tab {
    fn new(board: Board) -> Self {
        Self {
            opened: board.revision(),
            alive: Rc::new(()),
            board,
            names: Default::default(),
            labels: Vec::new(),
            acted: None,
            compact: None,
            selection: None,
            made: None,
            unreadable: false,
            view: Default::default(),
            search: Default::default(),
        }
    }

    /// Attach the same saved name to the visible result and its Undo.
    fn identify(&mut self, name: String) {
        if let Some(wrote) = &mut self.board.wrote {
            wrote.words = format!("{} “{name}”.", wrote.words.trim_end_matches('.'));
            wrote.undo = format!("{} “{name}”", wrote.undo);
        }
    }

    /// Read the new direction, number and label only after the checked write.
    /// A newly drawn arrow is appended to the file.
    fn saved_arrow(&mut self, app: &crate::Splat, id: Option<&str>) {
        let edge = match id {
            Some(id) => self.board.edge(id),
            None => self.board.edges().last(),
        };
        if let Some(edge) = edge {
            self.identify(self.arrow_name(app, edge));
        }
    }

    fn key(&self) -> String {
        format!("{:?}", self.opened)
    }

    fn unfinished_labels(&self) -> impl DoubleEndedIterator<Item = &Form> {
        self.labels.iter().filter(|form| form.unfinished())
    }

    /// The owner of a warning about this canvas. It shows only while the canvas is on screen.
    fn beside(&self) -> String {
        format!("{BESIDE}{}", self.key())
    }

    fn cards(selection: Option<&Selection>) -> Option<&Selection> {
        selection.filter(|s| !matches!(s.mode, Selected::Arrow(_)))
    }

    /// All the selected cards if this card is one of them, else this card alone.
    /// The selected cards, if this card is one of them.
    fn selection_with(&self, id: &str) -> Option<&Selection> {
        Self::cards(self.selection.as_ref()).filter(|selection| selection.contains(id))
    }

    fn with_selected(&self, id: &str) -> HashSet<String> {
        self.selection_with(id)
            .map(Selection::members)
            .unwrap_or_else(|| HashSet::from([id.to_owned()]))
    }

    /// An act on the first card also changes the other one.
    fn moves_with(&self, id: &str, other: &str) -> bool {
        let chosen = Self::cards(self.selection.as_ref());
        id == other || chosen.is_some_and(|chosen| chosen.contains(id) && chosen.contains(other))
    }

    fn selected(&self) -> Option<&str> {
        Some(&Self::cards(self.selection.as_ref())?.id)
    }

    fn arrow(&self) -> Option<&str> {
        let selection = self.selection.as_ref()?;
        matches!(selection.mode, Selected::Arrow(_)).then_some(&selection.id)
    }

    /// Free space for a card or a picker of this size.
    fn suggest(&mut self, size: (i32, i32), shifted: gpui::Point<Pixels>) -> Site {
        self.view.suggest(
            &self.board,
            Self::cards(self.selection.as_ref())
                .map(|s| &s.id)
                .or(self.made.as_ref())
                .map(String::as_str),
            size,
            shifted,
        )
    }

    fn selection_gone(&self) -> bool {
        let Some(selection) = &self.selection else {
            return false;
        };
        let missing = |id: &String| self.board.card(id).is_none_or(canvas::Card::is_group);
        match &selection.mode {
            Selected::Arrow(ends) => ends.edge(&self.board, &selection.id).is_none(),
            Selected::Cards(ids) if !ids.is_empty() => {
                missing(&selection.id) || ids.iter().any(missing)
            }
            _ => self.board.card(&selection.id).is_none(),
        }
    }

    /// Splat's own change can move an end of an arrow. The selection and the unfinished words
    /// stay with it. After an outside change of an end, the same ID is another arrow.
    fn follow_arrows<T>(&mut self, change: impl FnOnce(&mut Board) -> T) -> T {
        let selected = self.selection.as_mut().and_then(|s| match &mut s.mode {
            Selected::Arrow(ends) => Some((s.id.as_str(), ends)),
            _ => None,
        });
        let labels = self.labels.iter_mut();
        let labels = labels.filter_map(|form| match &mut form.field {
            Field::Arrow { ends, edge } => Some((edge.id()?, ends)),
            _ => None,
        });
        let held = selected.into_iter().chain(labels);
        let held: Vec<_> = held
            .map(|(id, ends)| {
                let before = self.board.edge(id).map(|edge| ends.joins(&Ends::of(edge)));
                (id, ends, before)
            })
            .collect();
        let did = change(&mut self.board);
        for (id, ends, before) in held {
            let now = self.board.edge(id).map(Ends::of);
            match (before, now) {
                (Some(true), Some(now)) => *ends = now,
                // Another arrow with this ID came to the same two cards.
                (Some(false), Some(now)) if ends.joins(&now) => ends.lost = true,
                _ => {}
            }
        }
        did
    }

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
        if self.selection_gone() {
            self.selection = None;
        }
        read.err()
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Text(Box<text::Visit>),
    Search(Placement),
    Target,
    Destination {
        note: Box<Note>,
        focus: bool,
    },
    Form(Form),
    Label,
}

#[derive(Clone)]
enum Placement {
    Add {
        site: Site,
        from: Option<viewport::Pull>,
    },
    Reconnect(Repair),
}

/// A repair belongs to the missing reference that opened the picker.
#[derive(Clone)]
struct Repair {
    id: String,
    file: String,
    note: Option<Uuid>,
}

impl Repair {
    fn check(&self, root: &mut SplatRoot) -> Result<(), String> {
        root.pages.canvas.refresh(true);
        if let Some(why) = &root.pages.canvas.read_error {
            return Err(why.clone());
        }
        let board = board(root).ok_or("Open a canvas first.")?;
        if board
            .card(&self.id)
            .is_some_and(|card| card.note() && card.file == self.file && card.note_id == self.note)
        {
            return Ok(());
        }
        let name = board.name();
        let why = format!(
            "{name}.canvas changed. Check the card for {} again.",
            self.file
        );
        cancel(root);
        Err(why)
    }
}

impl Placement {
    fn pull(&self) -> Option<&viewport::Pull> {
        match self {
            Self::Add { from, .. } => from.as_ref(),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Site {
    at: (i32, i32),
    /// Only a suggested position can move the board.
    pan: Option<AutoPan>,
}

#[derive(Clone)]
struct AutoPan {
    by: gpui::Point<Pixels>,
    to: CanvasTarget,
}

struct Form {
    field: Field,
    words: String,
    was: SavedWords,
    focus: bool,
    name_error: Option<String>,
}

/// Only the outside words the form shows may be replaced on a second save.
enum SavedWords {
    Opened(String),
    Changed(String),
}

impl SavedWords {
    fn words(&self) -> &str {
        match self {
            Self::Opened(words) | Self::Changed(words) => words,
        }
    }

    fn accepts(&mut self, now: &str, proposed: &str) -> bool {
        if now == self.words() || now == proposed {
            return true;
        }
        *self = Self::Changed(now.to_owned());
        false
    }
}

impl Form {
    fn unfinished(&self) -> bool {
        self.words != self.was.words()
    }
}

#[derive(Clone)]
enum Field {
    Name(Option<Box<Note>>),
    MakeNote { id: String, revision: Revision },
    Group(String),
    Rename,
    Duplicate,
    Arrow { ends: Ends, edge: Arrow },
}

/// A new arrow can start on a chosen side. A saved arrow owns its sides in the file.
#[derive(Clone)]
enum Arrow {
    New(Option<canvas::Side>),
    Saved(String),
}

impl From<String> for Arrow {
    fn from(id: String) -> Self {
        Self::Saved(id)
    }
}

impl Arrow {
    fn id(&self) -> Option<&str> {
        match self {
            Self::Saved(id) => Some(id),
            Self::New(_) => None,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Ends {
    from: String,
    to: String,
    /// The arrow went away, and another one took its ID and its cards.
    lost: bool,
}

impl Ends {
    fn edge<'a>(&self, board: &'a Board, id: &str) -> Option<&'a canvas::Edge> {
        board.edge(id).filter(|edge| self.joins(&Self::of(edge)))
    }

    fn of(edge: &canvas::Edge) -> Self {
        Self {
            from: edge.from.clone(),
            to: edge.to.clone(),
            lost: false,
        }
    }

    /// The same two cards, in either direction: Reverse, and its Undo, keep the arrow.
    fn joins(&self, other: &Self) -> bool {
        let (from, to) = (&other.from, &other.to);
        let same = |ends| (&self.from, &self.to) == ends;
        !self.lost && !other.lost && (same((from, to)) || same((to, from)))
    }
}

impl Field {
    fn arrow(&self) -> Option<(&Ends, Option<&str>)> {
        match self {
            Self::Arrow { ends, edge } => Some((ends, edge.id())),
            _ => None,
        }
    }

    /// An arrow that is on the board has an id. A new one has only its ends.
    fn same_arrow(&self, other: &Self) -> bool {
        match (self.arrow(), other.arrow()) {
            (Some((ends, Some(id))), Some((others, Some(other)))) => {
                id == other && ends.joins(others)
            }
            (Some((ends, None)), Some((others, None))) => ends == others,
            _ => false,
        }
    }

    fn label<'a>(&self, board: &'a Board) -> Result<Option<&'a str>, String> {
        let Some((ends, Some(id))) = self.arrow() else {
            return Ok(None);
        };
        let edge = ends
            .edge(board, id)
            .ok_or("The arrow is no longer on this canvas.")?;
        Ok(Some(&edge.label))
    }
}

impl State {
    /// The unsaved labels of arrows, each with the file of its canvas.
    pub(crate) fn label_uses(&self) -> impl Iterator<Item = DraftUse> {
        self.active.open.iter().flat_map(|(name, tab)| {
            tab.unfinished_labels().map(move |form| DraftUse {
                part: DraftPart::Label(form.words.to_string()),
                // With the saved words: an emptied label is an edit too.
                ..DraftUse::in_file(
                    format!("Canvases/{name}.canvas"),
                    format!("{}\n{}", form.was.words(), form.words),
                )
            })
        })
    }

    fn viewport(&mut self) -> &mut viewport::State {
        let name = self.active.current.as_ref();
        match name.and_then(|name| self.active.open.get_mut(name)) {
            Some(tab) => &mut tab.view,
            None => &mut self.blank,
        }
    }

    fn adding(&self) -> bool {
        matches!(self.mode, Mode::Search(Placement::Add { .. }))
    }

    // A deliberate pan or zoom (including either scrollbar) ends the automatic pan.
    fn proposal(&mut self) -> Option<((i32, i32), gpui::Point<Pixels>)> {
        let here = self.tab()?.view.place();
        let Mode::Search(Placement::Add {
            site: Site { at, pan: Some(pan) },
            ..
        }) = &mut self.mode
        else {
            return None;
        };
        if pan.to != here {
            pan.by = Default::default();
        }
        Some((*at, pan.by))
    }

    fn search(&mut self) -> &mut actions::State {
        if self.adding()
            && let Some(name) = &self.active.current
            && let Some(tab) = self.active.open.get_mut(name)
        {
            return &mut tab.search;
        }
        &mut self.reconnect
    }

    /// A name form that the tab or the menu of this canvas opened.
    fn names_file(&self) -> bool {
        matches!(
            self.mode,
            Mode::Form(Form {
                field: Field::Rename | Field::Duplicate,
                ..
            })
        )
    }

    fn open_form(&mut self, field: Field, was: String) {
        self.reset();
        let form = Form {
            field,
            words: was.clone(),
            was: SavedWords::Opened(was),
            focus: true,
            name_error: None,
        };
        if form.field.arrow().is_some() {
            self.resume_label(Some(form));
        } else {
            self.mode = Mode::Form(form);
        }
    }

    /// The name of a group, in the form of the page.
    fn open_group(&mut self, id: &str) {
        let label = self.tab().and_then(|tab| tab.board.group_name(id).ok());
        if let Some(label) = label.map(str::to_owned) {
            self.open_form(Field::Group(id.to_owned()), label);
        }
    }

    /// The form of a group ends, and the group has the keyboard.
    fn back_to_group(&mut self, id: &str) {
        self.resume();
        if self.tab().is_some_and(|tab| tab.board.card(id).is_some()) {
            self.viewport().resume(id);
        }
    }

    fn form_mut(&mut self) -> Option<&mut Form> {
        match self.mode {
            Mode::Form(ref mut form) => Some(form),
            Mode::Label => self.tab_mut()?.labels.last_mut(),
            _ => None,
        }
    }

    fn name_waits(&self) -> bool {
        matches!(&self.mode, Mode::Form(form) if form.unfinished())
    }

    /// False if a form holds an unsaved name. The form then says what to do first.
    fn name_settled(&mut self) -> bool {
        let waits = self.name_waits();
        if let Mode::Form(form) = &mut self.mode
            && waits
        {
            form.name_error = Some("Save or cancel the name first.".into());
        }
        !waits
    }

    fn form_error(&mut self) -> &mut Option<String> {
        match &mut self.mode {
            Mode::Form(form) => &mut form.name_error,
            _ => &mut self.error,
        }
    }

    fn resume_label(&mut self, requested: Option<Form>) {
        self.finish_text();
        let Some(tab) = self.tab_mut() else { return };
        let labels = &mut tab.labels;
        labels.retain(Form::unfinished);
        // Reopening an arrow makes its own entry the next one to resume.
        if let Some(form) = requested {
            match labels.iter().position(|f| f.field.same_arrow(&form.field)) {
                Some(i) => labels[i..].rotate_left(1),
                None => labels.push(form),
            }
        }
        let Some(form) = labels.last_mut() else {
            return;
        };
        form.focus = true;
        // The arrow can have the other direction since the DM typed the words.
        if let Field::Arrow { ends, edge } = &mut form.field
            && let Some(edge) = edge.id().and_then(|id| ends.edge(&tab.board, id))
        {
            *ends = Ends::of(edge);
        }
        let here = form.field.label(&tab.board).is_ok();
        if let Some((ends, id)) = form.field.arrow() {
            tab.selection = match id {
                Some(id) if here => Some(Selection {
                    id: id.to_owned(),
                    mode: Selected::Arrow(ends.clone()),
                }),
                None if tab.board.card(&ends.from).is_some() => {
                    Some(Selection::new(ends.from.clone()))
                }
                _ => None,
            };
        }
        self.error = None;
        self.mode = Mode::Label;
    }

    /// Why the open label has no arrow on the board as it is now.
    fn label_fault(&self) -> Option<String> {
        let tab = self.tab().filter(|_| matches!(self.mode, Mode::Label))?;
        tab.labels.last()?.field.label(&tab.board).err()
    }

    pub(crate) fn property_reader(&mut self) -> Option<&mut crate::world::Reader> {
        self.active.properties.reader.as_deref_mut()
    }

    fn active_id(&self) -> Option<Uuid> {
        self.owner.as_ref().map(|(id, _)| *id)
    }

    fn visit(&mut self, owner: Option<Owner>) {
        if self.owner == owner {
            return;
        }
        self.finish_text();
        let mut parked = std::mem::take(&mut self.parked);
        if let Some((previous, _)) = self.owner.take() {
            self.active.acts.clear();
            if let Some(reader) = self.property_reader() {
                reader.acts.clear();
            }
            parked.insert(previous, std::mem::take(&mut self.active));
        }
        let active = owner.as_ref().and_then(|(id, _)| parked.remove(id));
        *self = Self {
            active: active.unwrap_or_default(),
            owner,
            parked,
            ..Default::default()
        };
        if let Some((_, folder)) = &self.owner {
            for tab in self.active.open.values_mut() {
                tab.board.follow_folder(folder);
            }
        }
        self.reload();
    }

    pub(crate) fn shown_owners(&self) -> impl Fn(&str) -> bool + use<> {
        let here = self
            .tab()
            .filter(|tab| tab.acted == Some(tab.board.revision()));
        let here = here.map(|tab| [tab.key(), tab.beside()]);
        let open: HashSet<_> = self.active.open.values().map(Tab::key).collect();
        move |owner| {
            let here = here.iter().flatten().any(|here| here == owner);
            here || !open.contains(owner) && !owner.starts_with(BESIDE)
        }
    }

    /// Whether `add_note` is about a new canvas: none is open, or a note waits for one.
    pub(super) fn makes_canvas(&self) -> bool {
        let named = |form: &Form| matches!(form.field, Field::Name(_));
        self.tab().is_none()
            || matches!(self.mode, Mode::Destination { .. })
            || matches!(&self.mode, Mode::Form(form) if named(form))
    }

    fn tab(&self) -> Option<&Tab> {
        self.active.open.get(self.active.current.as_ref()?)
    }

    fn note_group(&mut self, visible: bool, window: &Window, cx: &gpui::App) {
        let Some(tab) = self
            .tab()
            .filter(|tab| visible && !tab.unreadable && tab.selection.is_none())
        else {
            self.visit_group = None;
            return;
        };
        if let Some(id) = tab.view.group_visit(&tab.board, window, cx) {
            if self.visit_source() != Some(id) {
                self.visit_group = Some((tab.opened, id.to_owned()));
            }
        } else if self.visit_source().is_none()
            || self
                .board_focus
                .as_ref()
                .is_some_and(|area| area.contains_focused(window, cx))
        {
            self.visit_group = None;
        }
    }

    fn visit_source(&self) -> Option<&str> {
        let tab = self.tab()?;
        tab.selected().or_else(|| {
            let (opened, id) = self.visit_group.as_ref()?;
            (*opened == tab.opened && tab.board.card(id).is_some_and(canvas::Card::is_group))
                .then_some(id)
        })
    }

    fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.active.open.get_mut(self.active.current.as_ref()?)
    }

    /// Nothing waits on the board: no search, form or arrow, and no open note.
    fn free(&self) -> bool {
        matches!(self.mode, Mode::Browse) && self.editor().is_none()
    }

    fn editor(&self) -> Option<&note::State> {
        match &self.tab()?.selection.as_ref()?.mode {
            Selected::Editing(editor) => Some(editor),
            _ => None,
        }
    }

    fn set_editor(&mut self, editor: Option<note::State>) {
        if let Some(card) = self.tab_mut().and_then(|tab| tab.selection.as_mut()) {
            match editor {
                Some(editor) => card.mode = Selected::Editing(editor),
                None if matches!(card.mode, Selected::Editing(_)) => {
                    card.mode = Selected::Cards(HashSet::new())
                }
                None => {}
            }
        }
    }

    fn reset(&mut self) {
        self.finish_text();
        self.viewport().cancel_nudge();
        self.set_editor(None);
        self.mode = Mode::Browse;
        self.error = None;
    }

    fn switch(&mut self, name: Option<String>) {
        if self.active.current != name {
            self.leave_discard();
        }
        self.reset();
        self.history = None;
        self.read_error = None;
        self.active.current = name;
    }

    fn load(&mut self, name: String) {
        let mut fault = None;
        if let Some(tab) = self.active.open.get_mut(&name) {
            fault = tab.refresh(true);
        } else if let Some((id, folder)) = &self.owner {
            match Board::open((*id, folder), &name) {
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
        names.dedup();
        let rows = names.iter().map(|name| (name.clone(), name.clone(), None));
        self.name_choices = Revised::new(ChoiceList::new(rows));
        self.names = names;
        self.names_changed = true;
    }

    pub(super) fn empty_page(&self) -> bool {
        self.names.is_empty() && self.read_error.is_none() && matches!(self.mode, Mode::Browse)
    }

    fn reload(&mut self) {
        self.finish_text();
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
        // Switch while the old tab can still put its draft action in Recent actions.
        let current = self.active.current.clone();
        let current = current.filter(|name| self.names.contains(name));
        match current.or_else(|| self.names.first().cloned()) {
            Some(name) => self.load(name),
            None => self.switch(None),
        }
        let names = &self.names;
        for (_, tab) in self.active.open.extract_if(|name, _| !names.contains(name)) {
            self.active.acts.object_gone(&tab.key());
        }
    }

    fn renamed(&mut self, old: &str) {
        let Some(tab) = self.active.open.remove(old) else {
            return;
        };
        self.active.text.rename(tab.opened, old, tab.board.name());
        self.names.retain(|other| other != old);
        self.put_tab(tab);
        self.resume();
    }

    /// Show this tab under its name. The results of an earlier file with that name end.
    fn put_tab(&mut self, tab: Tab) {
        let name = tab.board.name().to_owned();
        if let Some(gone) = self.active.open.insert(name.clone(), tab) {
            self.active.acts.object_gone(&gone.key());
        }
        let mut names = std::mem::take(&mut self.names);
        names.push(name.clone());
        self.set_names(names);
        self.switch(Some(name));
    }

    fn show_new(&mut self, board: Board) {
        self.put_tab(Tab::new(board));
        self.viewport().focus_board();
        self.wrote(None);
    }

    fn resume(&mut self) {
        let text = matches!(self.mode, Mode::Text(_));
        self.reset();
        if let Some(tab) = self.tab_mut() {
            let card = tab.selected().and_then(|id| tab.board.card(id));
            match card {
                Some(card) if text => tab.view.return_to(&card.id),
                Some(card) if tab.view.title_visible(card) => tab.view.resume(&card.id),
                _ => match tab.arrow().map(str::to_owned) {
                    Some(id) => tab.view.focus_arrow(id),
                    None => tab.view.focus_board(),
                },
            }
        }
    }

    #[cfg(test)]
    fn finding(&self) -> &str {
        match self.tab().filter(|_| self.adding()) {
            Some(tab) => tab.search.words(),
            None => self.reconnect.words(),
        }
    }

    fn compact(&mut self, display: Compact) {
        let Some(key) = self.tab().map(|tab| display.object(tab)) else {
            return;
        };
        let Some(id) = self.active.acts.of(key).map(|act| act.id) else {
            return;
        };
        // The toolbar already showed the old step. Keep it in Recent actions.
        let old = self.tab_mut().unwrap().compact.replace((id, display));
        if let Some((previous, _)) = old {
            self.retire(previous);
        }
    }

    // A draft can be recovered from any tab. Do not replay its message on another board
    // or after the next change. Its own toolbar slot can still return after an Undo.
    fn leave_discard(&mut self) {
        if let Some((id, Compact::Discard(_))) = self.tab().and_then(|tab| tab.compact.as_ref()) {
            self.retire(*id);
        }
    }

    fn retire(&mut self, id: ResultOrder) {
        let acts = &mut self.active.acts;
        if acts.current_mut().any(|act| act.id == id && !act.dismissed) {
            acts.dismiss(id);
        }
    }

    fn wrote(&mut self, placed: Option<(String, Option<Uuid>)>) {
        let Some(tab) = self.tab_mut() else { return };
        let Some(wrote) = tab.board.wrote.take() else {
            return;
        };
        tab.acted = Some(tab.board.revision());
        let (key, beside, opened) = (tab.key(), tab.beside(), tab.opened);
        let alive = Rc::downgrade(&tab.alive);
        let note = wrote.created_note();
        self.leave_discard();
        // Only the side that puts the card on the board needs the note.
        let mut notes = [None, placed];
        let (mut act, mut links, mut gone) = (wrote.act, wrote.links, wrote.gone);
        let removal = gone.is_some();
        let renamed = links.as_ref().map(|links| links.report.words());
        let owner = renamed.as_ref().map(|_| beside.clone());
        let mut kept = act
            .files()
            .iter()
            .all(|file| file.after.is_none())
            .then(|| self.take_board());
        let redo = if let Some(text) = note {
            Redo::Note(RedoWords::RetryWhile(text, alive))
        } else if let Some(text) = wrote.text {
            Redo::Text(RedoWords::RetryWhile(text, alive))
        } else {
            Redo::NoWords
        };
        let order = ResultOrder::step(HasUndo::Now);
        self.active
            .acts
            .swap_at(order, &key, wrote.words, wrote.undo, redo, move |root| {
                let state = &mut root.pages.canvas;
                let mut stays = String::new();
                if let Some((file, id)) = &notes[0] {
                    let (_, root) = state.owner.as_ref().expect("a canvas campaign");
                    let text = crate::world::file_fault::read_note(root, file)?;
                    if id.is_some() && splat::content::file_id(&text).whole() != *id {
                        return Err(format!("{file} no longer holds the same note."));
                    }
                }
                let files = &mut root.app.world_page.files;
                let swapped = state.swap_board(opened, &mut act, &mut kept, |act| match &owner {
                    Some(_) => files
                        .swap_canvas_name(act, &mut links)
                        .map(|why| stays = why),
                    None if removal => files.swap_removed_canvas(act, &mut gone),
                    None => files.swap_canvas(act),
                });
                if let Err(why) = swapped {
                    // A refused Undo of removal still owns its tab for another try.
                    // A refused Redo of creation ends the tab and all its retries.
                    if state.active.acts.pending_redo(order)
                        && let Some(tab) = kept.take()
                        && let Some(text) = canvas::redo_text(
                            tab.unfinished_labels().map(|form| form.words.as_str()),
                        )
                    {
                        state.active.acts.keep_redo_at(order, RedoWords::Copy(text));
                    }
                    return Err(why);
                }
                if let Some(owner) = &owner {
                    kept_links(&mut state.active.acts, owner.clone(), stays);
                }
                notes.reverse();
                Ok(())
            });
        if let Some(why) = renamed {
            kept_links(&mut self.active.acts, beside, why);
        }
    }

    /// Save the words of an open text card. False: they need a choice of the DM first.
    fn settle_text(&mut self) -> bool {
        self.save_text();
        if self.unsaved_text().is_some() {
            self.error = Some(text::CHOOSE_FIRST.into());
            return false;
        }
        self.finish_text();
        true
    }

    /// Change the canvas on screen. A file that changed outside refuses, and is read again.
    fn change<T>(&mut self, write: impl FnOnce(&mut Board) -> Result<T, String>) -> Option<T> {
        self.change_with(write, |_| {})
    }

    fn change_arrow(
        &mut self,
        app: &crate::Splat,
        id: Option<&str>,
        write: impl FnOnce(&mut Board) -> Result<(), String>,
    ) -> Option<()> {
        self.change_with(write, |tab| tab.saved_arrow(app, id))
    }

    fn change_with<T>(
        &mut self,
        write: impl FnOnce(&mut Board) -> Result<T, String>,
        describe: impl FnOnce(&mut Tab),
    ) -> Option<T> {
        if !self.settle_text() {
            return None;
        }
        let tab = self.tab_mut()?;
        match tab.follow_arrows(write) {
            Ok(did) => {
                if tab.board.wrote.is_some() {
                    describe(tab);
                }
                self.error = None;
                self.wrote(None);
                Some(did)
            }
            Err(why) => {
                self.refresh(true);
                self.error = Some(why);
                None
            }
        }
    }

    // The step holds the tab only while the file is absent. A later canvas
    // can use the same path without inheriting the selection or unfinished labels.
    fn take_board(&mut self) -> Box<Tab> {
        let name = self.active.current.clone().expect("the removed canvas");
        self.switch(None);
        let tab = self.active.open.remove(&name).expect("the open tab");
        self.reload();
        Box::new(tab)
    }

    fn swap_board(
        &mut self,
        opened: Revision,
        act: &mut Arc<FileAct>,
        kept: &mut Option<Box<Tab>>,
        swap: impl FnOnce(&mut Arc<FileAct>) -> Result<(), String>,
    ) -> Result<(), String> {
        // A path can be reused even by a byte-for-byte copy of a canvas.
        let mut current = None;
        let mut checked = None;
        for file in canvas::board_changes(act) {
            let name = file.path.file_stem().unwrap().to_string_lossy();
            let tab = self.active.open.get(name.as_ref());
            if let Some(bytes) = &file.after {
                checked = Some(bytes.clone());
                if tab.is_none_or(|tab| tab.opened != opened) {
                    return Err(format!("The original {name}.canvas is not open."));
                }
                current = Some(name.into_owned());
            } else if tab.is_some() {
                return Err(splat_campaign::file_batch::Refusal::Exists.words(&file.path));
            }
        }
        // World holds only a weak reference to the original placement. It must
        // never see the reversed step as permission to remove a note's card.
        swap(act)?;
        if let Some(tab) = kept.take() {
            self.put_tab(*tab);
            self.reload();
            self.resume();
            return Ok(());
        }
        let name = current.expect("checked the open canvas");
        if self.active.current.as_ref() != Some(&name) {
            self.switch(Some(name.clone()));
        }
        let Some(file) = canvas::board_changes(act).find(|file| file.after.is_some()) else {
            *kept = Some(self.take_board());
            return Ok(());
        };
        let tab = self.tab_mut().expect("checked the open canvas");
        let before: HashSet<_> = tab
            .board
            .cards()
            .iter()
            .map(|card| card.id.clone())
            .collect();
        // Another version can be on screen, with words for its own arrows. The arrows that this
        // step moves are those of the version that it checked.
        let checked = checked.expect("checked the open canvas");
        let stale = tab.board.show_checked(&checked).err();
        let put_back = |board: &mut Board| board.put_back(&file.path);
        let fault = tab.follow_arrows(put_back).err().or(stale);
        tab.acted = Some(tab.board.revision());
        if let Some(card) = tab
            .board
            .cards()
            .iter()
            .find(|card| !before.contains(&card.id))
        {
            tab.view.restored(card.id.clone());
        }
        if tab.board.name() != name {
            self.renamed(&name);
        } else if tab.selection_gone() {
            self.select(None);
        } else {
            self.reset();
        }
        self.read_error = fault;
        Ok(())
    }

    fn select(&mut self, next: Option<String>) {
        self.finish_text();
        if let Some(tab) = self.tab_mut() {
            // A press on empty space, with nothing selected, keeps the row of new cards.
            if next.is_some() || tab.selection.is_some() {
                tab.made = None;
            }
            tab.selection = next.map(Selection::new);
        }
        self.resume();
    }

    fn mark(&mut self, ids: HashSet<String>, preferred: Option<&str>) {
        self.mark_by(ids, |id| preferred == Some(id));
    }

    fn mark_by<K: Ord>(&mut self, mut ids: HashSet<String>, priority: impl Fn(&str) -> K) {
        let Some(tab) = self.tab_mut() else { return };
        ids.retain(|id| tab.board.card(id).is_some_and(|card| !card.is_group()));
        let first = tab
            .board
            .cards()
            .iter()
            .filter(|card| ids.contains(&card.id))
            .max_by_key(|card| (tab.view.title_visible(card), priority(&card.id)))
            .map(|card| card.id.as_str());
        tab.selection = first.map(|id| {
            ids.remove(id);
            Selection {
                id: id.to_owned(),
                mode: Selected::Cards(ids),
            }
        });
        self.resume();
    }

    fn submit(&mut self, app: &mut crate::Splat) -> Result<Option<Box<Note>>, String> {
        let Some(form) = self.form_mut() else {
            return Ok(None);
        };
        let (field, words) = (form.field.clone(), form.words.clone());
        if let Field::MakeNote { id, .. } = &field {
            self.check_text(id)?;
        }
        match (field, self.tab_mut()) {
            (Field::Name(note), _) => {
                let Some((id, folder)) = &self.owner else {
                    return Ok(None);
                };
                let board = Board::create((*id, folder), &words)?;
                self.show_new(board);
                return Ok(note);
            }
            (_, None) => return Err("Open the canvas again.".into()),
            (Field::MakeNote { id, revision }, Some(tab)) => {
                if tab.board.revision() != revision {
                    return Err(format!(
                        "{}.canvas changed. Choose the text card again.",
                        tab.board.name()
                    ));
                }
                tab.board
                    .make_note(&mut app.world_page.files, &id, &words)?;
                self.select(Some(id));
            }
            (Field::Group(id), Some(tab)) => {
                if let Some(why) = tab.refresh(true) {
                    return Err(why);
                }
                let now = tab.board.group_name(&id)?.to_owned();
                if let Mode::Form(form) = &mut self.mode
                    && !form.was.accepts(&now, words.trim())
                {
                    return Ok(None);
                }
                let tab = self.tab_mut().unwrap();
                tab.board.name_group(&id, words.trim())?;
                tab.identify(tab.card_name(app, &id));
                self.back_to_group(&id);
            }
            (Field::Rename, Some(tab)) => {
                let old = tab.board.name().to_owned();
                tab.board.rename(&mut app.world_page.files, &words)?;
                self.renamed(&old);
            }
            (Field::Duplicate, Some(tab)) => {
                let copy = tab.board.copy(&words)?;
                self.show_new(copy);
            }
            (Field::Arrow { ends, edge }, Some(tab)) => {
                if let Some(why) = tab.refresh(true) {
                    return Err(why);
                }
                let form = tab.labels.last_mut().unwrap();
                match &edge {
                    Arrow::Saved(id) => {
                        let Ok(Some(now)) = form.field.label(&tab.board) else {
                            // The footer says why.
                            return Ok(None);
                        };
                        if !form.was.accepts(now, &words) {
                            return Ok(None);
                        }
                        tab.board.label(id, &words)?;
                    }
                    Arrow::New(side) => {
                        tab.board
                            .connect_from(&ends.from, &ends.to, &words, *side)?;
                    }
                }
                tab.saved_arrow(app, edge.id());
                tab.labels.pop();
                self.resume();
            }
        }
        self.wrote(None);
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
        let lost = selected && tab.selection.is_none();
        if lost && matches!(self.mode, Mode::Target) {
            self.reset();
            self.error = Some("The starting card is no longer on this canvas.".into());
        }
        if changed || error.is_some() {
            self.text_changed();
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
    root.pages.canvas.tab()?.selected()
}

fn selection(root: &SplatRoot) -> Option<&Selection> {
    Tab::cards(root.pages.canvas.tab()?.selection.as_ref())
}

fn chosen(root: &SplatRoot, id: &str) -> bool {
    selection(root).is_some_and(|selection| selection.contains(id))
}

/// The card is selected, and no other one is.
fn selected_alone(root: &SplatRoot, id: &str) -> bool {
    selection(root).is_some_and(|selection| selection.only(id))
}

fn group(root: &SplatRoot, id: &str) -> HashSet<String> {
    let tab = root.pages.canvas.tab();
    tab.map(|tab| tab.with_selected(id)).unwrap_or_default()
}

/// Never resolve a card by its title. Two files can share a name, and another note can take
/// the old path of a renamed note.
fn resolved(root: &SplatRoot, id: &str) -> Option<usize> {
    resolve(&root.app, board(root)?.card(id)?)
}

fn resolve(app: &crate::Splat, card: &canvas::Card) -> Option<usize> {
    if !card.note() {
        return None;
    }
    let index = app.lookup.index()?;
    let at = index.campaign_file(app.campaigns.active_id()?, &card.file)?;
    let item = &index.items[at];
    let same = card.note_id.is_none_or(|note| item.entry.id == note);
    (crate::world::is_world(item) && same).then_some(at)
}

fn card_title(app: &crate::Splat, card: &canvas::Card) -> String {
    let name = resolve(app, card).and_then(|at| Some(app.lookup.index()?.shown_name(at)));
    name.unwrap_or_else(|| card.caption().to_owned())
}

fn title(root: &SplatRoot, id: &str) -> String {
    let card = board(root).and_then(|board| board.card(id));
    card.map_or_else(|| "Missing card".into(), |card| card_title(&root.app, card))
}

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
            let why = "The note changed or shares its ID with another file.";
            error(root, format!("Check {}. {why}", self.file.path()));
        } else {
            choose_card(root, &self.card);
            history(root, false, window, cx);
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

fn cancel(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    if let Mode::Text(v) = &state.mode
        && v.card.words.is_empty()
        && let Some(pan) = &v.pan
        && state.tab().is_some_and(|tab| tab.view.place() == pan.to)
    {
        let by = pan.by;
        state.viewport().pan(gpui::Point::default() - by);
    }
    if let Some((_, by)) = state.proposal() {
        state.viewport().pan(gpui::Point::default() - by);
    }
    if matches!(state.mode, Mode::Search(..)) {
        *state.search() = Default::default();
    }
    let keep = state
        .error
        .take()
        .filter(|_| matches!(state.mode, Mode::Form(_)));
    if state.names_file() {
        // The tab or its menu takes the keyboard back. The selected card stays put.
        state.reset();
    } else if let Mode::Form(Form {
        field: Field::Group(id),
        ..
    }) = &state.mode
    {
        let id = id.clone();
        state.back_to_group(&id);
    } else {
        state.leave(state.new_text());
    }
    state.error = keep;
}

/// Finish an edit, including one already saved. An open name can still block Undo and Redo.
pub(crate) fn guard() -> kit::acts::Guard {
    kit::acts::Guard {
        blocked: None,
        allow: |root| {
            if root.pages.canvas.text_edited() {
                root.pages.canvas.finish_text();
            }
            super::world::protect(root);
            root.pages.canvas.name_settled()
        },
    }
}

fn discard_form(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    if matches!(state.mode, Mode::Label)
        && let Some(tab) = state.tab_mut()
    {
        tab.labels.pop();
    }
    cancel(root);
}

pub(crate) fn takes_escape(root: &SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    matches!(
        root.pages.canvas.mode,
        Mode::Target | Mode::Label | Mode::Text(_)
    ) && board_focus(root).is_some_and(|f| f.contains_focused(window, cx))
}

fn connect_mode(root: &SplatRoot) -> bool {
    matches!(root.pages.canvas.mode, Mode::Target)
}

fn editing(root: &SplatRoot, id: &str) -> bool {
    selected(root) == Some(id) && root.pages.canvas.editor().is_some()
}

fn choose_card(root: &mut SplatRoot, id: &str) {
    let state = &mut root.pages.canvas;
    let target = matches!(state.mode, Mode::Target);
    let Some(tab) = state.tab_mut().filter(|tab| tab.board.card(id).is_some()) else {
        return;
    };
    match tab.selected().filter(|_| target).map(str::to_owned) {
        Some(from) if from == id => {
            state.error = Some("Choose another card for this arrow.".into());
        }
        Some(from) => {
            let field = Field::Arrow {
                ends: Ends {
                    from,
                    to: id.to_owned(),
                    lost: false,
                },
                edge: Arrow::New(None),
            };
            state.open_form(field, String::new());
        }
        None => {
            // A group is never selected. It has the keyboard only.
            let group = tab.board.card(id).is_some_and(canvas::Card::is_group);
            tab.selection = (!group).then(|| Selection::new(id.to_owned()));
            state.reset();
        }
    }
}

fn go_to(root: &mut SplatRoot, id: &str) {
    choose_card(root, id);
    let there = board(root).is_some_and(|board| board.card(id).is_some());
    if matches!(root.pages.canvas.mode, Mode::Browse) && there {
        root.pages.canvas.viewport().return_to(id);
    }
}

fn card_visit(root: &SplatRoot, tab: &Tab, id: Option<&str>) -> CardVisit {
    CardVisit {
        opened: tab.opened,
        board: tab.board.name().to_owned(),
        target: match id {
            Some(id) => CanvasTarget::Card(id.to_owned()),
            None => tab.view.place(),
        },
        title: id.map_or_else(|| "Canvas".to_owned(), |id| tab.card_name(&root.app, id)),
    }
}

fn jump(root: &mut SplatRoot, from: Option<&str>, to: &str) {
    let from = from.or_else(|| root.pages.canvas.visit_source());
    if !connect_mode(root)
        && from != Some(to)
        && let Some(tab) = root.pages.canvas.tab()
        && from.is_none_or(|from| tab.board.card(from).is_some())
        && tab.board.card(to).is_some()
    {
        let source = card_visit(root, tab, from);
        let destination = card_visit(root, tab, Some(to));
        root.places.visit_card(source, destination);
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
        CanvasTarget::View(origin, scale) => {
            if let Some(tab) = state.tab_mut() {
                tab.selection = None;
                tab.view.restore(origin, scale);
                tab.view.focus_board();
            }
        }
    }
}

fn edit_card(root: &mut SplatRoot, id: &str, at: Option<usize>) {
    let target = connect_mode(root);
    choose_card(root, id);
    if !target && selected(root) == Some(id) && resolved(root, id).is_some() {
        root.pages
            .canvas
            .set_editor(Some(note::State::Existing(at)));
    }
}

pub(super) fn add_note(root: &mut SplatRoot) {
    visit(root);
    let state = &mut root.pages.canvas;
    state.finish_text();
    if state.adding() {
        state.search().refocus();
    } else if !state.makes_canvas()
        && let Some(tab) = state.tab_mut()
    {
        let site = tab.suggest(viewport::PICKER, Default::default());
        search(root, Placement::Add { site, from: None });
    } else {
        let note = match &mut state.mode {
            Mode::Form(form) => {
                form.focus = true;
                return;
            }
            Mode::Destination { note, .. } => Some(note.clone()),
            _ => None,
        };
        state.open_form(Field::Name(note), String::new());
    }
}

fn search(root: &mut SplatRoot, placement: Placement) {
    let state = &mut root.pages.canvas;
    match &mut state.mode {
        Mode::Search(old @ Placement::Add { .. }) if matches!(placement, Placement::Add { .. }) => {
            *old = placement;
        }
        _ => {
            state.reset();
            state.reconnect = Default::default();
            state.mode = Mode::Search(placement);
        }
    }
    state.search().refocus();
}

fn reconnect(root: &mut SplatRoot, id: &str) {
    if connect_mode(root) {
        return choose_card(root, id);
    }
    let Some(card) = board(root)
        .and_then(|board| board.card(id))
        .filter(|card| card.note())
    else {
        return;
    };
    let repair = Repair {
        id: id.to_owned(),
        file: card.file.clone(),
        note: card.note_id,
    };
    // A note that moved outside Splat is only a suggestion.
    let suggestion = repair.note.and_then(|note| {
        let (campaign, index) = super::world::world(root)?;
        let at = index.position(note)?;
        let item = &index.items[at];
        (index.campaign_file(campaign.id, &item.entry.path) == Some(at)
            && crate::world::is_world(item)
            && index.duplicate_copies(item).is_none())
        .then(|| item.entry.name.clone())
    });
    search(root, Placement::Reconnect(repair));
    let search = root.pages.canvas.search();
    search.set(suggestion.unwrap_or_default());
}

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

    /// The entry of a row in Lookup, if it can go on a canvas.
    pub(super) fn of_entry(root: &mut SplatRoot, file: &kit::drag::Entry) -> Option<Self> {
        let (index, at) = placeable(root, file).ok()?;
        let note = Note::of(&index, index.items[at].entry.id)?;
        // Lookup can offer this before the DM visits a canvas.
        visit(root);
        Some(Self::new(root, root.app.campaigns.active_id()?, &note))
    }

    fn show(&self, root: &mut SplatRoot) -> bool {
        let beside = shown(root);
        let here = (beside || root.app.page == crate::Page::World)
            && root.app.campaigns.active_id() == Some(self.campaign);
        if here {
            if !beside {
                root.app
                    .world_page
                    .open_view(crate::world::page::View::Canvases);
            }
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

    /// A board on screen stays there. From another page, the canvas opens in World, and Back returns.
    pub(super) fn press(&self, root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
        if root.pages.canvas.active.current != self.canvas
            || root.app.campaigns.active_id() != Some(self.campaign)
            || !root.pages.canvas.name_settled()
        {
            return;
        }
        if !shown(root) && root.app.page != crate::Page::World {
            root.app.world_page.follow_campaign(self.campaign);
            root.show_page(crate::Page::World, cx);
        }
        if !self.show(root) {
            return;
        }
        if self.canvas.is_some() {
            // The file can have changed while no board was on screen.
            root.pages.canvas.refresh(true);
            from_world(root, &self.note, window);
        } else {
            let field = Field::Name(Some(Box::new(self.note.clone())));
            root.pages.canvas.open_form(field, String::new());
        }
    }
}

fn from_world(root: &mut SplatRoot, note: &Note, window: &Window) {
    let Some((campaign, index)) = super::world::world(root) else {
        return;
    };
    let at = index.campaign_file(campaign.id, &note.path);
    let item = at.map(|at| &index.items[at]);
    match item.filter(|item| item.entry.id == note.id && crate::world::is_world(item)) {
        Some(item) => place_note(root, item, None, window),
        None => error(root, changed_note(&note.path)),
    }
}

/// A board is on screen, and this note can go on it.
pub(super) fn takes(root: &SplatRoot, file: &kit::drag::Entry) -> bool {
    shown(root) && board(root).is_some() && placeable(root, file).is_ok()
}

/// The World note of this entry, or why it cannot go on a canvas.
fn placeable(
    root: &SplatRoot,
    file: &kit::drag::Entry,
) -> Result<(Arc<crate::lookup::ContentIndex>, usize), String> {
    const ONLY_WORLD: &str = "Only a World note of this campaign can go on a canvas.";
    if file.folder != crate::lookup::Folder::Campaign {
        return Err(ONLY_WORLD.into());
    }
    let Some((_, index)) = super::world::world(root) else {
        return Err("The campaign’s notes are still loading. Try again in a moment.".into());
    };
    // The card shows the whole note, also for a result that is one section of it.
    let whole = kit::drag::Entry {
        heading: None,
        ..file.clone()
    };
    let Ok(at) = index.at_entry_file(&whole) else {
        return Err(changed_note(&file.path));
    };
    let item = &index.items[at];
    if index.duplicate_copies(item).is_some() {
        return Err(shared_id(&file.path));
    }
    if !crate::world::is_world(item) || !crate::world::edit::editable_text(item, &index) {
        return Err(ONLY_WORLD.into());
    }
    Ok((index, at))
}

/// The file on disk still holds the note that Lookup read.
fn same_note(root: &SplatRoot, item: &Item) -> bool {
    root.app
        .campaigns
        .active_campaign()
        .is_some_and(|campaign| {
            crate::world::file_fault::read_campaign_note(&campaign, &item.entry.path)
                .is_ok_and(|text| item.is_still(&text))
        })
}

fn changed_note(path: &str) -> String {
    format!("{path} changed or moved. Choose the note again.")
}

fn shared_id(path: &str) -> String {
    format!("{path} shares an ID with another file. Repair the copies in World first.")
}

/// A note that the DM let go over the board. The card has its top left at this point of the file.
fn drop_note(root: &mut SplatRoot, file: &kit::drag::Entry, at: (i32, i32), window: &Window) {
    if !root.pages.canvas.name_settled() {
        return;
    }
    let (index, note) = match placeable(root, file) {
        Ok(found) => found,
        Err(why) => return error(root, why),
    };
    root.pages.canvas.reset();
    root.pages.canvas.refresh(true);
    let site = Site { at, pan: None };
    let placement = Placement::Add { site, from: None };
    place_note(root, &index.items[note], Some(placement), window);
}

fn place_note(root: &mut SplatRoot, item: &Item, placement: Option<Placement>, window: &Window) {
    if let Some(Placement::Reconnect(repair)) = &placement
        && let Err(why) = repair.check(root)
    {
        return error(root, why);
    }
    let entry = &item.entry;
    if !same_note(root, item) {
        return error(root, changed_note(&entry.path));
    }
    if let Some(card) = board(root).and_then(|board| board.placement(&entry.path, entry.id)) {
        let id = card.id.clone();
        if let Some(from) = placement.as_ref().and_then(Placement::pull)
            && !from.connect(root, &id)
        {
            return;
        }
        root.pages.canvas.search().placed();
        return go_to(root, &id);
    }
    let typed = (entry.kind == "world").then_some(entry.id);
    let height = note::fitted(root, item, window);
    let Some(tab) = root.pages.canvas.tab_mut() else {
        return;
    };
    let suggest = |tab: &mut Tab| tab.suggest((viewport::CARD_WIDTH, height), Default::default());
    let placement = match placement {
        // A long note is higher than the picker, so it can need another place.
        Some(Placement::Add { site, from })
            if site.pan.is_some()
                && height > viewport::CARD_HEIGHT
                && covered(&tab.board, site.at, height).next().is_some() =>
        {
            let site = suggest(tab);
            Placement::Add { site, from }
        }
        Some(placement) => placement,
        None => Placement::Add {
            site: suggest(tab),
            from: None,
        },
    };
    match put(
        root,
        canvas::FileCard::Path(&entry.path),
        typed,
        placement,
        (&entry.name, height),
    ) {
        Ok((id, _)) => {
            root.pages.canvas.search().placed();
            choose_card(root, &id);
            root.pages.canvas.viewport().resume(&id);
            root.pages.canvas.viewport().added(&id);
        }
        Err(why) => error(root, why),
    }
}

/// The cards that a new card of this height at `at` would lie on or stand against.
fn covered(board: &Board, at: (i32, i32), height: i32) -> impl Iterator<Item = &canvas::Card> {
    let apart = |start: i32, length: i32, other: i32, others: i32| {
        let gap = f32::from(theme::S) as i32;
        start.saturating_add(length).saturating_add(gap) <= other
            || other.saturating_add(others).saturating_add(gap) <= start
    };
    board.cards().iter().filter(move |card| {
        !apart(at.0, viewport::CARD_WIDTH, card.x, card.width)
            && !apart(at.1, height, card.y, card.height)
    })
}

fn put(
    root: &mut SplatRoot,
    card: canvas::FileCard<'_>,
    note: Option<Uuid>,
    placement: Placement,
    (name, height): (&str, i32),
) -> Result<(String, Option<canvas::Placement>), String> {
    let state = &mut root.pages.canvas;
    let tab = state.tab_mut().ok_or("Open a canvas first.")?;
    let file = card.file();
    let done = match placement {
        Placement::Reconnect(repair) => tab
            .board
            .reconnect(&repair.id, file, note)
            .map(|()| repair.id),
        Placement::Add { site, from } => {
            let size = (viewport::CARD_WIDTH, height);
            let from = from.as_ref().map(viewport::Pull::start);
            let result = tab.board.place(card, note, site.at, size, from);
            if from.is_none()
                && let Some(wrote) = &mut tab.board.wrote
            {
                wrote.words = format!("Added {name}.");
            }
            result
        }
    };
    let undo = tab.board.placement_undo();
    match done {
        Ok(id) => {
            state.wrote(Some((file.to_owned(), note)));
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
        && super::sessions::beside_draft(&root.app.sessions) == (Panel::Canvas, true)
}

pub(crate) fn shows_property(root: &SplatRoot, owner: &str) -> bool {
    let at = selected(root).and_then(|id| resolved(root, id));
    let open = at.and_then(|at| {
        let index = root.app.lookup.index()?;
        let item = index.items.get(at)?;
        crate::world::edit::editable(item, &index).then_some(item.entry.id)
    });
    let reader = &root.pages.canvas.active.properties.reader;
    open.is_some()
        && reader
            .as_ref()
            .is_some_and(|reader| reader.shows_act(owner, open))
}

/// Keyboard confirmation is separate from the availability of named Undo.
pub(crate) fn shows_step(root: &SplatRoot, id: ResultOrder, owner: &str) -> bool {
    shown(root) && text::shows_discard(root, id, owner)
        .unwrap_or_else(|| root.pages.canvas.shown_owners()(owner))
}

pub(crate) fn shown(root: &SplatRoot) -> bool {
    beside_draft(root)
        || root.app.page == crate::Page::World
            && root.app.world_page.at.view == crate::world::page::View::Canvases
}

pub(crate) fn board_focus(root: &SplatRoot) -> Option<gpui::FocusHandle> {
    if !shown(root) || board(root).is_none() {
        return None;
    }
    root.pages.canvas.board_focus.clone()
}

pub(crate) fn save_key(root: &mut SplatRoot, window: &Window, cx: &gpui::App) -> bool {
    if matches!(root.pages.canvas.mode, Mode::Text(_))
        && board_focus(root).is_some_and(|f| f.contains_focused(window, cx))
    {
        root.pages.canvas.save_text();
        return true;
    }
    shown(root) && note::save_key(root, window, cx)
}

fn owner(app: &crate::Splat) -> Option<Owner> {
    let campaign = app.campaigns.campaign(app.campaigns.active_id()?)?;
    Some((campaign.id, campaign.path.clone()))
}

pub(super) fn count(root: &SplatRoot) -> Option<String> {
    let n = root.pages.canvas.names.len();
    (n > 0).then(|| crate::design::count(n, "canvas", "canvases"))
}

pub(super) use controls::new_canvas;

pub(super) fn visit(root: &mut SplatRoot) {
    let state = &mut root.pages.canvas;
    state.visit(owner(&root.app));
    state.refresh(false);
}

/// Open the canvas of a link that the DM pressed, before this frame shows the page.
pub(crate) fn open_asked(root: &mut SplatRoot) {
    if let Some(name) = root.app.world_page.canvas.take() {
        visit(root);
        root.pages.canvas.open(&name);
        // The next `poll` follows the files of the page.
        root.ctx.request_repaint();
    }
}

pub(crate) fn poll(root: &mut SplatRoot, activated: bool) {
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if state.names_changed
        && let Some((campaign, _)) = &state.owner
        && let Some(index) = root.app.lookup.index()
    {
        state.names_changed = false;
        if index.canvases() != state.names {
            let changed = crate::lookup::Changed::canvases(*campaign);
            root.app.lookup.files_written(changed);
            root.ctx.request_repaint();
        }
    }
    if state.owner.is_some() && state.owner != owner(&root.app) {
        state.visit(None);
    }
    if visible {
        state.poll_text(&root.ctx);
    } else {
        state.finish_text();
        state.follow = Default::default();
        if matches!(state.mode, Mode::Form(_) | Mode::Label) {
            state.reset();
        }
    }
    if visible && state.follow.due(true, activated, &root.ctx) {
        if state.empty_page() {
            state.reload();
        } else if state.refresh(true) {
            root.ctx.request_repaint();
        }
    }
}

/// Keep the places of Back and Forward in step with the canvases. A tab's first revision follows
/// a rename: its name alone can be used again. A step reads each canvas that it can reach.
pub(crate) fn history(root: &mut SplatRoot, navigating: bool, window: &Window, cx: &gpui::App) {
    let Some(campaign) = root.app.campaigns.active_id() else {
        return;
    };
    let visible = shown(root);
    let state = &mut root.pages.canvas;
    if state.active_id() != Some(campaign) {
        return;
    }
    if navigating {
        state.refresh(true);
    }
    let generation = root.app.lookup.index().map(|index| index.generation());
    let key = state.tab();
    let key = key.map(|tab| (tab.board.revision(), generation, tab.unreadable));
    if navigating || key != state.history || state.history.is_none() && visible {
        state.history = key;
        let current = state.tab();
        let current = current.map(|tab| (tab.opened, tab.board.name().to_owned()));
        let mut checked = HashSet::new();
        checked.extend(current.as_ref().map(|(opened, _)| *opened));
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
                if tab.board.card(id).is_none() {
                    return false;
                }
                visit.title = tab.card_name(&root.app, id);
            }
            !tab.unreadable
        });
    }
    state.note_group(visible, window, cx);
    if visible && root.places.card().is_some() {
        let tab = root.pages.canvas.tab().filter(|tab| !tab.unreadable);
        let current = tab.map(|tab| card_visit(root, tab, root.pages.canvas.visit_source()));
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
    let scope = kit::PaneStop::new("campaign-canvas");
    let controls = controls::render(root, width, window, cx);
    let mut panel = kit::v_flex().size_full().gap(theme::XS).child(controls);
    if let Some(review) = text::review(root, cx) {
        panel = panel.child(review);
    } else if board(root).is_some() {
        panel = panel.child(viewport::render(root, window, cx));
    }
    let messages = controls::footer(root, cx);
    let messages = (!messages.is_empty()).then(|| {
        let messages = kit::v_flex().relative().gap(theme::XS).children(messages);
        messages.child(kit::results::keep_messages_clear())
    });
    let panel = panel.children(messages).on_key_down(cx.listener(
        |root, event: &gpui::KeyDownEvent, window, cx| {
            if viewport::clipboard_key(root, event, window, cx) {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if event.keystroke.key == "escape"
                && !cx.has_active_drag()
                && !matches!(root.pages.canvas.mode, Mode::Form(_))
            {
                if root.pages.canvas.viewport().cancel_box() {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if matches!(root.pages.canvas.mode, Mode::Browse) {
                    if root
                        .pages
                        .canvas
                        .tab()
                        .is_none_or(|t| t.selection.is_none())
                    {
                        return;
                    }
                    // The next letter starts a text card, so the board has the keyboard.
                    root.pages.canvas.select(None);
                    root.pages.canvas.viewport().focus_board();
                } else {
                    cancel(root);
                }
                cx.stop_propagation();
                cx.notify();
            }
        },
    ));
    let surface = scope.surface(kit::layer::scroll_room(panel, theme::FOCUS_WIDTH));
    kit::tabs::scope(kit::v_flex().size_full().child(surface), controls::TABS).into_any_element()
}
