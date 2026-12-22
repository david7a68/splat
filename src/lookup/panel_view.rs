//! The Lookup panel: its search and results, what it shows, its history and the NPC it made.
use super::search::{Hit, Matches, Snapshot, WrittenNotes};
use super::*;
use crate::history::{Step, Trail};
use crate::npc_generator::{Card, Generated, OpenCard, Reroll, TableProblem, Tables};
use crate::world::{Nav, Passage, Reader, WorldType, creation};
use splat_content::recovery::Kind;
use std::sync::mpsc::{self, TryRecvError};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Showing {
    Generated,
    Written(usize),
    Entry(usize),
    Choice,
    #[default]
    Nothing,
}

/// `query` is the search that opened the place, empty for a link.
struct Visit {
    shown: Shown,
    query: String,
    results_open: bool,
    passage: u64,
    target: Option<Passage>,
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
    Search { accept: bool },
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

/// The visit that a link led to, once the link has opened.
#[derive(Clone, Default)]
pub struct LinkVisit(Arc<std::sync::OnceLock<(Uuid, u64)>>);

impl LinkVisit {
    pub fn is_current(&self, lookup: &Lookup) -> bool {
        let here = lookup.current_id().zip(Some(lookup.here.passage));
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

impl Card for GeneratedCard {
    fn npc_mut(&mut self) -> &mut Generated {
        &mut self.npc
    }

    fn set_tables(&mut self, tables: Tables) {
        self.sources = tables.sources;
        self.problems = tables.problems;
    }
}

/// `file` is what the row's acts use. A heading that two sections share has none.
pub struct ResultRow {
    pub title: String,
    pub detail: String,
    pub line: Option<String>,
    pub terms: Vec<String>,
    pub selected: bool,
    pub file: Option<EntryFile>,
    pub event: Option<String>,
}

/// The list as drawn. A press on an older list does nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Results {
    pub made: u64,
    pub count: usize,
}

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
    Pending(mpsc::Receiver<Matches>),
    Ready(Matches),
}

/// How the index follows the files.
#[derive(Default)]
struct Load {
    answer: Option<mpsc::Receiver<Result<ContentIndex, String>>>,
    next: Changed,
    scope: Option<(Option<Uuid>, Vec<Uuid>)>,
    checking: Option<mpsc::Receiver<Changed>>,
    checked: bool,
    background: Option<StateContext>,
}

/// The search and what is open. Another campaign starts it again.
#[derive(Default)]
pub struct Here {
    query: String,
    search: Search,
    pub place: Option<world::SuggestedPlace>,
    pub create_error: Option<String>,
    /// An act of the DM changed the results, so the list shows the open row.
    pub requested: bool,
    results_open: bool,
    pub show_all: bool,
    highlight: Option<usize>,
    written: Arc<design::memo::Revised<WrittenNotes>>,
    open: Showing,
    npc_shown: bool,
    /// The search that opened it.
    found_by: String,
    /// The reader goes to the first match in the written note.
    pub jump_written: bool,
    passage: u64,
    target: Option<Passage>,
    trail: Trail<Visit>,
    /// The search opened this, so its next answer takes the same step in the history.
    typed: bool,
    waiting_for: Option<WaitingFor>,
    tracker_focus: Option<(Uuid, String)>,
}

pub struct Lookup {
    draft_editor: splat_content::recovery::Editor,
    pub open: bool,
    host: Host,
    view: View,
    pub focus_search: SearchFocus,
    pub reader: Reader,
    pub npc: Option<OpenCard<GeneratedCard>>,
    discarded: Option<GeneratedCard>,
    index: Option<Arc<ContentIndex>>,
    pub error: Option<String>,
    campaign: Option<Campaign>,
    load: Load,
    pub here: Here,
    visits: world::passage::Visits,
    // What the app does next.
    pub files_changed: bool,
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

#[cfg(any(test, feature = "test-support"))]
impl Lookup {
    pub fn busy(&self) -> bool {
        !self.load.checked || self.updating_index() || self.read_in_flight()
    }

    fn read_in_flight(&self) -> bool {
        self.load.answer.is_some() || self.load.checking.is_some() || self.search_pending()
    }

    pub fn wait_for_load(&mut self) -> bool {
        if let Search::Pending(answer) = &mut self.here.search {
            crate::state_context::wait_for_answer(answer);
        }
        if let Some(checking) = &mut self.load.checking {
            crate::state_context::wait_for_answer(checking);
        }
        if let Some(pending) = &mut self.load.answer {
            crate::state_context::wait_for_answer(pending);
        }
        self.read_in_flight()
    }

    pub fn stop_reading(&mut self) {
        self.load.answer = Some(mpsc::channel().1);
        self.index = None;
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
            focus_search: Default::default(),
            reader: notes.reader(),
            npc: None,
            discarded: None,
            index: None,
            error: None,
            campaign: None,
            load: Default::default(),
            here: Default::default(),
            visits: Default::default(),
            files_changed: false,
            open_in_library: None,
            open_written: None,
            library_draft: false,
            open_world_repair: None,
            open_world_names: false,
        }
    }

    pub fn updating_index(&self) -> bool {
        self.load.answer.is_some() || self.load.next != Changed::Nothing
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
        self.load.background = Some(ctx.clone());
        if !std::mem::replace(&mut self.load.checked, true) {
            let index = self.index.clone();
            self.load.checking = index.map(|index| ctx.background(move || index.changed_on_disk()));
        }
        let changed = self.load.checking.as_ref().map(mpsc::Receiver::try_recv);
        if let Some(Ok(changed)) = changed {
            self.load.checking = None;
            self.files_changed |= changed != Changed::Nothing;
            self.load.next.add(changed);
        }
        let active = campaigns.active_campaign();
        let id = active.as_ref().map(|campaign| campaign.id);
        if self.campaign.as_ref().map(|campaign| campaign.id) != id {
            self.leave_campaign(id);
        }
        self.campaign = active;
        let scope = Some((id, campaigns.modules().iter().map(|m| m.id).collect()));
        if self.load.scope != scope {
            self.load.scope = scope;
            self.load.next = Changed::Nothing;
            self.start_load(ctx, campaigns);
        }
        let answer = self.load.answer.as_ref().map(mpsc::Receiver::try_recv);
        if let Some(Ok(_) | Err(TryRecvError::Disconnected)) = answer {
            self.load.answer = None;
        }
        match answer {
            Some(Ok(Ok(index))) => self.take_index(index),
            Some(Ok(Err(error))) => self.error = Some(error),
            Some(Err(TryRecvError::Disconnected)) => self.error = Some("Reading stopped.".into()),
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        match std::mem::take(&mut self.load.next) {
            Changed::Nothing => {}
            Changed::Notes(files) if self.load.answer.is_some() => {
                self.load.next = Changed::Notes(files);
            }
            Changed::Notes(files) => match self.index.clone() {
                Some(index)
                    if index.modules == campaigns.modules() && index.campaign == self.campaign =>
                {
                    self.load.answer = Some(ctx.background(move || index.follow_files(&files)));
                }
                _ => self.start_load(ctx, campaigns),
            },
            Changed::Everything => self.start_load(ctx, campaigns),
        }
        if let Search::Pending(answer) = &self.here.search
            && let Ok(found) = answer.try_recv()
        {
            self.keep_matches(found);
        }
    }

    fn start_load(&mut self, ctx: &StateContext, campaigns: &Campaigns) {
        let (modules, campaign) = (campaigns.modules().to_vec(), self.campaign.clone());
        let id = |campaign: &Option<Campaign>| campaign.as_ref().map(|c| c.id);
        let before = self.index.clone();
        let before = before.filter(|index| id(&index.campaign) == id(&campaign));
        self.load.answer = Some(ctx.background(move || {
            ContentIndex::load_after(&modules, campaign.as_ref(), before.as_deref())
        }));
    }

    fn take_index(&mut self, index: ContentIndex) {
        if let Showing::Entry(at) = self.here.open {
            let file = self.index.as_ref().and_then(|index| index.entry_file(at));
            let at = file.and_then(|file| file.position_in(&index));
            self.here.open = at.map_or(Showing::Nothing, Showing::Entry);
        }
        self.reader.drop_choice();
        self.index = Some(Arc::new(index));
        self.error = None;
        self.check_target();
        self.restart_search();
        if self.load.next == Changed::Nothing {
            self.finish_waiting();
        }
    }

    pub fn files_written(&mut self, changed: Changed) {
        self.load.next.add(changed);
    }

    pub fn check_files(&mut self) {
        self.load.checked = false;
    }

    pub fn refresh(&mut self) {
        self.files_written(Changed::Everything);
    }

    fn leave_campaign(&mut self, to: Option<Uuid>) {
        self.discarded.take_if(|card| Some(card.campaign) != to);
        if self.load.scope.is_some() {
            self.index = None;
            self.error = None;
            self.here = Here::default();
        }
        self.reader.keep_log_lines();
    }

    pub fn set_written(&mut self, written: Vec<Written>) {
        let place = self.place_of(self.here.open);
        let written = Arc::new(design::memo::Revised::new(WrittenNotes::new(written)));
        self.here.written = written.clone();
        if let Showing::Written(_) = self.here.open {
            let to = place.and_then(|place| self.find(&place));
            self.here.open = to.unwrap_or_default();
        }
        if let Some(ctx) = &self.load.background
            && written.notes.len() > crate::body_search::INLINE_LIMIT
        {
            ctx.background(move || written.prepare());
        }
        self.restart_search();
    }

    /// `false` when a note is new, so the caller sends the whole list.
    pub fn replace_written(&mut self, changes: Vec<Written>) -> bool {
        let places = changes.iter().map(|note| &note.place);
        let places = places.map(|place| self.here.written.at.get(place).copied());
        let Some(places) = places.collect::<Option<Vec<usize>>>() else {
            return false;
        };
        let before = self.written_revision();
        Arc::make_mut(&mut self.here.written).revise(|written| {
            let mut changed = false;
            for (at, note) in places.into_iter().zip(changes) {
                changed |= written.replace(at, note);
            }
            changed.into()
        });
        if self.written_revision() != before {
            self.restart_search();
        }
        true
    }

    pub fn written_at(&self, at: usize) -> Option<&Written> {
        self.here.written.notes.get(at)
    }

    pub fn written_revision(&self) -> design::memo::Revision {
        self.here.written.revision()
    }

    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        let Some(campaign) = &self.campaign else {
            return;
        };
        if drafts.campaign() != Some(campaign.id) {
            return;
        }
        let index = self.index.as_deref();
        self.reader
            .recover(drafts, Kind::LOOKUP_READER, campaign, index);
        let id = campaign.id;
        let (draft, work) = drafts.claim::<GeneratedCard>(&self.draft_editor, Kind::LOOKUP_NPC);
        if let Some(card) = work.filter(|card| card.campaign == id && self.npc.is_none()) {
            self.keep_generated(card);
        }
        draft.changes(drafts, self.npc.is_some(), || self.generated_card());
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
        if self.here.open == Showing::Nothing || !self.here.query.is_empty() {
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
            _ if self.on_trackers() => return self.back_from_trackers(),
            (Place::Closed, _) => {
                self.open = true;
                self.view = View::TrackersFromClosed;
            }
            _ => self.view = View::TrackersOverLookup,
        }
        self.focus_search = SearchFocus::Keep;
        self.here.tracker_focus = None;
        self.here.waiting_for = None;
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
        self.here.waiting_for = None;
        self.here.typed = false;
        self.focus_search = SearchFocus::Keep;
        if self.place() != Place::Tile {
            self.view = View::Lookup;
        }
        self.open = false;
    }

    pub fn trackers_hold_something(&self) -> bool {
        self.showing() != Showing::Nothing || !self.here.query.is_empty()
    }

    pub fn back_from_trackers(&mut self) {
        self.view = View::Lookup;
        self.focus_search = SearchFocus::Selected;
        self.here.typed = false;
    }

    pub fn open_tracker_history(&mut self, note: Uuid, key: String) {
        let Some(at) = self.index.as_ref().and_then(|index| index.position(note)) else {
            return;
        };
        self.open_position(at);
        self.here.trail.leave(Some(Visit {
            shown: Shown::Tracker(note, key.clone()),
            query: String::new(),
            results_open: false,
            passage: 0,
            target: None,
        }));
        self.here.tracker_focus = Some((note, key));
    }

    pub fn take_tracker_focus(&mut self) -> Option<(Uuid, String)> {
        self.here.tracker_focus.take()
    }
}

/// What the reader shows, and the way back.
impl Lookup {
    pub fn showing(&self) -> Showing {
        if !self.reader.link_choices().is_empty() {
            Showing::Choice
        } else if self.here.npc_shown && self.npc.is_some() {
            Showing::Generated
        } else {
            self.here.open
        }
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
            Shown::Written(place) => {
                let at = self.here.written.at.get(place).copied();
                at.map(Showing::Written)
            }
            Shown::Card => self.npc.is_some().then_some(Showing::Generated),
        }
    }

    fn visit(&self) -> Option<Visit> {
        let here = &self.here;
        Some(Visit {
            shown: self.place_of(self.showing())?,
            query: here.found_by.clone(),
            results_open: here.results_open && !here.found_by.is_empty(),
            passage: here.passage,
            target: here.target.clone(),
        })
    }

    fn land(&mut self, to: Showing) {
        let here = &mut self.here;
        here.passage = 0;
        here.target = None;
        here.found_by.clear();
        here.highlight = None;
        here.jump_written = false;
        here.waiting_for = None;
        here.npc_shown = to == Showing::Generated;
        self.reader.drop_choice();
        if !here.npc_shown {
            here.tracker_focus = None;
            here.open = to;
        }
        if let Some(id) = self.current_id() {
            self.here.passage = self.visits.resume(self.index_campaign(), id);
        }
    }

    fn show_now(&mut self, to: Showing, again: bool) {
        self.here.typed = false;
        self.show_typed(to, again);
        self.here.typed = false;
    }

    /// `again` takes a step in the history also when the same note is open.
    fn show_typed(&mut self, to: Showing, again: bool) {
        if !self.here.typed {
            let from = self.visit();
            let place = from.as_ref().map(|visit| &visit.shown);
            if again || place != self.place_of(to).as_ref() {
                self.here.typed = true;
                self.here.trail.leave(from);
            }
        }
        self.land(to);
    }

    /// Clears what was read. The generated NPC stays.
    fn show_nothing(&mut self) {
        if let Showing::Entry(_) | Showing::Written(_) = self.showing() {
            self.show_typed(Showing::Nothing, false);
            self.reader.clear();
        }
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
            self.here.trail.peek(step).is_some()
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
        let mut trail = std::mem::take(&mut self.here.trail);
        if let Some(Shown::Tracker(note, key)) = trail.peek(step).map(|visit| &visit.shown) {
            self.here.tracker_focus = Some((*note, key.clone()));
            trail.go(step, None, |_| Some(()));
            self.here.trail = trail;
            self.here.waiting_for = None;
            self.view = View::TrackersOverLookup;
            return;
        }
        let landed = trail.go(step, self.visit(), |visit| self.find(&visit.shown));
        self.here.trail = trail;
        let Some((visit, to)) = landed else {
            return;
        };
        self.here.typed = false;
        self.land(to);
        if let Some(id) = self.current_id() {
            let campaign = self.index_campaign();
            self.visits.restore(campaign, id, visit.passage);
        }
        self.here.passage = visit.passage;
        self.here.target = visit.target;
        self.check_target();
        self.replace_query(&visit.query);
        self.here.found_by = visit.query;
        self.here.results_open = visit.results_open;
    }

    /// The entries and notes opened last, with a title and a detail.
    pub fn recent(&self) -> Vec<(Shown, String, String)> {
        let here = self.place_of(self.showing());
        let mut found: Vec<(Shown, String, String)> = Vec::new();
        for visit in self.here.trail.ahead(Step::Back).take(RECENT_LOOKS) {
            let place = &visit.shown;
            if Some(place) == here.as_ref() || found.iter().any(|(other, ..)| other == place) {
                continue;
            }
            let (title, detail) = match (self.find(place), &self.index) {
                (Some(Showing::Entry(at)), Some(index)) => {
                    let title = index.name_of(&index.items[at]).to_owned();
                    (title, index.result_detail(at))
                }
                (Some(Showing::Written(at)), _) => {
                    let note = &self.here.written.notes[at];
                    (note.title.clone(), note.detail.clone())
                }
                _ => continue,
            };
            found.push((place.clone(), title, detail));
            if found.len() == RECENT_SHOWN {
                break;
            }
        }
        found
    }

    pub fn open_recent(&mut self, recent: &Shown) {
        let last = self.here.trail.peek(Step::Back).map(|visit| &visit.shown);
        if last == Some(recent) && self.showing() == Showing::Nothing {
            self.go(Step::Back);
            self.replace_query("");
            self.here.found_by.clear();
        } else if let Some(to) = self.find(recent) {
            self.show_now(to, false);
        }
        self.here.results_open = false;
    }

    fn open_item(&self) -> Option<&Arc<Item>> {
        match self.here.open {
            Showing::Entry(at) => self.index.as_ref()?.items.get(at),
            _ => None,
        }
    }

    pub fn current_id(&self) -> Option<Uuid> {
        Some(self.open_item()?.entry.id)
    }

    fn index_campaign(&self) -> Option<Uuid> {
        Some(self.index.as_ref()?.campaign.as_ref()?.id)
    }

    pub fn passage(&self) -> u64 {
        self.here.passage
    }

    fn jump_to(&mut self, target: Option<Passage>) {
        self.here.target = target;
        if self.here.target.is_some()
            && let Some(id) = self.current_id()
        {
            let campaign = self.index_campaign();
            self.here.passage = self.visits.jump(campaign, id, std::convert::identity);
            self.check_target();
        }
    }

    /// A link's words become the one heading that they name.
    fn check_target(&mut self) {
        if let Some(Passage::Heading(words)) = &self.here.target
            && !words.starts_with('^')
        {
            let found = self.open_item().and_then(|item| item.heading_named(words));
            self.here.target = found.map(|words| Passage::Heading(words.to_owned()));
        }
    }

    /// The open entry, with the one heading that it was opened at.
    fn reading_file(&self) -> Option<EntryFile> {
        let Showing::Entry(at) = self.showing() else {
            return None;
        };
        let index = self.index.as_ref()?;
        let heading = self.here.target.as_ref().and_then(Passage::heading);
        Some(EntryFile {
            heading: heading
                .filter(|words| index.items[at].unique_heading(words))
                .map(str::to_owned),
            ..index.entry_file(at)?
        })
    }

    pub fn reading_section(&self) -> Option<EntryFile> {
        self.reading_file().filter(|file| file.heading.is_some())
    }

    pub fn link_visit(&self) -> LinkVisit {
        if let Some(WaitingFor::Link(_, visit)) = &self.here.waiting_for {
            return visit.clone();
        }
        let visit = LinkVisit::default();
        if let Some(id) = self.current_id() {
            let _ = visit.0.set((id, self.here.passage));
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
                let Some(at) = index.and_then(|index| index.at_file(*id, path)) else {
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
                self.here.waiting_for = None;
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
            return self.wait_for(WaitingFor::Link(link.clone(), visit));
        };
        let to = link.resolve(index);
        if let card::Destination::Nothing { words } = &to {
            self.replace_query(words);
            self.here.results_open = true;
        } else if self.open_destination(&to)
            && let Some(id) = to.object()
        {
            let _ = visit.0.set((id, self.here.passage));
        }
    }

    fn wait_for(&mut self, what: WaitingFor) {
        self.show();
        self.replace_query("");
        self.here.results_open = false;
        self.here.waiting_for = Some(what);
    }

    fn finish_waiting(&mut self) {
        match self.here.waiting_for.take() {
            Some(WaitingFor::Id(id)) => {
                if let Some(at) = self.index.as_ref().and_then(|index| index.position(id))
                    && self.showing() != Showing::Entry(at)
                {
                    self.show_now(Showing::Entry(at), false);
                }
            }
            Some(search @ WaitingFor::Search { .. }) if self.drawn() => {
                self.here.waiting_for = Some(search);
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
    }

    fn navigate(&mut self, position: usize) {
        let target = self.reader.requested_passage().cloned();
        self.show_now(Showing::Entry(position), target.is_some());
        self.jump_to(target);
        self.here.results_open = false;
        self.replace_query("");
    }

    pub fn open_id(&mut self, id: Uuid) {
        match self.index.as_ref().and_then(|index| index.position(id)) {
            Some(position) => self.open_position(position),
            None => self.wait_for(WaitingFor::Id(id)),
        }
    }

    pub fn open_creature_result(&mut self, id: Uuid) {
        self.open_id(id);
        let name = self.open_item().map(|item| item.entry.name.clone());
        if let Some(name) = name {
            self.replace_query(&name);
        }
    }

    pub fn follow_nav(&mut self, nav: Nav) {
        let index = self.index.clone();
        let changed = |id: Uuid| {
            let index = index.as_ref();
            index.map_or(Changed::Everything, |index| index.changed_note(id))
        };
        let (change, id) = match nav {
            Nav::Item(position) => return self.navigate(position),
            Nav::Missing(words) => return self.search_for(&words),
            Nav::Return { changed: id, show } => {
                let index = index.as_ref();
                let there = index.is_some_and(|index| index.position(show).is_some());
                (changed(id), if there { show } else { id })
            }
            Nav::Renamed(id) => (self.reader.take_written_files(), id),
            Nav::Reload(id) => (changed(id), id),
        };
        self.files_written(change);
        self.here.waiting_for = Some(WaitingFor::Id(id));
    }

    pub fn open_action_label(&self) -> Option<&'static str> {
        match self.showing() {
            Showing::Written(at) => Some(match self.written_at(at)?.place {
                WrittenIn::Session(_) => "Open this session",
                WrittenIn::Event(_) => "Open on the timeline",
            }),
            Showing::Entry(_) => {
                let item = self.open_item()?;
                match item.note_role() {
                    _ if item.in_world() => Some("Open in World"),
                    None => Some("Open in Library"),
                    Some(_) => None,
                }
            }
            _ => None,
        }
    }

    pub fn open_reason(&self) -> Option<String> {
        (self.library_draft && self.open_action_label() == Some("Open in Library"))
            .then(|| "To open this in Library, save or discard the Library draft first.".to_owned())
    }

    /// `source` is the byte of the match that the reader shows.
    pub fn press_open(&mut self, source: Option<usize>) {
        if let Showing::Written(at) = self.showing() {
            self.open_written = self.written_at(at).map(|note| {
                let text = note.text.clone();
                (note.place.clone(), source.map(|at| Excerpt { text, at }))
            });
        } else if let Some((file, item)) = self.reading_file().zip(self.open_item()) {
            self.open_in_library = Some(OpenEntry {
                entry: item.entry.clone(),
                file,
                passage: self.here.target.clone(),
                find: self.automatic_match(item),
            });
        }
    }

    /// The first searched word in the result's line, for the reader that opens elsewhere.
    fn automatic_match(&self, item: &Item) -> Option<ReaderMatch> {
        let matches = self.matches()?;
        if item.in_world() || item.lower.contains(&matches.query) {
            return None;
        }
        let line = matches.excerpt(self.here.highlight?)?.0;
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
        &self.here.query
    }

    fn replace_query(&mut self, words: &str) {
        let here = &mut self.here;
        here.create_error = None;
        here.place = None;
        here.search = Search::Idle;
        here.show_all = false;
        here.requested = !words.trim().is_empty();
        words.clone_into(&mut here.query);
    }

    pub fn set_query(&mut self, words: &str) {
        let same = self.here.query == words;
        if self.on_trackers() && !words.is_empty() {
            self.view = View::Lookup;
            if same {
                self.open_results();
            }
        }
        if same || self.on_trackers() {
            return;
        }
        self.reader.drop_choice();
        self.replace_query(words);
        self.here.waiting_for = None;
        if words.trim().is_empty() {
            self.here.typed = false;
            self.here.found_by.clear();
            self.here.highlight = None;
        } else {
            self.here.waiting_for = Some(WaitingFor::Search { accept: false });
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
        self.here.waiting_for = None;
        self.here.typed = false;
        self.show_nothing();
        self.here.typed = false;
        self.replace_query("");
    }

    /// Asks the index when the search is new. Returns the words that it asks for.
    pub fn refresh_matches(&mut self) -> String {
        let query = self.here.query.trim().to_lowercase();
        if let (Some(index), Search::Idle) = (&self.index, &self.here.search) {
            let source = Snapshot {
                index: index.clone(),
                written: self.here.written.clone(),
            };
            let words = query.clone();
            let inline = query.is_empty() || source.len() <= crate::body_search::INLINE_LIMIT;
            match self.load.background.as_ref().filter(|_| !inline) {
                Some(ctx) => {
                    let answer = ctx.background(move || source.find(words));
                    self.here.search = Search::Pending(answer);
                }
                None => self.keep_matches(source.find(words)),
            }
        }
        query
    }

    fn restart_search(&mut self) {
        let pending = self.search_pending();
        self.here.search = Search::Idle;
        if pending {
            self.refresh_matches();
        }
    }

    fn matches(&self) -> Option<&Matches> {
        match &self.here.search {
            Search::Ready(found) => Some(found),
            _ => None,
        }
    }

    fn hit(&self, row: usize) -> Option<(&Matches, Hit)> {
        let found = self.matches()?;
        Some((found, *found.hits.get(row)?))
    }

    fn keep_matches(&mut self, found: Matches) {
        let row = |hit: Hit| found.hits.iter().position(|other| *other == hit);
        let highlight = match self.here.open {
            _ if self.here.found_by != self.here.query => None,
            Showing::Written(at) => row(Hit::Written(at)),
            Showing::Entry(at) => {
                let headings = found.source.index.items[at].headings();
                let heading = match &self.here.target {
                    Some(Passage::Section { index, .. }) => Some(*index),
                    Some(Passage::Heading(words)) => {
                        headings.iter().position(|(other, _)| other == words)
                    }
                    _ => None,
                };
                let heading = heading.and_then(|n| row(Hit::Heading(at, n)));
                heading.or_else(|| row(Hit::Entry(at)))
            }
            _ => None,
        };
        self.here.show_all |= highlight >= Some(rows_shown(found.hits.len(), false));
        self.here.highlight = highlight;
        self.here.search = Search::Ready(found);
        self.open_requested_match();
    }

    fn open_requested_match(&mut self) {
        let Some(WaitingFor::Search { accept }) = self.here.waiting_for else {
            return;
        };
        self.here.waiting_for = None;
        if self.showing() == Showing::Choice {
            return;
        }
        let ambiguous = self.matches().is_some_and(|found| found.ambiguous);
        let opened = !ambiguous && self.preview_row(0);
        if !opened {
            self.show_nothing();
        }
        self.here.results_open = self.match_count() != 1;
        if opened && accept {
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
            Hit::Written(at) => (at, None),
            Hit::Entry(at) => {
                let excerpt = index.items[at].in_world().then(|| found.excerpt(row));
                (at, excerpt.flatten().and_then(|(_, passage)| passage))
            }
            Hit::Heading(at, n) => {
                let (words, unique) = index.items[at].headings()[n].clone();
                (
                    at,
                    Some(if unique {
                        Passage::Heading(words)
                    } else {
                        Passage::Section { index: n, words }
                    }),
                )
            }
        };
        if let Hit::Written(_) = hit {
            self.show_typed(Showing::Written(at), true);
            self.here.passage = next_made();
            self.here.jump_written = true;
        } else {
            self.show_typed(Showing::Entry(at), target.is_some());
            let id = index.items[at].entry.id;
            self.reader.show_passage(Some(id), target.clone());
            self.jump_to(target);
        }
        self.here.highlight = Some(row);
        self.here.found_by = self.here.query.clone();
        true
    }

    /// `false` when the list is not the one that `drawn` names.
    pub fn preview_result(&mut self, drawn: Results, row: usize) -> bool {
        if drawn != self.results() || !self.preview_row(row) {
            return false;
        }
        if row >= drawn.count {
            self.here.show_all = true;
            self.here.requested = true;
        }
        true
    }

    pub fn open_result(&mut self, drawn: Results, row: usize) -> bool {
        let opened = row < drawn.count && self.preview_result(drawn, row);
        if opened {
            self.close_results();
        }
        opened
    }

    pub fn match_count(&self) -> usize {
        self.matches().map_or(0, |found| found.hits.len())
    }

    pub fn search_pending(&self) -> bool {
        matches!(self.here.search, Search::Pending(_))
    }

    pub fn results_shown(&self) -> bool {
        self.here.results_open && !self.here.query.trim().is_empty() && !self.search_pending()
    }

    pub fn offers_results(&self) -> bool {
        self.match_count() != 0
            && !self.here.query.trim().is_empty()
            && !self.here.results_open
            && self.here.open != Showing::Nothing
    }

    pub fn open_results(&mut self) {
        self.here.results_open = true;
        self.here.requested = true;
    }

    pub fn close_results(&mut self) {
        let ambiguous = self.matches().is_some_and(|found| found.ambiguous);
        if self.match_count() != 0 && (self.here.highlight.is_some() || !ambiguous) {
            self.here.typed = false;
            self.here.results_open = false;
        }
    }

    /// Enter in the search field. `false` when the answer is not there yet.
    pub fn accept_search(&mut self) -> bool {
        if let Some(WaitingFor::Search { accept }) = &mut self.here.waiting_for {
            *accept = true;
        }
        if self.search_pending() || self.here.waiting_for.is_some() {
            return false;
        }
        self.close_results();
        !self.results_shown()
    }

    pub fn cancel_accept(&mut self) -> bool {
        match &mut self.here.waiting_for {
            Some(WaitingFor::Search { accept }) => std::mem::take(accept),
            _ => false,
        }
    }

    pub fn result_count(&self) -> usize {
        rows_shown(self.match_count(), self.here.show_all)
    }

    pub fn highlighted(&self) -> Option<usize> {
        self.here.highlight
    }

    pub fn results(&self) -> Results {
        Results {
            made: self.matches().map_or(0, |found| found.made),
            count: self.result_count(),
        }
    }

    pub fn result_row(&self, row: usize) -> Option<ResultRow> {
        let (found, hit) = self.hit(row).filter(|_| row < self.result_count())?;
        let index = &found.source.index;
        let mut shown = ResultRow {
            title: String::new(),
            detail: String::new(),
            line: found.excerpt(row).map(|(words, _)| words),
            terms: found.terms.clone(),
            selected: Some(row) == self.here.highlight,
            file: None,
            event: None,
        };
        match hit {
            Hit::Entry(at) => {
                let item = &index.items[at];
                shown.title = index.name_of(item).to_owned();
                shown.detail = index.result_detail(at);
                shown.file = index.entry_file(at);
                if let Some(folder) = index.shared_world_names.get(&at) {
                    shown.line = Some(folder.clone());
                }
                if found.ambiguous && item.in_world() && !item.duplicate_identity {
                    shown.detail = format!("{} · {}", item.entry.path, shown.detail);
                }
                let summary = item.summary();
                if shown.line.is_some()
                    && !summary.is_empty()
                    && let Some(rest) = shown.detail.strip_suffix(summary)
                {
                    shown.detail = rest.trim_end_matches(" · ").to_owned();
                }
            }
            Hit::Heading(at, n) => {
                let (heading, unique) = index.items[at].headings().get(n)?.clone();
                let path = &index.items[at].entry.path;
                shown.title = heading.clone();
                shown.detail = format!("Section {} · {path}", n + 1);
                if unique {
                    shown.detail = format!("Heading in {path}");
                    shown.file = index.entry_file(at);
                    shown.file.as_mut()?.heading = Some(heading);
                }
            }
            Hit::Written(at) => {
                let note = &found.source.written.notes[at];
                shown.title = note.title.clone();
                shown.detail = note.detail.clone();
                if let WrittenIn::Event(id) = &note.place {
                    shown.event = Some(id.clone());
                }
            }
        }
        Some(shown)
    }
}

/// New notes from the search's words, and the generated NPC.
impl Lookup {
    pub fn new_name(&self) -> Option<String> {
        self.campaign.as_ref()?;
        let found = self.matches().filter(|found| found.new_name)?;
        let query = &self.here.query;
        (found.query == query.trim().to_lowercase()).then(|| typed_name(query))
    }

    pub fn create_named(&mut self, kind: &WorldType, creations: &mut creation::Creations) {
        if let Some(name) = self.new_name() {
            let place = self.here.place.clone();
            self.create((&name, kind, ""), place.as_ref(), false, creations);
        }
    }

    pub fn save_generated(&mut self, creations: &mut creation::Creations) {
        if let Some(card) = self.generated_card().cloned() {
            let (npc, place) = (card.npc, card.place.as_deref());
            let words = (npc.name.as_str(), &WorldType::NPC, npc.details());
            self.create((words.0, words.1, &words.2), place, true, creations);
        }
    }

    fn create(
        &mut self,
        (name, kind, details): (&str, &WorldType, &str),
        place: Option<&world::SuggestedPlace>,
        npc: bool,
        creations: &mut creation::Creations,
    ) {
        let Some(campaign) = &self.campaign else {
            return;
        };
        let index = self.index.as_deref();
        match world::create_placed(campaign, index, place, name, kind, details) {
            Ok(made) => {
                let change = Changed::note(campaign.id, &made.relative);
                let card = self.npc.take_if(|_| npc).map(OpenCard::into_current);
                let card = card.map(creation::SavedCard::Lookup);
                let id = creations.record(campaign, made, card);
                self.replace_query("");
                self.here.results_open = false;
                self.files_written(change);
                self.here.waiting_for = Some(WaitingFor::Id(id));
                self.reader.focus_new_text(id);
            }
            Err(error) => self.here.create_error = Some(error),
        }
    }

    pub fn offers_generate(&self) -> bool {
        self.campaign.is_some()
            && self.index.is_some()
            && self.here.query.trim().is_empty()
            && self.showing() != Showing::Choice
            && self.npc.is_none()
    }

    pub fn generate(&mut self) {
        if let (Some(index), Some(campaign)) = (&self.index, &self.campaign) {
            let tables = index.npc_tables();
            let campaign = campaign.id;
            match crate::npc_generator::roll(&tables) {
                Ok(npc) => self.keep_generated(GeneratedCard {
                    campaign,
                    place: None,
                    npc,
                    sources: tables.sources,
                    problems: tables.problems,
                }),
                Err(error) => self.here.create_error = Some(error),
            }
        }
    }

    pub fn generated(&self) -> Option<&Generated> {
        self.generated_card().map(|card| &card.npc)
    }

    pub fn generated_card(&self) -> Option<&GeneratedCard> {
        self.npc.as_ref().map(OpenCard::current)
    }

    pub fn generated_name(&self) -> Option<&str> {
        self.generated().map(|npc| npc.name.as_str())
    }

    pub fn generated_place(&self) -> Option<&world::SuggestedPlace> {
        self.generated_card()?.place.as_deref()
    }

    pub fn generated_on_screen(&self) -> bool {
        self.showing() == Showing::Generated
    }

    pub fn show_generated(&mut self) {
        if self.npc.is_some() {
            self.show();
            self.show_card();
        }
    }

    pub fn show_card(&mut self) {
        self.show_now(Showing::Generated, false);
    }

    pub fn take_generated(&mut self) -> Option<OpenCard<GeneratedCard>> {
        self.npc.take()
    }

    fn hold(&mut self, card: GeneratedCard) {
        self.npc = Some(OpenCard::new(card));
        self.discarded = None;
        self.here.create_error = None;
    }

    pub fn keep_generated(&mut self, card: GeneratedCard) {
        self.hold(card);
        self.show_card();
    }

    pub fn edit_generated(&mut self, edit: impl FnOnce(&mut GeneratedCard)) {
        self.here.create_error = None;
        if let Some(card) = &mut self.npc {
            edit(card.edit());
        }
    }

    pub fn reroll_generated(&mut self, action: Reroll) {
        if let (Some(card), Some(index)) = (&mut self.npc, &self.index) {
            self.here.create_error = card.reroll(action, index.npc_tables()).err();
        }
    }

    pub fn undo_reroll_generated(&mut self) {
        self.here.create_error = None;
        self.npc.as_mut().map(OpenCard::undo);
    }

    pub fn creation_undone(&mut self, id: Uuid, card: Option<GeneratedCard>) {
        let open = self.current_id() == Some(id);
        if open {
            self.here.open = Showing::Nothing;
        }
        if let Some(card) = card {
            self.hold(card);
            self.here.npc_shown = open;
        }
        self.refresh();
    }

    pub fn discard_generated(&mut self) {
        self.here.create_error = None;
        self.discarded = self.npc.take().map(OpenCard::into_current);
    }

    pub fn discarded_name(&self) -> Option<&str> {
        self.discarded.as_ref().map(|card| card.npc.name.as_str())
    }

    pub fn undo_discard_generated(&mut self) {
        if let Some(card) = self.discarded.take() {
            self.keep_generated(card);
        }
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
