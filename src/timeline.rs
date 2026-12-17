//! The campaign's timeline: every encounter, rest, travel interval, day and major event,
//! in story order. It stands apart from session notes. A note refers to an event by its
//! stable ID, and the same link works in Obsidian, because each event is a block in
//! `Timeline.md`. Version 2 keeps the events in the body.

#[path = "timeline/checks.rs"]
pub mod checks;
#[path = "timeline/rows.rs"]
mod rows;
use rows::RowUndo;

use crate::design::icons;
use crate::stamp::Stamp;
use crate::state_context::StateContext;
/// The count of rows walked (`walks::rows_walked`), for a reader of the events outside the book.
pub use crate::walks::walked;
pub use splat_campaign::timeline::*;
use splat_content::file_fault::FileFault;
use splat_content_ui::note_draft::SaveDeadline;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

/// A session, as the timeline knows it.
#[derive(Clone, Debug)]
pub struct SessionLink {
    pub id: Uuid,
    pub label: String,
    /// The events its note links to.
    pub mentions: Vec<String>,
}

/// Saved, unfinished fights past Setup keep their HP after a long rest.
pub fn fights_that_keep_hp(
    events: &[Event],
    session: Option<Uuid>,
    saved_runs: &crate::saved_runs::SavedRuns,
) -> Vec<String> {
    // Each event's run is looked up, not searched for (issue #1041).
    events
        .iter()
        .filter(|event| {
            event.kind == Kind::Encounter
                && event.is_in(session)
                && event.run.is_some_and(|id| saved_runs.keeps_hp(id))
        })
        .map(|event| event.title.clone())
        .collect()
}

/// The Timeline file of one campaign: the owner of the Timeline's kept results that both pages
/// show (the Timeline page and a session's plan). The book is not replaced by a reload, and keeps
/// its stores over a campaign switch (`Book::open`), so a result outlives both pages and shows
/// again when its campaign does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TimelineFile(pub PathBuf);

crate::design::results::result_scope!(TimelineFile, 0: Path);

/// Reload discards a draft, including the version it was edited against. Undo can
/// recover the draft only while the file still holds the replacement.
pub struct Reloaded {
    file: TimelineFile,
    loaded: Vec<u8>,
    discarded: FailedWrite<Event>,
}

impl Reloaded {
    /// How many events the reload replaced.
    pub fn count(&self) -> usize {
        self.discarded.edited.len()
    }

    fn check(&self, read: &std::io::Result<Vec<u8>>) -> Result<(), crate::design::results::Cause> {
        use crate::design::results::{Cause, File};
        match read {
            Ok(bytes) if *bytes == self.loaded => Ok(()),
            Ok(_) => Err(Cause::Changed(File::Timeline)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Cause::Gone(File::Timeline)),
            Err(_) => Err(Cause::Unreadable(File::Timeline)),
        }
    }
}

impl crate::design::results::Kept for Reloaded {
    type Owner = TimelineFile;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> TimelineFile {
        self.file.clone()
    }
}

/// One event of one book's file: the owner of that event's last act (`EventAct`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OfEvent {
    pub file: TimelineFile,
    pub id: String,
}

crate::design::results::result_scope!(OfEvent, file.0: Path);

/// The DM's last act on one event, with its Undo: one slot for each event, in one store
/// (`BookResults::acts`), so a new act on the event replaces the older one (`Results::record`),
/// and no event holds two Undos. It stays while its event is as the act left it: any edit of
/// the event, from any page, ends it (`end_acts_that_changed`, which every touch runs), and so
/// does any other change its Undo cannot put back. Another event's act, a selection, a page
/// change and a clock leave it.
pub struct EventAct {
    row: RowUndo,
    owner: OfEvent,
    /// The event as the act left it.
    event: Event,
    /// Its label as the act left it (`Day 2 · Long rest`).
    label: String,
    what: Act,
}

/// A field with its own text history. Only these fields can be replaced by typing.
#[derive(Clone, Copy, Debug)]
pub enum EventText {
    Title,
    Place,
    Duration,
    Notes,
}

impl EventText {
    fn value(self, event: &mut Event) -> &mut String {
        match self {
            Self::Title => &mut event.title,
            Self::Place => &mut event.place,
            Self::Duration => &mut event.duration,
            Self::Notes => &mut event.notes,
        }
    }
}

/// The two choices in the form. Each carries both the value the DM saw and
/// the one picked. A press from an older view never overwrites newer data.
#[derive(Clone, Copy)]
pub enum EventChoice {
    Kind {
        from: Kind,
        to: Kind,
    },
    Session {
        from: Option<Uuid>,
        to: Option<Uuid>,
    },
}

impl EventChoice {
    fn apply(self, event: &mut Event) -> bool {
        match self {
            Self::Kind { from, to } if event.run.is_none() && from != to && event.kind == from => {
                event.kind = to
            }
            Self::Session { from, to } if from != to && event.own_session() == from => {
                event.set_own_session(to)
            }
            _ => return false,
        }
        true
    }

    pub fn field(self) -> &'static str {
        match self {
            Self::Kind { .. } => "Kind",
            Self::Session { .. } => "Session",
        }
    }

    fn reverse(self) -> Self {
        match self {
            Self::Kind { from, to } => Self::Kind { from: to, to: from },
            Self::Session { from, to } => Self::Session { from: to, to: from },
        }
    }
}

/// What the act was. The inverse is recorded by the operation itself.
enum Act {
    Choice(EventChoice),
    Ruling(bool, u64),
    Checks(Box<checks::Done>),
    /// The fight's memberships before Move it here.
    RunMoved(RunSessions),
    /// `<event> added.` The event was added, on Timeline or in a plan. Its Undo removes it while
    /// it is as the add left it, in the book and in the file (`undo_added`).
    Added,
    /// One event moved. The saved order guards both indices until Undo.
    Placed {
        from: usize,
        to: usize,
        after: std::rc::Rc<[String]>,
    },
}

impl EventAct {
    pub fn id(&self) -> &str {
        &self.owner.id
    }

    /// The event as the act left it.
    pub fn event(&self) -> &Event {
        &self.event
    }

    /// Its label as the act left it.
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_ruling(&self) -> bool {
        matches!(self.what, Act::Ruling(..))
    }

    pub fn is_added(&self) -> bool {
        matches!(self.what, Act::Added)
    }

    pub fn is_placed(&self) -> bool {
        self.placed_up().is_some()
    }

    pub fn placed_up(&self) -> Option<bool> {
        match self.what {
            Act::Placed { from, to, .. } => Some(to < from),
            _ => None,
        }
    }

    pub fn choice(&self) -> Option<EventChoice> {
        match self.what {
            Act::Choice(change) => Some(change),
            _ => None,
        }
    }

    pub fn checks(&self) -> Option<&checks::Done> {
        match &self.what {
            Act::Checks(done) => Some(done),
            _ => None,
        }
    }

    /// Does the act still stand over `events`: its event as it left it, and a move's order as
    /// it left it. Another file's acts stand.
    fn stands(&self, file: &TimelineFile, events: &[Event], event: Option<&Event>) -> bool {
        if self.owner.file != *file {
            return true;
        }
        event == Some(&self.event)
            && match &self.what {
                Act::Added
                | Act::Choice(_)
                | Act::Ruling(..)
                | Act::Checks(_)
                | Act::RunMoved(_) => true,
                Act::Placed { after, .. } => same_order(events, after),
            }
    }
}

/// The events are in the story order `order`.
fn same_order(events: &[Event], order: &[String]) -> bool {
    events.len() == order.len() && events.iter().zip(order).all(|(event, id)| event.id == *id)
}

impl crate::design::results::Kept for EventAct {
    type Owner = OfEvent;
    // A new act on the event replaces it. An edit or a read that changed its event or a move's
    // order ends it (`end_acts_that_changed`).
    const ENDS: crate::design::results::Ends = crate::design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> OfEvent {
        self.owner.clone()
    }
}

/// Only the words of the event changed from `before` to `after`: its title, place, notes or
/// result. Nothing the book's shape is made from (`Shape`) moved. What each reader of the words
/// reads is told by `WordEdit`.
fn words_only(before: &Event, after: &Event) -> bool {
    let mut with_old_words = after.clone();
    with_old_words.title.clone_from(&before.title);
    with_old_words.place.clone_from(&before.place);
    with_old_words.notes.clone_from(&before.notes);
    with_old_words.result.clone_from(&before.result);
    with_old_words == *before
}

/// A word edit of one event (`Book::edit_event`), with the readers whose input it changed, so
/// each reader follows only what it reads (`Book::word_edits_since`). A search reads every word
/// edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordEdit {
    /// The event's place in the story order.
    pub at: usize,
    /// A journey's title, which its fights' road days name (`road_day`): only that journey's
    /// fights' road days change.
    pub road: bool,
    /// What the party's carry reads of the event changed (`CarryInput`).
    pub carry: bool,
}

/// One pass over the current file's actions per revision. A frame only looks
/// up the open event, the newest add and the move (normally at most one).
#[derive(Default)]
struct ActIndex {
    events: std::collections::HashMap<String, crate::design::results::Position>,
    moves: Vec<crate::design::results::Position>,
    added: Option<OfEvent>,
    sessions: std::collections::HashMap<Option<Uuid>, OfEvent>,
}

/// The Timeline's kept results, each kind in its own store, owned by the book's file.
#[derive(Default)]
pub struct BookResults {
    /// Each event's last act (an add, a Place after), one for each event (`EventAct`).
    pub acts: crate::design::Results<OfEvent, EventAct>,
    /// Ending the newest Add must not promote an older one to newest.
    latest_add: std::collections::HashMap<TimelineFile, String>,
    pub reloaded: crate::design::Results<TimelineFile, Reloaded>,
    pub removal: crate::design::Results<OfEvent, Removal>,
}

/// A deleted event owns its own result and the exact row that Undo can restore.
pub struct Removal {
    row: RowUndo,
    file: TimelineFile,
    /// This removal's own identity: a new removal, even of the same event, has another.
    action: u64,
    index: usize,
    /// Its predecessor in story order, including rows waiting for Undo.
    after: Option<String>,
    /// The next visible row, in case an outside edit removes the predecessor.
    before: Option<String>,
    event: Event,
    /// Its name where it was.
    label: String,
    pub mentions: Vec<(Uuid, String)>,
    pub reopen: bool,
}

impl Removal {
    pub fn event(&self) -> &Event {
        &self.event
    }

    pub fn action(&self) -> u64 {
        self.action
    }

    /// Its name where it was.
    pub fn label(&self) -> &str {
        &self.label
    }
}

impl crate::design::results::Kept for Removal {
    type Owner = OfEvent;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> OfEvent {
        OfEvent {
            file: self.file.clone(),
            id: self.event.id.clone(),
        }
    }
}

/// Each removal action gets a number unique in this run of the app, across reloaded books.
static REMOVAL_ACTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

type LabelCounts = std::collections::HashMap<(Option<Uuid>, String, bool), usize>;

fn label_keys(event: &Event, day: u64) -> impl Iterator<Item = (Option<Uuid>, String, bool)> {
    event
        .sessions()
        .map(move |session| (session, event.label(day), !event.result.trim().is_empty()))
}

/// The removal notice on the plan and on Timeline. It names which event went, by its result or
/// state, and says when another event with the same name stays in this session. The plan passes
/// its own fights in `planned`; Timeline passes the removed event's own session and none.
pub fn removed_event_words(
    book: &Book,
    session: Option<Uuid>,
    removed: &Removal,
    planned: &[(String, bool)],
) -> String {
    let label = removed.label();
    let event = removed.event();
    let detail = if event.run.is_some() {
        played_fight_summary(event, false)
    } else {
        event.facts()
    };
    let detail = (!detail.trim().is_empty()).then_some(detail);
    let mut words = match detail {
        Some(detail) => format!("Deleted “{label}” ({detail})."),
        None => format!("Deleted “{label}”."),
    };
    // "The other" only makes sense when the removed fight was in this session; a removal made on
    // the Timeline page from another session names no other fight here. An event with no session
    // has no "other": events with no session are not one group.
    if session.is_none() || !event.is_in(session) {
        return words;
    }
    // One index for all visible receipts. A title edit updates just that event.
    let labels = book.revision.labels.get_or_init(|| {
        crate::walks::walked(book.events.len());
        let mut labels = LabelCounts::new();
        let shape = book.shape();
        for (event, day) in book.events.iter().zip(shape.days()) {
            for key in label_keys(event, *day) {
                *labels.entry(key).or_default() += 1;
            }
        }
        labels
    });
    let others = |ended| {
        labels
            .get(&(session, label.to_owned(), ended))
            .copied()
            .unwrap_or_default()
    };
    let ended = others(true);
    let mut count = ended + others(false);
    let mut result = ended > 0;
    for (name, played) in planned {
        if name == label {
            count += 1;
            result |= played;
        }
    }
    match (count, result) {
        (0, _) => {}
        (1, true) => words.push_str(&format!(" The other “{label}” and its result stay.")),
        (1, false) => words.push_str(&format!(" The other “{label}” stays.")),
        (n, true) => words.push_str(&format!(
            " {n} other “{label}” events stay, with their results."
        )),
        (n, false) => words.push_str(&format!(" {n} other “{label}” events stay.")),
    }
    words
}

/// A played fight names its result and last round once, on the row's second line.
pub fn played_fight_summary(event: &Event, open: bool) -> String {
    played_fight_line(event, open, false)
}

/// A played fight's line, as `played_fight_summary`; the fight played last that may continue
/// (`continues`) says its outcome and round, not `Ended`, since it can go on.
pub fn played_fight_line(event: &Event, open: bool, continues: bool) -> String {
    let state = |round: &str, paused, ended: bool| {
        let ended = ended && !continues;
        round
            .parse()
            .ok()
            .map(|round| crate::encounter_run::state_words(round, paused, ended))
    };
    if let Some((outcome, round)) = event.result.rsplit_once(", round ") {
        state(round, false, false).map(|words| format!("{outcome} · {words}"))
    } else if let Some(round) = event.result.strip_prefix("Ended in round ") {
        state(round, false, true)
    } else if let Some(round) = event.result.strip_prefix("Round ") {
        state(round, !open, false)
    } else {
        None
    }
    .unwrap_or_else(|| event.result.clone())
}

#[cfg(test)]
thread_local! {
    /// Files and bytes opened by this thread's Timeline disk checks.
    static DISK_READS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

fn read_file(path: &Path) -> std::io::Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    #[cfg(test)]
    DISK_READS.with(|reads| {
        let (files, size) = reads.get();
        reads.set((files + 1, size + bytes.len()));
    });
    Ok(bytes)
}

fn checked_timeline(bytes: &[u8]) -> Result<&str, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    parse(text)?;
    Ok(text)
}

/// Take this before the read. Until the file time tick has passed, the same stamp could
/// stand for a second write of the same length.
fn settled_stamp(path: &Path, now: SystemTime) -> Option<Stamp> {
    let stamp = Stamp::of(&fs::metadata(path).ok()?);
    stamp.settled(now).then_some(stamp)
}

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

pub fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Day => icons::DAY,
        Kind::Encounter => icons::ENCOUNTERS,
        Kind::ShortRest => icons::SHORT_REST,
        Kind::LongRest => icons::LONG_REST,
        Kind::Travel => icons::TRAVEL,
        Kind::Event => icons::MAJOR_EVENT,
    }
}

pub trait EventDisplay {
    fn time_warning(&self) -> Option<String>;
    fn summary(&self, session: Option<&str>) -> String;
    fn facts(&self) -> String;
    fn summary_with_result(&self, session: Option<&str>, result: &str) -> String;
}

impl EventDisplay for Event {
    /// Round 26 FG4, FD7: a length the clock cannot count is a warning with its icon, in the
    /// row's detail. Rows paint these words in the warning colour, and say `TIME_REPAIR` on
    /// hover; the event form says it below How long.
    fn time_warning(&self) -> Option<String> {
        self.time_not_read()
            .then(|| format!("{} {TIME_NOT_COUNTED}", icons::WARN))
    }

    /// The second line of a row: what is known, with the session if one is given.
    fn summary(&self, session: Option<&str>) -> String {
        self.summary_with_result(session, &self.result)
    }

    /// The row's facts without its warning, for words that name the event elsewhere: a
    /// removal's result and the list of what is written. Its state belongs to its rows.
    fn facts(&self) -> String {
        event_parts(self, None, &self.result, false)
    }

    fn summary_with_result(&self, session: Option<&str>, result: &str) -> String {
        event_parts(self, session, result, true)
    }
}

/// A plan row's facts of the event itself, before its state: its kind when it has a title of its
/// own, its length, its place, and a length the clock cannot count (`warning`). The plan puts
/// the day before them and the state after them, the same places on every kind's row.
pub fn plan_facts(event: &Event, warning: bool) -> String {
    event_parts(event, None, "", warning)
}

fn event_parts(event: &Event, session: Option<&str>, result: &str, warning: bool) -> String {
    let mut parts = Vec::new();
    // An untitled event already shows its kind as its name.
    if event.kind != Kind::Day && event.own_title().is_some() {
        parts.push(event.kind.word().to_owned());
    }
    for part in [event.duration.as_str(), event.place.as_str(), result] {
        if !part.trim().is_empty() {
            parts.push(part.to_owned());
        }
    }
    parts.extend(event.time_warning().filter(|_| warning));
    if let Some(session) = session {
        parts.push(session.to_owned());
    }
    parts.join(" · ")
}

/// A length the clock cannot count says so in these words, after the warning icon.
pub const TIME_NOT_COUNTED: &str = "Not counted in the day’s time";

/// How long's help in the plan's open journey.
pub const LENGTH_HELP: &str =
    "A number and a unit move the clock, such as 4 hours, 1 day or half a day.";

/// How to write a length the clock counts. The event form's help and the rows' hover say it.
pub const TIME_REPAIR: &str = "Write a number and a unit, such as 4 hours, 1 day or half a day.";

fn render(events: &[Event], sessions: &BTreeMap<Uuid, String>) -> Result<String, String> {
    Ok(formats::render(events, sessions))
}

/// Where Place after puts an event: first, or straight after another (its id).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Start,
    After(String),
}

fn new_id() -> String {
    let id = crate::hermetic::new_uuid().simple().to_string();
    format!("t-{}", &id[id.len() - 10..])
}

/// A standalone event for tests that build a whole timeline before laying it out.
#[cfg(any(test, feature = "test-support"))]
pub fn fixture_event() -> Event {
    Event::new(new_id(), Kind::Event, None)
}

/// A campaign's events, kept in step with its file. Edits save shortly after they stop.
///
/// What the last read found of the file is one private state (`unreadable`, `gone`): a file
/// that went always says why, so "gone, with no reason" cannot be written.
///
/// ```compile_fail,E0615
/// let mut book = splat_session_records::timeline::Book::default();
/// book.gone = true; // <- gone, and nothing says why
/// ```
///
/// ```compile_fail,E0615
/// let mut book = splat_session_records::timeline::Book::default();
/// book.unreadable = None; // <- read again by hand, while `gone` stays
/// ```
///
/// Its save state is one private state too (`unsaved`, `conflict`): a conflict is always an
/// edit not saved, and it moves only as an edit, a conflict or a save does.
///
/// ```compile_fail,E0615
/// let mut book = splat_session_records::timeline::Book::default();
/// book.conflict = true; // <- a conflict over no edit
/// ```
#[derive(Default)]
pub struct Book {
    /// The Timeline's kept results: a reload, a removal, a ruling.
    pub results: BookResults,
    // A folder switch makes a fresh Book. Within it the store revision
    // invalidates all the views together, including those of the plan.
    act_index:
        std::cell::RefCell<crate::design::memo::Memo<crate::design::memo::Revision, ActIndex>>,
    /// While an Undo reads the file first, the events' acts wait for its check (`undo_placed`).
    keep_acts: bool,
    path: Option<PathBuf>,
    /// Read through `events`; changed outside this file only through `events_mut`, which moves
    /// `revision`, so what is kept by it (`events_by_run`) never outlives a change.
    events: Vec<Event>,
    pub flags: Vec<splat::content::layout::Flag>,
    run_write: bool,
    pub run_open: bool,
    baseline: Option<Vec<u8>>,
    /// Original blocks queued by Undo, until the next write or reload.
    restoring: std::collections::HashMap<String, formats::RestoreRow>,
    /// The generated body last written, even while frontmatter is edited elsewhere.
    pending_run: Option<(RunFact, Option<Uuid>, bool, Option<Within>)>,
    /// Another timeline file in the Timeline's folder: the page warns, with its file line.
    pub duplicate: Option<PathBuf>,
    /// The events as last read or saved; only `set_saved` changes them, with `saved_at`.
    saved_events: Vec<Event>,
    /// Each saved event's place in `saved_events`, by its id.
    saved_at: std::collections::HashMap<String, usize>,
    pub renamed_links: BTreeMap<String, Vec<String>>,
    link_titles: BTreeMap<String, (String, String)>,
    reordered: std::collections::HashSet<String>,
    /// Saved, an edit waiting for its pause, or a conflict (`unsaved`, `conflict`). It moves
    /// only through `move_edits`.
    edits: Edits,
    last_check: Option<f64>,
    /// Only the idle check trusts these stamps. An act reads the Timeline's bytes.
    checked: Option<Stamp>,
    /// Each settled note beside the Timeline, and whether it holds a second Timeline.
    copies: std::collections::HashMap<PathBuf, (Stamp, bool)>,
    /// The file changed on disk, or cannot be read, under an edit that waits for its pause,
    /// as the last read found: why. The save, or a read that finds the file as it was, ends it.
    pub moved_under_edit: Option<String>,
    pub merged_outside: bool,
    /// What the last read found of the file (`unreadable`, `gone`): one state, so a file that
    /// went always says why.
    read: FileRead,
    pub error: Option<SaveError>,
    /// Each session's note name, for links in the file's body.
    pub session_links: BTreeMap<Uuid, String>,
    /// The length being typed in a journey's **How long**, on whichever page. One owner, so a
    /// draft on one page never outlives a newer length typed on the other.
    pub length: checks::LengthDraft,
    /// The last local copy of an edit the file refused. A word edit updates just its row.
    failed_rows: Option<FailedRows>,
    /// A folder change replaces the editor while the campaign still owns its drafts.
    draft_editor: splat_content::recovery::Editor,
    /// A damaged file must become readable before merging the draft and updating its fight.
    pending_write: Option<FailedWrite<Event>>,
    /// Goes up at each edit, read and write, so a reader can keep what it worked out from the
    /// events until they can have changed.
    changes: u64,
    /// The same changes, and each change of the file's bytes as read or written, as a
    /// `Revision` that a `Memo` can key by.
    revision: BookRevision,
    /// The events by the run they record, made again only when `revision` moves
    /// (`events_by_run`).
    by_run: crate::design::memo::Memo<crate::design::memo::Revision, EventsByRun>,
    /// The picker reads the shape and titles. Only a title edit invalidates it among word edits.
    names: crate::design::memo::Memo<crate::design::memo::Revision, std::sync::Arc<EventNames>>,
}

/// A failed write retains both sides of the DM's edit for the ordinary three-way merge.
/// Ordinary field edits need only their rows. Structural edits also need the order.
#[derive(serde::Serialize, serde::Deserialize)]
struct FailedWrite<E> {
    before: Vec<E>,
    edited: Vec<E>,
    reordered: std::collections::HashSet<String>,
    /// A conflict needs a comparison. Only a failed write can be retried.
    retry: Option<String>,
    run_write: bool,
}

struct FailedRows {
    revision: crate::design::memo::Revision,
    /// None for a structural edit, which needs the full order on each side.
    changed: Option<BTreeSet<usize>>,
}

impl FailedRows {
    fn pick<'a>(&self, events: &'a [Event]) -> Vec<&'a Event> {
        match &self.changed {
            Some(rows) => rows.iter().map(|&at| &events[at]).collect(),
            None => events.iter().collect(),
        }
    }
}

/// The short cause beside an event and the full explanation beside the file's retry.
/// Keep them together so a read or retry clears both at once.
#[derive(Debug)]
pub struct SaveError {
    pub cause: &'static str,
    pub message: String,
}

/// The two versions shown to the DM. Entering confirmation moves this snapshot
/// out of the comparison. A cancel or a write consumes that confirmation.
pub struct Compared {
    revision: crate::design::memo::Revision,
    draft: std::sync::Arc<str>,
    disk: std::sync::Arc<str>,
}

impl Compared {
    /// Share both sources with the comparison widget across frames.
    pub fn texts(&self) -> (&std::sync::Arc<str>, &std::sync::Arc<str>) {
        (&self.draft, &self.disk)
    }

    pub fn ask_to_overwrite(self) -> PendingOverwrite {
        PendingOverwrite(self)
    }
}

/// Only a successful comparison can enter the destructive prompt.
pub struct PendingOverwrite(Compared);

impl PendingOverwrite {
    pub fn compared(&self) -> &Compared {
        &self.0
    }

    pub fn cancel(self) -> Compared {
        self.0
    }
}

impl From<String> for SaveError {
    fn from(message: String) -> Self {
        Self {
            cause: "File cannot be saved",
            message,
        }
    }
}

impl From<&str> for SaveError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// The Timeline's save state. One enum, so a conflict is always an edit not saved; it moves
/// only by `Edits::after`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Edits {
    /// The events are as the file holds them.
    #[default]
    Saved,
    /// A write waits: an edit's, after its pause; or one that failed or was not confirmed,
    /// until the DM's retry (`save`).
    Waiting(SaveDeadline<Duration>),
    /// The file changed on disk under the edits. Saving stops until the DM chooses.
    Conflict,
}

/// What happens to the Timeline's edits.
#[derive(Clone, Copy, Debug)]
enum EditsMove {
    /// The DM or a run changed the events. A conflict stays until the DM chooses.
    Edit,
    /// The file changed on disk under the edits, or refused their save.
    Conflict,
    /// The edits are written, or a read of the file dropped them.
    Settle,
    /// The DM asked for a write of the events as they are (`Book::save_again`): it waits until
    /// it is written, so a failed one is there for the retry.
    Requested,
    /// The edits are on disk, but the system did not confirm the folder: the retry writes them
    /// again.
    Unconfirmed,
}

impl Edits {
    fn after(self, step: EditsMove) -> Self {
        match (self, step) {
            (Self::Conflict, EditsMove::Edit) | (_, EditsMove::Conflict) => Self::Conflict,
            (_, EditsMove::Edit | EditsMove::Requested | EditsMove::Unconfirmed) => {
                let previous = match self {
                    Self::Waiting(timer) => Some(timer),
                    _ => None,
                };
                let now = Duration::from_secs_f64(splat_design::frame_clock::now().max(0.0));
                Self::Waiting(SaveDeadline::edited(previous, now))
            }
            (_, EditsMove::Settle) => Self::Saved,
        }
    }
}

/// What the last read found of the Timeline file. One state, so a file that went always has its
/// reason, and a file that reads has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FileRead {
    /// Read as a timeline, or not there yet (no file was ever read).
    #[default]
    Read,
    /// Its bytes were read but do not form a timeline.
    Malformed(String),
    /// Its bytes could not be read. Even the same bytes are tried again when it reopens.
    Unreadable(String),
    /// It was here, and it is gone. Its events stay in memory until the DM chooses.
    Gone(String),
}

/// The link picker searches this index. Readers hold it weakly so old indexes can be freed.
pub struct EventNames {
    names: splat_content::matching::NameList,
    /// Each event's id, name (`Event::label`), day and link (`reference`), in story order.
    events: Vec<EventName>,
    by_id: std::collections::HashMap<String, usize>,
    /// A fresh number for each new index.
    serial: u64,
}

/// One event as the link picker shows and links it.
pub struct EventName {
    pub id: String,
    pub name: String,
    pub day: u64,
    /// `[[Timeline#^id|name]]`, the one form a link to an event has (`reference`).
    pub link: String,
    /// The Timeline file marks the event with its `^id`, so Obsidian follows the link to it. A
    /// Day is a heading with its id in a `%% splat id=… %%` comment: only Splat follows it.
    pub block: bool,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many events' name indexes this thread made (`EventNames::new`).
    pub static EVENT_NAMES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl EventNames {
    fn new(events: &[Event]) -> Self {
        #[cfg(any(test, feature = "test-support"))]
        EVENT_NAMES_MADE.with(|made| made.set(made.get() + 1));
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        crate::walks::walked(events.len());
        let days = day_numbers(events);
        let events: Vec<EventName> = events
            .iter()
            .zip(days)
            .map(|(event, day)| EventName {
                id: event.id.clone(),
                name: event.label(day),
                day,
                link: reference(event, day),
                block: event.kind != Kind::Day,
            })
            .collect();
        Self {
            names: splat_content::matching::NameList::new(events.iter().map(|e| e.name.as_str())),
            by_id: events
                .iter()
                .enumerate()
                .map(|(at, event)| (event.id.clone(), at))
                .collect(),
            events,
            serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// Changes whenever event names, links or order can have changed.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Rank the matching names before limiting them. Within a tier, give the
    /// latest in story order first. Return places for `event` and the full count.
    pub fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        let words = words.trim().to_lowercase();
        if words.is_empty() {
            return (Vec::new(), 0);
        }
        let shown = self.names.holding(&words);
        let all = shown.len();
        let mut found: Vec<_> = (0..all)
            .filter_map(|row| {
                let at = shown.at(row)?;
                Some((self.names.name_rank(at, &words)?, std::cmp::Reverse(at)))
            })
            .collect();
        if found.len() > best {
            found.select_nth_unstable(best);
            found.truncate(best);
        }
        found.sort_unstable();
        (found.into_iter().map(|(_, at)| at.0).collect(), all)
    }

    /// The event at place `at`.
    pub fn event(&self, at: usize) -> Option<&EventName> {
        self.events.get(at)
    }

    /// The place of the event `id`.
    pub fn place(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }
}

/// The positions of the events that record each run, in the events' order (issue #1048). Made
/// only by `Book::run_events`, from the book's own events.
#[derive(Default)]
struct EventsByRun(std::collections::HashMap<Uuid, Vec<usize>>);

impl EventsByRun {
    /// Made with one walk of `events`.
    fn new(events: &[Event]) -> Self {
        crate::walks::walked(events.len());
        let mut by_run: std::collections::HashMap<Uuid, Vec<usize>> =
            std::collections::HashMap::new();
        for (at, event) in events.iter().enumerate() {
            if let Some(run) = event.run {
                by_run.entry(run).or_default().push(at);
            }
        }
        Self(by_run)
    }
}

/// The events and where each run's are: what a reader of them looks a run's events up in. Only
/// `Book::run_events` makes one, so the index is always the one made from these events. A walk
/// of them is counted (`walks::rows_walked`).
#[derive(Clone, Copy)]
pub struct RunEvents<'a> {
    events: &'a [Event],
    by_run: &'a EventsByRun,
}

impl<'a> RunEvents<'a> {
    /// The events that record the run `run`, in the events' order, with their positions.
    pub fn of_run(&self, run: Uuid) -> impl DoubleEndedIterator<Item = (usize, &'a Event)> + 'a {
        let events = self.events;
        self.by_run
            .0
            .get(&run)
            .into_iter()
            .flatten()
            .map(move |&at| {
                crate::walks::walked(1);
                (at, &events[at])
            })
    }
}

/// [`Book`]'s revisions (issue #1152). `any` advances with `changes` and when `baseline`
/// changes. `shape` advances with each of those but a word edit of one event
/// (`Book::edit_event`), so what is made from the events' order, kinds, lengths, runs and
/// sessions (`Shape`) stays through typing: one owner, so no change can move one and not the
/// other.
#[derive(Clone, Debug)]
struct BookRevision {
    any: crate::design::memo::Revised<u64>,
    shape: crate::design::memo::Revised<u64>,
    /// What `shape` names, made at its first read after it advanced (`Book::shape`).
    made: std::sync::OnceLock<std::sync::Arc<Shape>>,
    labels: std::sync::OnceLock<LabelCounts>,
    /// The word edits since `shape` advanced, oldest first: the `any` revision each left, and
    /// the place of its event. At most `WORD_EDITS_KEPT`; `from` is the revision before the
    /// first kept one.
    words: std::collections::VecDeque<(crate::design::memo::Revision, WordEdit)>,
    from: crate::design::memo::Revision,
}

/// The most word edits a book keeps for its readers (`Book::word_edits_since`). A reader
/// that fell further behind makes what it keeps again.
const WORD_EDITS_KEPT: usize = 64;

impl Default for BookRevision {
    fn default() -> Self {
        let any = crate::design::memo::Revised::new(0);
        let from = any.revision();
        Self {
            any,
            shape: crate::design::memo::Revised::new(0),
            made: std::sync::OnceLock::new(),
            labels: std::sync::OnceLock::new(),
            words: std::collections::VecDeque::new(),
            from,
        }
    }
}

impl BookRevision {
    /// Any change but a word edit: the shape is made again at its next read.
    fn advance(&mut self) {
        let next = |n: &mut u64| {
            *n += 1;
            crate::design::memo::Changed::Yes
        };
        self.any.revise(next);
        self.shape.revise(next);
        self.made = std::sync::OnceLock::new();
        self.labels = std::sync::OnceLock::new();
        self.words.clear();
        self.from = self.any.revision();
    }

    /// A word edit of one event: the shape stays.
    fn advance_words(&mut self, edit: WordEdit) {
        self.any.revise(|n| {
            *n += 1;
            crate::design::memo::Changed::Yes
        });
        self.words.push_back((self.any.revision(), edit));
        if self.words.len() > WORD_EDITS_KEPT
            && let Some((dropped, _)) = self.words.pop_front()
        {
            self.from = dropped;
        }
    }

    /// The word edits after `seen`, oldest first; none when `seen` is older than the last
    /// change of the shape or than the kept edits.
    fn words_since(&self, seen: crate::design::memo::Revision) -> Option<Vec<WordEdit>> {
        let after = if seen == self.from {
            0
        } else {
            self.words
                .iter()
                .position(|(revision, _)| *revision == seen)?
                + 1
        };
        Some(
            self.words
                .iter()
                .skip(after)
                .map(|(_, edit)| *edit)
                .collect(),
        )
    }
}

/// One recording suggestion. Its source, key and initial event fields travel together.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedMarker {
    session: Uuid,
    key: String,
    legacy: String,
    marker: Marker,
}

impl RecordedMarker {
    pub fn new(session: Uuid, recording: &str, marker: Marker) -> Self {
        Self {
            session,
            key: marker.key(session, recording),
            legacy: marker.legacy_key(recording),
            marker,
        }
    }

    pub fn marker(&self) -> &Marker {
        &self.marker
    }
}

/// What the book's events give as a whole, made with one walk of them once per change of the
/// book's shape (`Book::shape`), never per frame or per typed letter: each event's start and
/// day, the clock now, each event's place by its id, and each session's events.
#[derive(Debug, PartialEq, Eq)]
pub struct Shape {
    starts: Vec<Option<u64>>,
    days: Vec<u64>,
    now: Option<u64>,
    at: std::collections::HashMap<String, usize>,
    sessions: std::collections::HashMap<Option<Uuid>, Vec<usize>>,
    /// The first event added from each recording suggestion, in story order.
    markers: std::collections::HashMap<String, usize>,
    /// The fights played in each journey, by the journey's id (`Within`).
    fights_in: std::collections::HashMap<String, Vec<usize>>,
}

impl Shape {
    fn new(events: &[Event]) -> Self {
        crate::walks::walked(events.len());
        let (starts, now) = clock_and_now(events);
        let days = starts.iter().copied().map(day_number).collect();
        let mut sessions: std::collections::HashMap<Option<Uuid>, Vec<usize>> =
            std::collections::HashMap::new();
        let mut fights_in: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        let mut markers = std::collections::HashMap::new();
        for (at, event) in events.iter().enumerate() {
            if !event.marker.is_empty() {
                markers.entry(event.marker.clone()).or_insert(at);
            }
            if let Some(within) = &event.within {
                fights_in
                    .entry(within.journey.clone())
                    .or_default()
                    .push(at);
            }
            for session in event.sessions() {
                sessions.entry(session).or_default().push(at);
            }
        }
        Self {
            starts,
            days,
            now,
            at: events
                .iter()
                .enumerate()
                .map(|(at, event)| (event.id.clone(), at))
                .collect(),
            sessions,
            markers,
            fights_in,
        }
    }

    /// The places of the fights played in the journey `journey` (its id), in story order.
    pub fn fights_in(&self, journey: &str) -> &[usize] {
        self.fights_in.get(journey).map_or(&[], Vec::as_slice)
    }

    /// Each event's start on the clock (`clock`).
    pub fn starts(&self) -> &[Option<u64>] {
        &self.starts
    }

    /// Each event's day (`day_numbers`).
    pub fn days(&self) -> &[u64] {
        &self.days
    }

    /// The clock after every event (`clock_now`).
    pub fn now(&self) -> Option<u64> {
        self.now
    }

    /// The places of the events `Event::is_in(session)` holds, in story order.
    pub fn of_session(&self, session: Option<Uuid>) -> &[usize] {
        self.sessions.get(&session).map_or(&[], Vec::as_slice)
    }
}

impl Book {
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn baseline(&self) -> Option<&[u8]> {
        self.baseline.as_deref()
    }

    /// Only a stamp taken before a read can describe its bytes. A stat after a write
    /// could already see another writer's file, so a write gives no stamp.
    fn set_baseline(&mut self, bytes: Option<Vec<u8>>, stamp: Option<Stamp>) {
        self.restoring.clear();
        self.baseline = bytes;
        self.checked = stamp;
        self.revision.advance();
    }

    pub fn open(&mut self, folder: Option<&Path>) {
        let path = folder.map(|folder| folder.join(FILE));
        if self.path == path {
            return;
        }
        // An edit in its pause before saving goes with the file it belongs to.
        self.save();
        if self.unsaved() {
            self.error.get_or_insert_with(|| {
                "Choose what to do with the unsaved timeline before changing folders.".into()
            });
            return;
        }
        // The stores stay: each result is scoped by its file, so another campaign shows none,
        // and coming back shows them again.
        *self = Self {
            path,
            session_links: std::mem::take(&mut self.session_links),
            results: std::mem::take(&mut self.results),
            ..Default::default()
        };
        self.read_now();
    }

    /// A failed press on a stale copy link refreshes only the list of copies.
    /// In particular, never reload the DM's own unsaved events here.
    pub fn missing_copy(&mut self, path: &Path) -> bool {
        if self.duplicate.as_deref() == Some(path) && matches!(path.try_exists(), Ok(false)) {
            self.check_copies(SystemTime::now());
            true
        } else {
            false
        }
    }

    fn check_copies(&mut self, now: SystemTime) {
        self.duplicate = None;
        let Some(path) = &self.path else {
            return;
        };
        let Some(files) = path.parent().and_then(|folder| fs::read_dir(folder).ok()) else {
            self.copies.clear();
            return;
        };
        // Keep only notes still in the folder. A failed read is tried again next time.
        let previous = std::mem::take(&mut self.copies);
        self.copies.reserve(previous.len());
        for file in files.flatten() {
            let other = file.path();
            if other == *path || !splat::content::is_note_file(&other) {
                continue;
            }
            let stamp = settled_stamp(&other, now);
            let copy = match previous.get(&other) {
                Some(&(old, copy)) if Some(old) == stamp => copy,
                _ => {
                    let Ok(bytes) = read_file(&other) else {
                        continue;
                    };
                    std::str::from_utf8(&bytes).is_ok_and(|text| {
                        text.lines()
                            .any(|line| line.starts_with("timeline_version:"))
                    })
                }
            };
            if copy && self.duplicate.is_none() {
                self.duplicate = Some(other.clone());
            }
            if let Some(stamp) = stamp {
                self.copies.insert(other, (stamp, copy));
            }
        }
    }

    /// Retry a failed read. A stale button must never discard a draft.
    pub fn retry_read(&mut self) {
        if self.unreadable().is_some() && !self.unsaved() {
            self.read_now();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reload(&mut self) {
        self.read_now();
    }

    fn read_now(&mut self) {
        let now = SystemTime::now();
        self.check_copies(now);
        let stamp = self
            .path
            .as_deref()
            .and_then(|path| settled_stamp(path, now));
        let read = self.path.as_deref().map(read_file);
        self.load(read, stamp);
    }

    fn load(&mut self, read: Option<std::io::Result<Vec<u8>>>, stamp: Option<Stamp>) {
        self.restoring.clear();
        self.checked = None;
        self.changes += 1;
        self.revision.advance();
        let file = self.file();
        if let Some(read) = &read {
            self.results.reloaded.disk_changed(|undo| {
                undo.file != file
                    || matches!(
                        undo.check(read),
                        Ok(()) | Err(crate::design::results::Cause::Unreadable(_))
                    )
            });
        }
        self.move_edits(EditsMove::Settle);
        self.reordered.clear();
        self.moved_under_edit = None;
        self.merged_outside = false;
        self.error = None;
        self.read = FileRead::Read;
        let Some(read) = read else {
            self.events.clear();
            return;
        };
        match read {
            Ok(bytes) => {
                match checked_timeline(&bytes) {
                    Ok(text) => {
                        let (events, flags) =
                            formats::parse_with_sessions(text, &self.session_links);
                        self.flags = flags;
                        let days = day_numbers(&events);
                        self.link_titles = events
                            .iter()
                            .enumerate()
                            .map(|(at, event)| {
                                (
                                    event.id.clone(),
                                    (event.title.clone(), reference_label(event, days[at])),
                                )
                            })
                            .collect();
                        self.set_saved(events.clone());
                        self.accept_events(events);
                    }
                    Err(error) => {
                        self.events.clear();
                        self.read = FileRead::Malformed(format!(
                            "{FILE} could not be read, so Splat did not change it. {error}"
                        ));
                    }
                }
                self.set_baseline(Some(bytes), stamp);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if self.baseline.is_some() {
                    self.read = FileRead::Gone(format!(
                        "{FILE} is gone from the folder. It may have been moved or renamed. Splat will not start another by itself."
                    ));
                } else {
                    self.events.clear();
                }
            }
            Err(e) => {
                self.events.clear();
                self.read = FileRead::Unreadable(FileFault::read(FILE, &e).message());
            }
        }
        if self.unreadable().is_none() {
            self.resume_pending();
        }
    }

    /// The fight update must find the event in the draft, including after Save again.
    fn resume_pending(&mut self) {
        if let Some(saved) = self.pending_write.take() {
            self.restore_failed_write(saved);
        }
        if let Some((fact, session, played, road)) = self.pending_run.take() {
            self.apply_run(&fact, session, played, road.as_ref());
        }
    }

    /// Note an edit. It saves after a short pause, or at the next `save`. One walk of the
    /// events, once per change: a word edit of one event goes through `edit_event`, which
    /// walks none.
    pub fn touch(&mut self) {
        self.changes += 1;
        self.revision.advance();
        self.noted_edit();
        self.end_acts_that_changed();
        // The days here, not from the shape: a batch of adds makes its shape once, at its
        // next read, not at each add.
        let days = day_numbers(&self.events);
        for (at, day) in days.into_iter().enumerate() {
            self.follow_link_title(at, day);
        }
    }

    /// A word edit of one event (`edit_event`): what `touch` does, for that one event. The
    /// book's shape stays, so no walk of the events.
    fn touch_words(&mut self, edit: WordEdit) {
        let at = edit.at;
        self.changes += 1;
        self.revision.advance_words(edit);
        self.noted_edit();
        // `edit` already ended this event's act. No other event or order changed.
        let day = self.shape().days()[at];
        self.follow_link_title(at, day);
    }

    /// What every edit notes: the book waits for its pause to save, and the results an edit
    /// ends go.
    fn noted_edit(&mut self) {
        self.run_write = false;
        self.merged_outside = false;
        let file = self.file();
        // The DM's next edit ends a refused Undo's answer, as any act does; the result itself
        // then stays only while its event is as the act left it (`end_acts_that_changed`).
        let events = &self.events;
        let shape = &self.revision.made;
        self.results.acts.end_refusals(
            |act| act.owner.file == file,
            |act| {
                let index = shape.get_or_init(|| std::sync::Arc::new(Shape::new(events)));
                act.stands(&file, events, index.at.get(act.id()).map(|&at| &events[at]))
            },
        );
        self.move_edits(EditsMove::Edit);
        self.results.reloaded.owner_changed(&file);
    }

    /// The link words of the event at `at`, on day `day`: a new title keeps the old words, so
    /// the notes' links to it can follow (`renamed_links`).
    fn follow_link_title(&mut self, at: usize, day: u64) {
        let event = &self.events[at];
        let label = reference_label(event, day);
        if let Some((title, old_label)) = self
            .link_titles
            .insert(event.id.clone(), (event.title.clone(), label))
            && title != event.title
        {
            let labels = self.renamed_links.entry(event.id.clone()).or_default();
            if !labels.contains(&old_label) {
                labels.push(old_label);
            }
        }
    }

    /// The book's file: the owner of its kept results.
    pub fn file(&self) -> TimelineFile {
        TimelineFile(self.path.clone().unwrap_or_default())
    }

    /// The owner of an event's results in either view.
    pub fn of_event(&self, id: &str) -> OfEvent {
        OfEvent {
            file: self.file(),
            id: id.to_owned(),
        }
    }

    /// Events from the file, or merged with it, replace the ones in memory.
    fn accept_events(&mut self, events: Vec<Event>) {
        self.changes += 1;
        self.revision.advance();
        self.events = events;
        self.end_acts_that_changed();
    }

    /// An event's last act belongs to its event: any change of that event (in Splat, on any
    /// page, or in the file), its removal, or a change of a move's order ends it
    /// (`EventAct::stands`); another event's change leaves it. Another file's acts stay. One
    /// walk of the events, then one look-up for each act: never a walk for each. While an
    /// Undo reads the file first (`undo_placed`), the acts wait for its check.
    fn end_acts_that_changed(&mut self) {
        if self.results.acts.is_empty() && self.results.removal.is_empty() {
            return;
        }
        let file = self.file();
        let by_id: std::collections::HashMap<&str, &Event> = self
            .events
            .iter()
            .map(|event| (event.id.as_str(), event))
            .collect();
        if !self.results.removal.is_empty() {
            let runs: std::collections::HashSet<_> =
                self.events.iter().filter_map(|e| e.run).collect();
            self.results.removal.source_changed(|gone| {
                gone.file != file
                    || (!by_id.contains_key(gone.event.id.as_str())
                        && !gone.event.run.is_some_and(|run| runs.contains(&run)))
            });
        }
        if self.keep_acts {
            return;
        }
        let events = &self.events;
        self.results
            .acts
            .source_changed(|act| act.stands(&file, events, by_id.get(act.id()).copied()));
    }

    /// Keep the act `what` on the event `id`, as the event is now, with its Undo
    /// (`EventAct`): it replaces the event's older act. Its ticket, for a page that holds the
    /// act's Undo outside the Timeline (Trackers' add).
    fn record_act(&mut self, id: &str, what: Act) -> Option<crate::design::results::Ticket> {
        let at = self.position(id)?;
        Some(self.record_act_at(at, what))
    }

    fn record_act_at(&mut self, at: usize, what: Act) -> crate::design::results::Ticket {
        let event = self.events[at].clone();
        let label = event.label(self.shape().days()[at]);
        let owner = self.of_event(&event.id);
        if matches!(what, Act::Added) {
            self.results
                .latest_add
                .insert(self.file(), event.id.clone());
        }
        self.results.acts.record_ticketed(EventAct {
            row: RowUndo::Pending,
            owner,
            event,
            label,
            what,
        })
    }

    /// Keep the add of `id`, as the event is now, with its Undo (`Act::Added`), in the event's
    /// one slot. Its ticket, for Trackers, which holds the Undo of an add it made.
    pub fn record_added(&mut self, id: &str) -> Option<crate::design::results::Ticket> {
        self.record_act(id, Act::Added)
    }

    /// The version of the events' acts (`Results::revision`): a page that holds an add's ticket
    /// (Trackers) reads it again only when this changed, so an unchanged frame visits no act.
    pub fn acts_revision(&self) -> crate::design::memo::Revision {
        self.results.acts.revision()
    }

    /// A caller can keep a ticket across campaign switches. Only the book owns the result.
    fn added_entry(
        &self,
        ticket: &crate::design::results::Ticket,
    ) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.results
            .acts
            .get_by(ticket)
            .filter(|shown| shown.value().is_added())
    }

    /// Project a caller's add into a footer of the open campaign, with its original ticket.
    pub fn added_view(
        &self,
        ticket: &crate::design::results::Ticket,
    ) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.added_entry(ticket)
            .filter(|shown| shown.value().owner.file == self.file())
    }

    /// The add that `ticket` names, while it stands (no newer act on that event and no change
    /// of it): `Some` with the refusal of its last Undo, if any.
    pub fn added_by(
        &self,
        ticket: &crate::design::results::Ticket,
    ) -> Option<Option<crate::design::results::Refusal>> {
        self.added_entry(ticket)
            .map(|shown| shown.refusal().cloned())
    }

    fn with_act_index<T>(&self, read: impl FnOnce(&ActIndex) -> T) -> T {
        let acts = &self.results.acts;
        let revision = acts.revision();
        let mut memo = self.act_index.borrow_mut();
        let index = memo.get_or(revision, || {
            let mut index = ActIndex::default();
            let file = self.file();
            for (position, shown) in acts.positions(&file.0) {
                let act = shown.value();
                index.events.insert(act.owner.id.clone(), position);
                if act.is_placed() {
                    index.moves.push(position);
                } else if act.is_added() {
                    index.added.get_or_insert_with(|| act.owner.clone());
                    for session in act.event.sessions() {
                        index
                            .sessions
                            .entry(session)
                            .or_insert_with(|| act.owner.clone());
                    }
                }
            }
            index
        });
        read(index)
    }

    pub fn event_act(&self, id: &str) -> Option<crate::design::results::Shown<'_, EventAct>> {
        let position = self.with_act_index(|index| index.events.get(id).copied())?;
        self.results.acts.at_position(position)
    }

    /// The result of an earlier Add is available with its event, or in Older results.
    pub fn latest_add(&self, id: &str) -> bool {
        self.results
            .latest_add
            .get(&self.file())
            .is_some_and(|last| last == id)
    }

    pub fn added_shown(&self) -> Option<OfEvent> {
        self.with_act_index(|index| index.added.clone())
    }

    pub fn added_in(&self, session: Option<Uuid>) -> Option<OfEvent> {
        self.with_act_index(|index| index.sessions.get(&session).cloned())
    }

    /// `Undo add`, pressed on the result its ticket names: the event goes while it is as the add
    /// left it, in the book and in the file (an edit there that Splat has not read yet). Else
    /// the result stays and opens with why, on every page that holds the ticket (Timeline, a
    /// plan, Trackers); the ticket stays for another press. The event's id, when it went.
    pub fn undo_added(&mut self, ticket: &crate::design::results::Ticket) -> Option<String> {
        self.undo_event(ticket, EventAct::is_added)
    }

    /// Move it here changes the fight's memberships. The session footer borrows the event's
    /// result, so a later edit has no second Undo to invalidate.
    pub fn move_run_to_session(
        &mut self,
        run: Uuid,
        session: Uuid,
    ) -> Option<crate::design::results::Ticket> {
        let event = self
            .events
            .iter_mut()
            .find(|event| event.run == Some(run))?;
        let id = event.id.clone();
        let previous = event.move_run_to(session);
        self.touch();
        self.record_act(&id, Act::RunMoved(previous))
    }

    pub fn run_move_view(
        &self,
        ticket: &crate::design::results::Ticket,
    ) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.results.acts.get_by(ticket).filter(|shown| {
            shown.value().owner.file == self.file()
                && matches!(shown.value().what, Act::RunMoved(_))
        })
    }

    pub fn undo_run_move(&mut self, ticket: &crate::design::results::Ticket) -> Option<String> {
        self.undo_event(ticket, |act| matches!(act.what, Act::RunMoved(_)))
    }

    pub fn choice_shown(&self, id: &str) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.event_act(id)
            .filter(|shown| shown.value().choice().is_some())
    }

    pub fn undo_choice(&mut self, ticket: crate::design::results::Ticket) {
        self.undo_event(&ticket, |act| act.choice().is_some());
    }

    fn record_checks(&mut self, id: &str, done: checks::Done) {
        self.record_act(id, Act::Checks(Box::new(done)));
    }

    pub fn checks_done(&self, id: &str) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.event_act(id)
            .filter(|shown| shown.value().checks().is_some())
    }

    pub fn undo_checks(&mut self, ticket: crate::design::results::Ticket) {
        if self
            .undo_event(&ticket, |act| act.checks().is_some())
            .is_some()
        {
            self.save();
        }
    }

    /// Only this path can consume a live event action. Check its identity
    /// before reading the file, and the event and its dependencies afterwards.
    fn undo_event(
        &mut self,
        ticket: &crate::design::results::Ticket,
        accepts: fn(&EventAct) -> bool,
    ) -> Option<String> {
        use crate::design::results::{
            Cause, FailedAct, Fallback, File, Kind, Name, Part, Recovery, Refusal, Step, Thing,
        };
        let file = self.file();
        let act = self.results.acts.get_by(ticket)?.value();
        if act.owner.file != file || !accepts(act) {
            return None;
        }
        let id = act.id().to_owned();
        let unchanged = if act.is_placed() {
            // A move also depends on the order. Take in the whole file, but
            // keep the ticket until its answer has been put on the result.
            self.keep_acts = true;
            let read = self.read_if_changed();
            self.keep_acts = false;
            read && self.unreadable().is_none()
        } else {
            self.event_unchanged_on_disk(&id)
        };
        let row_matches = self
            .results
            .acts
            .get_by(ticket)?
            .value()
            .row
            .matches(self, &id);
        let at = self.position(&id);
        let events = &self.events;
        let result = self.results.acts.undo_or_refuse_kept(ticket, |act| {
            if unchanged && row_matches && act.stands(&file, events, at.map(|i| &events[i])) {
                return Ok(());
            }
            let name = Name::new(act.label.as_str()).unwrap_or(Name::fallback(Fallback::ThisEvent));
            let failed = match act.what {
                Act::Added => FailedAct::NotRemoved {
                    what: Thing::new(Kind::Event, name),
                    from: Name::new(FILE).expect("a file name"),
                },
                Act::Placed { .. } | Act::RunMoved(_) => FailedAct::NotMovedBack {
                    what: Thing::new(Kind::Event, name),
                    within: Name::new(FILE).expect("a file name"),
                },
                Act::Choice(_) | Act::Ruling(..) | Act::Checks(_) => {
                    FailedAct::NotUndone { act: name }
                }
            };
            let cause = if act.is_placed() {
                Cause::ChangedAfter(File::Timeline)
            } else {
                Cause::PartChanged(Part::Event)
            };
            Err(Refusal::new(
                failed,
                cause,
                Recovery::First(Step::Check(File::Timeline)),
            ))
        });
        let Ok((act, ())) = result else {
            self.end_acts_that_changed();
            return None;
        };
        let at = at?;
        if act.is_added() {
            self.restoring
                .insert(id.clone(), formats::RestoreRow::UndoAdd);
        } else if !act.is_placed() {
            act.row.restore(self, &id);
        }
        match act.what {
            Act::Added => {
                // The inverse of Add is not a new Remove action.
                self.events.remove(at);
            }
            Act::Choice(change) => {
                change.reverse().apply(&mut self.events[at]);
            }
            Act::Ruling(restores, order) => {
                self.events[at].restores = restores;
                self.events[at].hp_order = order;
            }
            Act::Checks(done) => done.restore(&mut self.events[at]),
            Act::RunMoved(previous) => self.events[at].restore_run_sessions(previous),
            Act::Placed { from, to, .. } => self.move_event(to, from),
        }
        self.touch();
        Some(id)
    }

    fn text_for(&self, events: &[Event], source: Option<&str>) -> Result<String, String> {
        if let Some(source) = source {
            parse(source)?;
            return self.patch_events(source, events);
        }
        render(events, &self.session_links)
    }

    /// Keep outside-only edits; require a choice only for an item edited on both sides.
    fn merged_events(&self, disk: &str, overwrite: bool) -> Result<Vec<Event>, String> {
        parse(disk)?;
        if !overwrite {
            self.check_undo_rows(disk)?;
        }
        let disk = formats::parse_with_sessions(disk, &self.session_links).0;
        Self::merge(&self.saved_events, &self.events, &disk, overwrite)
    }

    fn merge(
        before: &[Event],
        edited: &[Event],
        disk: &[Event],
        overwrite: bool,
    ) -> Result<Vec<Event>, String> {
        // The reader keeps one event per id. Match each version once, independently
        // of where outside edits have moved it.
        fn index(events: &[Event]) -> std::collections::HashMap<&str, &Event> {
            events.iter().map(|e| (e.id.as_str(), e)).collect()
        }
        let saved = index(before);
        let ours = index(edited);
        let theirs = index(disk);
        for old in before {
            let here = ours.get(old.id.as_str()).copied();
            let there = theirs.get(old.id.as_str()).copied();
            if !overwrite && here != Some(old) && there != Some(old) && here != there {
                return Err("The same timeline item changed on both sides.".into());
            }
        }

        // Only ids present in all three versions can show a move. Keep outside
        // order unless we also moved an event.
        let order = |events: &[Event]| {
            events
                .iter()
                .filter(|e| {
                    saved.contains_key(e.id.as_str())
                        && ours.contains_key(e.id.as_str())
                        && theirs.contains_key(e.id.as_str())
                })
                .map(|e| e.id.clone())
                .collect::<Vec<_>>()
        };
        let baseline_order = order(before);
        let our_order = order(edited);
        let moved = our_order != baseline_order;
        if moved && !overwrite {
            let outside = order(disk);
            if outside != baseline_order && outside != our_order {
                return Err("The timeline order changed on both sides.".into());
            }
        }

        // A new event goes after the nearest preceding event still on disk.
        // Gather each run of additions before emitting the order, so neither
        // a long run of removals nor a run of insertions shifts the whole list.
        let mut additions = std::collections::HashMap::<Option<&str>, Vec<&Event>>::new();
        let mut after = None;
        for event in edited {
            if theirs.contains_key(event.id.as_str()) {
                after = Some(event.id.as_str());
            } else if saved.get(event.id.as_str()).copied() != Some(event) {
                additions.entry(after).or_default().push(event);
            }
        }
        let mut story = additions.remove(&None).unwrap_or_default();
        for event in disk {
            let id = event.id.as_str();
            if saved.contains_key(id) && !ours.contains_key(id) {
                continue;
            }
            story.push(event);
            if let Some(added) = additions.remove(&Some(id)) {
                story.extend(added);
            }
        }
        if moved {
            // Leave outside-only additions in their slots in the merged story.
            let mut ordered = edited.iter().filter(|event| {
                theirs.contains_key(event.id.as_str())
                    || saved.get(event.id.as_str()).copied() != Some(*event)
            });
            for event in &mut story {
                if ours.contains_key(event.id.as_str()) {
                    *event = ordered.next().expect("one slot per kept event");
                }
            }
        }

        Ok(story
            .into_iter()
            .map(|event| {
                let id = event.id.as_str();
                let old = saved.get(id).copied();
                let Some(ours) = ours.get(id).copied().filter(|e| Some(*e) != old) else {
                    return theirs[id].clone();
                };
                let mut updated = ours.clone();
                if overwrite
                    && old.is_some_and(|old| old.extra == ours.extra)
                    && let Some(theirs) = theirs.get(id)
                {
                    updated.extra.clone_from(&theirs.extra);
                }
                updated
            })
            .collect())
    }

    fn restore_failed_write(&mut self, saved: FailedWrite<Event>) {
        // Only the in-memory view takes our side. The file and its read baseline stay
        // untouched until the DM retries, chooses a version or reloads.
        let merge = |overwrite| Self::merge(&saved.before, &saved.edited, &self.events, overwrite);
        let (events, retry) = match merge(saved.retry.is_none()) {
            Ok(events) => (events, saved.retry),
            Err(_) => (
                merge(true).expect("overwrite resolves overlapping edits"),
                None,
            ),
        };
        if events != self.events {
            self.accept_events(events);
            self.move_edits(if retry.is_some() {
                EditsMove::Requested
            } else {
                EditsMove::Conflict
            });
            self.reordered = saved.reordered;
            self.error = retry.map(SaveError::from);
            self.run_write = saved.run_write;
        }
    }

    fn recover_failed_edits(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        // A campaign has one Timeline. Its session folder can move while Splat is closed.
        let (failure, failure_work) = drafts.claim::<FailedWrite<Event>>(
            &self.draft_editor,
            splat_content::recovery::Kind::TIMELINE_FAILED,
        );
        if let Some(saved) = failure_work {
            if self.unreadable().is_some() {
                failure.unchanged(drafts);
                self.pending_write = Some(saved);
                return;
            }
            self.restore_failed_write(saved);
        }
        if self.unreadable().is_some() {
            failure.unchanged(drafts);
            return;
        }
        if !self.not_saved() {
            self.failed_rows = None;
            failure.resolved(drafts);
            return;
        }

        let revision = self.revision();
        // Restore to a missing file starts from no events, even if Book remembers the
        // last file the DM saw there.
        let before: &[Event] = if self.baseline.is_some() {
            &self.saved_events
        } else {
            &[]
        };
        if self
            .failed_rows
            .as_ref()
            .is_some_and(|rows| rows.revision == revision)
            && failure.is_open(drafts)
        {
            failure.unchanged(drafts);
            return;
        }
        let changed = match self.failed_rows.take() {
            Some(mut rows) if let Some(edits) = self.word_edits_since(rows.revision) => {
                if let Some(changed) = &mut rows.changed {
                    changed.extend(edits.into_iter().map(|edit| edit.at));
                }
                rows.changed
            }
            _ => self
                .events
                .iter()
                .map(|e| &e.id)
                .eq(before.iter().map(|e| &e.id))
                .then(|| {
                    self.events
                        .iter()
                        .zip(before)
                        .enumerate()
                        .filter_map(|(at, (mine, old))| (mine != old).then_some(at))
                        .collect()
                }),
        };
        let rows = FailedRows { revision, changed };
        failure.update(
            drafts,
            FailedWrite {
                before: rows.pick(before),
                edited: rows.pick(&self.events),
                reordered: self.reordered.clone(),
                retry: self.retry_message().map(str::to_owned),
                run_write: self.run_write,
            },
        );
        self.failed_rows = Some(rows);
    }

    pub fn conflict_comparison(&self) -> Result<Compared, String> {
        let path = self.path.as_ref().ok_or("No campaign is open.")?;
        let disk = fs::read_to_string(path).map_err(|e| FileFault::read(FILE, &e).message())?;
        let (_, draft) = self.overwrite_draft(&disk)?;
        Ok(Compared {
            revision: self.revision(),
            draft: draft.into(),
            disk: disk.into(),
        })
    }

    /// Both the comparison and the write preserve outside-only edits and comments.
    fn overwrite_draft(&self, disk: &str) -> Result<(Vec<Event>, String), String> {
        let events = self.merged_events(disk, true)?;
        let draft = formats::patch(disk, &events, &self.session_links, false)?;
        Ok((events, draft))
    }

    /// Autosave, explicit save and both repairs report a refused write the same way.
    fn write(&mut self, compared: Option<&Compared>) {
        if let Err(mut error) = self.try_write(compared) {
            error.message.insert_str(0, "The timeline was not saved. ");
            self.error = Some(error);
        }
    }

    fn try_write(&mut self, compared: Option<&Compared>) -> Result<(), SaveError> {
        let path = &self.path.clone().ok_or("No campaign is open.")?;
        let current = fs::read(path).ok();
        // The conditional write below checks this same read. In particular a
        // change after comparison cannot silently become the new baseline.
        if let Some(shown) = compared {
            if current.as_deref() != Some(shown.disk.as_bytes()) {
                return Err("Timeline.md changed again on disk. Compare it before saving.".into());
            }
            let (merged, draft) = self.overwrite_draft(&shown.disk)?;
            if draft != shown.draft.as_ref() {
                return Err("The draft changed. Compare it again before saving.".into());
            }
            self.accept_events(merged);
            self.set_baseline(current.clone(), None);
            self.run_write = false;
        }
        let outside = current != self.baseline;
        let mut events = self.events.clone();
        if outside {
            let disk = current
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok());
            if let Some(disk) = disk.filter(|text| formats::is_v2(text)) {
                events = self
                    .merged_events(disk, false)
                    .inspect_err(|_| self.move_edits(EditsMove::Conflict))?;
            } else {
                self.move_edits(EditsMove::Conflict);
                return Err("Timeline.md changed on disk. Compare it before saving.".into());
            }
        }
        let source = current
            .as_deref()
            .map(std::str::from_utf8)
            .transpose()
            .map_err(|e| e.to_string())?;
        let text = match compared {
            Some(shown) => shown.draft.to_string(),
            None => self.text_for(&events, source)?,
        };
        let parent = path.parent().ok_or("Invalid timeline location.")?;
        if !parent.is_dir() {
            return Err(SaveError {
                cause: "Session folder not found",
                message: format!(
                    "Session folder is gone: {}. Edit the session folder in Session.",
                    parent.display()
                ),
            });
        }
        // The one conditional write: it checks the very file it replaces (`file_batch`).
        use splat_campaign::file_batch::{Written, write};
        let unsynced = match write(path, current.as_deref(), text.as_bytes()) {
            Written::Done(()) => None,
            // On disk: the baseline below moves, then the fault is shown.
            outcome @ Written::Unsynced(..) => outcome.words(path).map(|message| SaveError {
                cause: "Save not confirmed",
                message,
            }),
            Written::Refused(refusal) => {
                if let Some(fault) = refusal.fault(path) {
                    return Err(SaveError {
                        cause: fault.cause(),
                        message: fault.message(),
                    });
                }
                // A changed or newly occupied path needs a choice, not a retry.
                self.move_edits(EditsMove::Conflict);
                return Err("Timeline.md changed again on disk. Compare it before saving.".into());
            }
            outcome @ Written::NotRestored { .. } => {
                self.move_edits(EditsMove::Conflict);
                return Err(outcome.words(path).unwrap_or_default().into());
            }
        };
        self.rows_written(source, &text);
        self.flags = formats::parse_with_sessions(&text, &self.session_links).1;
        self.set_baseline(Some(text.into_bytes()), None);
        self.accept_events(events);
        self.set_saved(self.events.clone());
        self.merged_outside = outside;
        self.move_edits(if unsynced.is_some() {
            EditsMove::Unconfirmed
        } else {
            EditsMove::Settle
        });
        self.run_write = false;
        self.reordered.clear();
        self.moved_under_edit = None;
        // A folder the system did not confirm shows as the book's error, and the write waits for
        // a retry (`Unconfirmed`), which writes the same bytes again.
        self.error = unsynced;
        Ok(())
    }

    /// A conflict needs a choice. A failed write waits for the DM's retry.
    fn deadline(&self) -> Option<Duration> {
        match self.edits {
            Edits::Waiting(timer) if self.error.is_none() => Some(timer.due),
            _ => None,
        }
    }

    /// Make now the save the autosave timer would make, without its wait: a
    /// test's capture shows what the DM sees once the timer has run.
    pub fn save_pending(&mut self) {
        if self.deadline().is_some() {
            self.save();
        }
    }

    pub fn save(&mut self) {
        if !matches!(self.edits, Edits::Waiting(_))
            || self.unreadable().is_some()
            || self.path.is_none()
        {
            return;
        }
        self.write(None);
    }

    /// `Try to save again`, after a failed or unconfirmed write: the write that waits for it
    /// (`Edits::Waiting`) is made now.
    pub fn retry_save(&mut self) {
        self.error = None;
        self.save();
    }

    /// An edit typed against an older version of an event meets a newer one from the file:
    /// saving waits for the DM's choice, as for any edit made on both sides.
    pub fn edited_over_disk(&mut self) {
        self.touch();
        self.move_edits(EditsMove::Conflict);
    }

    /// An earlier comparison cannot authorize a later draft or another campaign.
    pub fn overwrite(&mut self, PendingOverwrite(shown): PendingOverwrite) {
        if self.conflict() && self.revision() == shown.revision {
            self.write(Some(&shown));
        }
    }

    /// The file went, and the DM keeps these events: they go where it was.
    pub fn save_again(&mut self) {
        if !self.gone() {
            return;
        }
        self.read = FileRead::Read;
        self.set_baseline(None, None);
        self.resume_pending();
        // The restore waits until it is written: a failed one stays for the DM's retry (`save`).
        self.move_edits(EditsMove::Requested);
        self.write(None);
    }

    /// An edit is waiting for its pause before it saves.
    pub fn unsaved(&self) -> bool {
        self.edits != Edits::Saved
    }

    /// The file changed on disk under the edits: saving stops until the DM chooses. A conflict
    /// is always an edit not saved (`unsaved`, `not_saved`).
    pub fn conflict(&self) -> bool {
        self.edits == Edits::Conflict
    }

    /// The one way the save state moves.
    fn move_edits(&mut self, step: EditsMove) {
        self.edits = self.edits.after(step);
    }

    /// The count of edits, reads and writes so far. The events are as they were while it stays.
    /// What a `Memo` keys the events and the file's bytes by.
    pub fn revision(&self) -> crate::design::memo::Revision {
        self.revision.any.revision()
    }

    /// The revision of the book's shape: it moves with `revision`, except at a word edit of
    /// one event (`edit_event`). What is made from the events' order, kinds, lengths, runs and
    /// sessions keys by it.
    pub fn shape_revision(&self) -> crate::design::memo::Revision {
        self.revision.shape.revision()
    }

    /// The word edits after `seen` (a `revision`), oldest first, each with the readers it
    /// changed (`WordEdit`): then nothing else changed since. None when anything else changed,
    /// or `seen` is too old: then a reader makes what it keeps again.
    pub fn word_edits_since(&self, seen: crate::design::memo::Revision) -> Option<Vec<WordEdit>> {
        self.revision.words_since(seen)
    }

    /// The events' days, starts, places and sessions (`Shape`): made at the first read after
    /// the shape changed, then read in O(1).
    pub fn shape(&self) -> std::sync::Arc<Shape> {
        let shape = self
            .revision
            .made
            .get_or_init(|| std::sync::Arc::new(Shape::new(&self.events)));
        // Each change of the events moves the revision, which drops the kept shape; a change
        // that did not would show here, and the shape is made for this read alone.
        if shape.days.len() == self.events.len() {
            shape.clone()
        } else {
            debug_assert!(false, "the events changed without a new revision");
            std::sync::Arc::new(Shape::new(&self.events))
        }
    }

    /// The place of the event `id`, by a look-up.
    pub fn position(&self, id: &str) -> Option<usize> {
        self.shape()
            .at
            .get(id)
            .copied()
            .filter(|&at| self.events.get(at).is_some_and(|event| event.id == id))
    }

    /// An input owns its history, but a late change is valid only for the
    /// same file, event and words. The duration draft is shared by both views.
    pub fn replace_text(
        &mut self,
        owner: &OfEvent,
        field: EventText,
        before: &str,
        after: &str,
    ) -> bool {
        let Some(at) = self
            .position(&owner.id)
            .filter(|_| owner.file == self.file())
        else {
            return false;
        };
        let event = &self.events[at];
        if matches!(field, EventText::Duration) && checks::shown(event) {
            if self.length.words(event) != before {
                return false;
            }
            self.length.type_words(event, after);
            return true;
        }
        if field.value(&mut self.events[at]) != before {
            return false;
        }
        self.edit(&owner.id, |event| after.clone_into(field.value(event)))
    }

    pub fn choose(&mut self, owner: &OfEvent, change: EventChoice) {
        let Some(at) = self
            .position(&owner.id)
            .filter(|_| owner.file == self.file())
        else {
            return;
        };
        if change.apply(&mut self.events[at]) {
            self.touch();
            self.record_act(&owner.id, Act::Choice(change));
        }
    }

    /// Change the event `id` with `edit`, as one field of its form: the one path of a form's
    /// edit. A change of its words alone (title, place, notes, result) is a word edit: the
    /// book's shape stays, and only this event's own records follow (`touch_words`). Any other
    /// change touches the book. The event's Place after result ends: an edit is the next act
    /// on it. False when the event is gone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn edit_event(&mut self, id: &str, edit: impl FnOnce(&mut Event)) -> bool {
        self.edit(id, edit)
    }

    fn edit(&mut self, id: &str, edit: impl FnOnce(&mut Event)) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let before = self.events[at].clone();
        edit(&mut self.events[at]);
        let after = &self.events[at];
        if *after == before {
            return true;
        }
        // An edit is the next act on the event: its last act ends.
        self.results.acts.owner_changed(&self.of_event(id));
        if words_only(&before, after) {
            let title = before.title != after.title;
            if title {
                self.names.forget();
            }
            if (title || before.result != after.result)
                && let Some(labels) = self.revision.labels.get_mut()
                && let Some(shape) = self.revision.made.get()
            {
                let day = shape.days[at];
                for key in label_keys(&before, day) {
                    if let std::collections::hash_map::Entry::Occupied(mut count) =
                        labels.entry(key)
                    {
                        *count.get_mut() -= 1;
                        if *count.get() == 0 {
                            count.remove();
                        }
                    }
                }
                for key in label_keys(after, day) {
                    *labels.entry(key).or_default() += 1;
                }
            }
            self.touch_words(WordEdit {
                at,
                road: title && after.kind == Kind::Travel,
                carry: CarryInput::of(&before) != CarryInput::of(after),
            });
        } else {
            self.touch();
        }
        true
    }

    /// The events, in their order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The events, to change: the book's revision moves first, so nothing kept by it (each
    /// run's events, a page's read of them) stays with the old events.
    pub fn events_mut(&mut self) -> &mut Vec<Event> {
        self.changes += 1;
        self.revision.advance();
        &mut self.events
    }

    /// The events with each run's looked up (issue #1048). The index is made from these
    /// events, again only when they can have changed (`revision`), so the two always match.
    pub fn run_events(&mut self) -> RunEvents<'_> {
        // A run is in the shape: a word edit keeps the index.
        let revision = self.shape_revision();
        let events = &self.events;
        RunEvents {
            events,
            by_run: self.by_run.get_or(revision, || EventsByRun::new(events)),
        }
    }

    /// The events' name index when it is made for the events now; `None` else. O(1): a draw
    /// reads it, and only the link picker's search makes it (`event_names`).
    pub fn event_names_made(&self) -> Option<std::sync::Arc<EventNames>> {
        self.names.get(self.shape_revision()).cloned()
    }

    /// A new index only after a change to the shape or a title (`edit_event`).
    pub fn event_names(&mut self) -> std::sync::Arc<EventNames> {
        let revision = self.shape_revision();
        let events = &self.events;
        self.names
            .get_or(revision, || std::sync::Arc::new(EventNames::new(events)))
            .clone()
    }

    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// The event `id` has words or a place that wait for the save: the one answer for its
    /// list row's mark, its title's mark and its save word (issue #1155). Only edits to this
    /// event count. Look-ups by its id, never a walk of the events.
    pub fn event_unsaved(&self, id: &str) -> bool {
        self.length.pending(id)
            || self.unsaved()
                && (self.reordered.contains(id)
                    || self.position(id).map(|at| &self.events[at])
                        != self.saved_at.get(id).map(|&at| &self.saved_events[at]))
    }

    /// The saved events are now `events`, with their places by id (`event_unsaved`).
    fn set_saved(&mut self, events: Vec<Event>) {
        self.saved_at = events
            .iter()
            .enumerate()
            .map(|(at, event)| (event.id.clone(), at))
            .collect();
        self.saved_events = events;
    }

    /// Read the replacement before giving up the draft. If the file is missing or
    /// damaged, the comparison keeps showing the fault and the draft stays open.
    pub fn reload_keeping_undo(&mut self) {
        let Some(Ok(loaded)) = self.path.as_deref().map(read_file) else {
            return;
        };
        if checked_timeline(&loaded).is_err() {
            return;
        }
        let discarded = FailedWrite {
            before: std::mem::take(&mut self.saved_events),
            edited: std::mem::take(&mut self.events),
            reordered: std::mem::take(&mut self.reordered),
            retry: None,
            run_write: false,
        };
        self.check_copies(SystemTime::now());
        self.load(Some(Ok(loaded.clone())), None);
        self.results.reloaded.record(Reloaded {
            file: self.file(),
            loaded,
            discarded,
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dropped(&self) -> Option<usize> {
        self.results
            .reloaded
            .get(&self.file())
            .map(|shown| shown.value().count())
    }

    /// Undo recovers a draft through the same merge as reopening after a crash.
    /// It never authorizes a write. Outside-only edits belong to both versions.
    pub fn undo_reload(&mut self, ticket: crate::design::results::Ticket) {
        use crate::design::results::{FailedAct, File, Recovery, Refusal, Step};
        let file = self.file();
        let Some(shown) = self.results.reloaded.get_by(&ticket) else {
            return;
        };
        if shown.value().file != file {
            return;
        }
        let restored = self.results.reloaded.undo_or_refuse(ticket, |undo| {
            let Err(cause) = undo.check(&read_file(&file.0)) else {
                return Ok(());
            };
            Err(Refusal::new(
                FailedAct::NothingPutBack,
                cause,
                Recovery::First(Step::Check(File::Timeline)),
            ))
        });
        if let Ok((undo, ())) = restored {
            self.restore_failed_write(undo.discarded);
            if self.conflict() {
                self.touch();
            }
        }
    }

    pub fn attention_status(&self) -> Option<crate::design::Status<'static>> {
        self.not_saved().then(|| crate::design::Status {
            icon: if self.conflict() {
                icons::WARN
            } else {
                icons::ERROR
            },
            word: if self.conflict() {
                "Timeline changed on disk"
            } else {
                "Timeline not saved"
            },
            color: if self.conflict() {
                crate::design::colors().document.external
            } else {
                crate::design::colors().document.invalid
            },
        })
    }

    /// The rail's short words for `attention_status`, as the notes have `Notes changed`: the
    /// rail's column holds them whole; the whole words are its hover.
    pub fn rail_word(&self) -> &'static str {
        if self.conflict() {
            "Timeline changed"
        } else {
            "Timeline not saved"
        }
    }

    /// A conflict waits for a choice, even when a failed write found it.
    pub fn retry_message(&self) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|_| !self.conflict())
            .map(|error| error.message.as_str())
    }

    /// Why this event is not in `Timeline.md`, in the words the Timeline page shows, or none.
    pub fn event_not_saved(&self, id: &str) -> Option<String> {
        if !self.not_saved() || !self.event_unsaved(id) {
            return None;
        }
        Some(
            self.retry_message()
                .unwrap_or("Timeline changed on disk.")
                .to_owned(),
        )
    }

    /// Why the file cannot be read, or that it went: the book then saves nothing by itself.
    pub fn unreadable(&self) -> Option<&str> {
        match &self.read {
            FileRead::Read => None,
            FileRead::Malformed(why) | FileRead::Unreadable(why) | FileRead::Gone(why) => Some(why),
        }
    }

    /// The file was here, and it is gone (`unreadable` says so).
    pub fn gone(&self) -> bool {
        matches!(self.read, FileRead::Gone(_))
    }

    pub fn not_saved(&self) -> bool {
        match self.edits {
            Edits::Saved => false,
            Edits::Waiting(_) => self.error.is_some(),
            Edits::Conflict => true,
        }
    }

    pub fn poll(&mut self, ctx: &StateContext) {
        let now = splat_design::frame_clock::now();
        if let Some(due) = self.deadline() {
            let time = Duration::from_secs_f64(now.max(0.0));
            if due > time {
                ctx.request_repaint_after(due - time);
            } else {
                self.save();
            }
        }
        if self
            .last_check
            .is_none_or(|at| now - at >= CHECK_DISK_EVERY.as_secs_f64())
        {
            self.last_check = Some(now);
            self.poll_files(SystemTime::now());
        }
    }

    fn poll_files(&mut self, now: SystemTime) {
        // A dirty or conflicted book still follows the folder's other timeline file.
        self.check_copies(now);
        if !self.unsaved() {
            self.follow_file(Some(now));
        }
    }

    /// An act that needs the newest events checks the bytes, even if the stamp is unchanged.
    /// An edit waiting for its pause is newer, so the file is not read over it: false says
    /// that the file changed under that edit and the events may lack what it holds.
    pub fn read_if_changed(&mut self) -> bool {
        if self.unsaved() {
            return self.check_under_edit();
        }
        self.check_copies(SystemTime::now());
        self.follow_file(None);
        true
    }

    fn follow_file(&mut self, poll: Option<SystemTime>) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let stamp = poll.and_then(|now| settled_stamp(path, now));
        if stamp.is_some() && stamp == self.checked {
            return;
        }
        let current = read_file(path);
        match &current {
            Ok(bytes)
                if self.baseline.as_ref() == Some(bytes)
                    && matches!(self.read, FileRead::Read | FileRead::Malformed(_)) =>
            {
                if poll.is_some() {
                    self.checked = stamp;
                }
                return;
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && (self.gone()
                        || (self.baseline.is_none() && self.unreadable().is_none())) =>
            {
                return;
            }
            _ => {}
        }
        // When a file returns, even with the old bytes, try it and any waiting run again.
        self.load(Some(current), stamp);
    }

    /// While an edit waits for its pause: does the file still hold what Splat last read? When
    /// it changed or cannot be read, `moved_under_edit` says so, and the events are the draft's.
    fn check_under_edit(&mut self) -> bool {
        let read = self.path.as_ref().map(fs::read);
        let same = read.as_ref().and_then(|bytes| bytes.as_ref().ok()) == self.baseline.as_ref();
        self.moved_under_edit = match read {
            _ if same => None,
            Some(Err(error)) if error.kind() != std::io::ErrorKind::NotFound => {
                Some(FileFault::read(FILE, &error).message())
            }
            _ => Some(CHANGED_UNDER_DRAFT.to_owned()),
        };
        same
    }

    /// Add after the session's last event, or at the end. A rest found in an old recording
    /// belongs with its session, not after what happened since.
    /// Where a new event of this session goes: after the session's last event.
    fn session_end(&self, session: Option<Uuid>) -> usize {
        session
            .and_then(|session| {
                self.events
                    .iter()
                    .rposition(|event| event.own_session() == Some(session))
            })
            .map_or(self.events.len(), |index| index + 1)
    }

    /// The events as `Timeline.md` holds them on disk now, when it can be read.
    pub fn on_disk(&self) -> Option<Vec<Event>> {
        let text = fs::read_to_string(self.path.as_ref()?).ok()?;
        self.disk_events(&text)
    }

    fn disk_events(&self, text: &str) -> Option<Vec<Event>> {
        parse(text).ok()?;
        Some(formats::parse_with_sessions(text, &self.session_links).0)
    }

    /// Before an Undo, check the event against the last read or save, even during a pending
    /// local edit. A change to another event is safe. A missing file is safe only before
    /// the first save. A book with no path is in memory only.
    pub fn event_unchanged_on_disk(&self, id: &str) -> bool {
        self.check_event_on_disk(id).unwrap_or(false)
    }

    /// A linked file's Undo must distinguish a failed read from a changed event.
    pub fn check_event_on_disk(&self, id: &str) -> Result<bool, String> {
        self.unchanged_on_disk(id, |_| true)
    }

    /// Check for a second event for a removed run in the very
    /// same read. There is no need to read or parse again if the bytes match.
    fn unchanged_on_disk(
        &self,
        id: &str,
        also: impl FnOnce(&[Event]) -> bool,
    ) -> Result<bool, String> {
        let Some(path) = self.path() else {
            return Ok(true);
        };
        match &self.read {
            FileRead::Read => {}
            FileRead::Unreadable(why) => return Err(why.clone()),
            FileRead::Gone(_) | FileRead::Malformed(_) => return Ok(false),
        }
        let bytes = match read_file(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(self.baseline.is_none());
            }
            Err(error) => return Err(FileFault::read(FILE, &error).message()),
        };
        if self.baseline() == Some(bytes.as_slice()) {
            return Ok(true);
        }
        let saved = self.saved_at.get(id).map(|&at| &self.saved_events[at]);
        let original = self
            .baseline()
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| formats::original_row(text, id));
        Ok(std::str::from_utf8(&bytes)
            .ok()
            .filter(|text| formats::original_row(text, id) == original)
            .and_then(|text| self.disk_events(text))
            .is_some_and(|events| {
                events.iter().find(|event| event.id == id) == saved && also(&events)
            }))
    }

    /// A run's fight that was placed in a journey goes after its session's last event, as any
    /// fight does, and is saved: its check changed in the merge of the save that placed it.
    pub fn leave_journey(&mut self, run: Uuid) {
        let Some(from) = self.events.iter().position(|event| event.run == Some(run)) else {
            return;
        };
        let mut event = self.events.remove(from);
        event.within = None;
        let at = self.session_end(event.own_session());
        self.events.insert(at, event);
        self.touch();
        self.save();
    }

    /// Start the clock before existing entries without moving any of them.
    pub fn start_clock(&mut self, session: Option<Uuid>) -> Option<String> {
        if self.events.is_empty() || self.shape().now().is_some() {
            return None;
        }
        Some(self.add_at(0, Event::new(new_id(), Kind::Day, session)))
    }

    pub fn add(&mut self, kind: Kind, session: Option<Uuid>) -> String {
        self.add_at(
            self.session_end(session),
            Event::new(new_id(), kind, session),
        )
    }

    /// Record a separate rest immediately after the linked fight, in its starting session.
    pub fn rest_after_fight(&mut self, owner: &OfEvent) -> Option<String> {
        let at = self
            .position(&owner.id)
            .filter(|_| owner.file == self.file())?;
        let fight = &self.events[at];
        fight.run?;
        Some(self.add_at(
            at + 1,
            Event::new(new_id(), Kind::LongRest, fight.own_session()),
        ))
    }

    fn add_at(&mut self, at: usize, event: Event) -> String {
        let id = event.id.clone();
        self.events.insert(at, event);
        self.touch();
        id
    }

    /// A live party rest always counts for starting HP. Recorded events use `add`
    /// and affect starting HP only if the DM chooses to count them.
    pub fn add_long_rest(&mut self, session: Uuid) -> String {
        let mut event = Event::new(new_id(), Kind::LongRest, Some(session));
        event.restores = true;
        event.played_order = self.next_order();
        self.add_at(self.session_end(Some(session)), event)
    }

    pub fn set_restores(&mut self, id: &str, restores: bool) {
        let order = self.next_order();
        let Some(event) = self
            .event_mut(id)
            .filter(|event| event.kind == Kind::LongRest)
        else {
            return;
        };
        if event.restores == restores || (restores && event.own_session().is_none()) {
            return;
        }
        let before = (event.restores, event.hp_order);
        event.restores = restores;
        // Counting a historical rest sets starting HP for its session. It never
        // becomes a live rest. An existing ruling keeps its place across toggles.
        if restores && event.starting_hp_order() == 0 {
            event.hp_order = order;
        }
        self.touch();
        self.record_act(id, Act::Ruling(before.0, before.1));
    }

    pub fn ruling_shown(&self, id: &str) -> Option<crate::design::results::Shown<'_, EventAct>> {
        self.event_act(id).filter(|shown| {
            shown.value().is_ruling()
                && self
                    .position(id)
                    .is_some_and(|at| self.events[at] == *shown.value().event())
        })
    }

    fn can_put_back<T>(current: Option<T>) -> Result<T, crate::design::results::Refusal> {
        use crate::design::results::{Cause, FailedAct, File, Part, Recovery, Refusal, Step};
        current.ok_or_else(|| {
            Refusal::new(
                FailedAct::NothingPutBack,
                Cause::PartChanged(Part::Event),
                Recovery::First(Step::Check(File::Timeline)),
            )
        })
    }

    /// `Undo ruling`, pressed on the result its ticket names: the rest as it was, while it is
    /// still as the ruling left it.
    pub fn undo_restores(&mut self, ticket: crate::design::results::Ticket) {
        self.undo_event(&ticket, EventAct::is_ruling);
    }

    /// Put event `id` where `place` says: first, or straight after another. The list is the
    /// story's order. Refused with its reason, and nothing moves, when either event is gone (a
    /// sync removed it) or the event would go after itself.
    pub fn place_with_undo(&mut self, id: &str, place: &Place) -> Result<(), &'static str> {
        let Some(index) = self.events.iter().position(|event| event.id == id) else {
            return Err("This event is no longer in the timeline. Nothing moved.");
        };
        let at = match place {
            Place::Start => 0,
            Place::After(after) if after == id => {
                return Err("An event cannot go after itself. Nothing moved.");
            }
            Place::After(after) => {
                let Some(before) = self.events.iter().position(|event| event.id == *after) else {
                    return Err("That event is no longer in the timeline. Nothing moved.");
                };
                // Its place once the moved event is out of the list, then one on.
                if before < index { before + 1 } else { before }
            }
        };
        if at != index {
            self.move_event(index, at);
            self.touch();
            self.record_act(
                id,
                Act::Placed {
                    from: index,
                    to: at,
                    after: self.story_order(),
                },
            );
        }
        Ok(())
    }

    fn move_event(&mut self, from: usize, to: usize) {
        let event = self.events.remove(from);
        self.reordered.insert(event.id.clone());
        self.events.insert(to, event);
    }

    /// The events' ids in story order.
    pub fn story_order(&self) -> std::rc::Rc<[String]> {
        self.events.iter().map(|event| event.id.clone()).collect()
    }

    /// The Place after results of this book's file, newest first, to show (`Act::Placed`). A
    /// move ends every older one, as it changes the order they left.
    pub fn placed_shown(
        &self,
    ) -> impl Iterator<Item = crate::design::results::Shown<'_, EventAct>> {
        let moves = self.with_act_index(|index| index.moves.clone());
        moves
            .into_iter()
            .filter_map(|position| self.results.acts.at_position(position))
    }

    /// `Undo move` of a Place after, pressed on the result its ticket names. First the book
    /// follows the file, by the poll's own path (`read_if_changed`); then the story order
    /// before the move comes back only while the file holds what Splat read
    /// and the order is the one the move left. Else the result stays and says why. The event's
    /// id, when it moved back.
    pub fn undo_placed(&mut self, ticket: crate::design::results::Ticket) -> Option<String> {
        self.undo_event(&ticket, EventAct::is_placed)
    }

    /// One press and one step of undo, not a dialog.
    pub fn remove(&mut self, id: &str) {
        self.remove_linked(id, Vec::new(), false);
    }

    /// A gap can hold several deleted neighbours. On Delete follow them forward to
    /// remember the immediate predecessor. On Undo follow them back to a visible row.
    /// A refused Undo can still have a result after sync put the row back.
    fn through_removed<'a>(
        &'a self,
        mut at: Option<&'a str>,
        link: impl Fn(&'a Removal) -> (Option<&'a str>, Option<&'a str>),
    ) -> Option<&'a str> {
        let mut links: std::collections::HashMap<_, _> = self
            .removals()
            .filter(|gone| self.position(&gone.event.id).is_none())
            .map(link)
            .collect();
        while let Some(next) = links.remove(&at) {
            at = next;
        }
        at
    }

    pub fn remove_linked(&mut self, id: &str, mentions: Vec<(Uuid, String)>, reopen: bool) {
        if let Some(index) = self.position(id) {
            let label = self.events[index].label(self.shape().days()[index]);
            let previous = index.checked_sub(1).map(|at| self.events[at].id.as_str());
            let after = self
                .through_removed(previous, |gone| {
                    (gone.after.as_deref(), Some(gone.event.id.as_str()))
                })
                .map(str::to_owned);
            let event = self.events.remove(index);
            self.touch();
            let removal = Removal {
                row: RowUndo::Pending,
                file: self.file(),
                action: REMOVAL_ACTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                index,
                after,
                before: self.events.get(index).map(|next| next.id.clone()),
                reopen,
                event,
                label,
                mentions,
            };
            self.results.removal.record(removal);
        }
    }

    pub fn removals(&self) -> impl Iterator<Item = &Removal> {
        self.results
            .removal
            .newest_first(self.path().unwrap_or_else(|| Path::new("")))
            .map(|shown| shown.value())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn removed(&self) -> Option<&str> {
        self.removals().next().map(Removal::label)
    }

    /// The event goes back after the event that was before it, so edits in other sessions since
    /// do not move it. An event that came back another way is not added twice.
    pub fn undo_remove(&mut self, ticket: crate::design::results::Ticket) -> Option<String> {
        let shown = self.results.removal.get_by(&ticket)?;
        let gone = shown.value();
        if gone.file != self.file() {
            return None;
        }
        let id = gone.event.id.clone();
        let current = self.position(&id).is_none()
            && gone.row.matches(self, &id)
            && !gone
                .event
                .run
                .is_some_and(|run| self.events.iter().any(|event| event.run == Some(run)))
            && self
                .unchanged_on_disk(&id, |disk| {
                    !gone.event.run.is_some_and(|run| {
                        disk.iter()
                            .any(|event| event.id != id && event.run == Some(run))
                    })
                })
                .unwrap_or(false);
        let (removal, ()) = self
            .results
            .removal
            .undo_or_refuse(ticket, |_| Self::can_put_back(current.then_some(())))
            .ok()?;
        removal.row.restore(self, &id);
        let previous = self.through_removed(removal.after.as_deref(), |gone| {
            (Some(gone.event.id.as_str()), gone.after.as_deref())
        });
        let at = match previous {
            None => 0,
            Some(after) => self
                .position(after)
                .map(|at| at + 1)
                .or_else(|| {
                    removal
                        .before
                        .as_deref()
                        .and_then(|next| self.position(next))
                })
                .unwrap_or_else(|| removal.index.min(self.events.len())),
        };
        self.events.insert(at, removal.event);
        self.touch();
        Some(id)
    }

    /// Every run sits on the timeline without a step from the DM. The DM's words stay, and
    /// so does the DM's undo, because a new round is not an edit.
    /// What a run says now. `played` means it changed while open, and it was not only opened.
    #[cfg(any(test, feature = "test-support"))]
    pub fn record_run(&mut self, fact: &RunFact, session: Option<Uuid>, played: bool) {
        self.record_run_at(fact, session, played, None);
    }

    /// `road`: the journey and check that a fight entering now is played at.
    fn record_run_at(
        &mut self,
        fact: &RunFact,
        session: Option<Uuid>,
        played: bool,
        road: Option<&Within>,
    ) {
        let dm_edit = self.unsaved() && !self.run_write;
        self.apply_run(fact, session, played, road);
        self.run_write = !dm_edit;
    }

    /// The order for what is played or ruled on next.
    pub fn next_order(&self) -> u64 {
        next_order(
            self.events
                .iter()
                .chain(self.removals().map(Removal::event)),
        )
    }

    /// The open run's facts changed, from `before`. A run that was already over when it opened
    /// is being read. It adds nothing to the story, whichever session is now current. `road`:
    /// the journey and the check where a fight that enters now is played.
    pub fn record_change(
        &mut self,
        before: Option<&RunFact>,
        fact: &RunFact,
        session: Option<Uuid>,
        road: Option<&Within>,
    ) {
        // A new ID with a run already open is that run's copy, which keeps its place in the story.
        let known = self.events.iter().any(|event| {
            event.run == Some(fact.id)
                || (fact.copied_from.is_some() && event.run == fact.copied_from)
        });
        // A loot roll or Undo in History is a step, but it cannot move the
        // old fight to today's session or add it to today's party history.
        let history = matches!(fact.state, RunState::Ended(_))
            && before
                .is_none_or(|old| old.id == fact.id && matches!(old.state, RunState::Ended(_)));
        if history && !known {
            return;
        }
        let played = !history && before.is_some_and(|old| fact.played_since(old));
        self.record_run_at(fact, session, played, road);
    }

    fn apply_run(
        &mut self,
        fact: &RunFact,
        session: Option<Uuid>,
        played: bool,
        road: Option<&Within>,
    ) {
        if self.unreadable().is_some() {
            self.pending_run = Some((fact.clone(), session, played, road.cloned()));
            return;
        }
        if !self.events.iter().any(|event| event.run == Some(fact.id))
            && let Some(original) = fact.copied_from
            && let Some(event) = self
                .events
                .iter_mut()
                .find(|event| event.run == Some(original))
        {
            event.run = Some(fact.id);
            self.touch();
        }
        let index = self
            .events
            .iter()
            .position(|event| event.run == Some(fact.id));
        // Undo may remove only the automatic row Begin combat creates. Keep the
        // comparison here so any new editable field is protected by default.
        // The result, order and journey position come from play itself.
        let automatic = |id, result, order, within| {
            let mut event = Event::new(id, Kind::Encounter, session);
            event.title = fact.name.clone();
            event.run = Some(fact.id);
            event.result = result;
            event.played_order = order;
            event.within = within;
            event
        };
        let result = match &fact.state {
            RunState::Setup => {
                // Undo of Begin combat. An event the DM wrote on stays, without a result.
                if let Some(index) = index {
                    let event = &self.events[index];
                    if *event
                        == automatic(
                            event.id.clone(),
                            event.result.clone(),
                            event.played_order,
                            event.within.clone(),
                        )
                    {
                        self.events.remove(index);
                        self.touch();
                    } else if !event.result.is_empty() {
                        self.events[index].result.clear();
                        self.touch();
                    }
                }
                return;
            }
            RunState::Running => format!("Round {}", fact.round),
            RunState::Ended(outcome) if outcome.trim().is_empty() => {
                format!("Ended in round {}", fact.round)
            }
            RunState::Ended(outcome) => format!("{outcome}, round {}", fact.round),
        };
        match index {
            Some(index) => {
                if self.events[index].result != result {
                    self.events[index].result = result;
                    self.touch();
                }
                // Opening a fight to read it is not playing it.
                if played {
                    let next = self.next_order();
                    if self.events[index].record_play(session, next) {
                        self.touch();
                    }
                }
            }
            None => {
                let order = self.next_order();
                let id = new_id();
                let at = self.session_end(session);
                self.events
                    .insert(at, automatic(id.clone(), result, order, None));
                self.touch();
                if let Some(within) = road {
                    self.place_in_journey(&id, within);
                }
            }
        }
    }

    /// A fight begun from a journey's check goes after that journey and the fights in it at
    /// the same or an earlier check, and is played at its check. With the journey gone, it
    /// stays where it is.
    fn place_in_journey(&mut self, id: &str, within: &Within) {
        let Some(from) = self.events.iter().position(|event| event.id == id) else {
            return;
        };
        let mut event = self.events.remove(from);
        let at = self
            .events
            .iter()
            .position(|journey| journey.id == within.journey)
            .map(|journey| {
                journey
                    + 1
                    + self.events[journey + 1..]
                        .iter()
                        .take_while(|other| {
                            other.within.as_ref().is_some_and(|other| {
                                other.journey == within.journey && other.at <= within.at
                            })
                        })
                        .count()
            });
        if at.is_some() {
            event.within = Some(within.clone());
        }
        self.events.insert(at.unwrap_or(from), event);
    }

    /// The event added from this suggestion, even after an edit or a move.
    pub fn suggested_event(&self, source: &RecordedMarker) -> Option<&Event> {
        let shape = self.shape();
        let at = shape
            .markers
            .get(&source.key)
            .or_else(|| shape.markers.get(&source.legacy))?;
        self.events.get(*at)
    }

    /// A transcript suggestion becomes a normal Timeline add. Both views use this one ticket.
    pub fn add_marker(
        &mut self,
        source: &RecordedMarker,
    ) -> Option<crate::design::results::Ticket> {
        if self.suggested_event(source).is_some() {
            return None;
        }
        let marker = source.marker();
        let session = Some(source.session);
        let mut event = Event::new(new_id(), marker.kind, session);
        event.title.clone_from(&marker.title);
        event.place.clone_from(&marker.place);
        event.duration.clone_from(&marker.duration);
        event.marker.clone_from(&source.key);
        if !marker.at.is_empty() {
            event.notes = format!("Near {} in the recording.", marker.at);
        }
        let at = self.session_end(session);
        self.add_at(at, event);
        Some(self.record_act_at(at, Act::Added))
    }

    /// One event, to change: the book's revision moves first, so nothing kept by it (the page's
    /// list, its pickers' events) keeps the old words. A change to save is `touch`'s.
    pub fn event_mut(&mut self, id: &str) -> Option<&mut Event> {
        self.revision.advance();
        self.events.iter_mut().find(|event| event.id == id)
    }
}

#[cfg(test)]
#[path = "timeline/test_support.rs"]
mod test_support;
#[cfg(test)]
pub use test_support::{TestUndo, press_footer_undo};

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    /// Both Plan and Timeline use edit_event. Read the file while more keys
    /// are arriving, before any blur, forced save or capture can flush it.
    #[test]
    fn event_notes_save_during_typing_and_after_a_pause() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        let id = book.add(Kind::Travel, None);
        book.save();
        let ctx = StateContext::new();
        let read = || {
            parse(&fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap()[0]
                .notes
                .clone()
        };
        for tick in 0..=21 {
            splat_design::frame_clock::set(f64::from(tick) / 2.0);
            assert!(book.edit_event(&id, |event| event.notes.push('x')));
            book.poll(&ctx);
            assert_eq!(read().len(), if tick < 20 { 0 } else { 21 });
        }
        splat_design::frame_clock::set(12.49);
        book.poll(&ctx);
        assert_eq!(read().len(), 21);
        splat_design::frame_clock::set(12.5);
        book.poll(&ctx);
        assert_eq!(read().len(), 22);

        let names = book.event_names();
        book.edit_event(&id, |event| event.title = "Ford".into());
        assert_eq!(names.find("Ford", 1).1, 0);
        assert_eq!(book.event_names().find("Ford", 1).1, 1);
        let crossing = book.add(Kind::Travel, None);
        book.edit_event(&crossing, |event| event.title = "Ford crossing".into());
        let names = book.event_names();
        let (best, count) = names.find("Ford", 1);
        assert_eq!(count, 2);
        assert_eq!(
            best,
            [names.place(&id).unwrap()],
            "rank the exact event before limiting results"
        );
    }

    #[test]
    fn i20_s1_separate_edits_keep_both_changes_without_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let mut book = book(dir.path());
        let first = book.add(Kind::Travel, None);
        let second = book.add(Kind::Travel, None);
        book.save();
        let baseline = fs::read_to_string(&path).unwrap();
        book.event_mut(&first).unwrap().title = "Splat road".into();
        book.touch();
        let mut disk_events = parse(&baseline).unwrap();
        disk_events[1].title = "Outside road".into();
        let disk = formats::patch(&baseline, &disk_events, &BTreeMap::new(), false).unwrap();
        fs::write(&path, format!("{disk}\nOutside prose.\n")).unwrap();
        book.save();
        assert!(!book.unsaved(), "{:?}", book.error);
        let saved = fs::read_to_string(&path).unwrap();
        let events = parse(&saved).unwrap();
        assert_eq!(
            events.iter().find(|e| e.id == first).unwrap().title,
            "Splat road"
        );
        assert_eq!(
            events.iter().find(|e| e.id == second).unwrap().title,
            "Outside road"
        );
        assert!(saved.contains("Outside prose."));
        assert_eq!(book.events, events);
        // iter-23-S FK2: A's event goes and is saved; B is edited; A's event comes back from
        // outside; the save of B merges A back. B's edit stays, and A's notice and Undo end,
        // because A's session changed.
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        book.session_links = BTreeMap::from([(a, "Session A".into()), (b, "Session B".into())]);
        let a_event = book.add(Kind::Travel, Some(a));
        let b_event = book.add(Kind::Travel, Some(b));
        book.save();
        let with_a = fs::read_to_string(&path).unwrap();
        book.remove(&a_event);
        book.save();
        book.event_mut(&b_event).unwrap().title = "B road".into();
        book.touch();
        assert!(book.removed().is_some(), "B's edit keeps A's Undo");
        fs::write(&path, &with_a).unwrap();
        book.save();
        assert!(!book.unsaved(), "{:?}", book.error);
        assert!(
            book.events.iter().any(|event| event.id == a_event),
            "A came back"
        );
        assert_eq!(
            book.events.iter().find(|e| e.id == b_event).unwrap().title,
            "B road"
        );
        assert!(book.removed().is_none(), "A's notice ends");
    }

    #[test]
    fn i20_s1_same_event_conflicts_and_overwrite_keeps_other_outside_edits() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        book.add(Kind::Travel, None);
        book.add(Kind::Travel, None);
        book.save();
        let path = dir.path().join(FILE);
        let before = fs::read_to_string(&path).unwrap();
        book.events[0].title = "My road".into();
        book.touch();
        let mut disk_events = parse(&before).unwrap();
        disk_events[0].title = "Their road".into();
        disk_events[1].notes = "Outside notes".into();
        let disk = formats::patch(&before, &disk_events, &BTreeMap::new(), false).unwrap();
        fs::write(&path, &disk).unwrap();
        book.save();
        assert!(book.conflict());
        let shown = book.conflict_comparison().unwrap();
        let (draft, compared_disk) = shown.texts();
        assert_eq!(compared_disk.as_ref(), disk);
        assert_eq!(
            draft
                .lines()
                .zip(disk.lines())
                .filter(|(a, b)| a != b)
                .count(),
            1
        );
        assert!(draft.contains("Outside notes"));
        let mut drafts = splat_content::recovery::Drafts::new(Some(Uuid::from_u128(7)));
        book.recover(&mut drafts);
        drafts.finish();
        let id = book.events[0].id.clone();
        book.edit_event(&id, |e| e.notes = "A warning on the bridge".into());
        book.recover(&mut drafts);
        book.overwrite(shown.ask_to_overwrite());
        assert!(book.conflict(), "the draft changed after comparison");
        assert_eq!(fs::read_to_string(&path).unwrap(), disk);
        let draft = book.conflict_comparison().unwrap().draft;
        drafts.restart();
        // The campaign moved its session folder before the DM reopened it.
        let moved = tempfile::tempdir().unwrap();
        fs::rename(path, moved.path().join(FILE)).unwrap();
        let dir = moved;
        let path = dir.path().join(FILE);
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        book.save_pending();
        assert!(book.conflict());
        assert_eq!(book.events[0].notes, "A warning on the bridge");
        assert_eq!(book.events[1].notes, "Outside notes");
        let shown = book.conflict_comparison().unwrap();
        assert_eq!(shown.draft, draft);
        assert_eq!(shown.disk.as_ref(), disk);
        assert_eq!(fs::read_to_string(&path).unwrap(), disk);
        book.overwrite(shown.ask_to_overwrite());
        assert!(!book.unsaved());
        assert_eq!(fs::read_to_string(&path).unwrap(), draft.as_ref());
        // A crash after Overwrite but before local cleanup does not restore a stale edit.
        drafts.restart();
        let mut again = self::book(dir.path());
        again.recover(&mut drafts);
        assert!(!again.unsaved());
        assert!(drafts.is_empty());
        // iter-23-S FK2: Overwrite merges A's event back from outside too, so its notice and
        // Undo end there, while the DM's own B edit wins.
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        book.session_links = BTreeMap::from([(a, "Session A".into()), (b, "Session B".into())]);
        let a_event = book.add(Kind::Travel, Some(a));
        let b_event = book.add(Kind::Travel, Some(b));
        book.save();
        let with_a = fs::read_to_string(&path).unwrap();
        book.remove(&a_event);
        book.save();
        book.event_mut(&b_event).unwrap().title = "My B road".into();
        book.touch();
        let mut outside = parse(&with_a).unwrap();
        outside.iter_mut().find(|e| e.id == b_event).unwrap().title = "Their B road".into();
        fs::write(
            &path,
            formats::patch(&with_a, &outside, &book.session_links, false).unwrap(),
        )
        .unwrap();
        book.save();
        assert!(book.conflict(), "the same B event changed on both sides");
        assert!(book.removed().is_some());
        // The merge itself ends A's notice, even when the write after it fails.
        use std::os::unix::fs::PermissionsExt;
        let open = fs::metadata(dir.path()).unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        book.overwrite(book.conflict_comparison().unwrap().ask_to_overwrite());
        fs::set_permissions(dir.path(), open).unwrap();
        assert!(book.error.is_some(), "the write after the merge failed");
        assert!(
            book.events.iter().any(|event| event.id == a_event),
            "A came back"
        );
        assert!(book.removed().is_none());
        book.overwrite(book.conflict_comparison().unwrap().ask_to_overwrite());
        assert!(!book.conflict(), "{:?}", book.error);
        assert_eq!(
            book.events.iter().find(|e| e.id == b_event).unwrap().title,
            "My B road"
        );
    }

    #[test]
    fn i20_s1_outside_add_remove_and_reorder_survive_a_run_result_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        for _ in 0..3 {
            book.add(Kind::Travel, None);
        }
        book.save();
        let path = dir.path().join(FILE);
        let before = fs::read_to_string(&path).unwrap();
        let mut disk_events = parse(&before).unwrap();
        disk_events.remove(1);
        disk_events.swap(0, 1);
        let mut added = disk_events[0].clone();
        added.id = "t-outside".into();
        added.title = "Outside addition".into();
        disk_events.push(added);
        let disk = formats::patch(&before, &disk_events, &BTreeMap::new(), false).unwrap();
        fs::write(&path, format!("{disk}Outside prose.\n")).unwrap();
        book.events[0].result = "Round 2".into();
        book.move_edits(EditsMove::Edit);
        book.run_write = true;
        book.save();
        assert!(!book.unsaved(), "{:?}", book.error);
        disk_events[1].result = "Round 2".into();
        assert_eq!(book.events, disk_events);
        assert!(fs::read_to_string(path).unwrap().contains("Outside prose."));
    }

    #[test]
    fn fight_summary_uses_run_state_words_without_changing_stored_result() {
        let mut event = event(Kind::Encounter, "");
        for (stored, open, shown) in [
            ("Round 2", true, "Round 2"),
            ("Round 2", false, "Round 2 · Paused"),
            ("Ended in round 3", false, "Ended · Round 3"),
            ("Ended in round 3", true, "Ended · Round 3"),
            (
                "Held the bridge, round 1",
                false,
                "Held the bridge · Round 1",
            ),
            (
                "Held the bridge, round 1",
                true,
                "Held the bridge · Round 1",
            ),
            ("A custom result", false, "A custom result"),
            ("A custom result", true, "A custom result"),
        ] {
            event.result = stored.into();
            assert_eq!(played_fight_summary(&event, open), shown);
            assert!(
                event
                    .summary_with_result(None, &played_fight_summary(&event, open))
                    .contains(shown)
            );
            assert!(event.summary(None).contains(stored));
            assert!(
                render(&[event.clone()], &BTreeMap::new())
                    .unwrap()
                    .contains(stored)
            );
        }
    }

    fn book(folder: &Path) -> Book {
        let mut book = Book::default();
        book.open(Some(folder));
        book
    }

    fn fact(state: RunState) -> RunFact {
        RunFact {
            id: Uuid::from_u128(7),
            copied_from: None,
            name: "Bridge Ambush".into(),
            round: 3,
            state,
            steps: 1,
        }
    }

    #[test]
    fn integrity_d1_unknown_properties_and_event_fields_survive() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        book.add(Kind::Travel, None);
        book.run_write = true;
        book.save();
        let path = dir.path().join(FILE);
        let text = fs::read_to_string(&path).unwrap().replacen(
            "timeline_version:",
            "# DM comment\ntags: [journey]\ntimeline_version:",
            1,
        ) + "  - weather: rain\n";
        fs::write(&path, text).unwrap();
        book.reload();
        book.events[0].title = "Road".into();
        book.touch();
        book.run_write = true;
        book.save();
        let saved = fs::read_to_string(path).unwrap();
        assert!(saved.contains("tags:"));
        assert!(saved.contains("weather: rain"));
        assert!(saved.contains("# DM comment"));
    }

    #[test]
    fn integrity_d17_a_repaired_timeline_is_polled_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, "broken").unwrap();
        let mut book = book(dir.path());
        assert!(book.unreadable().is_some());
        book.record_change(None, &fact(RunState::Running), None, None);
        let mut repaired = event(Kind::Travel, "1 hour");
        repaired.id = "t-repaired".into();
        fs::write(&path, render(&[repaired], &BTreeMap::new()).unwrap()).unwrap();
        book.poll(&StateContext::new());
        assert!(book.unreadable().is_none());
        assert_eq!(book.events.len(), 2);
        assert_eq!(book.events[1].run, Some(fact(RunState::Running).id));
        // A waiting round and an outside edit of another event both keep Undo.
        let rest = book.add(Kind::LongRest, None);
        book.save();
        book.remove(&rest);
        book.save();
        let saved = fs::read_to_string(&path).unwrap();
        fs::write(&path, "broken").unwrap();
        book.reload();
        assert!(book.unreadable().is_some());
        let later = RunFact {
            round: 5,
            ..fact(RunState::Running)
        };
        book.record_change(Some(&fact(RunState::Running)), &later, None, None);
        fs::write(&path, &saved).unwrap();
        book.last_check = None;
        book.poll(&StateContext::new());
        assert!(book.unreadable().is_none());
        assert_eq!(
            book.events[1].result, "Round 5",
            "the waiting round arrived"
        );
        assert_eq!(book.removed(), Some("Long rest"));
        book.save();
        let saved = fs::read_to_string(&path).unwrap();
        fs::write(&path, saved.replace("1 hour", "2 hours")).unwrap();
        book.reload();
        assert_ne!(
            book.events[0].duration, "1 hour",
            "the outside change arrived"
        );
        assert_eq!(press_footer_undo(&mut book, TestUndo::Remove), Some(rest));
    }

    #[test]
    fn a_quiet_timeline_check_reads_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let events = (0..30_000)
            .map(|i| Event::new(format!("t-{i}"), Kind::Event, None))
            .collect::<Vec<_>>();
        let text = formats::render(&events, &BTreeMap::new());
        fs::write(&path, &text).unwrap();
        let note = "A".repeat(1024);
        for i in 0..1500 {
            fs::write(dir.path().join(format!("{i}.md")), &note).unwrap();
        }
        let mut book = Book {
            path: Some(path),
            baseline: Some(text.into_bytes()),
            events,
            ..Default::default()
        };
        // Past even a two-second file time tick, so the first read can be kept.
        let now = std::time::SystemTime::now() + Duration::from_secs(5);
        let reads = || DISK_READS.with(|reads| reads.replace((0, 0)));
        reads();
        book.poll_files(now);
        let first = reads();
        assert_eq!(
            first,
            (1501, book.baseline().unwrap().len() + 1500 * note.len())
        );
        book.poll_files(now + CHECK_DISK_EVERY);
        assert_eq!(
            reads(),
            (0, 0),
            "quiet check after reading {first:?} (files, bytes)"
        );

        let copy = dir.path().join("2.md");
        let marker = "timeline_version: 2";
        fs::write(&copy, marker).unwrap();
        book.poll_files(now + CHECK_DISK_EVERY * 2);
        assert_eq!(reads(), (1, marker.len()), "only the changed note");
        assert_eq!(book.duplicate.as_deref(), Some(copy.as_path()));
        fs::write(&copy, &note).unwrap();
        book.poll_files(now + CHECK_DISK_EVERY * 3);
        assert_eq!(book.duplicate, None, "the note stopped being a copy");
    }

    #[test]
    fn integrity_d18_a_timeline_copy_is_named_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        book.add(Kind::Travel, None);
        book.save();
        let copy = dir.path().join("Timeline (conflict).md");
        fs::copy(dir.path().join(FILE), &copy).unwrap();
        book.poll(&StateContext::new());
        assert!(book.duplicate.as_deref() == Some(copy.as_path()));
        assert!(copy.exists());
        // M4 review: the copy is renamed outside, then removed, while the book is dirty (an
        // edit waits): the warning follows it, then ends, so its file line never opens an old
        // path.
        book.add(Kind::Travel, None);
        assert!(book.unsaved());
        let renamed = dir.path().join("Timeline (old).md");
        fs::rename(&copy, &renamed).unwrap();
        book.last_check = None;
        book.poll(&StateContext::new());
        assert_eq!(book.duplicate.as_deref(), Some(renamed.as_path()));
        fs::remove_file(&renamed).unwrap();
        book.last_check = None;
        book.poll(&StateContext::new());
        assert_eq!(book.duplicate, None);
        fs::copy(dir.path().join(FILE), &copy).unwrap();
        splat_design::frame_clock::advance(CHECK_DISK_EVERY);
        book.poll(&StateContext::new());
        assert_eq!(
            book.duplicate.as_deref(),
            Some(copy.as_path()),
            "the frame clock makes a check due"
        );
    }

    #[test]
    fn integrity_d22_a_recovery_copy_keeps_one_event_and_its_notes() {
        let mut book = Book::default();
        let original = fact(RunState::Running);
        book.record_change(None, &original, None, None);
        let mut expected = book.events()[0].clone();
        expected.notes = "DM's account".into();
        book.edit_event(&expected.id, |event| {
            event.notes.clone_from(&expected.notes)
        });
        let copy = RunFact {
            id: Uuid::new_v4(),
            copied_from: Some(original.id),
            ..original.clone()
        };
        book.record_change(Some(&original), &copy, None, None);
        expected.run = Some(copy.id);
        assert_eq!(book.events(), [expected]);
    }

    #[test]
    fn integrity_d19_a_folder_change_keeps_a_blocked_draft() {
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        let mut book = book(old.path());
        book.add(Kind::Travel, None);
        fs::write(old.path().join(FILE), "disk change").unwrap();
        book.open(Some(new.path()));
        assert_eq!(book.path, Some(old.path().join(FILE)));
        assert!(book.not_saved());
        assert_eq!(book.events.len(), 1);
    }

    #[test]
    fn a_rename_offers_old_link_words_even_before_the_first_save() {
        let mut book = Book::default();
        let id = book.add(Kind::LongRest, None);
        book.events[0].title = "Rest at [the mill]".into();
        book.touch();
        assert_eq!(book.renamed_links[&id], ["Long rest"]);
        assert_eq!(
            reference(&book.events[0], 0),
            format!("[[Timeline#^{id}|Rest at the mill]]")
        );
        book.touch();
        assert_eq!(book.renamed_links[&id], ["Long rest"]);
    }

    #[test]
    fn a_run_update_does_not_mark_an_unchanged_event_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let mut timeline = book(dir.path());
        let rest = timeline.add(Kind::LongRest, None);
        let event = timeline.add(Kind::Event, None);
        timeline.save();
        assert!(!timeline.event_unsaved(&rest));
        timeline.record_change(None, &fact(RunState::Running), None, None);
        assert!(timeline.unsaved());
        assert!(!timeline.event_unsaved(&rest));
        timeline.event_mut(&event).unwrap().notes = "Changed here".into();
        timeline.touch();
        assert!(timeline.event_unsaved(&event));
        timeline.save();
        assert!(!timeline.event_unsaved(&event));
        timeline
            .place_with_undo(&rest, &Place::After(event.clone()))
            .unwrap();
        assert!(timeline.event_unsaved(&rest));
        assert!(!timeline.event_unsaved(&event));
        timeline.save();
        assert!(!timeline.event_unsaved(&rest));
        timeline.event_mut(&event).unwrap().notes = "A second edit".into();
        timeline.touch();
        assert!(timeline.event_unsaved(&event));
        timeline.reload();
        assert!(!timeline.event_unsaved(&event));
        assert_eq!(
            timeline
                .events
                .iter()
                .find(|item| item.id == event)
                .unwrap()
                .notes,
            "Changed here"
        );
    }

    #[test]
    fn reading_an_ended_run_adds_nothing_to_the_story() {
        let mut book = Book::default();
        let ended = fact(RunState::Ended("Party won".into()));
        book.record_change(None, &ended, Some(Uuid::new_v4()), None);
        assert!(book.events.is_empty(), "it was over when it opened");
        let loot = RunFact {
            steps: ended.steps + 1,
            ..ended.clone()
        };
        let today = Some(Uuid::new_v4());
        book.record_change(Some(&ended), &loot, today, None);
        assert!(
            book.events.is_empty(),
            "rolling loot in History adds no fight"
        );

        // A run that ends while open is the story.
        let running = fact(RunState::Running);
        book.record_change(None, &running, None, None);
        assert_eq!(book.events.len(), 1);
        book.record_change(Some(&running), &ended, None, None);
        assert!(book.events[0].result.starts_with("Party won"));
        let event = book.events[0].clone();
        book.record_change(Some(&ended), &loot, today, None);
        assert_eq!(book.events[0], event, "the fight stays in its own session");

        // Keep both, on a run that ended: the copy has a new ID, and it is the story too.
        let copy = RunFact {
            id: Uuid::new_v4(),
            ..ended.clone()
        };
        book.record_change(Some(&ended), &copy, None, None);
        assert_eq!(book.events.len(), 2);

        // Opened again, it keeps its event up to date.
        book.record_change(None, &ended, None, None);
        assert_eq!(book.events.len(), 2);
    }

    #[test]
    fn events_round_trip_and_the_body_names_each_as_a_block() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = book(dir.path());
        let day = first.add(Kind::Day, None);
        first.event_mut(&day).unwrap().title = "Harvest Eve".into();
        let rest = first.add(Kind::LongRest, None);
        let travel = first.add(Kind::Travel, None);
        first.event_mut(&travel).unwrap().duration = "3 days".into();
        first.save();
        assert!(!first.not_saved());

        let text = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            text.contains(&format!("## Day 1: Harvest Eve\n%% splat id={day} %%")),
            "{text}"
        );
        assert!(text.contains(&format!("- Long rest ^{rest}")), "{text}");
        assert!(text.contains("3 days"), "{text}");
        // The catalogue scan treats any `splat_` frontmatter line as an entry.
        assert!(!text.lines().any(|line| line.starts_with("splat_")));
        assert_eq!(book(dir.path()).events, first.events);
    }

    fn event(kind: Kind, duration: &str) -> Event {
        let mut event = Event::new(String::new(), kind, None);
        event.duration = duration.to_owned();
        event
    }

    #[test]
    fn fmt_f3_dm_move_clears_continuation_and_keeps_next_run_save_working() {
        let dir = tempfile::tempdir().unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let run = Uuid::new_v4();
        let sessions = BTreeMap::from([(first, "Session 1".into()), (second, "Session 2".into())]);
        let mut e = event(Kind::Encounter, "");
        e.id = "t-fight".into();
        e.title = "Bridge".into();
        e.set_own_session(Some(first));
        e.record_play(Some(second), 2);
        e.run = Some(run);
        e.result = "Round 2".into();
        let path = dir.path().join(FILE);
        std::fs::write(
            &path,
            format!("{}\nDM prose.\n", formats::render(&[e], &sessions)),
        )
        .unwrap();
        let mut book = Book {
            session_links: sessions.clone(),
            ..Default::default()
        };
        book.open(Some(dir.path()));
        book.run_open = true;
        book.events[0].move_run_to(second);
        book.touch();
        book.record_run(
            &RunFact {
                id: run,
                copied_from: None,
                name: "Bridge".into(),
                round: 3,
                state: RunState::Running,
                steps: 3,
            },
            Some(second),
            true,
        );
        book.save();
        assert!(book.error.is_none(), "{:?}", book.error);
        book.reload();
        assert_eq!(book.events[0].own_session(), Some(second));
        assert!(book.events[0].sessions().eq([Some(second)]));
        assert_eq!(book.events[0].result, "Round 3");
        let saved = fs::read_to_string(path).unwrap();
        assert!(!saved.contains(&format!("continued_in={second}")));
        assert!(saved.contains("DM prose."));
    }

    #[test]
    fn fmt_f3_repeated_run_save_changes_only_result_line() {
        let dir = tempfile::tempdir().unwrap();
        let run = Uuid::new_v4();
        let mut event = event(Kind::Encounter, "");
        event.id = "t-fight".into();
        event.title = "Bridge".into();
        event.run = Some(run);
        event.result = "Round 1".into();
        let text = format!(
            "{}\nDM prose.\n",
            formats::render(&[event], &BTreeMap::new())
        );
        let path = dir.path().join(FILE);
        std::fs::write(&path, &text).unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        for round in [2, 3] {
            let before = std::fs::read_to_string(&path).unwrap();
            book.record_run(
                &RunFact {
                    id: run,
                    copied_from: None,
                    name: "Bridge".into(),
                    round,
                    state: RunState::Running,
                    steps: round as usize,
                },
                None,
                true,
            );
            book.save();
            assert!(book.error.is_none(), "{:?}", book.error);
            let after = std::fs::read_to_string(&path).unwrap();
            let noise = |raw: &str| {
                raw.lines()
                    .filter(|l| !l.starts_with("  - Result:"))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            assert_eq!(noise(&before), noise(&after));
            assert_ne!(before, after);
        }
    }
    use crate::encounter_run::{SavedRunInfo, Standing};

    fn hp_fight(label: &str, standing: Standing) -> (Event, SavedRunInfo) {
        let mut fight = event(Kind::Encounter, "");
        fight.title = "Bridge Ambush".into();
        fight.set_own_session(Some(Uuid::new_v4()));
        fight.run = Some(Uuid::new_v4());
        let run = SavedRunInfo {
            id: fight.run,
            label: label.into(),
            // The fixture's phase, as `Run::info` sets it from the run's state.
            setup: label.split(" · ").any(|part| part == "Setup"),
            ..SavedRunInfo::fixture(PathBuf::new(), fight.title.clone(), standing)
        };
        (fight, run)
    }

    #[test]
    fn fights_that_keep_hp_with_no_saved_runs() {
        let (fight, _) = hp_fight("Round 2 · Paused", Standing::Unfinished);
        assert!(
            fights_that_keep_hp(
                std::slice::from_ref(&fight),
                fight.own_session(),
                crate::saved_runs::SavedRuns::none()
            )
            .is_empty()
        );
    }

    #[test]
    fn fights_that_keep_hp_excludes_setup() {
        // A recovery copy's or a changed run's label starts with its mark, not its state: the
        // filter reads the typed phase, never the label's first word.
        for label in [
            "Setup · Paused",
            "Copy 2 · Setup · Paused",
            "Changed on disk · Setup · Paused",
        ] {
            let (fight, run) = hp_fight(label, Standing::Unfinished);
            assert!(
                fights_that_keep_hp(
                    std::slice::from_ref(&fight),
                    fight.own_session(),
                    &crate::saved_runs::SavedRuns::new(vec![run])
                )
                .is_empty(),
                "{label}"
            );
        }
    }

    #[test]
    fn fights_that_keep_hp_includes_paused_round_two_in_its_session() {
        let (fight, run) = hp_fight("Round 2 · Paused", Standing::Unfinished);
        let events = std::slice::from_ref(&fight);
        let runs = &crate::saved_runs::SavedRuns::new(vec![run]);
        assert_eq!(
            fights_that_keep_hp(events, fight.own_session(), runs),
            ["Bridge Ambush"]
        );
        assert!(fights_that_keep_hp(events, Some(Uuid::new_v4()), runs).is_empty());
        let continued = Uuid::new_v4();
        let mut fight = fight.clone();
        fight.record_play(Some(continued), 1);
        assert_eq!(
            fights_that_keep_hp(&[fight], Some(continued), runs),
            ["Bridge Ambush"]
        );
    }

    #[test]
    fn fights_that_keep_hp_excludes_ended() {
        let (fight, run) = hp_fight("Ended · Round 1", Standing::Ended);
        assert!(
            fights_that_keep_hp(
                std::slice::from_ref(&fight),
                fight.own_session(),
                &crate::saved_runs::SavedRuns::new(vec![run])
            )
            .is_empty()
        );
    }

    #[test]
    fn fights_that_keep_hp_includes_the_open_run() {
        let (fight, run) = hp_fight("Round 2", Standing::Unfinished);
        assert_eq!(
            fights_that_keep_hp(
                std::slice::from_ref(&fight),
                fight.own_session(),
                &crate::saved_runs::SavedRuns::new(vec![run])
            ),
            ["Bridge Ambush"]
        );
    }

    #[test]
    fn durations_are_read_in_one_closed_form() {
        assert_eq!(read_duration("8 hours"), Some(480));
        assert_eq!(read_duration("An hour"), Some(60));
        assert_eq!(read_duration("1.5 hours"), Some(90));
        assert_eq!(read_duration("2 weeks"), Some(14 * 1440));
        assert_eq!(read_duration("1 month"), Some(30 * 1440));
        assert_eq!(read_duration("1 year"), Some(360 * 1440));
        assert_eq!(read_duration("half a day"), Some(720));
        assert_eq!(read_duration("Half an hour"), Some(30));
        for words in [
            "a few hours",
            "soon",
            "",
            "3",
            "-1 day",
            "3 days and a bit",
            "half day",
            "half",
            "half a day more",
        ] {
            assert_eq!(read_duration(words), None, "{words}");
        }
    }

    #[test]
    fn the_clock_adds_exact_durations_and_a_day_moves_to_the_next_boundary() {
        use Kind::*;
        let days = |list: &[(Kind, &str)]| {
            let events: Vec<_> = list.iter().map(|(k, d)| event(*k, d)).collect();
            (day_numbers(&events), clock_now(&events))
        };
        // Before the first day there is no clock, and its durations do not count.
        assert_eq!(
            days(&[(Travel, "3 days"), (Day, "")]),
            (vec![0, 1], Some(0))
        );
        assert_eq!(days(&[(Day, ""), (Day, "")]).0, [1, 2]);
        let far = [
            event(Day, ""),
            event(Travel, "4294967295 days"),
            event(Event, ""),
        ];
        assert_eq!(Shape::new(&far).days(), [1, 1, 4294967296]);
        let long = (Travel, "9000000000000000000 minutes");
        assert_eq!(
            days(&[(Day, ""), long, long, long, (Day, "")]).1,
            Some(u64::MAX)
        );
        // A journey moves the clock, so adding a day after it counts another.
        assert_eq!(
            days(&[(Day, ""), (Travel, "1 day"), (Day, "")]),
            (vec![1, 1, 3], Some(2880))
        );
        // Forgotten or short durations cannot make the count drift.
        assert_eq!(days(&[(Day, ""), (LongRest, ""), (Day, "")]).0, [1, 1, 2]);
        assert_eq!(
            days(&[(Day, ""), (Travel, "30 hours"), (Day, "")]).0,
            [1, 1, 3]
        );
        assert_eq!(days(&[(Day, ""), (ShortRest, "")]).1, Some(60));
        assert_eq!(days(&[(Day, ""), (LongRest, "2 hours")]).1, Some(120));
        // Splitting a journey does not change where it ends.
        let split = days(&[
            (Day, ""),
            (Travel, "20 minutes"),
            (Travel, "20 minutes"),
            (Travel, "20 minutes"),
        ]);
        assert_eq!(split.1, Some(60));
        assert_eq!(days(&[(Day, ""), (Encounter, "")]).1, Some(0));
        assert_eq!(clock_words(1500), "Day 2, 01:00");
        // AD1: minutes show, so a ten-minute event ends at a different time from its start.
        assert_eq!(clock_words(0), "Day 1, 00:00");
        assert_eq!(clock_words(10), "Day 1, 00:10");
        assert_eq!(clock_words(DAY - 1), "Day 1, 23:59");
        assert_eq!(clock_words(DAY), "Day 2, 00:00");
    }

    #[test]
    fn a_length_the_clock_cannot_read_says_so() {
        assert!(event(Kind::Travel, "a few hours").time_not_read());
        // Round 26 FG4, FD7: the part is a warning with its icon, not a muted fact.
        assert_eq!(
            event(Kind::Travel, "a few hours").summary(Some("Session 8")),
            format!(
                "a few hours · {} Not counted in the day’s time · Session 8",
                icons::WARN
            )
        );
        assert!(!event(Kind::Travel, "half a day").time_not_read());
        assert_eq!(event(Kind::Travel, "half a day").time_warning(), None);
        assert!(!event(Kind::Travel, "3 days").time_not_read());
        // A day has no length, so words there are no warning.
        assert_eq!(event(Kind::Day, "a few hours").time_warning(), None);
        assert!(!event(Kind::Travel, "").time_not_read());
        assert_eq!(
            clock_now(&[event(Kind::Day, ""), event(Kind::Travel, "soon")]),
            Some(0)
        );
    }

    #[test]
    fn days_number_in_list_order_and_events_keep_the_day_they_follow() {
        let mut book = Book::default();
        book.add(Kind::Event, None);
        let first = book.add(Kind::Day, None);
        book.add(Kind::LongRest, None);
        book.add(Kind::Day, None);
        assert_eq!(day_numbers(&book.events), [0, 1, 1, 2]);
        book.place_with_undo(&first, &Place::Start).unwrap();
        assert_eq!(day_numbers(&book.events), [1, 1, 1, 2]);
        let order: Vec<_> = book.events.iter().map(|event| event.id.clone()).collect();
        book.place_with_undo(&first, &Place::Start).unwrap();
        assert_eq!(
            book.events
                .iter()
                .map(|event| &event.id)
                .collect::<Vec<_>>(),
            order.iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_reference_keeps_its_identity_and_written_alias() {
        let mut book = Book::default();
        let day = book.add(Kind::Day, None);
        let id = book.add(Kind::Encounter, None);
        book.event_mut(&id).unwrap().title = "Bridge [Ambush]".into();
        let days = day_numbers(&book.events);
        let link = reference(&book.events[1], days[1]);
        assert_eq!(link, format!("[[Timeline#^{id}|Bridge Ambush]]"));
        let note = format!(
            "We fought at {link}, on [[Timeline#^{day}]]. Then [[Timeline#^gone]], and {link} again."
        );
        assert_eq!(
            referenced_ids(&note),
            [id.clone(), day.clone(), "gone".into()]
        );
        book.event_mut(&id).unwrap().title = "The bridge".into();
        assert!(link.ends_with("|Bridge Ambush]]"));
        assert_eq!(referenced_ids(&link), [id]);
    }

    #[test]
    fn a_change_on_disk_stops_saving_until_the_dm_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        let day = book.add(Kind::Day, None);
        book.save();
        let path = dir.path().join(FILE);
        let mut outside_events = book.events.clone();
        outside_events[0].title = "Outside edit".into();
        let outside = render(&outside_events, &BTreeMap::new()).unwrap();
        fs::write(&path, &outside).unwrap();
        book.event_mut(&day).unwrap().title = "Our edit".into();
        book.add(Kind::LongRest, None);
        book.save();
        assert!(book.conflict());
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        // A later edit keeps the choice: saving still waits for it.
        book.touch();
        assert!(book.conflict(), "an edit ends the conflict");
        let revision = book.revision();
        book.retry_read();
        book.save_again();
        assert_eq!(book.revision(), revision, "stale file repairs do nothing");
        assert!(
            book.conflict(),
            "stale file repairs cannot discard a conflict"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        book.reload_keeping_undo();
        assert!(!book.conflict());
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.events[0].title, "Outside edit");
        book.event_mut(&day).unwrap().title = "Our next edit".into();
        book.add(Kind::Day, None);
        fs::write(&path, outside.replace("Outside edit", "Their next edit")).unwrap();
        book.save();
        assert!(book.conflict());
        let shown = book.conflict_comparison().unwrap();
        let again = shown.disk.replace("Their next edit", "Their last edit");
        assert_ne!(again, shown.disk.as_ref());
        fs::write(&path, &again).unwrap();
        book.overwrite(shown.ask_to_overwrite());
        assert!(book.conflict());
        assert_eq!(book.events[0].title, "Our next edit");
        assert_eq!(fs::read_to_string(&path).unwrap(), again);
        let refreshed = book.conflict_comparison().unwrap();
        assert_eq!(refreshed.disk.as_ref(), again);
        book.overwrite(refreshed.ask_to_overwrite());
        assert!(!book.conflict());
        let saved = self::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[0].title, "Our next edit");
    }

    #[test]
    fn a_reload_in_a_conflict_has_one_step_of_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        let day = book.add(Kind::Day, None);
        book.save();
        let outside = "---\ntimeline_version: 2\n---\n";
        fs::write(dir.path().join(FILE), outside).unwrap();
        book.event_mut(&day).unwrap().title = "Our edit".into();
        let rest = book.add(Kind::LongRest, None);
        book.save();
        assert!(book.conflict());
        book.reload_keeping_undo();
        assert!(book.events.is_empty());
        assert_eq!(book.dropped(), Some(2));
        book.load(Some(Err(std::io::ErrorKind::PermissionDenied.into())), None);
        book.retry_read();
        assert_eq!(book.dropped(), Some(2), "retry keeps the displaced events");
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Reload);
        assert_eq!(book.events[1].id, rest);
        assert_eq!(book.dropped(), None);
        // Undo brings back the choice, never permission for the timer or Ctrl+S to
        // replace the file that caused the conflict.
        let path = dir.path().join(FILE);
        book.save_pending();
        book.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            outside,
            "Undo reload must not write"
        );
        assert!(book.conflict());

        // An outside-only addition already there at reload belongs to both sides.
        let mut other = self::book(dir.path());
        let road = other.add(Kind::Travel, None);
        other.save();
        let with_road = fs::read(&path).unwrap();
        book.reload_keeping_undo();
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Reload);
        assert_eq!(book.events[0].title, "Our edit");
        assert_eq!(book.events[1].id, rest);
        assert_eq!(book.events[2].id, road);
        let mut drafts = splat_content::recovery::Drafts::default();
        book.recover(&mut drafts);
        drafts.restart();
        let mut recovered = self::book(dir.path());
        recovered.recover(&mut drafts);
        recovered.save_pending();
        assert!(recovered.conflict());
        assert_eq!(recovered.events, book.events);
        assert_eq!(fs::read(&path).unwrap(), with_road);

        // An invalid file is no replacement for a draft.
        fs::write(&path, "not a timeline").unwrap();
        book.reload_keeping_undo();
        assert!(book.conflict() && book.dropped().is_none());
        assert_eq!(book.events, recovered.events);
        fs::write(&path, &with_road).unwrap();
        book.reload_keeping_undo();
        assert_eq!(book.dropped(), Some(3));
        // A change after the reload stops Undo even before the next poll.
        other.edit_event(&road, |event| event.place = "East gate".into());
        other.save();
        let synced = fs::read(&path).unwrap();
        assert_ne!(synced, with_road);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Reload);
        assert!(
            book.results
                .reloaded
                .get(&book.file())
                .unwrap()
                .refusal()
                .is_some()
        );
        assert!(!book.unsaved());
        assert!(book.read_if_changed());
        assert_eq!(book.dropped(), None, "the new file ends Undo reload");
        assert_eq!(book.events[0].place, "East gate");
        book.save();
        assert_eq!(fs::read(&path).unwrap(), synced);
    }

    #[test]
    fn an_unreadable_file_is_left_alone_and_nothing_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, "written by hand").unwrap();
        let mut book = book(dir.path());
        assert!(book.unreadable().is_some());
        book.record_run(&fact(RunState::Running), None, true);
        assert!(book.events.is_empty());
        book.add(Kind::Day, None);
        book.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), "written by hand");
    }

    #[test]
    fn version_one_timeline_is_unreadable_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let text = "---\ntimeline_version: 1\ntimeline: []\n---\n";
        let unsupported = "Unsupported timeline version (expected 2).";
        assert_eq!(parse(text).unwrap_err(), unsupported);
        fs::write(dir.path().join(FILE), text).unwrap();
        let book = book(dir.path());
        assert!(book.events.is_empty());
        assert!(book.unreadable().unwrap().contains(unsupported));
        assert_eq!(fs::read_to_string(dir.path().join(FILE)).unwrap(), text);
    }

    #[test]
    fn a_run_adds_one_event_keeps_the_dms_words_and_undo_takes_it_back() {
        let session = Uuid::from_u128(1);
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        book.record_run(&fact(RunState::Setup), Some(session), true);
        assert!(book.events.is_empty());

        book.record_run(&fact(RunState::Running), Some(session), true);
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.events[0].kind, Kind::Encounter);
        assert_eq!(book.events[0].own_session(), Some(session));
        assert_eq!(book.events[0].result, "Round 3");

        // An untouched row leaves with Begin combat.
        book.record_run(&fact(RunState::Setup), Some(session), true);
        assert!(book.events.is_empty());
        book.record_run(&fact(RunState::Running), Some(session), true);
        let id = book.events[0].id.clone();
        let note = dir.path().join("Session 1.md");
        let link = format!("At the ford, see {}.\n", reference(&book.events[0], 1));
        fs::write(&note, &link).unwrap();
        book.save();
        book.edit_event(&id, |event| event.title = "The bridge at dusk".into());
        book.save();
        book.record_run(
            &fact(RunState::Ended("Party won".into())),
            Some(session),
            true,
        );
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.events[0].title, "The bridge at dusk");
        assert_eq!(book.events[0].result, "Party won, round 3");

        book.record_run(&fact(RunState::Setup), Some(session), true);
        book.save();
        let saved = self::book(dir.path());
        assert_eq!(saved.events.len(), 1);
        assert_eq!(saved.events[0].id, id);
        assert_eq!(saved.events[0].title, "The bridge at dusk");
        assert_eq!(saved.events[0].result, "");

        book.record_run(&fact(RunState::Running), Some(session), true);
        book.save();
        let saved = self::book(dir.path());
        assert_eq!(saved.events.len(), 1);
        assert_eq!(saved.events[0].title, "The bridge at dusk");
        assert_eq!(saved.events[0].result, "Round 3");
        assert_eq!(saved.events[0].run, Some(fact(RunState::Running).id));
        assert_eq!(fs::read_to_string(note).unwrap(), link);
        assert_eq!(referenced_ids(&link), [saved.events[0].id.clone()]);
        book.events[0].title = fact(RunState::Running).name;
        book.events[0].notes = "The ogre fled.".into();
        book.record_run(&fact(RunState::Setup), Some(session), true);
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.events[0].result, "");
    }

    /// F9, W5-D1: a fight begun from a journey's day-two check is played at that check, inside
    /// the journey, and the journey keeps its length and checks. Its one write is the fight's
    /// event in `Timeline.md`; the run's `Undo: begin combat` takes it back to the byte.
    #[test]
    fn w5_d1_a_fight_from_a_check_is_played_at_it_and_undo_restores_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let session = Some(Uuid::from_u128(1));
        let mut book = book(dir.path());
        book.add(Kind::Day, session);
        let journey = book.add(Kind::Travel, session);
        let rest = book.add(Kind::ShortRest, session);
        {
            let travel = book.event_mut(&journey).unwrap();
            travel.duration = "2 days".into();
            travel.checks_table = Some("road".into());
            travel.checks = vec![
                Check::new(0, "3 · Nothing stirs.".into()),
                Check::new(24, "16 · [[Bridge Ambush]] waits.".into()),
            ];
        }
        book.save();
        let journey_before = book.event_mut(&journey).unwrap().clone();
        // An edit on disk a moment before: the rest gets a place in Obsidian.
        let mut outside = parse(&fs::read_to_string(&path).unwrap()).unwrap();
        outside.iter_mut().find(|e| e.id == rest).unwrap().place = "The ford".into();
        let text = formats::patch(
            &fs::read_to_string(&path).unwrap(),
            &outside,
            &book.session_links,
            false,
        )
        .unwrap();
        fs::write(&path, &text).unwrap();
        book.read_if_changed();
        let before = fs::read_to_string(&path).unwrap();

        // Act A: combat begins, from the check at 24 hours.
        let road = Within {
            journey: journey.clone(),
            at: 24,
        };
        let running = fact(RunState::Running);
        book.record_change(Some(&fact(RunState::Setup)), &running, session, Some(&road));
        let kinds: Vec<_> = book.events.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Day, Kind::Travel, Kind::Encounter, Kind::ShortRest],
            "the fight is in the journey, before what follows it"
        );
        let starts = clock(&book.events);
        assert_eq!(starts[2], Some(DAY), "the fight starts at Day 2, 00:00");
        assert_eq!(
            starts[3],
            Some(2 * DAY),
            "the journey still ends at Day 3, 00:00"
        );
        assert_eq!(clock_now(&book.events), Some(2 * DAY + HOUR));
        assert_eq!(day_numbers(&book.events)[2], 2);
        assert_eq!(book.events[1], journey_before, "the journey is as it was");

        // A failed save keeps the fight in memory and says so; the next save writes it.
        use std::os::unix::fs::PermissionsExt;
        let open = fs::metadata(dir.path()).unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        book.save();
        fs::set_permissions(dir.path(), open).unwrap();
        assert_eq!(
            book.error.as_ref().map(|error| error.cause),
            Some("No permission to save"),
            "the event shows the file error's short cause"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        book.save();
        let written = fs::read_to_string(&path).unwrap();
        assert!(
            written.contains(&format!("journey={journey} at=24")),
            "{written}"
        );
        assert!(
            written.contains("- Place: The ford"),
            "the outside edit stays"
        );
        // After a restart the file gives the same day.
        let again = self::book(dir.path());
        assert_eq!(again.events, book.events);
        assert_eq!(clock(&again.events)[2], Some(DAY));

        // Act B, unrelated: the DM names the rest. Then Undo of A takes only A's event.
        book.event_mut(&rest).unwrap().title = "Breather".into();
        book.touch();
        book.save();
        book.record_change(Some(&running), &fact(RunState::Setup), session, None);
        book.save();
        let undone = fs::read_to_string(&path).unwrap();
        assert_eq!(
            undone,
            before.replace("- Short rest ^", "- Short rest: **Breather** ^")
        );
        assert_eq!(book.events[1], journey_before);
    }

    /// Review round 2, finding 5: the road fight's Undo gives back the file to the byte, with LF
    /// or CRLF and with or without a final line break, after a restart, an act B and an outside
    /// edit.
    #[test]
    fn pr284_r2_undo_matrix() {
        let mut failures = Vec::new();
        for crlf in [false, true] {
            for final_lf in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let mut b = book(dir.path());
                let session = Some(Uuid::from_u128(1));
                b.add(Kind::Day, session);
                let road = b.add(Kind::Travel, session);
                b.event_mut(&road).unwrap().duration = "2 days".into();
                b.save();
                let path = dir.path().join(FILE);
                let mut before = fs::read_to_string(&path).unwrap();
                if !final_lf {
                    before = before.trim_end_matches('\n').to_owned();
                }
                if crlf {
                    before = before.replace('\n', "\r\n");
                }
                fs::write(&path, &before).unwrap();
                b = book(dir.path());
                let run = fact(RunState::Running);
                let within = Within {
                    journey: road.clone(),
                    at: 24,
                };
                b.record_change(Some(&fact(RunState::Setup)), &run, session, Some(&within));
                b.save();
                assert!(b.error.is_none() && b.events.iter().any(|e| e.run == Some(run.id)));
                // Restart; act B names the journey; an outside edit gives it a place.
                b = book(dir.path());
                b.event_mut(&road).unwrap().title = "Northern road".into();
                b.touch();
                b.save();
                let disk = fs::read_to_string(&path).unwrap();
                let mut outside = parse(&disk).unwrap();
                outside.iter_mut().find(|e| e.id == road).unwrap().place = "The ford".into();
                let text = formats::patch(&disk, &outside, &b.session_links, false).unwrap();
                fs::write(&path, text).unwrap();
                b.record_change(Some(&run), &fact(RunState::Setup), session, None);
                b.save();
                assert!(b.error.is_none(), "{:?}", b.error);
                let mut expected = parse(&before).unwrap();
                let journey = expected.iter_mut().find(|e| e.id == road).unwrap();
                journey.title = "Northern road".into();
                journey.place = "The ford".into();
                let expected = formats::patch(&before, &expected, &b.session_links, false).unwrap();
                let actual = fs::read_to_string(&path).unwrap();
                if actual != expected {
                    failures.push(format!(
                        "crlf={crlf}, final_lf={final_lf}: expected {expected:?}, got {actual:?}"
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Review of PR 284, finding 2: Begin decides from the file on disk, and a change that lands
    /// after that read meets the check again after the save's merge. Either way the fight is an
    /// ordinary one, never at the old day.
    #[test]
    fn pr284_review_stale_check_at_begin() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = book(dir.path());
        let session = Some(Uuid::from_u128(1));
        b.add(Kind::Day, session);
        let road = b.add(Kind::Travel, session);
        let e = b.event_mut(&road).unwrap();
        e.duration = "2 days".into();
        e.checks = vec![Check::new(24, "16 · [[Bridge Ambush]] waits.".into())];
        let mark = checks::RoadMark::new(&road, &e.checks[0]).unwrap();
        b.save();
        let path = dir.path().join(FILE);
        let disk = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            disk.replace("16 · [[Bridge Ambush]] waits.", "17 · Nothing happens."),
        )
        .unwrap();
        assert_eq!(
            mark.place(&b.on_disk().unwrap(), session),
            Err(checks::OffRoad::Changed),
            "the file on disk has another check"
        );
        // The change lands after Begin read the file: the save merges it, and the check after
        // the merge sends the fight after the session's last event.
        let within = mark.place(&b.events, session).unwrap();
        let running = fact(RunState::Running);
        b.record_change(
            Some(&fact(RunState::Setup)),
            &running,
            session,
            Some(&within),
        );
        b.save();
        assert!(b.error.is_none(), "the outside edit merged");
        assert_eq!(
            mark.place(&b.events, session),
            Err(checks::OffRoad::Changed)
        );
        b.leave_journey(running.id);
        let fight = b.events.iter().position(|e| e.run.is_some()).unwrap();
        assert_eq!(
            clock(&b.events)[fight],
            Some(2 * DAY),
            "Day 3, not the old Day 2"
        );
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("17 · Nothing happens.") && !text.contains("journey="));
    }

    /// Review finding 3: the place inside a journey holds only for a fight; an event whose kind
    /// changed is an ordinary event in the sequence.
    #[test]
    fn pr284_review_changed_kind_uses_ordinary_clock() {
        let mut road = event(Kind::Travel, "2 days");
        road.id = "t-road".into();
        let mut changed = event(Kind::Day, "");
        changed.within = Some(Within {
            journey: road.id.clone(),
            at: 24,
        });
        let events = [event(Kind::Day, ""), road, changed];
        assert_eq!(clock(&events)[2], Some(3 * DAY));
    }

    /// Review finding 3: the clock after a journey is the later of its end and each fight's
    /// end inside it, so a fight never ends after `Now`.
    #[test]
    fn pr284_review_duration_beyond_journey() {
        let mut road = event(Kind::Travel, "2 days");
        road.id = "t-road".into();
        let mut fight = event(Kind::Encounter, "2 days");
        fight.within = Some(Within {
            journey: road.id.clone(),
            at: 24,
        });
        let mut events = vec![event(Kind::Day, ""), road, fight];
        assert_eq!(clock(&events)[2], Some(DAY));
        assert_eq!(
            clock_now(&events),
            Some(3 * DAY),
            "the fight ends Day 4, 00:00"
        );
        events[2].duration = "1 hour".into();
        assert_eq!(clock_now(&events), Some(2 * DAY), "the journey ends later");
        // A saved hour offset whose minute conversion would wrap to zero is off the road.
        events[2].within.as_mut().unwrap().at = 1 << 62;
        assert_eq!(
            (road_day(&events, &clock(&events), 2, 1), clock_now(&events)),
            (None, Some(2 * DAY + HOUR))
        );
    }

    /// Review finding 5: the road fight's Undo gives back a valid file with no blank line
    /// between events to the byte, as it does a file with blank lines (the test above).
    #[test]
    fn pr284_review_compact_file_exact_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = book(dir.path());
        let session = Some(Uuid::from_u128(1));
        b.add(Kind::Day, session);
        let road = b.add(Kind::Travel, session);
        b.event_mut(&road).unwrap().duration = "2 days".into();
        b.add(Kind::ShortRest, session);
        b.save();
        let path = dir.path().join(FILE);
        let before = fs::read_to_string(&path).unwrap().replace("\n\n- ", "\n- ");
        fs::write(&path, &before).unwrap();
        b = book(dir.path());
        let run = fact(RunState::Running);
        let road = Within {
            journey: road,
            at: 24,
        };
        b.record_change(Some(&fact(RunState::Setup)), &run, session, Some(&road));
        b.save();
        assert!(b.events.iter().any(|e| e.run == Some(run.id)));
        b.record_change(Some(&run), &fact(RunState::Setup), session, None);
        b.save();
        assert_eq!(fs::read_to_string(path).unwrap(), before);
    }

    /// Review finding 5: an ordinary add and its Undo write the bytes that `main` writes. The
    /// removal leaves the line break that the add brought; only a road fight takes its own.
    #[test]
    fn pr284_review_plain_add_undo_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut b = book(dir.path());
        b.add(Kind::Day, None);
        b.save();
        let path = dir.path().join(FILE);
        let before = fs::read_to_string(&path).unwrap();
        let id = b.add(Kind::ShortRest, None);
        let ticket = b.record_added(&id).unwrap();
        b.save();
        let added = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(b.undo_added(&ticket), None);
        assert!(b.added_by(&ticket).unwrap().is_some());
        assert!(!path.exists());
        fs::write(&path, added).unwrap();
        assert_eq!(b.undo_added(&ticket), Some(id));
        b.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        assert!(b.removed().is_none(), "Undo add is not a new removal");

        let first = b.events()[0].id.clone();
        b.remove(&first);
        let other = b.add(Kind::Event, Some(Uuid::from_u128(1)));
        let ticket = b.record_added(&other).unwrap();
        assert_eq!(b.undo_added(&ticket), Some(other));
        assert_eq!(press_footer_undo(&mut b, TestUndo::Remove), Some(first));
    }

    /// A fight inside a journey that the DM later shortened, or moved before it, follows the
    /// event before it, as any fight does: never a day the journey no longer covers.
    #[test]
    fn w5_d1_a_fight_outside_its_journey_now_follows_the_event_before_it() {
        let mut travel = event(Kind::Travel, "1 day");
        travel.id = "t-road".into();
        let mut fight = event(Kind::Encounter, "");
        fight.within = Some(Within {
            journey: "t-road".into(),
            at: 24,
        });
        let events = [event(Kind::Day, ""), travel.clone(), fight.clone()];
        assert_eq!(clock(&events)[2], Some(DAY));
        let events = [event(Kind::Day, ""), fight, travel];
        assert_eq!(clock(&events)[1], Some(0));
    }

    #[test]
    fn a_fight_played_on_under_a_later_session_goes_on_there_and_reading_it_does_not() {
        let temp = tempfile::tempdir().unwrap();
        let mut book = book(temp.path());
        let (first, later) = (Some(Uuid::new_v4()), Some(Uuid::new_v4()));
        let run = fact(RunState::Running);
        book.record_run(&run, first, true);
        assert!(book.events[0].sessions().eq([first]));
        book.save();
        book.reload();
        assert_eq!(book.shape().of_session(first), &[0]);
        // Opened under the later session, and closed again: nothing was played.
        book.record_run(&run, later, false);
        assert!(book.events[0].sessions().eq([first]));
        assert_eq!(party_state(&book.events, later), PartyState::default());
        book.record_run(&run, later, true);
        assert!(book.events[0].sessions().eq([first, later]));
        assert_eq!(book.events[0].own_session(), first);
        book.save();
        book.reload();
        assert_eq!(book.shape().of_session(later), &[0]);
        // Opening the fight in a third session leaves the first two alone.
        let third = Some(Uuid::new_v4());
        let sessions = [first, later, third];
        let check = |book: &Book, expected: [bool; 3]| {
            let shape = book.shape();
            assert_eq!(sessions.map(|s| book.events[0].is_in(s)), expected);
            assert_eq!(
                sessions.map(|s| shape.of_session(s).len()),
                expected.map(usize::from)
            );
        };
        book.record_change(None, &run, third, None);
        check(&book, [true, true, false]);
        // Play one more round. Each session should still show the same fight once.
        let mut next = run.clone();
        next.steps += 1;
        next.round += 1;
        book.record_change(Some(&run), &next, third, None);
        check(&book, [true; 3]);
        book.save();
        assert!(book.error.is_none(), "{:?}", book.error);
        book.reload();
        assert_eq!(book.events.len(), 1);
        assert_eq!(book.events[0].run, Some(run.id));
        check(&book, [true; 3]);
    }

    #[test]
    fn a_fight_resumed_late_is_the_latest_word_on_the_party() {
        let temp = tempfile::tempdir().unwrap();
        let mut book = book(temp.path());
        let session = Some(Uuid::new_v4());
        let mut bridge = fact(RunState::Running);
        book.record_run(&bridge, session, true);
        let shrine = RunFact {
            id: Uuid::from_u128(8),
            name: "Shrine".into(),
            ..fact(RunState::Running)
        };
        book.record_run(&shrine, session, true);
        let order = |book: &Book| -> Vec<Uuid> {
            party_state(&book.events, session)
                .fights
                .iter()
                .map(|fight| fight.0)
                .collect()
        };
        assert_eq!(order(&book), vec![bridge.id, shrine.id]);
        // Opened and not played: the order stays.
        book.record_run(&bridge, session, false);
        assert_eq!(order(&book), vec![bridge.id, shrine.id]);
        bridge.steps += 1;
        book.record_run(&bridge, session, true);
        assert_eq!(order(&book), vec![shrine.id, bridge.id]);
        // A rest marked after that wipes both, wherever it sits in the list.
        let rest = book.add(Kind::LongRest, session);
        let next = book.next_order();
        let event = book.event_mut(&rest).unwrap();
        event.restores = true;
        event.played_order = next;
        let state = party_state(&book.events, session);
        assert!(state.rested && state.fights.is_empty());
    }

    #[test]
    fn a_run_opened_over_its_own_older_copy_was_not_played() {
        let before = RunFact {
            steps: 4,
            ..fact(RunState::Running)
        };
        let opened = RunFact {
            steps: 0,
            ..fact(RunState::Running)
        };
        assert!(!opened.played_since(&before));
        let hit = RunFact {
            steps: 1,
            ..fact(RunState::Running)
        };
        assert!(hit.played_since(&opened));
        let other = RunFact {
            id: Uuid::from_u128(8),
            ..hit.clone()
        };
        assert!(!other.played_since(&opened));
    }

    #[test]
    fn a_fight_resumed_from_an_older_file_is_still_the_latest_word() {
        let temp = tempfile::tempdir().unwrap();
        let mut book = book(temp.path());
        let session = Some(Uuid::new_v4());
        let mut bridge = fact(RunState::Running);
        book.record_run(&bridge, session, true);
        let shrine = RunFact {
            id: Uuid::from_u128(8),
            ..fact(RunState::Running)
        };
        book.record_run(&shrine, session, true);
        // As a file written before fights had an order.
        book.events
            .iter_mut()
            .for_each(|event| event.played_order = 0);
        bridge.steps += 1;
        book.record_run(&bridge, session, true);
        let fights = party_state(&book.events, session).fights;
        assert_eq!(fights.last().map(|fight| fight.0), Some(bridge.id));
        // The last representable order stays last on another save of that fight.
        book.events[0].played_order = u64::MAX;
        let next = book.next_order();
        assert_eq!(
            (next, book.events[0].record_play(session, next)),
            (u64::MAX, false)
        );
    }

    #[test]
    fn a_rest_put_back_stays_before_what_was_played_since() {
        let temp = tempfile::tempdir().unwrap();
        let mut book = book(temp.path());
        let session = Some(Uuid::new_v4());
        let mut bridge = fact(RunState::Running);
        book.record_run(&bridge, session, true);
        let rest = book.add(Kind::LongRest, session);
        let next = book.next_order();
        let event = book.event_mut(&rest).unwrap();
        event.restores = true;
        event.played_order = next;
        book.remove(&rest);
        bridge.steps += 1;
        book.record_run(&bridge, session, true);
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove),
            Some(rest)
        );
        let state = party_state(&book.events, session);
        assert!(state.rested);
        assert_eq!(state.fights.len(), 1, "the fight came after the rest");
    }

    #[test]
    fn a_new_round_is_not_an_edit_so_undo_stays() {
        let mut book = Book::default();
        let rest = book.add(Kind::LongRest, None);
        book.record_run(&fact(RunState::Running), None, true);
        book.remove(&rest);
        let next = RunFact {
            round: 4,
            ..fact(RunState::Running)
        };
        book.record_run(&next, None, true);
        assert_eq!(book.events[0].result, "Round 4");
        // iter-23-S FK2: the round is the session's state now, so another session's edit after
        // it still keeps the Undo.
        book.add(Kind::Travel, Some(Uuid::from_u128(1)));
        assert_eq!(book.removed(), Some("Long rest"));
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove),
            Some(rest.clone())
        );
        // Setup and a new fight in either session leave the deletion alone.
        book.remove(&rest);
        let started = RunFact {
            id: Uuid::from_u128(8),
            ..fact(RunState::Setup)
        };
        book.record_run(&started, None, true);
        assert!(
            !book
                .events
                .iter()
                .any(|event| event.run == Some(started.id))
        );
        assert_eq!(book.removed(), Some("Long rest"), "Setup keeps Undo");
        let elsewhere = RunFact {
            id: Uuid::from_u128(9),
            ..fact(RunState::Running)
        };
        book.record_run(&elsewhere, Some(Uuid::from_u128(1)), true);
        assert!(
            book.events
                .iter()
                .any(|event| event.run == Some(elsewhere.id))
        );
        assert_eq!(
            book.removed(),
            Some("Long rest"),
            "another session's combat"
        );
        let begun = RunFact {
            state: RunState::Running,
            ..started
        };
        book.record_run(&begun, None, true);
        assert!(book.events.iter().any(|event| event.run == Some(begun.id)));
        assert_eq!(book.removed(), Some("Long rest"));
        assert!(!book.events.iter().any(|event| event.id == rest));
        // A removed fight whose run comes back in another session: its Undo would give the run
        // a second event, so it ends.
        let fight = book
            .events
            .iter()
            .find(|event| event.run == Some(elsewhere.id))
            .unwrap()
            .id
            .clone();
        book.remove(&fight);
        book.record_run(&elsewhere, Some(Uuid::from_u128(2)), true);
        assert_eq!(
            book.removed(),
            Some("Long rest"),
            "only the matching fight expires"
        );
        assert_eq!(
            book.events
                .iter()
                .filter(|event| event.run == Some(elsewhere.id))
                .count(),
            1
        );
    }

    #[test]
    fn a_file_that_goes_keeps_the_events_and_starts_nothing_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let mut book = book(dir.path());
        let rest = book.add(Kind::LongRest, None);
        book.save();
        fs::rename(&path, dir.path().join("Moved.md")).unwrap();
        book.reload();
        assert!(book.gone());
        assert_eq!(book.events[0].id, rest);
        book.record_run(&fact(RunState::Running), None, true);
        assert_eq!(book.events.len(), 1);
        assert!(!path.exists());
        book.save_again();
        assert!(book.unreadable().is_none());
        assert!(fs::read_to_string(&path).unwrap().contains(&rest));
        // What the run said while the file was gone is recorded, and is in the file.
        assert_eq!(book.events[1].result, "Round 3");
        assert!(fs::read_to_string(&path).unwrap().contains("Round 3"));
        assert!(!book.not_saved());
        // The file goes again, and comes back from outside Splat. The next look finds it,
        // and what the run said meanwhile is recorded.
        let valid = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        book.reload();
        assert!(book.gone());
        let next = RunFact {
            round: 4,
            ..fact(RunState::Running)
        };
        book.record_run(&next, None, true);
        book.last_check = None;
        book.poll(&StateContext::new());
        assert!(book.gone(), "nothing to find yet");
        fs::write(&path, valid).unwrap();
        // A file that went is looked for once each pause between looks, not on each frame.
        book.poll(&StateContext::new());
        assert!(book.gone(), "the next look is after the pause");
        book.last_check = None;
        book.poll(&StateContext::new());
        assert!(book.unreadable().is_none());
        assert_eq!(book.events[1].result, "Round 4");
        // The file goes again, with no edit waiting, and the folder refuses the restore. The
        // restore waits for the DM's retry, and says so.
        book.save();
        assert!(!book.unsaved(), "{:?}", book.error);
        fs::rename(&path, dir.path().join("Moved again.md")).unwrap();
        book.reload();
        assert!(book.gone() && !book.unsaved());
        use std::os::unix::fs::PermissionsExt;
        let open = fs::metadata(dir.path()).unwrap().permissions();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        book.save_again();
        fs::set_permissions(dir.path(), open).unwrap();
        assert!(!path.exists(), "the folder refused the restore");
        assert!(book.not_saved(), "the failed restore says so");
        let message = book.retry_message().unwrap().to_owned();
        let mut drafts = splat_content::recovery::Drafts::default();
        book.recover(&mut drafts);
        drafts.restart();
        let expected = book.events.clone();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        book.save_pending();
        assert!(!path.exists(), "recovery waits for an explicit retry");
        assert!(book.not_saved());
        assert_eq!(book.retry_message(), Some(message.as_str()));
        assert_eq!(book.events, expected);
        // An unreadable file, moved with the session folder and then removed. Save again
        // must restore both events before the open fight reports its new round.
        let broken = tempfile::tempdir().unwrap();
        let moved = tempfile::tempdir().unwrap();
        let moved_file = moved.path().join(FILE);
        fs::write(broken.path().join(FILE), "invalid").unwrap();
        drafts.restart();
        let mut blocked = self::book(broken.path());
        blocked.recover(&mut drafts);
        drafts.finish();
        fs::rename(broken.path().join(FILE), &moved_file).unwrap();
        blocked.open(Some(moved.path()));
        blocked.recover(&mut drafts);
        assert!(blocked.unreadable().is_some());
        blocked.record_run(&RunFact { round: 5, ..next }, None, true);
        fs::remove_file(&moved_file).unwrap();
        blocked.reload();
        assert!(blocked.gone());
        blocked.save_again();
        let restored = self::book(moved.path());
        assert_eq!(restored.events.len(), 2);
        assert_eq!(restored.events[0].id, rest);
        assert_eq!(restored.events[1].id, expected[1].id);
        assert_eq!(restored.events[1].result, "Round 5");
        // The retry writes the events, but the system does not confirm the folder: that too
        // waits for the next retry, which writes again.
        splat_campaign::file_batch::fail_folder_sync(true);
        book.retry_save();
        assert_eq!(fs::read(&path).ok().as_deref(), book.baseline(), "restored");
        assert!(book.not_saved(), "the unconfirmed write says so");
        book.retry_save();
        splat_campaign::file_batch::fail_folder_sync(false);
        assert!(
            book.not_saved(),
            "the retry wrote again, and was not confirmed"
        );
        book.retry_save();
        let restored = fs::read(&path).expect("the retry wrote the file");
        assert_eq!(
            Some(&restored[..]),
            book.baseline(),
            "the bytes Splat holds"
        );
        assert!(String::from_utf8(restored).unwrap().contains(&rest));
        assert!(!book.not_saved(), "{:?}", book.error);
        // An edit's write is not confirmed either. While it waits, nothing saves it by itself
        // (`save_pending` is the timer's save), and another device's edit that comes in is not
        // read over it. The retry keeps that edit: Splat writes only over the bytes it read.
        splat_campaign::file_batch::fail_folder_sync(true);
        let ours = book.add(Kind::Event, None);
        book.save();
        splat_campaign::file_batch::fail_folder_sync(false);
        assert!(book.not_saved(), "the unconfirmed edit says so");
        let mut other = self::book(dir.path());
        let theirs = other.add(Kind::Event, None);
        other.save();
        let outside = fs::read(&path).unwrap();
        book.save_pending();
        assert!(book.not_saved(), "nothing saved it by itself");
        book.last_check = None;
        book.poll(&StateContext::new());
        assert!(!book.read_if_changed(), "the file changed under the write");
        assert_eq!(fs::read(&path).unwrap(), outside, "nothing wrote over it");
        assert!(book.position(&theirs).is_none());
        book.retry_save();
        assert!(!book.not_saved(), "{:?}", book.error);
        let merged = fs::read_to_string(&path).unwrap();
        assert!(merged.contains(&theirs), "the other edit is kept");
        assert!(merged.contains(&ours) && merged.contains(&rest));
    }

    #[test]
    fn removal_undo_belongs_to_the_deleted_event() {
        let mut book = Book::default();
        book.add(Kind::Day, None);
        let rest = book.add(Kind::LongRest, None);
        book.add(Kind::Travel, None);
        book.remove(&rest);
        assert_eq!(book.removed(), Some("Long rest"));
        assert_eq!(book.events.len(), 2);
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove),
            Some(rest.clone())
        );
        assert_eq!(book.events[1].id, rest);
        book.remove(&rest);
        book.add(Kind::Day, None);
        assert_eq!(press_footer_undo(&mut book, TestUndo::Remove), Some(rest));
        let (one, two) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
        let mut book = Book::default();
        let first = book.add(Kind::Travel, one);
        let rest = book.add(Kind::LongRest, one);
        book.remove(&rest);
        let other = book.add(Kind::Day, two);
        book.place_with_undo(&other, &Place::Start).unwrap();
        assert_eq!(book.events[0].id, other, "B's edit happened");
        assert_eq!(book.removed(), Some("Long rest"), "B's edit keeps A's Undo");
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove),
            Some(rest.clone())
        );
        let order: Vec<_> = book.events.iter().map(|event| event.id.clone()).collect();
        assert_eq!(order, [other, first.clone(), rest.clone()]);
        assert!(book.removed().is_none(), "the words go with the Undo");
        book.remove(&rest);
        book.add(Kind::Travel, one);
        assert_eq!(press_footer_undo(&mut book, TestUndo::Remove), Some(rest));
        // Before the next poll, a sync that put the same event back must stop Undo.
        let dir = tempfile::tempdir().unwrap();
        let mut saved = self::book(dir.path());
        let road = saved.add(Kind::Travel, one);
        saved.event_mut(&road).unwrap().place = "Market".into();
        let rest = saved.add(Kind::LongRest, one);
        let ferry = saved.add(Kind::Travel, two);
        saved.event_mut(&ferry).unwrap().place = "River".into();
        saved.save();
        let path = dir.path().join(FILE);
        let original = fs::read_to_string(&path).unwrap();
        saved.remove(&rest);
        saved.save();
        let removed = fs::read_to_string(&path).unwrap();
        fs::write(&path, &original).unwrap();
        assert_eq!(press_footer_undo(&mut saved, TestUndo::Remove), None);
        assert!(
            saved
                .results
                .removal
                .get(&saved.of_event(&rest))
                .unwrap()
                .refusal()
                .is_some()
        );
        fs::write(
            &path,
            removed.replace("Market", "Mill").replace("River", "Ford"),
        )
        .unwrap();
        assert_eq!(press_footer_undo(&mut saved, TestUndo::Remove), Some(rest));
        saved.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace("Market", "Mill").replace("River", "Ford")
        );

        let rest = saved.events[1].id.clone();
        saved.edit_event(&rest, |event| event.notes = "Read [[North gate]].".into());
        saved.save();
        let before = fs::read(&path).unwrap();
        saved.remove(&rest);
        let ticket = saved
            .results
            .removal
            .get(&saved.of_event(&rest))
            .unwrap()
            .ticket_for_caller_test();
        saved.remove(&ferry);
        saved.save();
        saved.undo_remove(ticket);
        saved.save();
        assert_eq!(
            (saved.events[1].notes.as_str(), saved.position(&ferry)),
            ("Read [[North gate]].", None)
        );
        press_footer_undo(&mut saved, TestUndo::Remove);
        saved.save();
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "both rows return in order"
        );

        // Of five rows, delete the middle one and then both its neighbours.
        // Restoring any one of them must leave room for either of the others.
        saved.add(Kind::Travel, two);
        saved.add(Kind::Travel, two);
        saved.save();
        let order = saved.story_order();
        let original = fs::read(&path).unwrap();
        for restore in [[2, 1, 3], [3, 2, 1], [1, 3, 2]] {
            for at in [2, 1, 3] {
                saved.remove(&order[at]);
            }
            saved.save();
            for at in restore {
                let ticket = saved
                    .results
                    .removal
                    .get(&saved.of_event(&order[at]))
                    .unwrap()
                    .ticket_for_caller_test();
                saved.undo_remove(ticket);
                saved.save();
            }
            assert_eq!(
                fs::read(&path).unwrap(),
                original,
                "Undo restores story order across deleted neighbours: {restore:?}"
            );
        }

        // A second removal before the first Undo reaches disk must still own the original.
        let text =
            "---\ntimeline_version: 2\n---\n\n- Encounter: **Bridge** ^t-a\n  - Restores: maybe\n";
        fs::write(&path, text).unwrap();
        let mut saved = self::book(dir.path());
        for _ in 0..2 {
            saved.remove("t-a");
            saved.save();
            assert_eq!(
                press_footer_undo(&mut saved, TestUndo::Remove).as_deref(),
                Some("t-a")
            );
        }
        saved.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);

        // A new round of a different fight leaves the deletion alone, even in this session.
        let mut book = Book::default();
        book.add(Kind::Travel, one);
        book.record_change(None, &fact(RunState::Running), one, None);
        let rest = book.add(Kind::LongRest, one);
        book.remove(&rest);
        let later = RunFact {
            round: 5,
            ..fact(RunState::Running)
        };
        book.record_change(Some(&fact(RunState::Running)), &later, one, None);
        book.add(Kind::Day, two);
        assert_eq!(
            book.removed(),
            Some("Long rest"),
            "m-p0-hold-follows: the run's round in A's session is no edit; B's edit keeps A's Undo"
        );
    }

    #[test]
    fn markers_are_read_from_a_transcript_and_read_as_words() {
        let text = "## 01:00:00\n\n<!-- splat:event kind=\"long_rest\" at=\"01:00:00\" title=\"Rest at the mill\" duration=\"8 hours\" place=\"Old mill\" -->\nWe sleep.\n<!-- splat:event kind=\"dance\" title=\"Not a kind\" -->\n<!-- other comment -->\n<!-- splat:event kind=\"day\" -->\nMorning.\n";
        let markers = parse_markers(text);
        assert_eq!(markers.len(), 2);
        assert_eq!(
            markers[0],
            Marker {
                kind: Kind::LongRest,
                title: "Rest at the mill".into(),
                at: "01:00:00".into(),
                place: "Old mill".into(),
                duration: "8 hours".into(),
            }
        );
        assert_eq!(markers[1].kind, Kind::Day);
        assert_eq!(markers[1].title, "");
        let reading = markers_for_reading(text);
        assert!(
            reading.contains("**Long rest: Rest at the mill**\n\nWe sleep."),
            "{reading}"
        );
        assert!(reading.contains("**Day: Day**\n\nMorning."), "{reading}");
        assert!(!reading.contains("kind=\"long_rest\""));
        assert!(parse_markers("<!-- splat:event kind=\"day\"").is_empty());
    }

    #[test]
    fn a_marker_becomes_an_event_only_when_the_dm_adds_it() {
        let session = Uuid::from_u128(2);
        let marker = parse_markers(
            "<!-- splat:event kind=\"travel\" at=\"00:10:00\" title=\"To Emberfall\" duration=\"3 days\" -->",
        )
        .remove(0);
        let original = RecordedMarker::new(session, "night", marker.clone());
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        assert!(book.suggested_event(&original).is_none());
        let ticket = book.add_marker(&original).unwrap();
        let event = book.suggested_event(&original).unwrap();
        let id = event.id.clone();
        assert_eq!(book.added_view(&ticket).unwrap().value().id(), id);
        assert_eq!(
            (event.kind, event.title.as_str(), event.duration.as_str()),
            (Kind::Travel, "To Emberfall", "3 days")
        );
        assert_eq!(event.notes, "Near 00:10:00 in the recording.");
        // A rename does not bring the offer back, and another event does not answer for it.
        book.edit_event(&id, |event| event.title = "The road".into());
        assert!(book.added_view(&ticket).is_none());
        assert!(
            book.undo_added(&ticket).is_none(),
            "a late press keeps the edit"
        );
        assert_eq!(
            book.suggested_event(&original)
                .map(|event| event.id.as_str()),
            Some(id.as_str())
        );
        let other = book.add(Kind::Travel, Some(session));
        book.event_mut(&other).unwrap().title = "To Emberfall".into();
        let next = RecordedMarker::new(session, "another night", marker.clone());
        assert!(book.suggested_event(&next).is_none(), "another recording");
        let added = book.add_marker(&next).unwrap();
        book.edit_event(&id, |event| event.place = "Ford".into());
        assert!(book.undo_added(&added).is_some());
        assert!(
            book.suggested_event(&next).is_none(),
            "the other Add was undone"
        );
        assert_eq!(
            book.suggested_event(&original)
                .map(|event| event.place.as_str()),
            Some("Ford"),
            "the original suggestion still leads to the edited place"
        );
        book.edit_event(&id, |event| event.duration = "4 days".into());
        assert_eq!(
            book.suggested_event(&original)
                .map(|event| event.duration.as_str()),
            Some("4 days"),
            "the original suggestion still leads to the edited duration"
        );
        let moved = Uuid::from_u128(3);
        book.choose(
            &book.of_event(&id),
            EventChoice::Session {
                from: Some(session),
                to: Some(moved),
            },
        );
        book.save();
        book.reload();
        assert_eq!(
            book.suggested_event(&original).and_then(Event::own_session),
            Some(moved),
            "the same suggestion follows a move after reopening"
        );
        let count = book.events().len();
        book.add_marker(&original);
        assert_eq!(
            book.events().len(),
            count,
            "a late Add cannot count Travel twice"
        );
        let offered = |host, marker| {
            book.suggested_event(&RecordedMarker::new(host, "night", marker))
                .is_none()
        };
        assert!(offered(moved, marker.clone()), "another session");
        let mut place = marker.clone();
        place.place = "Ford".into();
        assert!(offered(session, place), "different original place");
        let mut duration = marker.clone();
        duration.duration = "4 days".into();
        assert!(offered(session, duration), "different original duration");
        let mut title = marker;
        title.title = "The road".into();
        assert!(offered(session, title), "different original title");

        // Previously saved markers carry only the original recording, time, kind and title.
        book.edit_event(&id, |event| {
            event.marker = "night 00:10:00 travel To Emberfall".into()
        });
        book.save();
        book.reload();
        assert_eq!(
            book.suggested_event(&original).map(|event| &event.id),
            Some(&id),
            "a saved marker still links to its edited event"
        );
    }

    #[test]
    fn long_rest_ruling_can_be_turned_off_on_and_undone() {
        let played = Uuid::new_v4();
        let session = Some(played);
        let mut book = Book::default();
        book.record_run(&fact(RunState::Running), session, true);
        let before = party_state(&book.events, session);
        let id = book.add_long_rest(played);
        let order = book.event_mut(&id).unwrap().played_order;
        assert!(order > 0);
        assert!(party_state(&book.events, session).rested);
        book.set_restores(&id, false);
        assert_eq!(party_state(&book.events, session), before);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert!(party_state(&book.events, session).rested);
        assert!(book.ruling_shown(&id).is_none());
        book.set_restores(&id, false);
        book.set_restores(&id, true);
        assert!(party_state(&book.events, session).rested);
        assert_eq!(book.event_mut(&id).unwrap().played_order, order);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert_eq!(party_state(&book.events, session), before);
        book.remove(&id);
        assert_eq!(party_state(&book.events, session), before);
        // A live party rest restores. Removing it takes the ruling back.
        let added = book.add_long_rest(played);
        assert!(party_state(&book.events, session).rested);
        book.remove(&added);
        assert_eq!(party_state(&book.events, session), before);
        // Recording history has no effect on play. The explicit ruling follows
        // the fight, and its Undo also restores the previous starting HP order.
        let recorded = book.add(Kind::LongRest, session);
        let last = last_play(&book.events);
        assert!(last.is_some());
        assert_eq!(party_state(&book.events, session), before);
        book.set_restores(&recorded, true);
        assert!(party_state(&book.events, session).fights.is_empty());
        assert_eq!(last_play(&book.events), last);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert_eq!(last_play(&book.events), last);
        assert_eq!(party_state(&book.events, session), before);
        let unassigned = book.add(Kind::LongRest, None);
        book.set_restores(&unassigned, true);
        assert!(!book.event_mut(&unassigned).unwrap().restores);
        assert_eq!(last_play(&book.events), last);
        let earlier = Uuid::new_v4();
        let older = Some(earlier);
        let history = book.add(Kind::LongRest, older);
        let original = formats::render(&book.events, &BTreeMap::new());
        book.set_restores(&history, true);
        let saved = formats::patch(&original, &book.events, &BTreeMap::new(), false).unwrap();
        let (loaded, flags) = formats::parse(&saved);
        assert!(flags.is_empty());
        assert_eq!(
            last_play(&loaded),
            last,
            "history leaves Continue fight available"
        );
        assert_eq!(party_state(&loaded, session), before);
        assert!(party_state(&loaded, older).rest_order > 0);
        book.set_restores(&history, false);
        assert_eq!(last_play(&book.events), last);
        book.add_long_rest(earlier);
        assert_eq!(
            last_play(&book.events),
            None,
            "a live rest ends Continue fight across sessions"
        );
    }

    #[test]
    fn rest_ruling_undo_follows_its_event_and_keeps_play_order() {
        let played = Uuid::new_v4();
        let session = Some(played);
        let mut book = Book::default();
        let id = book.add_long_rest(played);
        book.record_run(&fact(RunState::Running), session, true);
        book.set_restores(&id, false);
        book.set_restores(&id, true);
        assert_eq!(party_state(&book.events, session).fights.len(), 1);
        book.event_mut(&id).unwrap().notes = "Later edit".into();
        assert!(book.ruling_shown(&id).is_none());
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert!(book.event_mut(&id).unwrap().restores);
        book.set_restores(&id, false);
        let other = book.add(Kind::LongRest, session);
        book.set_restores(&other, true);
        let first = book.ruling_shown(&id).unwrap().ticket_for_caller_test();
        book.undo_restores(first);
        assert!(book.event_mut(&id).unwrap().restores && book.event_mut(&other).unwrap().restores);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert!(!book.event_mut(&other).unwrap().restores);
        // Recording markers remain proposals, without an automatic HP ruling.
        let marker = book.add(Kind::LongRest, session);
        assert!(!book.event_mut(&marker).unwrap().restores);
    }

    #[test]
    fn the_partys_state_follows_the_last_fight_or_a_rest_after_it() {
        let session = Some(Uuid::new_v4());
        let event = |kind, run, restores| {
            let mut event = Event::new(new_id(), kind, session);
            event.title = "A".into();
            event.run = run;
            event.restores = restores;
            event
        };
        let first = Uuid::new_v4();
        let mut events = vec![event(Kind::ShortRest, None, false)];
        assert_eq!(party_state(&events, session), PartyState::default());
        events.push(event(Kind::Encounter, Some(first), false));
        assert_eq!(party_state(&events, session).fights.len(), 1);
        // A rest that restored nobody changes nothing.
        events.push(event(Kind::LongRest, None, false));
        assert_eq!(party_state(&events, session).fights.len(), 1);
        // A marked rest wipes out the fights before it, and later fights count from it.
        events.push(event(Kind::LongRest, None, true));
        let rested = party_state(&events, session);
        assert!(rested.rested && rested.fights.is_empty());
        let second = Uuid::new_v4();
        events.push(event(Kind::Encounter, Some(second), false));
        let state = party_state(&events, session);
        assert!(state.rested);
        assert_eq!(state.fights[0].0, second);
        // A fight that went on under a later session counts there too.
        let later = Some(Uuid::new_v4());
        assert_eq!(party_state(&events, later), PartyState::default());
        events.last_mut().unwrap().record_play(later, 1);
        assert_eq!(party_state(&events, later).fights[0].0, second);
        // Another session's fight, or none, has nothing to say about this one.
        assert_eq!(party_state(&events, None), PartyState::default());
        assert_eq!(
            party_state(&events, Some(Uuid::new_v4())),
            PartyState::default()
        );
    }

    #[test]
    fn an_event_goes_after_its_sessions_last_event() {
        let (first, second) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
        let mut book = Book::default();
        book.add(Kind::Day, first);
        book.add(Kind::Day, second);
        let late = book.add(Kind::LongRest, first);
        assert_eq!(book.events[1].id, late);
        let new = book.add(Kind::Travel, Some(Uuid::from_u128(3)));
        assert_eq!(book.events[3].id, new);
    }

    #[test]
    fn an_event_can_be_placed_after_any_other_or_first() {
        let mut book = Book::default();
        let first = book.add(Kind::Day, None);
        let second = book.add(Kind::Day, None);
        let third = book.add(Kind::LongRest, None);
        book.place_with_undo(&third, &Place::After(first.clone()))
            .unwrap();
        assert_eq!(book.events[1].id, third);
        book.place_with_undo(&second, &Place::Start).unwrap();
        assert_eq!(book.events[0].id, second);
        // Later in the list: straight after it.
        book.place_with_undo(&second, &Place::After(third.clone()))
            .unwrap();
        let order = |book: &Book| -> Vec<String> {
            book.events.iter().map(|event| event.id.clone()).collect()
        };
        assert_eq!(order(&book), [first.clone(), third.clone(), second.clone()]);
        // After what is gone, or after itself, it is refused with its reason, and nothing moves.
        let changes = book.changes;
        assert_eq!(
            book.place_with_undo(&second, &Place::After("gone".to_owned())),
            Err("That event is no longer in the timeline. Nothing moved.")
        );
        assert_eq!(
            book.place_with_undo(&first, &Place::After(first.clone())),
            Err("An event cannot go after itself. Nothing moved.")
        );
        assert!(book.place_with_undo("gone", &Place::Start).is_err());
        assert_eq!(order(&book), [first.clone(), third, second]);
        assert_eq!(
            book.changes, changes,
            "a refused move changes nothing to save"
        );
        // Review of PR 1184: an event has one slot for its last act. An add, then Place after
        // on it before any edit: the move replaces the add, and no Undo add stays beside it.
        let added = book.add(Kind::Event, None);
        book.record_added(&added);
        book.place_with_undo(&added, &Place::Start).unwrap();
        assert!(
            book.added_shown().is_none() && book.placed_shown().count() == 1,
            "one act for the event: its move"
        );
        // An edit of the moved event, by the book's one edit path (the Timeline's form and
        // the Session plan both use it), or by any other path that touches the book, ends it.
        book.edit_event(&added, |event| event.notes = "Moved here.".into());
        assert_eq!(
            book.placed_shown().count(),
            0,
            "an edit ends the move's Undo"
        );
        book.place_with_undo(&added, &Place::After(first.clone()))
            .unwrap();
        book.events_mut()[1].notes = "From the plan.".into();
        book.touch();
        assert_eq!(
            book.placed_shown().count(),
            0,
            "an edit through a touch ends it too"
        );

        // A file in the DM's words. A move, its save, an unrelated edit of another event, then
        // Undo and a save: the file is the first file byte for byte, but for that edit.
        let text = "---\ntimeline_version: 2\n---\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Notes: Hold the bridge.\n\n- Event: **Ferry** ^t-ferry\n\n- Event: **Mill** ^t-mill\n";
        let edit_b = |book: &mut Book| {
            book.edit_event("t-ferry", |event| {
                event.notes = "The bell rings twice.".into()
            })
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        fs::write(&path, text).unwrap();
        let mut only_b = self::book(dir.path());
        assert!(edit_b(&mut only_b));
        only_b.save();
        let expected = fs::read_to_string(&path).unwrap();
        assert_ne!(expected, text, "the edit of B is in the file");
        fs::write(&path, text).unwrap();
        let mut edited = self::book(dir.path());
        let bridge = edited.of_event("t-fight");
        let kind = EventChoice::Kind {
            from: Kind::Encounter,
            to: Kind::Event,
        };
        edited.choose(&bridge, kind);
        let ticket = edited
            .choice_shown("t-fight")
            .unwrap()
            .ticket_for_caller_test();
        edited.save();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("- Major event: **Bridge**")
        );
        assert!(edit_b(&mut edited));
        edited.save();
        edited.undo_choice(ticket);
        edited.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            expected,
            "Undo Kind restores Encounter exactly and keeps the edit of B"
        );
        edited.choose(&bridge, kind);
        edited.save();
        let current = fs::read_to_string(&path).unwrap();
        let outside = current.replace("**Mill**", "**Windmill**");
        assert_ne!(outside, current);
        fs::write(&path, outside).unwrap();
        let ticket = edited
            .choice_shown("t-fight")
            .unwrap()
            .ticket_for_caller_test();
        edited.undo_choice(ticket);
        edited.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            expected.replace("**Mill**", "**Windmill**"),
            "Undo also keeps a sync of B before the next poll"
        );
        edited.choose(&bridge, kind);
        edited.save();
        let ticket = edited
            .choice_shown("t-fight")
            .unwrap()
            .ticket_for_caller_test();
        edited.undo_choice(ticket);
        let current = fs::read_to_string(&path).unwrap();
        let synced = current.replace("- Major event:", "- MAJOR EVENT:");
        assert_ne!(synced, current);
        fs::write(&path, &synced).unwrap();
        edited.save();
        assert!(
            edited.conflict(),
            "even spelling changed after Undo is protected"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), synced);
        assert!(edited.conflict_comparison().is_ok());
        edited.reload();
        edited.choose(&bridge, kind.reverse());
        assert!(edited.choice_shown("t-fight").is_some());
        assert!(edited.replace_text(&bridge, EventText::Place, "", "North ford"));
        assert!(edited.choice_shown("t-fight").is_none());
        assert!(!edited.replace_text(&bridge, EventText::Place, "", "Stale"));
        assert_eq!(
            edited.events()[edited.position("t-fight").unwrap()].place,
            "North ford"
        );

        fs::write(&path, text).unwrap();
        let mut book = self::book(dir.path());
        book.place_with_undo("t-fight", &Place::After("t-mill".into()))
            .unwrap();
        book.save();
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("- Encounter: **Bridge**"),
            "the move keeps the moved block's words"
        );
        edit_b(&mut book);
        assert_eq!(
            press_footer_undo(&mut book, TestUndo::Placed),
            Some("t-fight".to_owned())
        );
        book.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            expected,
            "Undo gives back the first file's bytes, and B's edit stays"
        );
        // A move, its save, and a sync that adds an event before the next poll: Undo reads the
        // file first, by the poll's path, and refuses with its reason; nothing moves.
        book.place_with_undo("t-fight", &Place::After("t-mill".into()))
            .unwrap();
        book.save();
        let synced = format!(
            "{}\n- Event: **Cave** ^t-cave\n",
            fs::read_to_string(&path).unwrap()
        );
        fs::write(&path, &synced).unwrap();
        assert_eq!(
            press_footer_undo(&mut book, TestUndo::Placed),
            None,
            "Undo refuses: the file changed after the move"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            synced,
            "the refused Undo writes nothing"
        );
        assert!(
            book.position("t-cave").is_some() && book.position("t-fight") > book.position("t-mill"),
            "the book has the synced event, and the move stands"
        );
        assert!(
            book.placed_shown()
                .next()
                .and_then(|shown| shown.refusal())
                .is_some_and(|why| why.words().as_str().starts_with("Undo failed.")),
            "the refusal identifies the failed Undo and keeps its reason on screen"
        );
    }
}
