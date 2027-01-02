//! The Lookup panel: its search and results, what it shows, its history and the NPC it made.
use super::search::{Hit, Matches, RepeatedTitles, Snapshot, WrittenNotes};
use super::*;
use crate::history::{Step, Trail};
use crate::npc_generator::{Card, Generated, OpenCard, Reroll, TableProblem, Tables};
use crate::requests::Ask;
use crate::world::{
    Nav, Passage, Reader, WorldType,
    files::{NewForm, SavedCard},
};
use splat_content::recovery::Kind;
use std::sync::mpsc::{self, TryRecvError};

const RESULTS_SHOWN: usize = 5;
const RECENT_SHOWN: usize = 5;
const RECENT_LOOKS: usize = 50;
/// More than the list shows, because a note can go away.
const RECENT_KEPT: usize = 10;
pub const RESULTS_LISTED: usize = 8;
pub const SEARCH_HELP: &str = "Rules, spells, creatures, items and your notes.";
pub const SEARCH_HELP_ALONE: &str = "Rules, spells, creatures and items.";
pub const SEARCH_HINT: &str = "Search…";
pub const PANEL_CLOSES: &str = "Press Escape to close.";
pub const OWN_NAMES_HELP: &str = "To use your own, add a table of names to a note. Paste the marker on the line above the table. Change 1d6 to the number of names.";
pub const NAMES_MARKER: &str = "<!-- splat:rolls key=npc-name dice=1d6 -->";
pub const COPY_MARKER: &str = "Copy the marker";
pub const BUILT_IN_NAMES: &str = "Names from Splat’s lists.";
pub const USE_OWN_NAMES: &str = "Use your own names";

/// A place that Back can return to, found again after a reload.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Tracker(Uuid, String),
    Entry(EntryFile),
    Written(WrittenIn),
    Card,
}

/// A place of `Recent` in the saved UI state.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    /// The path says which file it was when two have one id.
    Entry(Uuid, String),
    Session(Uuid),
    Event(String),
}

impl Kept {
    fn of(place: &Shown) -> Option<Self> {
        Some(match place {
            Shown::Entry(file) => Self::Entry(file.id, file.path.clone()),
            Shown::Written(WrittenIn::Session(id)) => Self::Session(*id),
            Shown::Written(WrittenIn::Event(id)) => Self::Event(id.clone()),
            Shown::Tracker(..) | Shown::Card => return None,
        })
    }
}

/// What `Recent` had in each campaign.
pub type KeptRecent = std::collections::BTreeMap<Uuid, Vec<Kept>>;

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

/// A link can point into the results without choosing a search match.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum RowSource {
    #[default]
    None,
    Link,
    Search,
}

/// What the panel shows beside its search. Back returns all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The words in the search beside the entry.
    words: String,
    row: RowSource,
    results_open: bool,
    /// The DM chose the entry, which closed the list. The entry comes back without the list.
    chosen: bool,
    pub show_all: bool,
    pub passage: u64,
    target: Option<Passage>,
}

impl Seen {
    fn forget_words(&mut self) {
        self.words.clear();
        self.row = RowSource::None;
    }
}

/// The reader's place stays the same while Trackers or a link choice covers it.
/// A tracker history can share a passage with an ordinary visit to its note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryVisit {
    note: Uuid,
    passage: u64,
    from_tracker: bool,
}

/// What the reader showed, with the search beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    shown: Shown,
    seen: Seen,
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
    /// The search, with its words selected.
    Selected,
    /// What Lookup shows: the results, the reader or the name of the new NPC.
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
    New(world::TextFocus),
    Search { accept: bool },
    Link(card::PendingLink),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Lookup,
    Interrupted,
    TrackersOverLookup,
    TrackersFromClosed,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GeneratedCard {
    pub campaign: Uuid,
    pub place: Option<Arc<world::SuggestedPlace>>,
    pub npc: Generated,
    pub problems: Vec<TableProblem>,
    pub sources: Vec<String>,
}

impl Card for GeneratedCard {
    fn npc_mut(&mut self) -> &mut Generated {
        &mut self.npc
    }

    fn set_tables(&mut self, tables: Tables, action: Reroll) {
        tables.update_sources(action, &mut self.sources, &mut self.problems);
    }
}

/// `file` is what the row's acts use. A heading that two sections share has none.
pub struct ResultRow {
    pub title: String,
    pub detail: String,
    pub line: Option<String>,
    /// The line is a folder, and its end tells two notes apart.
    pub folder: bool,
    pub terms: Vec<String>,
    pub selected: bool,
    pub file: Option<EntryFile>,
    /// The containing note, only for a heading that two sections share. It is not a link.
    pub note: Option<EntryFile>,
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
    Ready(Box<Matches>),
}

/// How the index follows the files.
#[derive(Default)]
struct Load {
    disk: Disk,
    next: Changed,
    modules: Option<Vec<Module>>,
    checked: bool,
    background: Option<StateContext>,
}

/// Only one check consumes watch events. It returns paths, so a save can
/// update the index before the check lands without losing an outside edit.
enum Disk {
    Ready(watch::Watches),
    Checking {
        answer: mpsc::Receiver<(watch::Watches, Changed, Option<load::WatchedNote>)>,
        following: Option<mpsc::Receiver<Result<ContentIndex, String>>>,
    },
    Loading {
        answer: mpsc::Receiver<Result<(watch::Watches, ContentIndex), String>>,
        /// Defer the catalogue decision only until this particular read lands.
        single: Option<Single>,
    },
}

/// Work left for readers of the other catalogues after a file check.
pub enum ReaderCheck {
    None,
    Catalogue(CatalogueChange),
    Drafts,
    Added(Entry),
    Updated(WorldEdit),
}

/// A change whose effect on other readers depends on the note we read back.
enum Single {
    Watched(load::WatchedNote),
    Created { path: String, source: u64 },
}

impl Single {
    fn accepted(&self, before: &ContentIndex, next: &ContentIndex) -> Option<ReaderCheck> {
        match self {
            Self::Watched(note) => note.accepted(before, next),
            Self::Created { path, source } => {
                // Only the first index that added this unique plain file can vouch for it.
                let at = next.added_since(before.generation())?;
                let item = next.items.get(at)?;
                (item.entry.path == *path && item.source_text() == Some(*source))
                    .then(|| ReaderCheck::Added(item.entry.clone()))
            }
        }
    }
}

impl Disk {
    fn follow(
        ctx: &StateContext,
        watches: watch::Watches,
        index: Arc<ContentIndex>,
        files: BTreeSet<crate::library::FileId>,
        single: Option<Single>,
    ) -> Self {
        Self::Loading {
            single,
            answer: ctx
                .background(move || index.follow_files(&files).map(|index| (watches, index))),
        }
    }
}

impl Default for Disk {
    fn default() -> Self {
        Self::Ready(watch::Watches::default())
    }
}

fn read_result<T>(answer: &mpsc::Receiver<Result<T, String>>) -> Option<Result<T, String>> {
    match answer.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err("Reading stopped.".into())),
    }
}

/// The search and what is open. Another campaign starts it again.
#[derive(Default)]
pub struct Here {
    query: String,
    search: Search,
    pub place: Option<world::SuggestedPlace>,
    pub create_error: Option<world::CreateError>,
    /// An act of the DM changed the results, so the list shows the open row.
    pub requested: bool,
    pub seen: Seen,
    pub highlight: Option<usize>,
    written: Arc<design::memo::Revised<WrittenNotes>>,
    repeated: RepeatedTitles,
    open: Showing,
    /// The open entry after a rename that gave it a new id, until the index has it.
    moved: Option<EntryFile>,
    npc_shown: bool,
    /// The reader goes to the first match in the written note.
    pub jump_written: bool,
    trail: Trail<Visit>,
    /// Entries actually read in this campaign, including ones no longer on either trail.
    recent: Vec<Shown>,
    /// The search opened this, so its next answer takes the same step in the history.
    typed: bool,
    waiting_for: Option<WaitingFor>,
    tracker_focus: Option<(Uuid, String)>,
}

#[derive(Clone, Copy)]
pub enum IndexRead<'a> {
    Reading,
    Failed(&'a str),
    Current,
}

#[derive(Default)]
pub struct Lookup {
    draft_editor: splat_content::recovery::Editor,
    pub open: bool,
    pub host: Host,
    view: View,
    pub focus_search: SearchFocus,
    pub reader: Reader,
    npc: Option<OpenCard<GeneratedCard>>,
    pub acts: design::Acts<Lookup>,
    index: Option<Arc<ContentIndex>>,
    pub error: Option<String>,
    campaign: Option<Campaign>,
    load: Load,
    pub here: Here,
    visits: world::passage::Visits,
    /// `Recent` of the last time, and of the other campaigns.
    kept: KeptRecent,
    // What the app does next.
    /// An independent request to check every reader, even if a catalogue also arrived.
    pub files_changed: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub hold_reads: bool,
    pub library_waits: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl Lookup {
    pub fn busy(&self) -> bool {
        !self.hold_reads && matches!(self.index_read(), IndexRead::Reading) || self.search_pending()
    }

    fn read_in_flight(&self) -> bool {
        !matches!(self.load.disk, Disk::Ready(_)) || self.search_pending()
    }

    pub fn wait_for_load(&mut self) -> bool {
        if let Search::Pending(answer) = &mut self.here.search {
            crate::state_context::wait_for_answer(answer);
        }
        match &mut self.load.disk {
            Disk::Ready(_) => {}
            Disk::Checking {
                following: Some(answer),
                ..
            } if self.load.next != Changed::Everything => {
                crate::state_context::wait_for_answer(answer)
            }
            Disk::Checking { answer, .. } => crate::state_context::wait_for_answer(answer),
            Disk::Loading { answer, .. } => crate::state_context::wait_for_answer(answer),
        }
        self.read_in_flight()
    }

    pub fn stop_reading(&mut self) {
        self.load.disk = Disk::Loading {
            answer: mpsc::channel().1,
            single: None,
        };
        self.index = None;
    }
}

/// The index: read in the background, and again when a file changed.
impl Lookup {
    pub fn with_world_notes(notes: &world::texts::Texts) -> Self {
        Self {
            reader: notes.reader(),
            ..Self::default()
        }
    }

    pub fn updating_index(&self) -> bool {
        self.load.next != Changed::Nothing
            || match &self.load.disk {
                Disk::Ready(_) => false,
                Disk::Checking { following, .. } => following.is_some(),
                Disk::Loading { .. } => true,
            }
    }

    fn scan_pending(&self) -> bool {
        !self.load.checked || matches!(self.load.disk, Disk::Checking { .. })
    }

    /// Even before the scan finds a changed file, a search result can be out of date.
    pub fn index_read(&self) -> IndexRead<'_> {
        if self.scan_pending() || self.updating_index() {
            IndexRead::Reading
        } else if let Some(why) = &self.error {
            IndexRead::Failed(why)
        } else {
            IndexRead::Current
        }
    }

    pub fn index(&self) -> Option<Arc<ContentIndex>> {
        self.index.clone()
    }

    pub fn campaign(&self) -> Option<&Campaign> {
        self.campaign.as_ref()
    }

    pub fn custom_types(&self) -> Option<(u64, &ChoiceList<WorldType>)> {
        let index = self.index.as_ref()?;
        Some((index.generation(), index.world_lists.custom_types()))
    }

    pub fn roll_table_choices(&self) -> Option<(u64, &ChoiceList<String>)> {
        let index = self.index.as_ref()?;
        Some((
            index.generation(),
            index.loot_sources_ref().tables.choices(),
        ))
    }

    pub fn poll(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> ReaderCheck {
        self.load.background = Some(ctx.clone());
        let active = campaigns.active_campaign();
        let id = active.as_ref().map(|campaign| campaign.id);
        let moved =
            self.campaign.as_ref().map(Campaign::place) != active.as_ref().map(Campaign::place);
        if self.campaign.as_ref().map(|campaign| campaign.id) != id {
            self.leave_campaign(id);
        }
        self.campaign = active;
        let check = if moved || self.load.modules.as_deref() != Some(campaigns.modules()) {
            self.files_changed |= matches!(
                self.load.disk,
                Disk::Checking { .. }
                    | Disk::Loading {
                        single: Some(_),
                        ..
                    }
            );
            self.load.modules = Some(campaigns.modules().to_vec());
            self.load.checked = true;
            self.load.next = Changed::Nothing;
            self.load.disk = self.start_load(ctx, campaigns, watch::Watches::default());
            ReaderCheck::None
        } else {
            self.poll_disk(ctx, campaigns)
        };
        if let Search::Pending(answer) = &self.here.search
            && let Ok(found) = answer.try_recv()
        {
            self.keep_matches(found);
        }
        check
    }

    fn poll_disk(&mut self, ctx: &StateContext, campaigns: &Campaigns) -> ReaderCheck {
        let mut check = ReaderCheck::None;
        // Finish this save before applying any paths the check found. A later
        // save joins those paths or starts another read. A full refresh
        // supersedes this read, but still needs the check's outside changes.
        if self.load.next != Changed::Everything
            && let Disk::Checking { following, .. } = &mut self.load.disk
            && let Some(answer) = following
        {
            let Some(result) = read_result(answer) else {
                return ReaderCheck::None;
            };
            *following = None;
            match result {
                Ok(index) => check = self.take_index(index),
                Err(why) => {
                    self.error = Some(why);
                    self.load.next = Changed::Everything;
                }
            }
        }
        let current = |index: &ContentIndex, campaign: &Option<Campaign>| {
            index.modules == campaigns.modules() && index.campaign == *campaign
        };
        let mut single = None;
        let mut watches = match &mut self.load.disk {
            Disk::Ready(_) if self.load.checked && self.load.next == Changed::Nothing => {
                return ReaderCheck::None;
            }
            Disk::Ready(watches) => std::mem::take(watches),
            Disk::Checking { answer, following } => match answer.try_recv() {
                Ok((watches, changed, note)) => {
                    if matches!(check, ReaderCheck::None)
                        && self.load.checked
                        && self.load.next == Changed::Nothing
                        && self.error.is_none()
                        && let Some(note) = note
                    {
                        single = Some(Single::Watched(note));
                        check = ReaderCheck::Drafts;
                    }
                    self.files_changed |= single.is_none() && changed.affects_other_readers();
                    self.load.next.add(changed);
                    if self.load.checked && self.load.next == Changed::Nothing {
                        // No further index is coming. A later save cannot answer this request.
                        self.here
                            .waiting_for
                            .take_if(|w| matches!(w, WaitingFor::Id(_)));
                    }
                    watches
                }
                Err(TryRecvError::Empty) => {
                    if let Changed::Notes(files) = &mut self.load.next
                        && let Some(index) = self.index.as_ref()
                        && current(index, &self.campaign)
                    {
                        let index = index.clone();
                        let files = std::mem::take(files);
                        self.load.next = Changed::Nothing;
                        *following = Some(ctx.background(move || index.follow_files(&files)));
                    }
                    return check;
                }
                Err(TryRecvError::Disconnected) => {
                    self.files_changed = true;
                    self.load.next = Changed::Everything;
                    watch::Watches::default()
                }
            },
            Disk::Loading { single, .. } if self.load.next == Changed::Everything => {
                self.files_changed |= single.is_some();
                watch::Watches::default()
            }
            #[cfg(any(test, feature = "test-support"))]
            Disk::Loading { .. } if self.hold_reads => return ReaderCheck::None,
            Disk::Loading { answer, single } => {
                let Some(result) = read_result(answer) else {
                    return ReaderCheck::None;
                };
                if let Some(note) = single {
                    if self.load.checked
                        && self.load.next == Changed::Nothing
                        && let Ok((_, index)) = &result
                        && current(index, &self.campaign)
                        && let Some(before) = &self.index
                        && let Some(accepted) = note.accepted(before, index)
                    {
                        check = accepted;
                    } else {
                        self.files_changed = true;
                    }
                }
                match result {
                    Ok((watches, index)) => {
                        if let notice @ ReaderCheck::Catalogue(_) = self.take_index(index) {
                            check = notice;
                        }
                        watches
                    }
                    Err(why) => {
                        self.error = Some(why);
                        watch::Watches::default()
                    }
                }
            }
        };
        let next = std::mem::take(&mut self.load.next);
        self.load.disk = match (next, self.index.clone()) {
            (Changed::Nothing, Some(index)) if !self.load.checked => {
                self.load.checked = true;
                Disk::Checking {
                    answer: ctx.background(move || {
                        let (changed, note) = index.changed_on_disk(Some(&mut watches));
                        (watches, changed, note)
                    }),
                    following: None,
                }
            }
            (Changed::Nothing, _) => {
                self.load.checked = true;
                Disk::Ready(watches)
            }
            (Changed::Notes(files), Some(index)) if current(&index, &self.campaign) => {
                Disk::follow(ctx, watches, index, files, single)
            }
            _ => {
                self.files_changed |= single.is_some();
                self.start_load(ctx, campaigns, watches)
            }
        };
        check
    }

    /// Only an idle reader can vouch for one new plain note. An earlier request
    /// or a check already in progress keeps the ordinary refresh.
    pub fn follow_created(&mut self, campaign: Uuid, note: &world::MadeNote) -> bool {
        if matches!(self.index_read(), IndexRead::Current)
            && let Some(index) = &self.index
            && index
                .campaign
                .as_ref()
                .is_some_and(|active| active.id == campaign)
            && note.id == world::note_id(&note.relative)
            && let Some(ctx) = &self.load.background
            && let Disk::Ready(watches) = &mut self.load.disk
            && let Changed::Notes(files) = Changed::note(campaign, &note.relative)
        {
            let single = Single::Created {
                path: note.relative.clone(),
                source: text_hash(note.text()),
            };
            let watches = std::mem::take(watches);
            self.load.disk = Disk::follow(ctx, watches, index.clone(), files, Some(single));
            return true;
        }
        false
    }

    fn start_load(
        &mut self,
        ctx: &StateContext,
        campaigns: &Campaigns,
        retired: watch::Watches,
    ) -> Disk {
        let previous = std::mem::take(&mut self.load.disk);
        let (modules, campaign) = (campaigns.modules().to_vec(), self.campaign.clone());
        let id = |campaign: &Option<Campaign>| campaign.as_ref().map(|c| c.id);
        let before = self.index.clone();
        let before = before.filter(|index| id(&index.campaign) == id(&campaign));
        Disk::Loading {
            single: None,
            answer: ctx.background(move || {
                // A queued reply can own watches too. Close them off the window thread.
                drop((previous, retired));
                let watches = watch::Watches::start(&modules, campaign.as_ref());
                let index =
                    ContentIndex::load_after(&modules, campaign.as_ref(), before.as_deref())?;
                Ok((watches, index))
            }),
        }
    }

    fn take_index(&mut self, index: ContentIndex) -> ReaderCheck {
        if let Showing::Entry(at) = self.here.open {
            let file = self.index.as_ref().and_then(|index| index.entry_file(at));
            let files = [&file, &self.here.moved].into_iter().flatten();
            let at = files.filter_map(|file| file.position_in(&index)).next();
            self.here.open = at.map_or(Showing::Nothing, Showing::Entry);
        }
        if self.load.next == Changed::Nothing {
            self.here.moved = None;
            // An earlier read cannot clear the refusal while its check is queued.
            world::CreateError::follow(&mut self.here.create_error, &index);
            // Save can find a file before the index does. The new preview
            // now owns the name check, even if the card is put away.
            if let Some(error) = &self.here.create_error
                && let Some(path) = world::occupied_entry(error.message())
                && let Some(npc) = self.generated()
                && path == world::new_entry_path(self.index.as_deref(), &npc.name, &WorldType::NPC)
            {
                self.here.create_error = None;
            }
        }
        self.reader.many = None;
        let mut check = ReaderCheck::None;
        // A Session scan can find an outside edit. World can add or rename
        // an entry without reading the whole catalogue.
        if let Some(old) = &self.index
            && old.campaign.as_ref().map(Campaign::place)
                == index.campaign.as_ref().map(Campaign::place)
        {
            if let Some(WorldChange::Catalogue(change)) = index.change_since(old.generation) {
                match change {
                    Some(change) => check = ReaderCheck::Catalogue(change.clone()),
                    None => self.files_changed = true,
                }
            } else if old.catalogue != index.catalogue
                && let Some(key) = &index.catalogue
            {
                check = ReaderCheck::Catalogue(CatalogueChange::All(Arc::clone(key)));
            }
        }
        if index.last_full_read == index.generation {
            self.error = None;
        }
        // A save can open its own note now. Only the scan can supply a missing link target.
        let wait = self.scan_pending()
            && matches!(self.here.waiting_for, Some(WaitingFor::Id(id)) if index.position(id).is_none());
        self.index = Some(Arc::new(index));
        self.check_target();
        self.restart_search();
        if self.load.next == Changed::Nothing && !wait {
            self.finish_waiting();
        }
        check
    }

    pub fn files_written(&mut self, changed: Changed) {
        self.load.next.add(changed);
    }

    pub fn check_files(&mut self) {
        self.load.checked = false;
    }

    /// The DM asks for it after a failed read.
    pub fn read_again(&mut self) {
        self.error = None;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        self.files_written(Changed::Everything);
    }

    fn leave_campaign(&mut self, next: Option<Uuid>) {
        self.kept = self.recent_to_keep();
        self.acts.campaign(next);
        if self.load.modules.is_some() {
            self.index = None;
            self.error = None;
            self.here = Here::default();
        }
        self.reader.clear();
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
        self.reader
            .recover(drafts, Kind::LOOKUP_READER, campaign.id);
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

    pub fn show(&mut self) {
        self.open |= self.host == Host::Free;
        self.view = View::Lookup;
    }

    /// Shows Lookup, with the keyboard in the search and its words selected.
    pub fn take_keyboard(&mut self) {
        let resume = self.view == View::Interrupted;
        let closed = self.place() == Place::Closed;
        self.show();
        self.back_from_trackers();
        let chosen = self.here.seen.chosen;
        if resume || closed && chosen {
            return;
        }
        if self.here.open == Showing::Nothing || !self.here.query.is_empty() {
            self.open_results();
            self.here.seen.chosen = chosen;
        } else {
            self.close_results();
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
        self.reader.focus_text = None;
        self.finish_search();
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
        self.finish_search();
    }

    pub fn open_tracker_history(&mut self, note: Uuid, key: String) {
        let Some(at) = self.index.as_ref().and_then(|index| index.position(note)) else {
            return;
        };
        self.open_position(at);
        self.here.trail.leave(Some(Visit {
            shown: Shown::Tracker(note, key.clone()),
            seen: Seen::default(),
        }));
        self.here.tracker_focus = Some((note, key));
    }

    pub fn take_tracker_focus(&mut self) -> Option<(Uuid, String)> {
        self.here.tracker_focus.take()
    }

    pub fn reading_tracker_history(&self) -> bool {
        !self.on_trackers()
            && !self.results_shown()
            && matches!(self.showing(), Showing::Entry(_))
            && self.entry_visit().is_some_and(|visit| visit.from_tracker)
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

    pub fn visit(&self) -> Option<Visit> {
        let mut seen = self.here.seen.clone();
        seen.results_open &= !seen.chosen;
        Some(Visit {
            shown: self.place_of(self.showing())?,
            seen,
        })
    }

    fn land(&mut self, to: Showing) {
        self.reader.focus_text = None;
        let here = &mut self.here;
        here.seen = Seen {
            results_open: here.seen.results_open,
            show_all: here.seen.show_all,
            words: here.query.clone(),
            ..Seen::default()
        };
        here.highlight = None;
        here.jump_written = false;
        here.waiting_for = None;
        here.npc_shown = to == Showing::Generated;
        self.reader.many = None;
        if !here.npc_shown {
            here.tracker_focus = None;
            here.open = to;
            here.moved = None;
        }
        if let Some(id) = self.current_id() {
            self.here.seen.passage = self.visits.resume(self.index_campaign(), id);
        }
    }

    fn show_now(&mut self, to: Showing, again: bool) {
        // A link counts both the result the DM followed it from and its destination.
        self.finish_search();
        self.show_typed(to, again);
        self.finish_search();
    }

    /// A search can show many previews. Only its final choice belongs in Recent.
    pub fn finish_search(&mut self) {
        if std::mem::take(&mut self.here.typed) {
            self.remember();
        }
    }

    fn remember(&mut self) {
        let Some(place @ (Shown::Entry(_) | Shown::Written(_))) = self.place_of(self.showing())
        else {
            return;
        };
        let recent = &mut self.here.recent;
        recent.retain(|other| *other != place);
        recent.insert(0, place);
        recent.truncate(RECENT_LOOKS);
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
            self.reader.many = None;
            return;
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
        if let Some((visit, to)) = landed {
            self.come_back(visit, to);
        }
    }

    /// Lookup opens on the entry of an earlier visit. It stays closed when that entry is gone.
    pub fn return_to(&mut self, visit: Visit) {
        let Some(to) = self.find(&visit.shown) else {
            return;
        };
        self.show();
        let from = self.visit();
        // Two visits to one file can have different searches and scroll positions.
        if from.as_ref() == Some(&visit) {
            return;
        }
        self.here.trail.leave(from);
        self.come_back(visit, to);
    }

    fn come_back(&mut self, visit: Visit, to: Showing) {
        self.finish_search();
        self.land(to);
        self.remember();
        if let Some(id) = self.current_id() {
            let campaign = self.index_campaign();
            self.visits.restore(campaign, id, visit.seen.passage);
        }
        self.replace_query(&visit.seen.words);
        self.here.seen = visit.seen;
        self.check_target();
    }

    /// The last visits, with a clue when another file could have the same title.
    pub fn recent(&self) -> Vec<(Shown, String, Option<String>)> {
        let here = self.showing();
        let mut found: Vec<(Shown, String, Showing)> = Vec::new();
        let kept = self.kept_here().iter().filter_map(|kept| self.shown(kept));
        for place in self.here.recent.iter().cloned().chain(kept) {
            let Some(to) = self.find(&place).filter(|&to| to != here) else {
                continue;
            };
            if found.iter().any(|(_, _, other)| *other == to) {
                continue;
            }
            let Some(place) = self.place_of(to) else {
                continue;
            };
            let title = match (to, &self.index) {
                (Showing::Entry(at), Some(index)) => index.name_of(&index.items[at]),
                (Showing::Written(at), _) => &self.here.written.notes[at].title,
                _ => continue,
            };
            found.push((place, title.to_owned(), to));
            if found.len() == RECENT_SHOWN {
                break;
            }
        }
        let titles: Vec<_> = found.iter().map(|(_, title, _)| title.clone()).collect();
        found
            .into_iter()
            .map(|(place, title, to)| {
                let shared = titles.iter().filter(|other| **other == title).count() > 1;
                let detail = match (to, &self.index) {
                    (Showing::Entry(at), Some(index)) => {
                        let item = &index.items[at];
                        if item.duplicate_identity.is_some() || item.file_clue.is_some() {
                            Some(index.result_detail(at))
                        } else if let Some(folder) = index.shared_folder(at) {
                            Some(format!("{folder} · {}", index.result_detail(at)))
                        } else {
                            shared.then(|| index.result_detail(at))
                        }
                    }
                    (Showing::Written(at), _) if shared => {
                        Some(self.here.written.notes[at].detail.clone())
                    }
                    _ => None,
                };
                (place, title, detail)
            })
            .collect()
    }

    fn kept_here(&self) -> &[Kept] {
        let campaign = self.campaign.as_ref();
        let kept = campaign.and_then(|campaign| self.kept.get(&campaign.id));
        kept.map_or(&[], Vec::as_slice)
    }

    fn shown(&self, kept: &Kept) -> Option<Shown> {
        Some(match kept {
            Kept::Entry(id, path) => {
                let index = self.index.as_ref()?;
                let renamed = || index.one_file(*id).ok();
                let at = index.at_file(*id, path).or_else(renamed)?;
                Shown::Entry(index.entry_file(at)?)
            }
            Kept::Session(id) => Shown::Written(WrittenIn::Session(*id)),
            Kept::Event(id) => Shown::Written(WrittenIn::Event(id.clone())),
        })
    }

    pub fn restore_recent(&mut self, kept: &KeptRecent) {
        self.kept.clone_from(kept);
    }

    /// `Recent` of each campaign for the saved UI state, most recent first.
    pub fn recent_to_keep(&self) -> KeptRecent {
        let mut all = self.kept.clone();
        let Some(campaign) = &self.campaign else {
            return all;
        };
        // Keep a missing visit in case its file comes back. For a moved file,
        // compare and save the same current path that Recent opens.
        let places = self.here.recent.iter().filter_map(|place| {
            let current = self.find(place).and_then(|to| self.place_of(to));
            Kept::of(current.as_ref().unwrap_or(place))
        });
        let kept = self.kept_here().iter().map(|old| {
            self.shown(old)
                .as_ref()
                .and_then(Kept::of)
                .unwrap_or_else(|| old.clone())
        });
        let mut recent: Vec<Kept> = Vec::new();
        for place in places.chain(kept) {
            if recent.len() == RECENT_KEPT {
                break;
            }
            if !recent.contains(&place) {
                recent.push(place);
            }
        }
        if !recent.is_empty() {
            all.insert(campaign.id, recent);
        }
        all
    }

    pub fn open_recent(&mut self, recent: &Shown) {
        let Some(to) = self.find(recent) else {
            return;
        };
        let last = self.here.trail.peek(Step::Back);
        if self.showing() == Showing::Nothing
            && last.and_then(|visit| self.find(&visit.shown)) == Some(to)
        {
            self.go(Step::Back);
            self.replace_query("");
            self.here.seen.forget_words();
        } else {
            self.show_now(to, false);
        }
        self.here.seen.results_open = false;
    }

    fn item_of(&self, showing: Showing) -> Option<&Arc<Item>> {
        match showing {
            Showing::Entry(at) => self.index.as_ref()?.items.get(at),
            _ => None,
        }
    }

    /// The reader’s `Add to fight` for the open entry, before the reader draws it.
    pub fn press_fight(&mut self) {
        if let Some(item) = self.open_item().cloned() {
            self.reader.open_item(&item);
            self.reader.press_fight();
        }
    }

    fn open_item(&self) -> Option<&Arc<Item>> {
        self.item_of(self.here.open)
    }

    pub fn current_id(&self) -> Option<Uuid> {
        Some(self.open_item()?.entry.id)
    }

    fn index_campaign(&self) -> Option<Uuid> {
        Some(self.index.as_ref()?.campaign.as_ref()?.id)
    }

    fn jump_to(&mut self, target: Option<Passage>) {
        self.here.seen.target = target;
        if self.here.seen.target.is_some()
            && let Some(id) = self.current_id()
        {
            let campaign = self.index_campaign();
            self.here.seen.passage = self.visits.jump(campaign, id, std::convert::identity);
            self.check_target();
        }
    }

    /// A link's words become the one heading that they name. When the heading is gone, so is
    /// the result that opened it.
    fn check_target(&mut self) {
        let item = self.open_item();
        // Library entries resolve links against the headings drawn by the reader.
        if item.is_some_and(|item| !item.has_outline()) {
            return;
        }
        let found = match &self.here.seen.target {
            Some(Passage::Heading(words)) if !words.starts_with('^') => item
                .and_then(|item| item.heading_named(words))
                .map(|words| Passage::Heading(words.to_owned())),
            Some(Passage::Section { .. }) if self.target_heading().is_none() => None,
            _ => return,
        };
        if found.is_none() {
            self.here.seen.row = RowSource::None;
        }
        self.here.seen.target = found;
    }

    /// The heading that the open entry was opened at, as its place in the note.
    fn target_heading(&self) -> Option<usize> {
        let headings = self.open_item()?.headings();
        match self.here.seen.target.as_ref()? {
            Passage::Heading(words) => headings.iter().position(|(other, _)| other == words),
            Passage::Section { index, words } => {
                let found = headings.get(*index).filter(|(other, _)| other == words);
                found.map(|_| *index)
            }
            _ => None,
        }
    }

    /// The open entry, with the one heading that it was opened at.
    fn reading_file(&self) -> Option<EntryFile> {
        let Showing::Entry(at) = self.showing() else {
            return None;
        };
        let index = self.index.as_ref()?;
        let heading = self.target_heading();
        let heading = heading.map(|n| &index.items[at].headings()[n]);
        Some(EntryFile {
            heading: heading
                .filter(|(_, once)| *once)
                .map(|(words, _)| words.clone()),
            ..index.entry_file(at)?
        })
    }

    pub fn reading_section(&self) -> Option<EntryFile> {
        self.reading_file().filter(|file| file.heading.is_some())
    }

    pub fn entry_visit(&self) -> Option<EntryVisit> {
        let note = self.current_id()?;
        let back = self.here.trail.peek(Step::Back).map(|visit| &visit.shown);
        Some(EntryVisit {
            note,
            passage: self.here.seen.passage,
            from_tracker: matches!(back, Some(Shown::Tracker(id, _)) if *id == note),
        })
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
            card::Destination::Pending(link) => self.follow_pending(link),
            card::Destination::Object { id, path, heading } => {
                let index = self.index.as_ref();
                let Some(at) = index.and_then(|index| index.at_file(*id, path)) else {
                    return false;
                };
                let target = heading.clone().map(Passage::Heading);
                self.reader.show_passage(None, target);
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
                    .choose_link(&index, files, words, heading.clone());
            }
            card::Destination::Timeline(id) => self.reader.asks.push(Ask::Event(id.clone())),
            card::Destination::Canvas(_) => self.reader.asks.push(Ask::Open(to.clone())),
            card::Destination::Nothing { .. } => return false,
        }
        true
    }

    fn follow_pending(&mut self, link: &card::PendingLink) {
        let Some(index) = &self.index else {
            return self.wait_for(WaitingFor::Link(link.clone()));
        };
        let to = link.resolve(index);
        if let card::Destination::Nothing { words } = &to {
            self.replace_query(words);
            self.here.seen.results_open = true;
        } else {
            self.open_destination(&to);
        }
    }

    fn wait_for(&mut self, what: WaitingFor) {
        self.show();
        self.here.seen.results_open = false;
        self.here.waiting_for = Some(what);
    }

    fn show_indexed(&mut self, id: Uuid, focus: Option<world::TextFocus>) {
        let Some(at) = self.index.as_ref().and_then(|index| index.position(id)) else {
            return;
        };
        if self.showing() != Showing::Entry(at) {
            self.show_now(Showing::Entry(at), false);
        }
        self.reader.focus_text = focus;
    }

    fn finish_waiting(&mut self) {
        match self.here.waiting_for.take() {
            Some(WaitingFor::Id(id)) => self.show_indexed(id, None),
            Some(WaitingFor::New(focus)) => self.show_indexed(focus.id(), Some(focus)),
            Some(search @ WaitingFor::Search { .. }) if self.drawn() => {
                self.here.waiting_for = Some(search);
                self.refresh_matches();
            }
            Some(WaitingFor::Link(link)) if self.drawn() => self.follow_pending(&link),
            _ => {}
        }
    }

    pub fn open_position(&mut self, position: usize) {
        self.show();
        self.navigate(position);
    }

    /// The words stay in the search, so its results are one press away.
    fn navigate(&mut self, position: usize) {
        let target = self.reader.passage.clone().map(|(_, target)| target);
        self.show_now(Showing::Entry(position), target.is_some());
        self.here.seen.row = RowSource::Link;
        self.jump_to(target);
        self.here.seen.results_open = false;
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
            self.here.seen.words = name;
        }
    }

    pub fn follow_nav(&mut self, nav: Nav) {
        let id = match nav {
            Nav::Item(position) => return self.navigate(position),
            Nav::Missing(words) => return self.search_for(&words),
            Nav::Show(id) => id,
        };
        self.here.waiting_for = Some(WaitingFor::Id(id));
    }

    /// The page that has this entry or note, as the words of an action.
    pub fn open_label(&self, showing: Showing) -> Option<&'static str> {
        match showing {
            Showing::Written(at) => Some(match self.written_at(at)?.place {
                WrittenIn::Session(_) => "Open this session",
                WrittenIn::Event(_) => "Open on the timeline",
            }),
            Showing::Entry(_) => {
                let item = self.item_of(showing)?;
                match item.note_role() {
                    _ if item.in_world() => Some("Open in World"),
                    None => Some("Open in Library"),
                    Some(_) => None,
                }
            }
            _ => None,
        }
    }

    pub fn open_reason(&self, label: &str) -> Option<String> {
        (self.library_waits && label == "Open in Library").then(|| {
            "Library has a draft whose file changed. Choose there what to keep.".to_owned()
        })
    }

    /// Ask for the match in the session or event that will open on its page.
    pub fn written_to_open(
        &self,
        source: impl FnOnce(&Written) -> Option<usize>,
    ) -> Option<(WrittenIn, Option<Excerpt>)> {
        let Showing::Written(at) = self.showing() else {
            return None;
        };
        let note = self.written_at(at)?;
        let text = note.text.clone();
        Some((
            note.place.clone(),
            source(note).map(|at| Excerpt { text, at }),
        ))
    }

    pub fn entry_to_open(&self) -> Option<OpenEntry> {
        let (mut file, item) = self.reading_file().zip(self.open_item())?;
        if !item.has_outline()
            && let Some(Passage::Heading(heading)) = &self.here.seen.target
        {
            file.heading = Some(heading.clone());
        }
        Some(OpenEntry {
            entry: item.entry.clone(),
            file,
            passage: self.here.seen.target.clone(),
            find: self.automatic_match(item),
        })
    }

    /// The first searched word in the result's line, for the reader that opens elsewhere.
    fn automatic_match(&self, item: &Item) -> Option<ReaderMatch> {
        let (matches, row) = self.found_row()?;
        if item.in_world() || item.lower.contains(&matches.query) {
            return None;
        }
        let line = matches.excerpt(row)?.0;
        let hit = matching::first_found(&line, &matches.line_words(row))?;
        let words = line[hit].to_owned();
        // The reader counts the places inside a longer number too.
        let text = crate::body_search::prose(&item.entry);
        let first = matching::first_found(&text, std::slice::from_ref(&words));
        let before = 0..first.map_or(0, |first| first.start);
        Some(ReaderMatch {
            occurrence: matching::find_ignoring_case(&text, before, &words).len(),
            words,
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
        here.seen.show_all = false;
        here.requested = !words.trim().is_empty();
        words.clone_into(&mut here.query);
    }

    pub fn set_query(&mut self, words: &str) {
        // A space or a capital letter asks nothing new.
        let same = self.here.query.trim().to_lowercase() == words.trim().to_lowercase();
        if self.on_trackers() {
            if words.is_empty() {
                return;
            }
            self.view = View::Lookup;
            if same {
                self.open_results();
            }
        }
        if same {
            words.clone_into(&mut self.here.query);
        } else {
            self.ask(words);
        }
    }

    fn ask(&mut self, words: &str) {
        self.reader.many = None;
        self.replace_query(words);
        self.here.waiting_for = None;
        if words.trim().is_empty() {
            self.finish_search();
            self.here.seen.forget_words();
            self.here.highlight = None;
        } else {
            self.here.waiting_for = Some(WaitingFor::Search { accept: false });
        }
        self.refresh_matches();
    }

    pub fn search_for(&mut self, words: &str) {
        self.show();
        // A search of its own, also when the same words stand beside an entry that a link opened.
        self.finish_search();
        self.ask(words);
        self.focus_search = SearchFocus::Selected;
        self.open_results();
    }

    /// Asks the index when the search is new. Returns the words that it asks for.
    pub fn refresh_matches(&mut self) -> String {
        let query = self.here.query.trim().to_lowercase();
        if let (Some(index), Search::Idle) = (&self.index, &self.here.search) {
            let source = Snapshot {
                index: index.clone(),
                written: self.here.written.clone(),
                repeated: self.here.repeated.rows.clone(),
            };
            let words = query.clone();
            let inline = query.is_empty() || source.len() <= crate::body_search::INLINE_LIMIT;
            match self.load.background.as_ref().filter(|_| !inline) {
                Some(ctx) => {
                    let answer = ctx.background_search(move || source.find(words));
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
        if let Some(index) = &self.index {
            self.here.repeated.follow(index, &self.here.written);
        }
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

    /// The words of the search to find in the open session note or event. The reader goes to the
    /// line that the row shows. All the words count when the title has them all, or without a row.
    pub fn found_words(&self) -> Vec<String> {
        let all = || Some(self.index.as_ref()?.search_words(&self.here.query));
        let shown = self.found_row().map(|(found, row)| {
            let shown = found.line_words(row);
            if shown.is_empty() {
                found.terms(row)
            } else {
                shown
            }
        });
        shown.or_else(all).unwrap_or_default()
    }

    fn found_row(&self) -> Option<(&Matches, usize)> {
        self.matches()
            .zip(self.here.highlight)
            .filter(|_| self.here.seen.row == RowSource::Search)
    }

    pub fn has_found_row(&self) -> bool {
        self.found_row().is_some()
    }

    fn hit(&self, row: usize) -> Option<(&Matches, Hit)> {
        let found = self.matches()?;
        Some((found, found.hit(row)?))
    }

    fn mark_open_row(&mut self) {
        let Some(found) = self.matches() else {
            return;
        };
        let highlight = match self.here.open {
            _ if self.here.seen.row == RowSource::None => None,
            _ if self.here.seen.row == RowSource::Link && !self.here.seen.results_open => None,
            _ if self.here.seen.words.trim().to_lowercase() != found.query => None,
            Showing::Written(at) => found.hits.row_of(Hit::Written(at)),
            Showing::Entry(at) => {
                let heading = self.target_heading();
                let heading = heading.and_then(|n| found.hits.row_of(Hit::Heading(at, n)));
                heading.or_else(|| found.hits.row_of(Hit::Entry(at)))
            }
            _ => None,
        };
        self.here.seen.show_all |= highlight >= Some(rows_shown(found.hits.len(), false));
        self.here.requested |= self.here.seen.row == RowSource::Link
            && highlight.is_some()
            && highlight != self.here.highlight;
        self.here.highlight = highlight;
    }

    fn keep_matches(&mut self, found: Matches) {
        self.here.search = Search::Ready(Box::new(found));
        self.mark_open_row();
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
        self.here.seen.results_open = self.match_count() != 1;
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
            self.here.seen.passage = next_made();
            self.here.jump_written = true;
        } else {
            self.show_typed(Showing::Entry(at), target.is_some());
            let id = index.items[at].entry.id;
            self.reader.show_passage(Some(id), target.clone());
            if target.is_none() && index.items[at].in_world() {
                // The name matches, so the note opens without the mark of an earlier search.
                self.visits.restore(self.index_campaign(), id, 0);
                self.here.seen.passage = 0;
            }
            self.jump_to(target);
        }
        self.here.highlight = Some(row);
        self.here.seen.row = RowSource::Search;
        true
    }

    /// `false` when the list is not the one that `drawn` names.
    pub fn preview_result(&mut self, drawn: Results, row: usize) -> bool {
        if drawn != self.results() || !self.preview_row(row) {
            return false;
        }
        if row >= drawn.count {
            self.here.seen.show_all = true;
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

    /// What a row of the results opens, and the id of its entry.
    pub fn result_opens(&self, row: usize) -> Option<(Showing, Option<Uuid>)> {
        let (_, hit) = self.hit(row)?;
        let showing = match hit {
            Hit::Entry(at) | Hit::Heading(at, _) => Showing::Entry(at),
            Hit::Written(at) => Showing::Written(at),
        };
        let id = self.item_of(showing).map(|item| item.entry.id);
        Some((showing, id))
    }

    pub fn match_count(&self) -> usize {
        self.matches().map_or(0, |found| found.hits.len())
    }

    /// The kinds of the results and their counts, when the list does not show all of them at once.
    pub fn kinds(&self) -> &[(filters::Kind, usize)] {
        let found = self.matches();
        let found = found.filter(|found| found.hits.len() > RESULTS_SHOWN + 1);
        found.map_or(&[], |found| &found.kinds)
    }

    pub fn show_kind(&mut self, kind: filters::Kind) {
        let words = kind.only(&self.here.query);
        self.set_query(&words);
        self.focus_search = SearchFocus::Selected;
    }

    pub fn search_pending(&self) -> bool {
        matches!(self.here.search, Search::Pending(_))
    }

    /// The results also show when the entry in their place is gone, for example deleted outside.
    pub fn results_shown(&self) -> bool {
        (self.here.seen.results_open || self.showing() == Showing::Nothing)
            && !self.here.query.trim().is_empty()
            && !self.search_pending()
    }

    pub fn offers_results(&self) -> bool {
        self.match_count() != 0
            && !self.here.query.trim().is_empty()
            && !self.here.seen.results_open
            && self.here.open != Showing::Nothing
    }

    pub fn open_results(&mut self) {
        self.here.seen.results_open = true;
        self.here.seen.chosen = false;
        self.here.requested = true;
        self.mark_open_row();
    }

    pub fn close_results(&mut self) {
        let ambiguous = self.matches().is_some_and(|found| found.ambiguous);
        if self.match_count() != 0 && (self.has_found_row() || !ambiguous) {
            self.finish_search();
            self.here.seen.results_open = false;
            self.here.seen.chosen = true;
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
        // After a link no result is open. Enter opens the best one, as it does for new words.
        let ambiguous = self.matches().is_some_and(|found| found.ambiguous);
        if !self.has_found_row() && !ambiguous {
            self.preview_row(0);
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
        rows_shown(self.match_count(), self.here.seen.show_all)
    }

    pub fn results(&self) -> Results {
        Results {
            made: self.matches().map_or(0, |found| found.made),
            count: self.result_count(),
        }
    }

    pub fn result_row(&self, row: usize) -> Option<ResultRow> {
        self.result_row_with_member(row, |_| None)
    }

    pub fn result_row_with_member(
        &self,
        row: usize,
        member: impl FnOnce(&Item) -> Option<String>,
    ) -> Option<ResultRow> {
        let (found, hit) = self.hit(row).filter(|_| row < self.result_count())?;
        let index = &found.source.index;
        let mut shown = ResultRow {
            title: String::new(),
            detail: String::new(),
            line: found.second_line(row, member),
            folder: false,
            terms: found.terms(row),
            selected: Some(row) == self.here.highlight,
            file: None,
            note: None,
            event: None,
        };
        match hit {
            Hit::Entry(at) => {
                let item = &index.items[at];
                shown.title = index.name_of(item).to_owned();
                shown.detail = index.result_detail(at);
                shown.file = index.entry_file(at);
                if let Some(folder) = index.shared_folder(at) {
                    shown.line = Some(folder.to_owned());
                    shown.folder = true;
                }
                if found.ambiguous && item.in_world() && item.duplicate_identity.is_none() {
                    shown.detail = format!("{} · {}", item.entry.path, shown.detail);
                }
                let summary = item.summary();
                if !summary.is_empty()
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
                } else {
                    shown.note = index.entry_file(at);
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

/// The World note about a party member has an id made from the member's. A new title of the note
/// keeps it, and another note or member of the same name is not it.
fn member_note_id(member: Uuid) -> Uuid {
    splat::character::stable_id(&format!("splat:notes-about:{member}"))
}

const MEMBER_NOTE: &str = "player character";

/// New notes from the search's words, about a party member, and the generated NPC.
impl Lookup {
    pub fn new_name(&self) -> Option<String> {
        self.campaign.as_ref()?;
        let found = self.matches().filter(|found| found.new_name)?;
        let query = &self.here.query;
        (found.query == query.trim().to_lowercase()).then(|| typed_name(query))
    }

    pub fn create_named(&mut self, kind: &WorldType, files: &mut world::files::Files) {
        if let (Some(campaign), Some(name)) = (&self.campaign, self.new_name()) {
            let mut form = NewForm::new("note", &self.here.query, self.here.place.clone());
            form.note_type = kind.as_str().to_owned();
            let made = world::create_placed(
                campaign,
                self.index.as_deref(),
                form.place.as_ref(),
                &name,
                kind,
                "",
            );
            self.open_made(made, Some(form.submitted()), files);
        }
    }

    /// The DM's own words about a party member.
    pub fn member_note(&self, member: Uuid) -> Option<card::Destination> {
        let index = self.index.as_ref()?;
        let at = index.position(member_note_id(member))?;
        Some(index.object_at(at, None))
    }

    /// Opens that note. The first time it makes the note, which links to the member. A title that
    /// another note has gets a number.
    pub fn open_member_note(&mut self, member: Uuid, name: &str, files: &mut world::files::Files) {
        if let Some(note) = self.member_note(member) {
            self.open_destination(&note);
            return;
        }
        let (Some(index), Some(campaign)) = (self.index.as_deref(), &self.campaign) else {
            return;
        };
        let title = format!("{name} notes");
        let numbered = (2..).map(|number| format!("{title} {number}"));
        let free = |title: &String| index.titled(&title.to_lowercase()).next().is_none();
        let mut titles = std::iter::once(title.clone()).chain(numbered);
        let Some(title) = titles.find(free) else {
            return;
        };
        let link = index.position(member).map(|at| index.link_to(at));
        let link = link.unwrap_or_else(|| format!("[[{name}]]"));
        let about = format!("About {link}.\n");
        let (id, kind) = (member_note_id(member), WorldType::from_words(MEMBER_NOTE));
        let made = world::create_known(campaign, Some(index), id, &title, &kind, &about);
        self.show();
        self.open_made(made, None, files);
    }

    pub fn save_generated(&mut self, files: &mut world::files::Files) {
        if let (Some(campaign), Some(card)) = (&self.campaign, self.generated_card()) {
            let made = world::create_placed(
                campaign,
                self.index.as_deref(),
                card.place.as_deref(),
                &card.npc.name,
                &WorldType::NPC,
                &card.npc.details(),
            );
            self.open_made(made, Some(SavedCard::Lookup(card.clone())), files);
        }
    }

    fn open_made(
        &mut self,
        made: Result<world::MadeNote, world::CreateError>,
        saved: Option<SavedCard>,
        files: &mut world::files::Files,
    ) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        let npc = matches!(saved, Some(SavedCard::Lookup(_)));
        match made {
            Ok(made) => {
                let change = Changed::note(campaign.id, &made.relative);
                if npc {
                    self.take_generated();
                }
                let focus = world::TextFocus::after_create(&campaign, &made, self.index_read());
                files.record(&campaign, made, saved);
                self.replace_query("");
                self.here.seen.results_open = false;
                self.files_written(change);
                self.here.waiting_for = Some(WaitingFor::New(focus));
            }
            Err(error @ world::CreateError::Template(..)) => {
                // The generated card has its own preview. A named note has no
                // preview after the type menu closes, so keep its type here.
                self.here.create_error = (!npc).then_some(error);
                self.files_written(Changed::templates(campaign.id));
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
                Err(error) => self.here.create_error = Some(error.into()),
            }
        }
    }

    pub fn generated(&self) -> Option<&Generated> {
        self.generated_card().map(|card| &card.npc)
    }

    pub fn generated_card(&self) -> Option<&GeneratedCard> {
        self.npc.as_ref().map(OpenCard::current)
    }

    pub fn can_undo_reroll(&self) -> bool {
        self.npc.as_ref().is_some_and(OpenCard::can_undo)
    }

    /// A generated visit belongs to the one card held here. Saving, discarding or
    /// handing it to World ends those visits on both sides of the current entry.
    pub fn take_generated(&mut self) -> Option<OpenCard<GeneratedCard>> {
        let card = self.npc.take()?;
        self.here.npc_shown = false;
        self.here
            .trail
            .retain_mut(|visit| visit.shown != Shown::Card);
        Some(card)
    }

    pub fn generated_on_screen(&self) -> bool {
        self.showing() == Showing::Generated
    }

    pub fn show_generated(&mut self) {
        if self.npc.is_some() {
            self.show();
            self.show_now(Showing::Generated, false);
        }
    }

    /// The card gives its place to what stood there. The NPC waits in a row with `Show`.
    pub fn hide_generated(&mut self) {
        self.here.npc_shown = false;
        self.focus_search = SearchFocus::Selected;
    }

    fn hold(&mut self, card: GeneratedCard) {
        self.npc = Some(OpenCard::new(card));
        self.acts.clear();
        self.here.create_error = None;
    }

    pub fn keep_generated(&mut self, card: GeneratedCard) {
        self.hold(card);
        self.show_now(Showing::Generated, false);
    }

    pub fn edit_generated(&mut self, edit: impl FnOnce(&mut GeneratedCard)) {
        self.here.create_error = None;
        if let Some(card) = &mut self.npc {
            edit(card.edit());
        }
    }

    pub fn reroll_generated(&mut self, action: Reroll) {
        if let (Some(card), Some(index)) = (&mut self.npc, &self.index) {
            self.here.create_error = card
                .reroll(action, index.npc_tables())
                .err()
                .map(Into::into);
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

    /// The id of a note can come from its path. The open entry and the history go with it, also
    /// under a generated NPC.
    pub fn follow_moved(&mut self, from: Uuid, to: Uuid, path: &str) {
        if from == to {
            return;
        }
        let follow = |file: &mut EntryFile| {
            if file.id == from {
                (file.id, file.path) = (to, path.to_owned());
            }
        };
        let open = |lookup: &Self| match lookup.place_of(lookup.here.open)? {
            Shown::Entry(file) => Some(file),
            _ => None,
        };
        self.here.moved = self.here.moved.take().or_else(|| open(self));
        self.here.moved.iter_mut().for_each(follow);
        let visits = self.here.trail.iter_mut().map(|visit| &mut visit.shown);
        for place in visits.chain(&mut self.here.recent) {
            match place {
                Shown::Entry(file) => follow(file),
                Shown::Tracker(note, _) if *note == from => *note = to,
                _ => {}
            }
        }
    }

    pub fn discard_generated(&mut self) {
        self.here.create_error = None;
        let Some(card) = self.take_generated().map(OpenCard::into_current) else {
            return;
        };
        let name = card.npc.name.clone();
        self.acts.discarded("npc", name, move |lookup| {
            lookup.keep_generated(card.clone());
            Ok(())
        });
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
    splat::content::stat_blocks::capital(&name)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
