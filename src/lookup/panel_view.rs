//! The Lookup panel: its search and results, what it shows, its history and the NPC it made.
use super::search::{Hit, Matches, Snapshot, WrittenNotes};
use super::*;
use crate::history::{Step, Trail};
use crate::npc_generator::{Generated, OpenCard, Reroll, TableProblem};
use crate::world::{Nav, Passage, Reader, WorldType, creation::Creations};
use splat_content::recovery::Kind;
use std::sync::mpsc;

const RESULTS_SHOWN: usize = 5;
const RECENT_SHOWN: usize = 5;
const RECENT_LOOKS: usize = 50;
pub const RESULTS_LISTED: usize = 8;
pub const SEARCH_HELP: &str = "Search built-in rules, every package, this campaign’s own entries, session notes and the timeline.";
pub const PANEL_CLOSES: &str = "Press Escape to close.";
pub const OWN_NAMES_HELP: &str = "To use your own, add a table of names to a note. Paste the marker on the line above the table. Change 1d6 to the number of names.";
pub(crate) const NAMES_MARKER: &str = "<!-- splat:rolls key=npc-name dice=1d6 -->";
pub const COPY_MARKER: &str = "Copy the marker";
pub const BUILT_IN_NAMES: &str = "Built-in names.";
pub const USE_OWN_NAMES: &str = "Use your own names";

/// A place that Back can return to, found again after a reload.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Tracker(Uuid, String),
    Entry(EntryFile),
    Written(WrittenIn),
    Card,
}

/// What the reader shows, as positions in the index and the written notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    Generated,
    Written(usize),
    Entry(usize),
    Choice,
    Nothing,
}

struct Visit {
    shown: Shown,
    selected: Option<Selection>,
    passage: u64,
    target: Option<Passage>,
}

/// The result that opened the entry, to find it again in the same search.
#[derive(Clone)]
struct Selection {
    section: Option<usize>,
    query: String,
    result: Shown,
    expanded: bool,
    open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    pub recent: Shown,
    pub title: String,
    pub detail: String,
    pub shared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Closed,
    Panel,
    Tile,
    Arranged,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchFocus {
    #[default]
    Keep,
    Selected,
    Reader,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Host {
    #[default]
    Free,
    Tile,
    Arranged,
}

/// What the next index or search answer opens.
enum WaitingFor {
    Id(Uuid),
    Search,
    AcceptSearch,
    Link(card::PendingLink, LinkVisit),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Lookup,
    Interrupted,
    TrackersOverLookup,
    TrackersFromClosed,
}

#[derive(Clone, Default)]
pub struct LinkVisit(Arc<std::sync::OnceLock<(Uuid, u64)>>);

impl LinkVisit {
    pub fn is_current(&self, lookup: &Lookup) -> bool {
        let here = lookup.current_id().zip(Some(lookup.passage));
        here.is_some() && self.0.get().copied() == here
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GeneratedCard {
    pub campaign: Uuid,
    #[serde(default)]
    pub place: Option<Arc<world::SuggestedPlace>>,
    pub npc: Generated,
    pub problems: Vec<TableProblem>,
    pub sources: Vec<String>,
}

pub struct ResultRow {
    pub title: String,
    pub detail: String,
    pub line: Option<String>,
    pub terms: Vec<String>,
    pub selected: bool,
    pub to: Option<card::Destination>,
}

/// The list as drawn. A press on an older list does nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Results {
    pub made: u64,
    pub count: usize,
}

impl Results {
    pub fn open(self, lookup: &mut Lookup, row: usize) -> bool {
        let opened = row < self.count && self.preview(lookup, row);
        if opened {
            lookup.close_results();
        }
        opened
    }

    pub fn preview(self, lookup: &mut Lookup, row: usize) -> bool {
        if self != lookup.results() || !lookup.preview_row(row) {
            return false;
        }
        if row >= self.count {
            lookup.show_all_results();
            lookup.requested = true;
        }
        lookup.remember_result(row);
        true
    }
}

#[derive(PartialEq)]
pub struct ReaderTarget(Option<Uuid>, Shown);

#[derive(Debug, PartialEq)]
pub struct Excerpt {
    pub text: Arc<str>,
    pub at: usize,
}

pub struct ReaderMatch {
    pub words: String,
    pub options: matching::FindOptions,
    pub occurrence: usize,
    pub source: Option<std::ops::Range<usize>>,
}

pub struct OpenEntry {
    pub entry: Entry,
    pub file: EntryFile,
    pub passage: Option<Passage>,
    pub find: Option<ReaderMatch>,
}

#[derive(Default)]
enum Search {
    #[default]
    Idle,
    Pending(Snapshot, mpsc::Receiver<Matches>),
    Ready(Matches),
}

pub struct Lookup {
    draft_editor: splat_content::recovery::Editor,
    pub open: bool,
    host: Host,
    view: View,
    pub reader: Reader,
    held: HeldNpc,
    generated_shown: bool,
    pub create_error: Option<String>,
    // The index, and the files that it follows.
    index: Option<Arc<ContentIndex>>,
    pending: Option<mpsc::Receiver<Result<ContentIndex, String>>>,
    next: Changed,
    pub error: Option<String>,
    scope: Option<(Option<Uuid>, Vec<Uuid>)>,
    campaign: Option<Campaign>,
    pub files_changed: bool,
    checking: Option<mpsc::Receiver<Changed>>,
    files_checked: bool,
    written: Arc<design::memo::Revised<WrittenNotes>>,
    // The search.
    query: String,
    search: Search,
    background: Option<StateContext>,
    pub search_place: Option<world::SuggestedPlace>,
    /// The results changed by an act of the DM, so the list shows the open row.
    pub requested: bool,
    pub focus_search: SearchFocus,
    results_open: bool,
    show_all: bool,
    selected: Option<Selection>,
    highlight: Option<usize>,
    // What is open.
    current: Option<usize>,
    reading_written: Option<usize>,
    /// The reader goes to the first match in the written note.
    pub jump_written: bool,
    trail: Trail<Visit>,
    passage: u64,
    visits: world::passage::Visits,
    target: Option<Passage>,
    /// The search opened this entry, so its next answer takes the same step in the history.
    typed_shown: bool,
    waiting_for: Option<WaitingFor>,
    tracker_focus: Option<(Uuid, String)>,
    // What the app opens elsewhere.
    pub open_in_library: Option<OpenEntry>,
    pub open_written: Option<(WrittenIn, Option<Excerpt>)>,
    pub library_draft: bool,
    pub open_world_repair: Option<String>,
    pub open_world_names: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Lookup {
    fn default() -> Self {
        Self::with_world_notes(&Default::default())
    }
}

/// The index: read in the background, and again when a file changed.
impl Lookup {
    pub fn with_world_notes(notes: &world::texts::WorldNotes) -> Self {
        Self {
            draft_editor: Default::default(),
            open: false,
            host: Default::default(),
            view: Default::default(),
            reader: notes.reader(),
            held: Default::default(),
            generated_shown: false,
            create_error: None,
            index: None,
            pending: None,
            next: Default::default(),
            error: None,
            scope: None,
            campaign: None,
            files_changed: false,
            checking: None,
            files_checked: false,
            written: Default::default(),
            query: String::new(),
            search: Default::default(),
            background: None,
            search_place: None,
            requested: false,
            focus_search: Default::default(),
            results_open: false,
            show_all: false,
            selected: None,
            highlight: None,
            current: None,
            reading_written: None,
            jump_written: false,
            trail: Default::default(),
            passage: 0,
            visits: Default::default(),
            target: None,
            typed_shown: false,
            waiting_for: None,
            tracker_focus: None,
            open_in_library: None,
            open_written: None,
            library_draft: false,
            open_world_repair: None,
            open_world_names: false,
        }
    }

    pub fn updating_index(&self) -> bool {
        self.pending.is_some() || self.next != Changed::Nothing
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        !self.files_checked || self.updating_index() || self.read_in_flight()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn read_in_flight(&self) -> bool {
        self.pending.is_some() || self.checking.is_some() || self.search_pending()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) -> bool {
        if let Search::Pending(_, answer) = &mut self.search {
            crate::state_context::wait_for_answer(answer);
        }
        if let Some(checking) = &mut self.checking {
            crate::state_context::wait_for_answer(checking);
        }
        if let Some(pending) = &mut self.pending {
            crate::state_context::wait_for_answer(pending);
        }
        self.read_in_flight()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_reading(&mut self) {
        self.pending = Some(mpsc::channel().1);
        self.index = None;
    }

    pub fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.clone()
    }

    pub fn campaign(&self) -> Option<&Campaign> {
        self.campaign.as_ref()
    }

    pub fn custom_types(&self) -> Option<(u64, &ChoiceList<WorldType>)> {
        let index = self.index.as_ref()?;
        Some((index.generation(), &index.world_lists.custom_types))
    }

    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        self.background = Some(ctx.clone());
        let active = campaigns.active_campaign();
        if !self.files_checked {
            let index = self.index.clone();
            self.checking = index.map(|index| ctx.background(move || index.changed_on_disk()));
        }
        self.files_checked = true;
        if let Some(changed) = self.checking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.checking = None;
            self.files_changed |= changed != Changed::Nothing;
            self.next.add(changed);
        }
        let id = active.as_ref().map(|c| c.id);
        if self.campaign.as_ref().map(|c| c.id) != id {
            self.leave_campaign(id);
        }
        self.campaign = active;
        let scope = (id, campaigns.modules().iter().map(|m| m.id).collect());
        if self.scope.as_ref() != Some(&scope) {
            self.scope = Some(scope);
            self.next = Changed::Nothing;
            self.start_load(ctx, campaigns);
        }
        match self.pending.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(Ok(index))) => {
                self.pending = None;
                let file = self.current_file();
                self.current = file.and_then(|file| file.position_in(&index));
                self.reader.drop_choice();
                self.index = Some(Arc::new(index));
                self.check_passage();
                self.restart_search();
                self.error = None;
                if self.next == Changed::Nothing {
                    self.finish_waiting();
                }
            }
            Some(Ok(Err(error))) => {
                self.pending = None;
                self.error = Some(error);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.pending = None;
                self.error = Some("Reading stopped.".into());
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        match std::mem::take(&mut self.next) {
            Changed::Nothing => {}
            Changed::Everything => self.start_load(ctx, campaigns),
            Changed::Notes(files) if self.pending.is_some() => self.next = Changed::Notes(files),
            Changed::Notes(files) => match &self.index {
                Some(index)
                    if index.modules == campaigns.modules() && index.campaign == self.campaign =>
                {
                    let index = Arc::clone(index);
                    self.pending = Some(ctx.background(move || index.follow_files(&files)));
                }
                _ => self.start_load(ctx, campaigns),
            },
        }
        self.finish_search();
    }

    fn start_load(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        let (modules, campaign) = (campaigns.modules().to_vec(), self.campaign.clone());
        let id = |campaign: &Option<Campaign>| campaign.as_ref().map(|c| c.id);
        let before = self.index.clone();
        let before = before.filter(|index| id(&index.campaign) == id(&campaign));
        self.pending = Some(ctx.background(move || {
            ContentIndex::load_after(&modules, campaign.as_ref(), before.as_deref())
        }));
    }

    pub fn files_written(&mut self, changed: Changed) {
        self.next.add(changed);
    }

    pub fn check_files(&mut self) {
        self.files_checked = false;
    }

    pub fn refresh(&mut self) {
        self.next.add(Changed::Everything);
    }

    fn leave_campaign(&mut self, to: Option<Uuid>) {
        self.tracker_focus = None;
        self.held.campaign_changed(to);
        if self.scope.is_some() {
            self.index = None;
            self.error = None;
            self.waiting_for = None;
            self.replace_query("");
            self.trail = Trail::default();
            self.current = None;
            self.reading_written = None;
            self.written = Default::default();
            self.selected = None;
            self.highlight = None;
            self.typed_shown = false;
            self.open_written = None;
            self.open_in_library = None;
            self.open_world_repair = None;
        }
        self.reader.keep_log_lines();
    }

    pub fn set_written(&mut self, written: Vec<Written>) {
        let place = self.reading_written.and_then(|at| self.written_at(at));
        let place = place.map(|note| note.place.clone());
        self.written = Arc::new(design::memo::Revised::new(WrittenNotes::new(written)));
        self.reading_written = place.and_then(|place| self.written.at.get(&place).copied());
        if let Some(ctx) = &self.background
            && self.written.notes.len() > crate::body_search::INLINE_LIMIT
        {
            let written = self.written.clone();
            ctx.background(move || written.prepare());
        }
        self.restart_search();
    }

    /// `false` when a note is new, so the caller sends the whole list.
    pub fn replace_written(&mut self, changes: Vec<Written>) -> bool {
        let places = &self.written.at;
        let at: Option<Vec<usize>> = changes
            .iter()
            .map(|note| places.get(&note.place).copied())
            .collect();
        let Some(at) = at else {
            return false;
        };
        let before = self.written.revision();
        Arc::make_mut(&mut self.written).revise(|written| {
            let mut changed = false;
            for (at, note) in at.into_iter().zip(changes) {
                changed |= written.replace(at, note);
            }
            changed.into()
        });
        if self.written.revision() != before {
            self.restart_search();
        }
        true
    }

    pub fn written_at(&self, at: usize) -> Option<&Written> {
        self.written.notes.get(at)
    }

    pub fn written_revision(&self) -> design::memo::Revision {
        self.written.revision()
    }

    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(active) = self.campaign.as_ref() else {
            return;
        };
        if drafts.campaign() != Some(active.id) {
            return;
        }
        let index = self.index.as_deref();
        self.reader
            .recover(drafts, Kind::LOOKUP_READER, active, index);
        let campaign = active.id;
        let (draft, work) = drafts.claim::<GeneratedCard>(&self.draft_editor, Kind::LOOKUP_NPC);
        if let Some(card) = work.filter(|card| card.campaign == campaign)
            && !self.held.is_held()
        {
            self.keep_generated(card);
        }
        draft.changes(drafts, self.held.is_held(), || self.held.card());
    }
}

/// Where the panel is, and the trackers that share its place.
impl Lookup {
    pub fn place(&self) -> Place {
        match (self.host, self.open) {
            (Host::Tile, _) => Place::Tile,
            (Host::Arranged, _) => Place::Arranged,
            (Host::Free, true) => Place::Panel,
            (Host::Free, false) => Place::Closed,
        }
    }

    pub fn drawn(&self) -> bool {
        matches!(self.place(), Place::Panel | Place::Tile)
    }

    pub fn set_host(&mut self, host: Host) {
        self.host = host;
    }

    fn show(&mut self) {
        self.open |= self.host == Host::Free;
        self.view = View::Lookup;
    }

    pub fn take_keyboard(&mut self) {
        let resume = self.view == View::Interrupted;
        self.back_from_trackers();
        if resume {
            return;
        }
        if self.current.is_none() || !self.query.is_empty() {
            self.open_results();
        } else {
            self.close_results();
        }
    }

    pub fn toggle(&mut self) {
        if self.open && !self.on_trackers() {
            self.close();
        } else {
            self.open = true;
            self.take_keyboard();
        }
    }

    pub fn toggle_trackers(&mut self) {
        match (self.place(), self.view) {
            (Place::Arranged, _) => return,
            (Place::Panel, View::TrackersFromClosed) => return self.close(),
            (_, View::TrackersOverLookup | View::TrackersFromClosed) if self.drawn() => {
                return self.back_from_trackers();
            }
            (Place::Closed, _) => {
                self.open = true;
                self.view = View::TrackersFromClosed;
            }
            _ => self.view = View::TrackersOverLookup,
        }
        self.focus_search = SearchFocus::Keep;
        self.tracker_focus = None;
        self.waiting_for = None;
    }

    pub fn show_trackers(&mut self) {
        if !self.on_trackers() {
            self.toggle_trackers();
        }
    }

    pub fn on_trackers(&self) -> bool {
        self.drawn() && self.tracker_view()
    }

    pub fn tracker_view(&self) -> bool {
        matches!(
            self.view,
            View::TrackersFromClosed | View::TrackersOverLookup
        )
    }

    pub fn make_room_for_run(&mut self) {
        self.close();
        if self.place() == Place::Closed {
            self.view = View::Interrupted;
        }
    }

    pub fn close(&mut self) {
        self.waiting_for = None;
        self.focus_search = SearchFocus::Keep;
        self.typed_shown = false;
        if self.place() != Place::Tile {
            self.view = View::Lookup;
        }
        self.open = false;
    }

    pub fn trackers_hold_something(&self) -> bool {
        self.showing() != Showing::Nothing || !self.query.is_empty()
    }

    pub fn back_from_trackers(&mut self) {
        self.view = View::Lookup;
        self.focus_search = SearchFocus::Selected;
        self.typed_shown = false;
    }

    pub fn open_tracker_history(&mut self, note: Uuid, key: String) {
        let Some(at) = self.index.as_ref().and_then(|index| index.position(note)) else {
            return;
        };
        self.open_position(at);
        self.trail.leave(Some(Visit {
            shown: Shown::Tracker(note, key.clone()),
            selected: None,
            passage: 0,
            target: None,
        }));
        self.tracker_focus = Some((note, key));
    }

    pub fn take_tracker_focus(&mut self) -> Option<(Uuid, String)> {
        self.tracker_focus.take()
    }
}

/// What the reader shows, and the way back.
impl Lookup {
    pub fn showing(&self) -> Showing {
        if !self.reader.link_choices().is_empty() {
            Showing::Choice
        } else if self.generated_shown && self.held.is_held() {
            Showing::Generated
        } else if let Some(at) = self.reading_written {
            Showing::Written(at)
        } else {
            self.current.map_or(Showing::Nothing, Showing::Entry)
        }
    }

    fn reads(&self) -> bool {
        matches!(self.showing(), Showing::Entry(_) | Showing::Written(_))
    }

    fn place_of(&self, showing: Showing) -> Option<Shown> {
        match showing {
            Showing::Generated => Some(Shown::Card),
            Showing::Written(at) => Some(Shown::Written(self.written_at(at)?.place.clone())),
            Showing::Entry(at) => self.index.as_ref()?.entry_file(at).map(Shown::Entry),
            Showing::Choice | Showing::Nothing => None,
        }
    }

    fn find(&self, place: &Shown) -> Option<Showing> {
        match place {
            Shown::Tracker(..) => None,
            Shown::Entry(file) => file.position_in(self.index.as_ref()?).map(Showing::Entry),
            Shown::Written(place) => self.written.at.get(place).copied().map(Showing::Written),
            Shown::Card => self.held.is_held().then_some(Showing::Generated),
        }
    }

    fn visit(&self) -> Option<Visit> {
        Some(Visit {
            shown: self.place_of(self.showing())?,
            selected: self.selected.clone(),
            passage: self.passage,
            target: self.target.clone(),
        })
    }

    fn land(&mut self, to: Showing) {
        self.passage = 0;
        self.target = None;
        self.selected = None;
        self.highlight = None;
        self.jump_written = false;
        self.waiting_for = None;
        self.reader.drop_choice();
        self.generated_shown = to == Showing::Generated;
        if to != Showing::Generated {
            self.tracker_focus = None;
            self.reading_written = None;
        }
        match to {
            Showing::Entry(at) => {
                self.current = Some(at);
                if let Some(id) = self.current_id() {
                    self.passage = self.visits.resume(self.index_campaign(), id);
                }
            }
            Showing::Written(at) => self.reading_written = Some(at),
            _ => {}
        }
    }

    fn show_now(&mut self, to: Showing) -> bool {
        self.typed_shown = false;
        let here = self.visit();
        let changed = here.as_ref().map(|visit| &visit.shown) != self.place_of(to).as_ref();
        if changed {
            self.trail.leave(here);
        }
        self.land(to);
        changed
    }

    /// `again` takes a step in the history also when the same note is open.
    fn show_typed(&mut self, to: Showing, again: bool) {
        if !self.typed_shown && !(again && self.showing() == to) {
            self.typed_shown = self.show_now(to);
            return;
        }
        if !self.typed_shown {
            self.trail.leave(self.visit());
        }
        self.typed_shown = true;
        self.land(to);
    }

    fn show_nothing_typed(&mut self) {
        if !self.reads() {
            return;
        }
        if !self.typed_shown {
            self.trail.leave(self.visit());
            self.typed_shown = true;
        }
        self.show_nothing();
    }

    fn show_nothing(&mut self) {
        self.current = None;
        self.reading_written = None;
        self.selected = None;
        self.highlight = None;
        self.reader.clear();
    }

    pub fn can_return_to_tab(&self) -> bool {
        !self.on_trackers() && self.showing() != Showing::Choice
    }

    pub fn can_step(&self, step: Step) -> bool {
        if self.on_trackers() {
            step == Step::Back && self.trackers_hold_something()
        } else if self.showing() == Showing::Choice {
            step == Step::Back
        } else {
            self.trail.peek(step).is_some()
        }
    }

    pub fn go(&mut self, step: Step) {
        if !self.can_step(step) {
            return;
        }
        if self.on_trackers() {
            return self.back_from_trackers();
        }
        if self.showing() == Showing::Choice {
            return self.reader.drop_choice();
        }
        let next = self.trail.peek(step).map(|visit| &visit.shown);
        if let Some(Shown::Tracker(note, key)) = next {
            self.tracker_focus = Some((*note, key.clone()));
            let _ = self.trail.go(step, None, |_| Some(()));
            self.waiting_for = None;
            self.view = View::TrackersOverLookup;
            return;
        }
        let here = self.visit();
        let mut trail = std::mem::take(&mut self.trail);
        let landed = trail.go(step, here, |visit| self.find(&visit.shown));
        self.trail = trail;
        let Some((visit, to)) = landed else {
            return;
        };
        self.typed_shown = false;
        self.land(to);
        self.passage = visit.passage;
        if let (Showing::Entry(_), Some(id)) = (to, self.current_id()) {
            let campaign = self.index_campaign();
            self.visits.restore(campaign, id, self.passage);
        }
        self.target = visit.target;
        self.check_passage();
        self.selected = visit.selected;
        self.results_open = self.selected.as_ref().is_some_and(|row| row.open);
        let query = self.selected.as_ref().map(|row| row.query.clone());
        self.replace_query(&query.unwrap_or_default());
    }

    pub fn recent(&self) -> Vec<RecentRow> {
        let here = self.place_of(self.showing());
        let mut found: Vec<RecentRow> = Vec::new();
        for visit in self.trail.ahead(Step::Back).take(RECENT_LOOKS) {
            let place = &visit.shown;
            if Some(place) == here.as_ref() || found.iter().any(|row| row.recent == *place) {
                continue;
            }
            let (title, detail) = match (self.find(place), &self.index) {
                (Some(Showing::Entry(at)), Some(index)) => (
                    index.name_of(&index.items[at]).to_owned(),
                    index.result_detail(at),
                ),
                (Some(Showing::Written(at)), _) => {
                    let note = &self.written.notes[at];
                    (note.title.clone(), note.detail.clone())
                }
                _ => continue,
            };
            let mut shared = false;
            for row in found.iter_mut().filter(|row| row.title == title) {
                (row.shared, shared) = (true, true);
            }
            found.push(RecentRow {
                recent: place.clone(),
                title,
                detail,
                shared,
            });
            if found.len() == RECENT_SHOWN {
                break;
            }
        }
        found
    }

    pub fn open_recent(&mut self, recent: &Shown) {
        let last = self.trail.peek(Step::Back).map(|visit| &visit.shown);
        if last == Some(recent) && self.place_of(self.showing()).is_none() {
            self.go(Step::Back);
            self.replace_query("");
            self.selected = None;
        } else if let Some(to) = self.find(recent) {
            self.show_now(to);
        }
        self.results_open = false;
    }

    pub fn current_id(&self) -> Option<Uuid> {
        Some(self.index.as_ref()?.items.get(self.current?)?.entry.id)
    }

    fn current_file(&self) -> Option<EntryFile> {
        self.index.as_ref()?.entry_file(self.current?)
    }

    fn index_campaign(&self) -> Option<Uuid> {
        Some(self.index.as_ref()?.campaign.as_ref()?.id)
    }

    pub fn passage(&self) -> u64 {
        self.passage
    }

    fn jump_passage(&mut self) {
        if let Some(id) = self.current_id() {
            let campaign = self.index_campaign();
            self.passage = self.visits.jump(campaign, id, std::convert::identity);
            self.check_passage();
        }
    }

    fn check_passage(&mut self) {
        use crate::note_draft::headings::LinkHeading;
        let heading = self.target.as_ref().and_then(Passage::heading);
        let Some(heading) = heading.filter(|words| !words.starts_with('^')) else {
            return;
        };
        let found = || {
            let (index, at) = (self.index.as_ref()?, self.current?);
            let (item, mut file) = (index.items.get(at)?, index.entry_file(at)?);
            file.heading = Some(heading.to_owned());
            if index.at_entry_file(&file).is_ok() {
                return self.target.clone();
            }
            let key = LinkHeading::of_link(heading);
            let headings = world::headings(&item.entry.body).into_iter();
            let words = headings
                .filter(|_| item.in_world())
                .find(|words| LinkHeading::heading(words) == key)?;
            file.heading = Some(words.clone());
            index.at_entry_file(&file).ok()?;
            Some(Passage::Heading(words))
        };
        self.target = found();
    }

    /// The open note, with the one heading that it was opened at.
    fn reading_file(&self) -> Option<EntryFile> {
        let mut file = self.current_file()?;
        let item = &self.index.as_ref()?.items[self.current?];
        file.heading = match self.target.as_ref() {
            Some(Passage::Heading(words)) => Some(words),
            Some(Passage::Section { index, words })
                if item.outline().headings.get(*index) == Some(words) =>
            {
                Some(words)
            }
            _ => None,
        }
        .filter(|words| !words.starts_with('^') && item.unique_heading(words))
        .cloned();
        Some(file)
    }

    pub fn reading_section(&self) -> Option<EntryFile> {
        self.reading_file().filter(|file| {
            file.heading.is_some()
                && file.folder == Folder::Campaign
                && matches!(self.showing(), Showing::Entry(_))
        })
    }

    pub fn link_visit(&self) -> LinkVisit {
        if let Some(WaitingFor::Link(_, visit)) = &self.waiting_for {
            return visit.clone();
        }
        let visit = LinkVisit::default();
        if let Some(id) = self.current_id() {
            let _ = visit.0.set((id, self.passage));
        }
        visit
    }

    pub fn open_words(&mut self, words: &str) {
        let to = self.index.as_ref().map(|index| index.bold_name(words));
        match to {
            Some(to @ card::Destination::Object { .. }) => {
                self.open_destination(&to);
            }
            _ => self.search_for(words),
        }
    }

    pub fn open_note_link(&mut self, target: &str, from: Option<&NoteFile>, ctx: &StateContext) {
        let to = card::Destination::from_note(self.index.as_deref(), target, from);
        self.open_destination(&to);
        ctx.request_repaint();
    }

    pub fn open_destination(&mut self, to: &card::Destination) -> bool {
        match to {
            card::Destination::Pending(link) => self.follow_pending(link, LinkVisit::default()),
            card::Destination::Object { id, path, heading } => {
                let index = self.index.as_ref();
                let Some(at) = index.and_then(|index| index.place(*id, path)) else {
                    return false;
                };
                self.reader.show_heading(heading.clone());
                self.open_position(at);
            }
            card::Destination::Several {
                files,
                words,
                heading,
            } => {
                let Some(index) = self.index.clone() else {
                    return false;
                };
                self.show();
                self.waiting_for = None;
                self.reader
                    .offer_files(&index, files, words, heading.clone());
            }
            card::Destination::Timeline(id) => self.reader.open_timeline = Some(id.clone()),
            card::Destination::Nothing { .. } => return false,
        }
        true
    }

    fn follow_pending(&mut self, link: &card::PendingLink, visit: LinkVisit) {
        let Some(index) = &self.index else {
            self.show();
            self.replace_query("");
            self.results_open = false;
            self.waiting_for = Some(WaitingFor::Link(link.clone(), visit));
            return;
        };
        let to = link.resolve(index);
        if let card::Destination::Nothing { words } = &to {
            self.waiting_for = None;
            self.replace_query(words);
            self.results_open = true;
        } else if self.open_destination(&to)
            && let Some(id) = to.object()
        {
            let _ = visit.0.set((id, self.passage));
        }
    }

    fn finish_waiting(&mut self) {
        match self.waiting_for.take() {
            Some(WaitingFor::Id(id)) => {
                if let Some(at) = self.index.as_ref().and_then(|index| index.position(id))
                    && self.showing() != Showing::Entry(at)
                {
                    self.show_now(Showing::Entry(at));
                }
            }
            Some(search @ (WaitingFor::Search | WaitingFor::AcceptSearch)) if self.drawn() => {
                self.waiting_for = Some(search);
                self.refresh_matches();
            }
            Some(WaitingFor::Link(link, visit)) if self.drawn() => {
                self.follow_pending(&link, visit);
            }
            _ => {}
        }
    }

    pub fn open_position(&mut self, position: usize) {
        self.show();
        self.navigate(position);
        self.results_open = false;
        self.replace_query("");
    }

    fn navigate(&mut self, position: usize) {
        let target = self.reader.requested_passage().cloned();
        if target.is_some() && self.showing() == Showing::Entry(position) {
            self.trail.leave(self.visit());
        }
        self.show_now(Showing::Entry(position));
        self.target = target;
        if self.target.is_some() {
            self.jump_passage();
        }
    }

    pub fn open_id(&mut self, id: Uuid) {
        match self.index.as_ref().and_then(|index| index.position(id)) {
            Some(position) => self.open_position(position),
            None => {
                self.show();
                self.results_open = false;
                self.replace_query("");
                self.waiting_for = Some(WaitingFor::Id(id));
            }
        }
    }

    pub fn open_creature_result(&mut self, id: Uuid) {
        self.open_id(id);
        let index = self.index.as_ref();
        let name =
            index.and_then(|index| Some(index.items[index.position(id)?].entry.name.clone()));
        if let Some(name) = name {
            self.replace_query(&name);
        }
    }

    pub fn follow_nav(&mut self, nav: Nav) {
        let changed = |id: Uuid| {
            let index = self.index.as_ref();
            index.map_or(Changed::Everything, |index| index.changed_note(id))
        };
        let (change, id) = match nav {
            Nav::Item(position) => {
                self.navigate(position);
                self.results_open = false;
                self.replace_query("");
                return;
            }
            Nav::Missing(words) => return self.search_for(&words),
            Nav::Return { changed: id, show } => {
                let index = self.index.as_ref();
                let there = index.is_some_and(|index| index.position(show).is_some());
                (changed(id), if there { show } else { id })
            }
            Nav::Renamed(id) => (self.reader.take_written_files(), id),
            Nav::Reload(id) => (changed(id), id),
        };
        self.files_written(change);
        self.waiting_for = Some(WaitingFor::Id(id));
    }

    pub fn reader_target(&self) -> Option<ReaderTarget> {
        let place = match self.showing() {
            Showing::Entry(_) => Shown::Entry(self.reading_file()?),
            written @ Showing::Written(_) => self.place_of(written)?,
            _ => return None,
        };
        Some(ReaderTarget(self.campaign.as_ref().map(|c| c.id), place))
    }

    fn open_target(&self) -> Option<&Item> {
        let (Showing::Entry(at), Some(index)) = (self.showing(), &self.index) else {
            return None;
        };
        let item = index.items.get(at)?;
        (!item.is_note() || item.is_world_note()).then_some(item)
    }

    pub fn open_action_label(&self) -> Option<&'static str> {
        if let Showing::Written(at) = self.showing() {
            return Some(match self.written_at(at)?.place {
                WrittenIn::Session(_) => "Open this session",
                WrittenIn::Event(_) => "Open on the timeline",
            });
        }
        Some(if self.open_target()?.in_world() {
            "Open in World"
        } else {
            "Open in Library"
        })
    }

    pub fn open_reason(&self) -> Option<String> {
        (self.library_draft && self.open_action_label() == Some("Open in Library"))
            .then(|| "To open this in Library, save or discard the Library draft first.".to_owned())
    }

    /// `source` is the byte of the match that the reader shows.
    pub fn press_open(&mut self, shown: &ReaderTarget, source: Option<usize>) {
        if self.reader_target().as_ref() != Some(shown) {
            return;
        }
        match &shown.1 {
            Shown::Written(place) => {
                let note = self.reading_written.and_then(|at| self.written_at(at));
                let excerpt = source.zip(note).map(|(at, note)| Excerpt {
                    text: note.text.clone(),
                    at,
                });
                self.open_written = Some((place.clone(), excerpt));
            }
            Shown::Entry(file) => {
                self.open_in_library = self.open_target().map(|item| OpenEntry {
                    entry: item.entry.clone(),
                    file: file.clone(),
                    passage: self.target.clone(),
                    find: self.automatic_match(item),
                });
            }
            Shown::Tracker(..) | Shown::Card => {}
        }
    }

    /// The first searched word in the result's line, for the reader that opens elsewhere.
    fn automatic_match(&self, item: &Item) -> Option<ReaderMatch> {
        let matches = self.matches()?;
        if item.in_world() || item.lower.contains(&matches.query) {
            return None;
        }
        let line = matches.excerpt(self.highlight?)?.0;
        let hit = matching::first_found(&line, &matches.terms)?;
        Some(ReaderMatch {
            words: line[hit].to_owned(),
            occurrence: 0,
            options: Default::default(),
            source: None,
        })
    }
}

/// The search and its results.
impl Lookup {
    pub fn query(&self) -> &str {
        &self.query
    }

    fn replace_query(&mut self, words: &str) {
        self.create_error = None;
        self.search_place = None;
        self.search = Search::Idle;
        self.requested = !words.trim().is_empty();
        words.clone_into(&mut self.query);
    }

    pub fn set_query(&mut self, words: &str) {
        if self.on_trackers() {
            if words.is_empty() {
                return;
            }
            self.view = View::Lookup;
            if self.query == words {
                self.open_results();
            }
        }
        if self.query == words {
            return;
        }
        self.waiting_for = None;
        self.reader.drop_choice();
        self.replace_query(words);
        if words.trim().is_empty() {
            self.typed_shown = false;
            self.selected = None;
            self.highlight = None;
        } else {
            self.waiting_for = Some(WaitingFor::Search);
        }
        self.refresh_matches();
    }

    pub fn search_for(&mut self, words: &str) {
        self.show();
        self.set_query(words);
        self.focus_search = SearchFocus::Selected;
        self.open_results();
    }

    pub fn clear_search(&mut self) {
        self.waiting_for = None;
        if self.reads() {
            self.trail.leave(self.visit());
        }
        self.replace_query("");
        self.show_nothing();
        self.typed_shown = false;
    }

    pub fn refresh_matches(&mut self) -> String {
        let query = self.query.trim().to_lowercase();
        if let Some(index) = &self.index
            && matches!(self.search, Search::Idle)
        {
            let source = Snapshot {
                index: index.clone(),
                written: self.written.clone(),
            };
            let (asked, words) = (source.clone(), query.clone());
            match &self.background {
                Some(ctx)
                    if !query.is_empty() && source.len() > crate::body_search::INLINE_LIMIT =>
                {
                    let answer = ctx.background(move || source.find(words));
                    self.search = Search::Pending(asked, answer);
                }
                _ => self.keep_matches(source.find(words)),
            }
        }
        query
    }

    fn restart_search(&mut self) {
        let pending = self.search_pending();
        self.search = Search::Idle;
        if pending {
            self.refresh_matches();
        }
    }

    fn finish_search(&mut self) {
        if let Search::Pending(source, answer) = &self.search {
            match answer.try_recv() {
                Ok(found) => self.keep_matches(found),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    let nothing = source.clone().find(String::new());
                    self.keep_matches(nothing);
                }
            }
        }
    }

    fn matches(&self) -> Option<&Matches> {
        match &self.search {
            Search::Ready(found) => Some(found),
            _ => None,
        }
    }

    fn hit(&self, row: usize) -> Option<(&Matches, Hit)> {
        let found = self.matches()?;
        Some((found, *found.hits.get(row)?))
    }

    fn keep_matches(&mut self, found: Matches) {
        let selected = self.selected.as_ref().filter(|row| row.query == self.query);
        self.highlight = selected.and_then(|row| {
            let hit = match self.find(&row.result)? {
                Showing::Written(at) if self.reading_written == Some(at) => Hit::Written(at),
                Showing::Entry(at) if self.reading_written.is_none() => {
                    let index = self.index.as_ref()?;
                    let (note, heading) = index.target_of(at);
                    let Shown::Entry(file) = &row.result else {
                        return None;
                    };
                    let headings = index.items[at].searchable_headings();
                    match row.section {
                        _ if self.current != Some(note) => return None,
                        Some(n) if headings.get(n) == file.heading.as_ref() => Hit::Heading(at, n),
                        None if file.heading == heading => Hit::Entry(at),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            found.hits.iter().position(|&other| other == hit)
        });
        let shown = rows_shown(found.hits.len(), false);
        self.show_all = selected.is_some_and(|row| row.expanded)
            || self.highlight.is_some_and(|row| row >= shown);
        self.search = Search::Ready(found);
        self.open_requested_match();
    }

    fn open_requested_match(&mut self) {
        let accept = match self.waiting_for {
            Some(WaitingFor::Search) => false,
            Some(WaitingFor::AcceptSearch) => true,
            _ => return,
        };
        self.waiting_for = None;
        if self.showing() == Showing::Choice {
            return;
        }
        self.results_open = self.match_count() != 1;
        if self.matches().is_some_and(|found| found.ambiguous) || !self.preview_row(0) {
            self.show_nothing_typed();
            return;
        }
        self.remember_result(0);
        if accept {
            self.close_results();
            self.focus_search = SearchFocus::Reader;
        }
    }

    fn preview_row(&mut self, row: usize) -> bool {
        let Some((found, hit)) = self.hit(row) else {
            return false;
        };
        let index = found.source.index.clone();
        let (at, target) = match hit {
            Hit::Written(at) => {
                self.show_typed(Showing::Written(at), true);
                self.passage = next_made();
                self.jump_written = true;
                return true;
            }
            Hit::Entry(at) => {
                let excerpt = index.items[at].in_world().then(|| found.excerpt(row));
                let passage = excerpt.flatten().and_then(|(_, passage)| passage);
                let (at, heading) = index.target_of(at);
                (at, heading.map(Passage::Heading).or(passage))
            }
            Hit::Heading(at, n) => {
                let words = index.items[at].searchable_headings()[n].clone();
                let target = if index.items[at].unique_heading(&words) {
                    Passage::Heading(words)
                } else {
                    Passage::Section { index: n, words }
                };
                (at, Some(target))
            }
        };
        self.show_typed(Showing::Entry(at), target.is_some());
        let id = index.items[at].entry.id;
        self.reader.show_passage(Some(id), target.clone());
        self.target = target;
        if self.target.is_some() {
            self.jump_passage();
        }
        true
    }

    fn remember_result(&mut self, row: usize) {
        let result = self.hit(row).and_then(|(_, hit)| match hit {
            Hit::Written(at) => Some((self.place_of(Showing::Written(at))?, None)),
            Hit::Entry(_) => Some((Shown::Entry(self.row_file(row)?), None)),
            Hit::Heading(_, n) => Some((Shown::Entry(self.row_file(row)?), Some(n))),
        });
        if let Some((result, section)) = result {
            self.highlight = Some(row);
            self.selected = Some(Selection {
                section,
                query: self.query.clone(),
                result,
                expanded: self.show_all,
                open: self.results_open,
            });
        }
    }

    pub fn match_count(&self) -> usize {
        self.matches().map_or(0, |found| found.hits.len())
    }

    pub fn search_pending(&self) -> bool {
        matches!(self.search, Search::Pending(..))
    }

    pub fn results_shown(&self) -> bool {
        self.results_open && !self.query.trim().is_empty() && !self.search_pending()
    }

    /// A session's row has no act of its own, so one that is open needs no list.
    pub fn offers_results(&self) -> bool {
        let open_session = self.match_count() == 1
            && matches!(self.showing(), Showing::Written(at)
                if matches!(self.written.notes[at].place, WrittenIn::Session(_))
                    && self.hit(0).is_some_and(|(_, hit)| hit == Hit::Written(at)));
        self.match_count() != 0
            && !self.query.trim().is_empty()
            && !open_session
            && !self.results_open
            && (self.current.is_some() || self.reading_written.is_some())
    }

    pub fn open_results(&mut self) {
        self.results_open = true;
        self.requested = true;
        if let Some(row) = &mut self.selected {
            row.open = true;
        }
    }

    pub fn close_results(&mut self) {
        let ambiguous = self.matches().is_some_and(|found| found.ambiguous);
        if self.match_count() == 0 || self.highlight.is_none() && ambiguous {
            return;
        }
        self.typed_shown = false;
        self.results_open = false;
        if let Some(row) = &mut self.selected {
            row.open = false;
        }
    }

    /// Enter in the search field. `false` when the answer is not there yet.
    pub fn accept_search(&mut self) -> bool {
        if matches!(self.waiting_for, Some(WaitingFor::Search)) {
            self.waiting_for = Some(WaitingFor::AcceptSearch);
        }
        if self.search_pending() || self.waiting_for.is_some() {
            return false;
        }
        self.close_results();
        !self.results_shown()
    }

    pub fn cancel_accept(&mut self) -> bool {
        let waits = matches!(self.waiting_for, Some(WaitingFor::AcceptSearch));
        if waits {
            self.waiting_for = Some(WaitingFor::Search);
        }
        waits
    }

    pub fn result_count(&self) -> usize {
        rows_shown(self.match_count(), self.show_all)
    }

    pub fn all_results(&self) -> bool {
        self.show_all
    }

    pub fn more_results(&self) -> bool {
        self.result_count() < self.match_count()
    }

    pub fn show_all_results(&mut self) {
        self.show_all = true;
        if let Some(row) = &mut self.selected {
            row.expanded = true;
        }
    }

    pub fn highlighted(&self) -> Option<usize> {
        self.highlight
    }

    pub fn results(&self) -> Results {
        Results {
            made: self.matches().map_or(0, |found| found.made),
            count: self.result_count(),
        }
    }

    pub fn result_rows(&self) -> Vec<ResultRow> {
        let rows = 0..self.result_count();
        rows.filter_map(|row| self.result_row(row)).collect()
    }

    pub fn result_row(&self, row: usize) -> Option<ResultRow> {
        let (found, hit) = self.hit(row).filter(|_| row < self.result_count())?;
        let index = &found.source.index;
        let mut line = found.excerpt(row).map(|(words, _)| words);
        let (title, detail, to) = match hit {
            Hit::Entry(at) => {
                let item = &index.items[at];
                let shared = index.shared_world_names.get(&at);
                line = shared.map(|(_, short)| short.clone()).or(line);
                let mut detail = index.result_detail(at);
                if found.ambiguous && item.in_world() && !item.duplicate_identity {
                    detail = format!("{} · {detail}", item.entry.path);
                }
                if line.is_some()
                    && !item.summary().is_empty()
                    && let Some(rest) = detail.strip_suffix(item.summary())
                {
                    detail = rest.trim_end_matches(" · ").to_owned();
                }
                let title = index.name_of(item).to_owned();
                (title, detail, Some(index.result_destination(at)))
            }
            Hit::Heading(at, n) => {
                let item = &index.items[at];
                let title = item.searchable_headings().get(n)?.clone();
                let path = &item.entry.path;
                if item.unique_heading(&title) {
                    let to = index.object_at(at, Some(title.clone()));
                    (title, format!("Heading in {path}"), Some(to))
                } else {
                    (title, format!("Section {} · {path}", n + 1), None)
                }
            }
            Hit::Written(at) => {
                let note = &found.source.written.notes[at];
                (note.title.clone(), note.detail.clone(), None)
            }
        };
        Some(ResultRow {
            title,
            detail,
            line,
            terms: found.terms.clone(),
            selected: Some(row) == self.highlight,
            to,
        })
    }

    pub fn result_id(&self, row: usize) -> Option<String> {
        let (_, hit) = self.hit(row).filter(|_| row < self.result_count())?;
        Some(format!("{hit:?}"))
    }

    pub fn result_event(&self, row: usize) -> Option<&str> {
        match self.hit(row)? {
            (found, Hit::Written(at)) => match &found.source.written.notes[at].place {
                WrittenIn::Event(id) => Some(id),
                WrittenIn::Session(_) => None,
            },
            _ => None,
        }
    }

    /// The file that a row's acts use: none for a heading that two sections share.
    pub fn result_file(&self, row: usize) -> Option<EntryFile> {
        let shared = matches!(self.hit(row)?, (found, Hit::Heading(at, n)) if {
            let item = &found.source.index.items[at];
            !item.unique_heading(&item.searchable_headings()[n])
        });
        self.row_file(row).filter(|_| !shared)
    }

    fn row_file(&self, row: usize) -> Option<EntryFile> {
        let (found, hit) = self.hit(row).filter(|_| row < self.result_count())?;
        let index = &found.source.index;
        match hit {
            Hit::Entry(at) => index.entry_file(at),
            Hit::Heading(at, n) => Some(EntryFile {
                heading: Some(index.items[at].searchable_headings().get(n)?.clone()),
                ..index.entry_file(at)?
            }),
            Hit::Written(_) => None,
        }
    }
}

/// New notes from the search's words, and the generated NPC.
impl Lookup {
    pub fn new_name(&self) -> Option<String> {
        self.campaign.as_ref()?;
        let found = self.matches().filter(|found| found.new_name)?;
        (found.query == self.query.trim().to_lowercase()).then(|| typed_name(&self.query))
    }

    pub fn create_named(&mut self, kind: &WorldType, creations: &mut Creations) {
        let (Some(campaign), Some(name)) = (self.campaign.clone(), self.new_name()) else {
            return;
        };
        let (index, place) = (self.index.as_deref(), self.search_place.as_ref());
        match world::create_placed(&campaign, index, place, &name, kind, "") {
            Ok(made) => {
                let change = Changed::note(campaign.id, &made.relative);
                self.made(creations.record(&campaign, made, None), change);
            }
            Err(error) => self.create_error = Some(error),
        }
    }

    fn made(&mut self, id: Uuid, change: Changed) {
        self.replace_query("");
        self.results_open = false;
        self.files_written(change);
        self.waiting_for = Some(WaitingFor::Id(id));
        self.reader.focus_new_text(id);
    }

    pub fn offers_generate(&self) -> bool {
        self.campaign.is_some()
            && self.index.is_some()
            && self.query.trim().is_empty()
            && self.showing() != Showing::Choice
            && !self.held.is_held()
    }

    pub fn generate(&mut self) {
        let (true, Some(index), Some(campaign)) =
            (self.offers_generate(), &self.index, &self.campaign)
        else {
            return;
        };
        let tables = index.npc_tables();
        match crate::npc_generator::roll(&tables) {
            Ok(npc) => {
                let card = GeneratedCard {
                    campaign: campaign.id,
                    place: None,
                    npc,
                    sources: tables.sources,
                    problems: tables.problems,
                };
                self.keep_generated(card);
                self.create_error = None;
            }
            Err(error) => self.create_error = Some(error),
        }
    }

    pub fn generated(&self) -> Option<&Generated> {
        self.held.get()
    }

    pub fn generated_card(&self) -> Option<&GeneratedCard> {
        self.held.card()
    }

    pub fn generated_name(&self) -> Option<&str> {
        self.held.get().map(|npc| npc.name.as_str())
    }

    pub fn generated_place(&self) -> Option<&world::SuggestedPlace> {
        self.held.card()?.place.as_deref()
    }

    pub fn generated_on_screen(&self) -> bool {
        self.showing() == Showing::Generated
    }

    pub fn show_generated(&mut self) {
        if self.held.is_held() {
            self.show();
            self.show_card();
            self.reading_written = None;
        }
    }

    pub fn show_card(&mut self) {
        self.show_now(Showing::Generated);
    }

    pub fn take_generated(&mut self) -> Option<OpenCard<GeneratedCard>> {
        self.held.take_card()
    }

    pub fn keep_generated(&mut self, card: GeneratedCard) {
        self.held.hold(card);
        self.show_card();
    }

    pub fn set_generated_name(&mut self, words: &str) {
        self.held.rename(words);
        let error = self.create_error.as_deref();
        if error.is_some_and(world::entry_name_error) {
            self.create_error = None;
        }
    }

    pub fn set_generated_attribute(&mut self, at: usize, words: &str) {
        self.held.edit_attribute(at, words);
    }

    pub fn set_generated_place(&mut self, place: Option<world::SuggestedPlace>) {
        if self.generated_on_screen() {
            self.create_error = None;
            self.held.set_place(place);
        }
    }

    pub fn reroll_generated(&mut self, action: Reroll) {
        if self.generated_on_screen()
            && let Some(index) = &self.index
        {
            self.create_error = self.held.reroll(action, index.npc_tables()).err();
        }
    }

    pub fn can_undo_reroll(&self) -> bool {
        self.generated_on_screen() && self.held.can_undo_reroll()
    }

    pub fn undo_reroll_generated(&mut self) {
        self.held.undo_reroll();
        self.create_error = None;
    }

    pub fn save_generated(&mut self, creations: &mut Creations) {
        let (Some(campaign), Some(npc)) = (self.campaign.clone(), self.held.get()) else {
            return;
        };
        let (index, place) = (self.index.as_deref(), self.generated_place());
        let details = npc.details();
        match world::create_placed(
            &campaign,
            index,
            place,
            &npc.name,
            &WorldType::NPC,
            &details,
        ) {
            Ok(made) => {
                let card = self.held.end(HeldEnd::Saved);
                let change = Changed::note(campaign.id, &made.relative);
                let card = card.map(world::creation::SavedCard::Lookup);
                self.made(creations.record(&campaign, made, card), change);
            }
            Err(error) => self.create_error = Some(error),
        }
    }

    pub fn creation_undone(&mut self, id: Uuid, card: Option<GeneratedCard>) {
        let open = self.current_id() == Some(id);
        if open {
            self.current = None;
        }
        if let Some(card) = card {
            self.held.hold(card);
            self.generated_shown = open;
        }
        self.refresh();
    }

    pub fn discard_generated(&mut self) {
        self.held.end(HeldEnd::Discarded);
        self.create_error = None;
    }

    pub fn discarded_name(&self) -> Option<&str> {
        self.held.discarded().map(|npc| npc.name.as_str())
    }

    pub fn undo_discard_generated(&mut self) {
        if self.held.undo_discard() {
            self.show_card();
            self.create_error = None;
        }
    }

    pub fn generated_to_world(&mut self) {
        self.open_world_names = self.held.is_held();
        self.create_error = None;
    }
}

fn rows_shown(matches: usize, show_all: bool) -> usize {
    if show_all || matches <= RESULTS_SHOWN + 1 {
        matches
    } else {
        RESULTS_SHOWN
    }
}

fn typed_name(typed: &str) -> String {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().any(char::is_uppercase) {
        return name;
    }
    let mut chars = name.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}

pub fn search_hint(width: f32) -> &'static str {
    if width < design::XXL * 10.0 {
        "Search…"
    } else {
        "Search entries and notes…"
    }
}

#[cfg(test)]
#[path = "old_tests.rs"]
mod tests;
