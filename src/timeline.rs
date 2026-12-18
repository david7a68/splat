//! The campaign's timeline: every encounter, rest, travel interval, day and major event,
//! in story order. It stands apart from session notes. A note refers to an event by its
//! stable ID, and the same link works in Obsidian, because each event is a block in
//! `Timeline.md`. Version 2 keeps the events in the body.

#[path = "timeline/checks.rs"]
pub mod checks;

use crate::design::{
    icons,
    memo::{Changed, Memo, Revised, Revision},
    results::{
        Cause, FailedAct, Fallback, File, Kind as ResultKind, Name, Part, Position, Recovery,
        Refusal, Shown, Step, Thing, Ticket,
        undo::{self, How, ItemAct, Items, Undone, Undos},
    },
};
use crate::stamp::Stamp;
use crate::state_context::StateContext;
/// The count of rows walked (`walks::rows_walked`), for a reader of the events outside the book.
pub use crate::walks::walked;
use formats::Story;
use splat_campaign::pieces::Piece;
pub use splat_campaign::timeline::*;
use splat_content::{file_fault::FileFault, recovery};
use splat_content_ui::note_draft::SaveDeadline;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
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

/// The DM took the file's version. The draft it replaced comes back with Undo, and then waits
/// for the DM's choice again.
pub struct Reloaded {
    file: TimelineFile,
    draft: Story,
    events: Vec<Event>,
}

impl Reloaded {
    /// How many events the reload replaced.
    pub fn count(&self) -> usize {
        self.events.len()
    }
}

impl undo::Act for Reloaded {
    type Object = TimelineFile;
    type World = Book;
    type Done = ();
    fn object(&self) -> TimelineFile {
        self.file.clone()
    }
    /// A file that changed since the reload refuses: the DM sees the new file first. Another
    /// campaign's reload stands: the open book is not its file.
    fn stands(&self, book: &Book) -> Result<(), Refusal> {
        if book.path() != Some(self.file.0.as_path()) {
            return Ok(());
        }
        let file = File::Timeline;
        let refusal = Refusal::new(
            FailedAct::NothingPutBack,
            Cause::ChangedAfter(file),
            Recovery::First(Step::Check(file)),
        );
        book.file_unchanged()
            .unwrap_or(false)
            .then_some(())
            .ok_or(refusal)
    }
    /// The draft comes back, and the DM chooses again. It never authorizes a write.
    fn put_back(&self, book: &mut Book) -> Result<(), Refusal> {
        book.hold(self.draft.clone(), self.events.clone());
        Ok(())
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
/// (`BookResults::acts`), so a new act on the event replaces the older one. Every act has the
/// same inverse (`ItemAct`): the event's piece from before it. So the act stands while its
/// event is as it left it, and another event's act, a selection, a page change and a clock
/// leave it.
pub struct EventAct {
    owner: OfEvent,
    /// The event's piece as the act left it (a removal has the event that went), and its Undo.
    item: ItemAct<Piece<Event>>,
    /// Its label then (`Day 2 · Long rest`).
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
}

/// What the act was, for its words.
enum Act {
    Choice(EventChoice),
    Ruling,
    Checks(checks::Done),
    /// Move it here gave the fight to another session.
    RunMoved,
    /// `<event> added.`, on Timeline or in a plan.
    Added,
    Removed(Removal),
    /// One event moved. The saved order guards both places until Undo (`How::Place`).
    Placed,
}

/// What the notice of a removal says besides the event.
#[derive(Clone)]
pub struct Removal {
    /// This removal's own identity: a new removal, even of the same event, has another.
    pub action: u64,
    /// The notes that still link to the event.
    pub mentions: Vec<(Uuid, String)>,
    /// The event was open, and its Undo opens it again.
    pub reopen: bool,
}

impl EventAct {
    pub fn id(&self) -> &str {
        &self.owner.id
    }

    /// The event as the act left it.
    pub fn event(&self) -> &Event {
        &self.item.after.item
    }

    /// Its label as the act left it.
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_ruling(&self) -> bool {
        matches!(self.what, Act::Ruling)
    }

    pub fn is_added(&self) -> bool {
        matches!(self.what, Act::Added)
    }

    pub fn is_run_move(&self) -> bool {
        matches!(self.what, Act::RunMoved)
    }

    pub fn placed_up(&self) -> Option<bool> {
        match self.item.how {
            How::Place { from, to, .. } => Some(to < from),
            _ => None,
        }
    }

    pub fn removal(&self) -> Option<&Removal> {
        match &self.what {
            Act::Removed(removal) => Some(removal),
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

    /// Why its Undo did not act.
    fn refusal(&self) -> Refusal {
        let name = Name::new(&*self.label).unwrap_or(Name::fallback(Fallback::ThisEvent));
        let file = || Name::new(FILE).expect("a file name");
        let what = |name| Thing::new(ResultKind::Event, name);
        let (failed, cause) = match self.what {
            Act::Added => (
                FailedAct::NotRemoved {
                    what: what(name),
                    from: file(),
                },
                Cause::PartChanged(Part::Event),
            ),
            Act::Placed => (
                FailedAct::NotMovedBack {
                    what: what(name),
                    within: file(),
                },
                Cause::ChangedAfter(File::Timeline),
            ),
            Act::RunMoved => (
                FailedAct::NotMovedBack {
                    what: what(name),
                    within: file(),
                },
                Cause::PartChanged(Part::Event),
            ),
            Act::Removed(_) => (FailedAct::NothingPutBack, Cause::PartChanged(Part::Event)),
            Act::Choice(_) | Act::Ruling | Act::Checks(_) => (
                FailedAct::NotUndone { act: name },
                Cause::PartChanged(Part::Event),
            ),
        };
        Refusal::new(failed, cause, Recovery::First(Step::Check(File::Timeline)))
    }
}

impl undo::Act for EventAct {
    type Object = OfEvent;
    type World = Book;
    type Done = ();
    fn object(&self) -> OfEvent {
        self.owner.clone()
    }
    /// Is the story still as the act left it? Another file's acts stand. A removed event did
    /// not come back another way, and nothing else records its run.
    fn stands(&self, book: &Book) -> Result<(), Refusal> {
        let other_file = self.owner.file.0.as_path() != book.path().unwrap_or(Path::new(""));
        let run_free = || {
            let run = self.event().run;
            run.is_none_or(|run| !book.shape().runs.contains_key(&run))
        };
        let removed = matches!(self.what, Act::Removed(_));
        let stands = self.item.stands(book) && (!removed || run_free());
        (other_file || stands)
            .then_some(())
            .ok_or_else(|| self.refusal())
    }
    /// The piece goes back, and the shape is made again for the press's check of the others.
    fn put_back(&self, book: &mut Book) -> Result<(), Refusal> {
        self.item.put_back(book);
        book.revision.advance();
        Ok(())
    }
}

/// The events as one list for an act's Undo: the story's pieces, and the events beside them.
impl Items<Piece<Event>> for Book {
    fn items(&self) -> &[Piece<Event>] {
        self.story.pieces()
    }
    fn at(&self, id: &str) -> Option<usize> {
        self.position(id)
    }
    fn set(&mut self, at: usize, piece: Piece<Event>) {
        self.events[at] = piece.item.clone();
        self.story.put_back(at, piece);
    }
    fn insert(&mut self, at: usize, piece: Piece<Event>) {
        self.story.insert(at, piece.clone());
        self.events.insert(at, piece.item);
    }
    fn remove(&mut self, at: usize) {
        self.story.take_back(at);
        self.events.remove(at);
    }
    fn place(&mut self, from: usize, to: usize) {
        self.move_event(from, to);
    }
    fn show(&mut self, piece: &Piece<Event>) -> Option<usize> {
        let at = self.story.show(&piece.item.id)?;
        self.events.insert(at, piece.item.clone());
        Some(at)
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
    events: HashMap<String, Position>,
    moves: Vec<Position>,
    added: Option<OfEvent>,
    sessions: HashMap<Option<Uuid>, OfEvent>,
}

/// The Timeline's kept results, owned by the book's file. They outlive a campaign switch.
#[derive(Default)]
pub struct BookResults {
    /// Each event's last act, one for each event (`EventAct`).
    pub acts: Undos<EventAct>,
    /// Ending the newest Add must not promote an older one to newest.
    latest_add: HashMap<TimelineFile, String>,
    pub reloaded: Undos<Reloaded>,
    /// The story of each campaign that is not open, with the places of its removed events.
    stories: HashMap<TimelineFile, Story>,
}

/// Each removal action gets a number unique in this run of the app, across reloaded books.
static REMOVAL_ACTIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The removal notice on the plan and on Timeline: which event went, by its result or facts.
pub fn removed_event_words(removed: &EventAct) -> String {
    let event = removed.event();
    let detail = if event.run.is_some() {
        played_fight_summary(event, false)
    } else {
        event.facts()
    };
    match detail.trim() {
        "" => format!("Deleted “{}”.", removed.label()),
        detail => format!("Deleted “{}” ({detail}).", removed.label()),
    }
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
/// The file is in one of four states, and each has one way on:
///
/// - read, with no edit (`Edits::Saved`): a change of the file is read;
/// - edited (`Edits::Waiting`): the save replaces the file while it holds what Splat read;
/// - conflict (`Edits::Conflict`): the file changed under the edit, and the DM chooses a version;
/// - blocked (`FileRead`): it cannot be read or it went, and nothing is written over it.
///
/// Both states are private, and each moves only here.
///
/// ```compile_fail,E0615
/// let mut book = splat_session_records::timeline::Book::default();
/// book.gone = true; // <- gone, and nothing says why
/// ```
///
/// ```compile_fail,E0615
/// let mut book = splat_session_records::timeline::Book::default();
/// book.conflict = true; // <- a conflict over no edit
/// ```
#[derive(Default)]
pub struct Book {
    /// The Timeline's kept results: each event's last act, and a reload.
    pub results: BookResults,
    // A folder switch makes a fresh Book. Within it the store revision
    // invalidates all the views together, including those of the plan.
    act_index: std::cell::RefCell<Memo<Revision, ActIndex>>,
    path: Option<PathBuf>,
    /// The events, to read and to change. `touch` makes the story say the same.
    events: Vec<Event>,
    /// The file's text as pieces, with the DM's words around and inside the events.
    story: Story,
    /// The bytes of the last read or write: what a save may replace.
    baseline: Option<Vec<u8>>,
    pub flags: Vec<splat::content::layout::Flag>,
    /// Each day whose heading has another number than its place, with that number.
    pub days_written: HashMap<String, u64>,
    read: FileRead,
    edits: Edits,
    /// The open run's update, while nothing but it waits for a write. Splat makes it again on
    /// a file that changed, so it never asks the DM.
    run: Option<RunUpdate>,
    pub error: Option<SaveError>,
    pub run_open: bool,
    /// Another timeline file in the Timeline's folder: the page warns, with its file line.
    pub duplicate: Option<PathBuf>,
    /// Each settled note beside the Timeline, and whether it holds a second Timeline.
    copies: HashMap<PathBuf, (Stamp, bool)>,
    last_check: Option<f64>,
    /// Only the idle check trusts this stamp. An act reads the Timeline's bytes.
    checked: Option<Stamp>,
    pub renamed_links: BTreeMap<String, Vec<String>>,
    link_titles: BTreeMap<String, String>,
    /// Each session's note name, for links in the file's body.
    pub session_links: BTreeMap<Uuid, String>,
    /// The length being typed in a journey's **How long**, on whichever page.
    pub length: checks::LengthDraft,
    /// The draft of an edit that the file refused, and the revision it was last kept at.
    draft_editor: recovery::Editor,
    drafted: Option<Revision>,
    draft: Option<Left>,
    revision: BookRevision,
    /// The picker reads the shape and titles. Only a title edit invalidates it among word edits.
    names: Memo<Revision, Arc<EventNames>>,
}

/// What an open run said last (`Book::record_change`).
#[derive(Clone)]
struct RunUpdate {
    fact: RunFact,
    session: Option<Uuid>,
    played: bool,
    /// The journey and check that a fight entering now is played at.
    road: Option<Within>,
}

/// An edit that could not be saved, for the next start: the whole text, its events as the DM
/// left them (a save refuses words the text cannot hold, so the text can lack them), and the
/// file it was written against. While the file is still that one, the save goes on; else the
/// DM chooses.
#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    text: String,
    events: Vec<Event>,
    base: Option<String>,
    /// It waited for the DM (a conflict, or a file that went), and it waits again.
    waits: bool,
}

/// What a close left for the Timeline. A failed write from before drafts held the whole text
/// (its events before and after the DM's edit) is read once, as a draft that waits for the DM.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Left {
    Draft(Draft),
    Write {
        before: Vec<Event>,
        edited: Vec<Event>,
    },
}

/// The short cause beside an event and the full explanation beside the file's retry.
/// Keep them together so a read or retry clears both at once.
#[derive(Debug)]
pub struct SaveError {
    pub cause: &'static str,
    pub message: String,
}

impl From<String> for SaveError {
    fn from(message: String) -> Self {
        Self {
            cause: "File cannot be saved",
            message,
        }
    }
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

/// The Timeline's save state. A conflict is always an edit that is not saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Edits {
    /// The events are as the file holds them.
    #[default]
    Saved,
    /// A write waits for the DM's pause, or after a failed one for the DM's retry.
    Waiting(SaveDeadline<Duration>),
    /// The file changed on disk under the edits. Saving stops until the DM chooses.
    Conflict,
}

impl Edits {
    /// The DM or a run changed the events. A conflict stays until the DM chooses.
    fn edited(self) -> Self {
        let previous = match self {
            Self::Conflict => return self,
            Self::Waiting(timer) => Some(timer),
            Self::Saved => None,
        };
        let now = Duration::from_secs_f64(splat_design::frame_clock::now().max(0.0));
        Self::Waiting(SaveDeadline::edited(previous, now))
    }
}

/// What the last read found of the file. A file that does not read always says why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum FileRead {
    /// Read as a timeline, or not there yet (no file was ever read).
    #[default]
    Read,
    Unreadable(String),
    /// A read failed under the DM's edit. The edit waits until the file reads as it was.
    Unchecked(String),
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

/// The events and where each run's are: what a reader of them looks a run's events up in. A walk
/// of them is counted (`walks::rows_walked`).
#[derive(Clone, Copy)]
pub struct RunEvents<'a> {
    events: &'a [Event],
    shape: &'a Shape,
}

impl<'a> RunEvents<'a> {
    /// The events that record the run `run`, in the events' order, with their positions.
    pub fn of_run(&self, run: Uuid) -> impl DoubleEndedIterator<Item = (usize, &'a Event)> + 'a {
        let events = self.events;
        let of_run = self.shape.runs.get(&run).map_or(&[][..], Vec::as_slice);
        of_run.iter().map(move |&at| {
            crate::walks::walked(1);
            (at, &events[at])
        })
    }
}

/// [`Book`]'s revisions (issue #1152). `any` advances at each change. `shape` advances with each
/// but a word edit of one event (`Book::edit`), so what is made from the events' order, kinds,
/// lengths, runs and sessions (`Shape`) stays through typing.
#[derive(Clone, Debug)]
struct BookRevision {
    any: Revised<u64>,
    shape: Revised<u64>,
    /// What `shape` names, made at its first read after it advanced.
    made: OnceLock<Arc<Shape>>,
    /// The word edits since `shape` advanced, oldest first: the `any` revision each left, and
    /// the place of its event. At most `WORD_EDITS_KEPT`; `from` is the revision before the
    /// first kept one.
    words: VecDeque<(Revision, WordEdit)>,
    from: Revision,
}

/// The most word edits a book keeps for its readers (`Book::word_edits_since`). A reader
/// that fell further behind makes what it keeps again.
const WORD_EDITS_KEPT: usize = 64;

impl Default for BookRevision {
    fn default() -> Self {
        let any = Revised::new(0);
        let from = any.revision();
        Self {
            any,
            shape: Revised::new(0),
            made: OnceLock::new(),
            words: VecDeque::new(),
            from,
        }
    }
}

impl BookRevision {
    fn next(count: &mut u64) -> Changed {
        *count += 1;
        Changed::Yes
    }

    /// Any change but a word edit: the shape is made again at its next read.
    fn advance(&mut self) {
        self.any.revise(Self::next);
        self.shape.revise(Self::next);
        self.made = OnceLock::new();
        self.words.clear();
        self.from = self.any.revision();
    }

    /// A word edit of one event: the shape stays.
    fn advance_words(&mut self, edit: WordEdit) {
        self.any.revise(Self::next);
        self.words.push_back((self.any.revision(), edit));
        if self.words.len() > WORD_EDITS_KEPT
            && let Some((dropped, _)) = self.words.pop_front()
        {
            self.from = dropped;
        }
    }

    /// The word edits after `seen`, oldest first; none when `seen` is older than the last
    /// change of the shape or than the kept edits.
    fn words_since(&self, seen: Revision) -> Option<Vec<WordEdit>> {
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

    fn shape(&self, events: &[Event]) -> &Arc<Shape> {
        self.made.get_or_init(|| Arc::new(Shape::new(events)))
    }
}

/// One recording suggestion. Its source, key and initial event fields travel together.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedMarker {
    session: Uuid,
    key: String,
    marker: Marker,
}

impl RecordedMarker {
    pub fn new(session: Uuid, recording: &str, marker: Marker) -> Self {
        Self {
            session,
            key: marker.key(session, recording),
            marker,
        }
    }

    pub fn marker(&self) -> &Marker {
        &self.marker
    }
}

/// What the book's events give as a whole, made with one walk of them once per change of the
/// book's shape (`Book::shape`), never per frame or per typed letter.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shape {
    starts: Vec<Option<u64>>,
    days: Vec<u64>,
    now: Option<u64>,
    at: HashMap<String, usize>,
    sessions: HashMap<Option<Uuid>, Vec<usize>>,
    runs: HashMap<Uuid, Vec<usize>>,
    /// The first event added from each recording suggestion, in story order.
    markers: HashMap<String, usize>,
    /// The fights played in each journey, by the journey's id (`Within`).
    fights_in: HashMap<String, Vec<usize>>,
}

impl Shape {
    fn new(events: &[Event]) -> Self {
        crate::walks::walked(events.len());
        let (starts, now) = clock_and_now(events);
        let mut shape = Self {
            days: starts.iter().copied().map(day_number).collect(),
            starts,
            now,
            ..Default::default()
        };
        for (at, event) in events.iter().enumerate() {
            shape.at.insert(event.id.clone(), at);
            if let Some(run) = event.run {
                shape.runs.entry(run).or_default().push(at);
            }
            if !event.marker.is_empty() {
                shape.markers.entry(event.marker.clone()).or_insert(at);
            }
            if let Some(within) = &event.within {
                let fights = shape.fights_in.entry(within.journey.clone());
                fights.or_default().push(at);
            }
            for session in event.sessions() {
                shape.sessions.entry(session).or_default().push(at);
            }
        }
        shape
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

    pub fn open(&mut self, folder: Option<&Path>) {
        let path = folder.map(|folder| folder.join(FILE));
        if self.path == path {
            return;
        }
        // An edit in its pause before saving goes with the file it belongs to.
        self.save();
        if self.unsaved() {
            self.error.get_or_insert_with(|| {
                "Choose what to do with the unsaved timeline before changing folders."
                    .to_owned()
                    .into()
            });
            return;
        }
        // Each result is scoped by its file, so another campaign shows none, and coming back
        // shows them again.
        let (file, story) = (self.file(), std::mem::take(&mut self.story));
        self.results.stories.insert(file, story);
        *self = Self {
            path,
            session_links: std::mem::take(&mut self.session_links),
            results: std::mem::take(&mut self.results),
            ..Default::default()
        };
        self.story = self
            .results
            .stories
            .remove(&self.file())
            .unwrap_or_default();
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

    /// Retry a failed read. A draft stays: the file that came back is then a conflict.
    pub fn retry_read(&mut self) {
        if self.unreadable().is_none() {
        } else if self.unsaved() {
            self.follow(None);
        } else {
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
        match self.path.clone() {
            Some(path) => self.load(read_file(&path), settled_stamp(&path, now)),
            None => self.load(Err(io::ErrorKind::NotFound.into()), None),
        }
    }

    /// The file as it is now, and whether it is still what Splat last read or wrote.
    fn look(&self, path: &Path) -> (io::Result<Vec<u8>>, bool) {
        let read = read_file(path);
        let same = match &read {
            Ok(bytes) => self.baseline.as_ref() == Some(bytes),
            Err(error) => error.kind() == io::ErrorKind::NotFound && self.baseline.is_none(),
        };
        (read, same)
    }

    /// Follow the file: take in a change of it, or stop before the DM's edit when it changed
    /// under one. False when the events are not the file's with only the DM's own edits since.
    fn follow(&mut self, poll: Option<SystemTime>) -> bool {
        if let Some(path) = self.path.clone() {
            // Taken before the read, so it can only describe bytes at least that new.
            let stamp = poll.and_then(|now| settled_stamp(&path, now));
            if stamp.is_none() || stamp != self.checked {
                match self.look(&path) {
                    (_, true) => {
                        self.checked = stamp;
                        if matches!(self.read, FileRead::Unchecked(_)) {
                            self.read = FileRead::Read;
                        }
                    }
                    // Only the fight's own update waits: it is made again on the new events.
                    (read, false) if !self.unsaved() || self.run.is_some() => {
                        self.load(read, stamp);
                    }
                    (Err(error), false) if error.kind() == io::ErrorKind::NotFound => self.went(),
                    // The edit waits, unchanged, until the file can be read.
                    (Err(error), false) => {
                        self.read = FileRead::Unchecked(FileFault::read(FILE, &error).message());
                    }
                    _ => {
                        self.read = FileRead::Read;
                        self.edits = Edits::Conflict;
                    }
                }
            }
        }
        !self.conflict() && self.unreadable().is_none()
    }

    /// The file is gone. Its events stay, and there is no other version to choose from.
    fn went(&mut self) {
        self.baseline = None;
        if self.conflict() {
            self.edits = Edits::Saved.edited();
        }
        self.read = FileRead::Gone(format!(
            "{FILE} is gone from the folder. It may have been moved or renamed. Splat will not start another by itself."
        ));
    }

    /// Take the file's version in place of the book's.
    fn load(&mut self, read: io::Result<Vec<u8>>, stamp: Option<Stamp>) {
        // Another version of the file ends the Undo of the last reload.
        self.results.reloaded.end(&self.file());
        self.edits = Edits::Saved;
        self.error = None;
        self.checked = stamp;
        self.revision.advance();
        let had = self.baseline.take().is_some() || self.gone();
        let found = match read {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string());
                let read = text.and_then(|text| {
                    check_version(text)?;
                    Ok(formats::read(text, Some(&self.session_links)))
                });
                self.baseline = Some(bytes);
                read.map_err(|error| {
                    format!("{FILE} could not be read, so Splat did not change it. {error}")
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && had => return self.went(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(formats::read(&Story::default().text(&[]), None))
            }
            Err(error) => Err(FileFault::read(FILE, &error).message()),
        };
        match found {
            Ok(read) => {
                let old = std::mem::replace(&mut self.story, read.story);
                self.story.keep_hidden(old);
                self.events = read.events;
                self.flags = read.flags;
                self.days_written = read.days;
                self.read = FileRead::Read;
            }
            Err(error) => {
                self.events.clear();
                self.read = FileRead::Unreadable(error);
                return;
            }
        }
        self.link_titles = self
            .events
            .iter()
            .zip(day_numbers(&self.events))
            .map(|(event, day)| (event.id.clone(), reference_label(event, day)))
            .collect();
        self.end_acts_that_changed();
        // What waited for a file that reads: a draft, then the fight's update on top of it.
        if let Some(draft) = self.draft.take() {
            self.resume(draft);
        }
        if let Some(run) = self.run.take() {
            self.record_update(run);
        }
    }

    /// Note an edit. It saves after a short pause, or at the next `save`. One walk of the
    /// events, once per change: a word edit of one event goes through `edit`, which walks none.
    pub fn touch(&mut self) {
        self.revision.advance();
        self.story.spell(&self.events, &self.session_links);
        self.noted_edit();
        self.end_acts_that_changed();
        for (at, day) in day_numbers(&self.events).into_iter().enumerate() {
            self.follow_link_title(at, day);
        }
    }

    /// What every edit notes: the book waits for its pause to save, and the results an edit
    /// ends go. A refused Undo's answer ends as at any act; its result stays while it holds.
    fn noted_edit(&mut self) {
        let file = self.file();
        undo::answered(self, Self::acts, |act| act.owner.file == file);
        self.results.reloaded.end(&file);
        self.run = None;
        self.edits = self.edits.edited();
    }

    /// A title, a change of kind or a new day number can change a link's words.
    fn follow_link_title(&mut self, at: usize, day: u64) {
        let event = &self.events[at];
        let label = reference_label(event, day);
        if let Some(old_label) = self.link_titles.insert(event.id.clone(), label.clone())
            && old_label != label
        {
            let labels = self.renamed_links.entry(event.id.clone()).or_default();
            if !labels.contains(&old_label) {
                labels.push(old_label);
            }
        }
    }

    /// The events' acts, for the one Undo path (`design::results::undo`).
    fn acts(&mut self) -> &mut Undos<EventAct> {
        &mut self.results.acts
    }

    /// An event's last act ends at any change that its Undo cannot put back (`EventAct::stands`).
    fn end_acts_that_changed(&mut self) {
        undo::changed(self, Self::acts);
    }

    /// The DM's act on the event at `at`: change it, and keep the act with its Undo.
    fn act(&mut self, at: usize, what: Act, change: impl FnOnce(&mut Event)) -> Ticket {
        self.story.spell(&self.events, &self.session_links);
        let before = self
            .story
            .piece(at)
            .cloned()
            .expect("the story has each event");
        change(&mut self.events[at]);
        self.touch();
        self.record(at, How::Edit(before), what)
    }

    /// Keep an act on the event at `at`, as it is now, in place of its older one.
    fn record(&mut self, at: usize, how: How<Piece<Event>>, what: Act) -> Ticket {
        self.story.spell(&self.events, &self.session_links);
        let after = self
            .story
            .piece(at)
            .expect("the story has each event")
            .clone();
        let label = after.item.label(self.shape().days[at]);
        let owner = self.of_event(&after.item.id);
        if matches!(what, Act::Added) {
            let file = self.file();
            self.results.latest_add.insert(file, owner.id.clone());
        }
        self.results.acts.record(EventAct {
            owner,
            item: ItemAct { after, how },
            label,
            what,
        })
    }

    /// Keep the add of `id`, as the event is now, with its Undo. Its ticket, for a page that
    /// holds the Undo of an add it made.
    pub fn record_added(&mut self, id: &str) -> Option<Ticket> {
        let at = self.position(id)?;
        Some(self.record(at, How::Add, Act::Added))
    }

    /// The version of the events' acts: a page that holds an act's ticket reads it again only
    /// when this changed, so an unchanged frame visits no act.
    pub fn acts_revision(&self) -> Revision {
        self.results.acts.revision()
    }

    /// The act that `ticket` names, for a footer of the open campaign.
    pub fn act_view(&self, ticket: &Ticket) -> Option<Shown<'_, EventAct>> {
        let shown = self.results.acts.get_by(ticket)?;
        (shown.value().owner.file == self.file()).then_some(shown)
    }

    /// The add that `ticket` names, while it stands (no newer act on that event and no change
    /// of it): `Some` with the refusal of its last Undo, if any.
    pub fn added_by(&self, ticket: &Ticket) -> Option<Option<Refusal>> {
        let shown = self.results.acts.get_by(ticket)?;
        shown.value().is_added().then(|| shown.refusal().cloned())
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
                if act.placed_up().is_some() {
                    index.moves.push(position);
                } else if act.is_added() {
                    index.added.get_or_insert_with(|| act.owner.clone());
                    for session in act.event().sessions() {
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

    /// The event's last act. Its removal is not here: the event has no row.
    pub fn event_act(&self, id: &str) -> Option<Shown<'_, EventAct>> {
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

    /// Move it here changes the fight's sessions. The session's footer borrows the result.
    pub fn move_run_to_session(&mut self, run: Uuid, session: Uuid) -> Option<Ticket> {
        let at = self.events.iter().position(|e| e.run == Some(run))?;
        Some(self.act(at, Act::RunMoved, |event| event.move_run_to(session)))
    }

    /// Undo the act that `ticket` names: the one inverse of every act. First the book follows
    /// the file, and the act waits for the answer. Then the event gets its old piece back, while
    /// the story is as the act left it; else the result stays and says why, on every page that
    /// holds the ticket. The event's id, when it worked.
    pub fn undo(&mut self, ticket: &Ticket) -> Option<String> {
        let file = self.file();
        // An Undo needs the file as it is: one that went or does not parse refuses it too.
        let read = |book: &mut Self, act: &EventAct| {
            let read = book.read_if_changed() && book.unreadable().is_none();
            book.story.spell(&book.events, &book.session_links);
            read.then_some(()).ok_or_else(|| act.refusal())
        };
        let Undone::Done(act, ()) = undo::press(self, Self::acts, ticket, &file.0, read) else {
            return None;
        };
        self.touch();
        self.story.undone(&act.owner.id);
        // A journey's checks are saved at once, and so is their Undo.
        if matches!(act.what, Act::Checks(_)) {
            self.save();
        }
        Some(act.owner.id)
    }

    /// The whole file as the book has it.
    fn text(&self) -> String {
        self.story.text(self.shape().days())
    }

    /// The last read or written file, by its content: a draft is of one version.
    fn base(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let bytes = self.baseline.as_ref()?;
        Some(format!("{:x}", Sha256::digest(bytes)))
    }

    /// A draft from before a close. While the file is the one it was written against, its save
    /// goes on.
    fn resume(&mut self, left: Left) {
        let draft = self.draft_of(left);
        if self.baseline.as_deref() == Some(draft.text.as_bytes()) {
            return;
        }
        let goes_on = !draft.waits && draft.base == self.base();
        let mine = formats::read(&draft.text, Some(&self.session_links));
        self.hold(mine.story, draft.events);
        if goes_on {
            self.edits = Edits::Saved.edited();
        } else if self.baseline.is_none() {
            // A file that went waits for Save again: Splat starts none by itself.
            self.went();
        }
    }

    /// Put a draft over the file's version. The DM chooses between them.
    fn hold(&mut self, draft: Story, events: Vec<Event>) {
        let file = std::mem::replace(&mut self.story, draft);
        self.story.compare(&file);
        self.events = events;
        self.story.spell(&self.events, &self.session_links);
        self.revision.advance();
        self.end_acts_that_changed();
        self.edits = Edits::Conflict;
    }

    /// Keep an edit that the file refuses through a close or a crash.
    pub fn recover(&mut self, drafts: &mut recovery::Drafts) {
        if self.path.is_none() {
            return;
        }
        // A campaign has one Timeline. Its session folder can move while Splat is closed.
        let (claim, left) =
            drafts.claim::<Left>(&self.draft_editor, recovery::Kind::TIMELINE_FAILED);
        // An older draft is laid over the file's events, so it waits for a file that reads.
        let mut resumed = false;
        if let Some(left) = left {
            if self.unreadable().is_some() {
                self.draft = Some(left);
            } else {
                self.resume(left);
                // Its words stay drafted until they are written, or the DM edits them.
                (self.drafted, resumed) = (Some(self.revision()), true);
            }
        }
        let now = Some(self.revision());
        let drafted = self.drafted == now && (resumed || claim.is_open(drafts));
        if self.draft.is_some() || (self.unsaved() && drafted) {
            claim.unchanged(drafts);
        } else if self.unsaved() && (self.not_saved() || self.gone() || claim.is_open(drafts)) {
            // A draft that exists follows the DM's edits until they are written.
            self.story.spell(&self.events, &self.session_links);
            claim.update(
                drafts,
                Draft {
                    text: self.text(),
                    events: self.events.clone(),
                    base: self.base(),
                    waits: self.conflict() || self.gone(),
                },
            );
            self.drafted = now;
        } else {
            claim.resolved(drafts);
        }
    }

    fn draft_of(&self, left: Left) -> Draft {
        let (before, edited) = match left {
            Left::Draft(draft) => return draft,
            Left::Write { before, edited } => (before, edited),
        };
        // Its rows are the edited ones, or for an add, a delete or a move, all of them.
        let mut events = edited;
        if before
            .iter()
            .map(|e| &e.id)
            .eq(events.iter().map(|e| &e.id))
        {
            let mut all = self.events.clone();
            for event in events {
                match self.position(&event.id) {
                    Some(at) => all[at] = event,
                    None => all.push(event),
                }
            }
            events = all;
        }
        let mut story = self.story.clone();
        story.spell(&events, &self.session_links);
        Draft {
            text: story.text(&day_numbers(&events)),
            events,
            base: None,
            waits: true,
        }
    }

    pub fn conflict_comparison(&self) -> Result<Compared, String> {
        let path = self.path.as_ref().ok_or("No campaign is open.")?;
        let disk = fs::read_to_string(path).map_err(|e| FileFault::read(FILE, &e).message())?;
        Ok(Compared {
            revision: self.revision(),
            draft: self.text().into(),
            disk: disk.into(),
        })
    }

    /// Autosave, the DM's retry and the overwrite report a refused write the same way.
    fn write(&mut self, expected: Option<Vec<u8>>, text: String) {
        if let Err(mut error) = self.try_write(expected, text) {
            error.message.insert_str(0, "The timeline was not saved. ");
            self.error = Some(error);
        }
    }

    /// Replace the file while it holds `expected`.
    fn try_write(&mut self, expected: Option<Vec<u8>>, text: String) -> Result<(), SaveError> {
        use splat_campaign::file_batch::{Written, write};
        let path = self.path.clone().ok_or("No campaign is open.".to_owned())?;
        let read = formats::read(&text, Some(&self.session_links));
        if let Some(event) = formats::not_read_back(&self.events, &read.events) {
            return Err(format!(
                "{FILE} cannot hold the words of “{}”. Take out “%% splat”, and “*” at the ends of its title.",
                event.label(0)
            )
            .into());
        }
        let folder = path.parent().unwrap_or(&path);
        if !folder.is_dir() {
            return Err(SaveError {
                cause: "Session folder not found",
                message: format!(
                    "Session folder is gone: {}. Edit the session folder in Session.",
                    folder.display()
                ),
            });
        }
        match write(&path, expected.as_deref(), text.as_bytes()) {
            Written::Done(()) | Written::Unsynced(..) => {}
            Written::Refused(refusal) if let Some(fault) = refusal.fault(&path) => {
                return Err(SaveError {
                    cause: fault.cause(),
                    message: fault.message(),
                });
            }
            outcome => {
                // The path holds other words now: a choice, not a retry.
                self.edits = Edits::Conflict;
                let words = "Timeline.md changed again on disk. Compare it before saving.";
                return Err(match outcome {
                    Written::Refused(_) => words.to_owned(),
                    outcome => outcome.words(&path).unwrap_or_default(),
                }
                .into());
            }
        }
        self.story.saved();
        self.read = FileRead::Read;
        self.flags = read.flags;
        self.days_written = read.days;
        self.baseline = Some(text.into_bytes());
        self.checked = None;
        self.edits = Edits::Saved;
        self.run = None;
        self.error = None;
        self.revision.advance();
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
        // The file is read first, so an update of the fight alone goes on top of its new words.
        if self.unsaved() && self.path.is_some() && self.follow(None) && self.unsaved() {
            self.story.spell(&self.events, &self.session_links);
            self.write(self.baseline.clone(), self.text());
        }
    }

    /// `Try to save again`, after a failed write.
    pub fn retry_save(&mut self) {
        self.error = None;
        if self.gone() {
            self.save_again();
        } else {
            self.save();
        }
    }

    /// An edit typed against an older version of an event meets a newer one from the file:
    /// saving waits for the DM's choice, as for any edit made on both sides.
    pub fn edited_over_disk(&mut self) {
        self.touch();
        self.edits = Edits::Conflict;
    }

    /// An earlier comparison cannot authorize a later draft or another campaign.
    pub fn overwrite(&mut self, PendingOverwrite(shown): PendingOverwrite) {
        if self.conflict() && self.revision() == shown.revision {
            let expected = shown.disk.as_bytes().to_vec();
            self.write(Some(expected), shown.draft.to_string());
        }
    }

    /// The file went, and the DM keeps these events: they go where it was.
    pub fn save_again(&mut self) {
        if !self.gone() {
            return;
        }
        // A draft that waited for a file that reads is what the DM keeps.
        if let Some(left) = self.draft.take() {
            let draft = self.draft_of(left);
            let story = formats::read(&draft.text, Some(&self.session_links)).story;
            (self.story, self.events) = (story, draft.events);
            self.revision.advance();
        }
        // It waits until it is written: a failed one stays gone, for the DM's retry.
        self.edits = Edits::Saved.edited();
        if let Some(run) = self.run.take() {
            self.apply_run(&run);
        }
        self.story.spell(&self.events, &self.session_links);
        // Only while the file is still missing: one that came back is the DM's to compare.
        self.write(None, self.text());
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

    /// The version of the events and the file's bytes: what a `Memo` keys them by.
    pub fn revision(&self) -> Revision {
        self.revision.any.revision()
    }

    pub fn changes(&self) -> u64 {
        *self.revision.any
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
    pub fn shape(&self) -> Arc<Shape> {
        self.revision.shape(&self.events).clone()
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
            // The field the DM left is settled before another takes the draft.
            checks::settle_length(self, Some(at));
            self.length.type_words(&self.events[at], after);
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
        let mut changed = self.events[at].clone();
        if change.apply(&mut changed) {
            self.act(at, Act::Choice(change), |event| *event = changed);
        }
    }

    /// Change the event `id` with `edit`, as one field of its form: the one path of a form's
    /// edit. A change of its words alone (title, place, notes, result) is a word edit: the
    /// book's shape stays, and only this event's own records follow . Any other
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
        self.results.acts.end(&self.of_event(id));
        if !words_only(&before, after) {
            self.touch();
            return true;
        }
        let title = before.title != after.title;
        if title {
            self.names.forget();
        }
        self.revision.advance_words(WordEdit {
            at,
            road: title && after.kind == Kind::Travel,
            carry: CarryInput::of(&before) != CarryInput::of(after),
        });
        self.story.edit(at, after, &self.session_links);
        self.noted_edit();
        let day = self.shape().days[at];
        self.follow_link_title(at, day);
        true
    }

    /// The events, in their order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The events, for a test to change before `touch`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn events_mut(&mut self) -> &mut Vec<Event> {
        self.revision.advance();
        &mut self.events
    }

    /// The events with each run's looked up (issue #1048).
    pub fn run_events(&self) -> RunEvents<'_> {
        RunEvents {
            events: &self.events,
            shape: self.revision.shape(&self.events),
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

    /// The event `id` has words or a place that wait for the save: the one answer for its
    /// list row's mark, its title's mark and its save word (issue #1155).
    pub fn event_unsaved(&self, id: &str) -> bool {
        self.length.pending(id) || self.unsaved() && self.story.unsaved(id)
    }

    /// Read the replacement before giving up the draft. If the file is missing or
    /// damaged, the comparison keeps showing the fault and the draft stays open.
    pub fn reload_keeping_undo(&mut self) {
        let Some(Ok(bytes)) = self.path.as_deref().map(read_file) else {
            return;
        };
        if !std::str::from_utf8(&bytes).is_ok_and(|text| check_version(text).is_ok()) {
            return;
        }
        let (draft, events) = (self.story.clone(), self.events.clone());
        self.load(Ok(bytes), None);
        self.results.reloaded.record(Reloaded {
            file: self.file(),
            draft,
            events,
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dropped(&self) -> Option<usize> {
        let shown = self.results.reloaded.get(&self.file())?;
        Some(shown.value().count())
    }

    /// The Undo of the last reload (`Reloaded`).
    pub fn undo_reload(&mut self, ticket: Ticket) {
        let file = self.file();
        let reloaded: undo::Store<Reloaded> = |book| &mut book.results.reloaded;
        undo::press(self, reloaded, &ticket, &file.0, |_, _| Ok(()));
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
            FileRead::Unreadable(why) | FileRead::Unchecked(why) | FileRead::Gone(why) => Some(why),
        }
    }

    /// The file was here, and it is gone (`unreadable` says so).
    pub fn gone(&self) -> bool {
        matches!(self.read, FileRead::Gone(_))
    }

    pub fn not_saved(&self) -> bool {
        match self.edits {
            Edits::Saved => false,
            Edits::Waiting(_) => self.error.is_some() || self.unreadable().is_some(),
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
            self.follow(Some(now));
        }
    }

    /// An act that needs the newest events checks the bytes, even if the stamp is unchanged.
    /// False: the file changed under an edit, or could not be read under one, so the events
    /// may lack what it holds. A file that reads but does not parse is read: `unreadable` says
    /// why, as the act's own answer.
    pub fn read_if_changed(&mut self) -> bool {
        self.check_copies(SystemTime::now());
        self.follow(None);
        let missed = matches!(self.read, FileRead::Unchecked(_) | FileRead::Gone(_));
        !self.conflict() && !(missed && self.unsaved())
    }

    /// Does the file still hold what Splat last read or wrote? Another file's Undo asks this
    /// before it removes a file that an event names.
    pub fn file_unchanged(&self) -> Result<bool, String> {
        let Some(path) = self.path() else {
            return Ok(true);
        };
        match self.look(path) {
            (Err(error), false) if error.kind() != io::ErrorKind::NotFound => {
                Err(FileFault::read(FILE, &error).message())
            }
            (_, same) => Ok(same && self.unreadable().is_none()),
        }
    }

    /// Where a new event of this session goes: after the session's last event, or at the end. A
    /// rest found in an old recording belongs with its session, not after what happened since.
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
        check_version(&text).ok()?;
        Some(formats::read(&text, Some(&self.session_links)).events)
    }

    /// A run's fight that was placed in a journey goes after its session's last event, as any
    /// fight does, and is saved: its check changed in the merge of the save that placed it.
    pub fn leave_journey(&mut self, run: Uuid) {
        let Some(from) = self.events.iter().position(|event| event.run == Some(run)) else {
            return;
        };
        let mut event = self.events.remove(from);
        event.within = None;
        let to = self.session_end(event.own_session());
        self.events.insert(from, event);
        self.move_event(from, to);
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

    /// Insert the rest at the fight in story order, in the session shown before the press.
    pub fn rest_after_fight(&mut self, owner: &OfEvent, session: Option<Uuid>) -> Option<String> {
        let at = self
            .position(&owner.id)
            .filter(|_| owner.file == self.file())?;
        self.events[at].run?;
        Some(self.add_at(at + 1, Event::new(new_id(), Kind::LongRest, session)))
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
        let Some(at) = self.position(id) else {
            return;
        };
        let event = &self.events[at];
        if event.kind != Kind::LongRest
            || event.restores == restores
            || (restores && event.own_session().is_none())
        {
            return;
        }
        // Counting a historical rest sets starting HP for its session. It never
        // becomes a live rest. An existing ruling keeps its place across toggles.
        let order = match event.starting_hp_order() {
            0 if restores => self.next_order(),
            _ => event.hp_order,
        };
        self.act(at, Act::Ruling, |event| {
            event.restores = restores;
            event.hp_order = order;
        });
    }

    pub fn ruling_shown(&self, id: &str) -> Option<Shown<'_, EventAct>> {
        self.event_act(id).filter(|shown| shown.value().is_ruling())
    }

    pub fn choice_shown(&self, id: &str) -> Option<Shown<'_, EventAct>> {
        self.event_act(id)
            .filter(|shown| shown.value().choice().is_some())
    }

    pub fn checks_done(&self, id: &str) -> Option<Shown<'_, EventAct>> {
        self.event_act(id)
            .filter(|shown| shown.value().checks().is_some())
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
            let order = self.events.iter().map(|event| event.id.clone()).collect();
            let (from, to) = (index, at);
            self.record(at, How::Place { from, to, order }, Act::Placed);
        }
        Ok(())
    }

    fn move_event(&mut self, from: usize, to: usize) {
        let event = self.events.remove(from);
        self.events.insert(to, event);
        self.story.place(from, to);
    }

    /// The Place after results of this book's file, newest first, to show. A move ends every
    /// older one, as it changes the order they left.
    pub fn placed_shown(&self) -> impl Iterator<Item = Shown<'_, EventAct>> {
        let moves = self.with_act_index(|index| index.moves.clone());
        moves
            .into_iter()
            .filter_map(|position| self.results.acts.at_position(position))
    }

    /// One press and one step of undo, not a dialog.
    pub fn remove(&mut self, id: &str) {
        self.remove_linked(id, Vec::new(), false);
    }

    /// `mentions`: the notes that link to the event, for its notice.
    pub fn remove_linked(&mut self, id: &str, mentions: Vec<(Uuid, String)>, reopen: bool) {
        let Some(at) = self.position(id) else {
            return;
        };
        self.story.spell(&self.events, &self.session_links);
        let after = self
            .story
            .piece(at)
            .expect("the story has each event")
            .clone();
        let label = after.item.label(self.shape().days[at]);
        let owner = self.of_event(id);
        let follows = at.checked_sub(1).map(|at| self.events[at].id.clone());
        self.events.remove(at);
        self.touch();
        self.results.acts.record(EventAct {
            owner,
            item: ItemAct {
                after,
                how: How::Remove { follows },
            },
            label,
            what: Act::Removed(Removal {
                action: REMOVAL_ACTIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                mentions,
                reopen,
            }),
        });
    }

    /// The removals of this book's file, newest first.
    pub fn removals(&self) -> impl Iterator<Item = &EventAct> {
        self.results
            .acts
            .newest_first(self.path().unwrap_or_else(|| Path::new("")))
            .map(|shown| shown.value())
            .filter(|act| act.removal().is_some())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn removed(&self) -> Option<&str> {
        self.removals().next().map(EventAct::label)
    }

    /// What a run says now. `played` means it changed while open, and it was not only opened.
    #[cfg(any(test, feature = "test-support"))]
    pub fn record_run(&mut self, fact: &RunFact, session: Option<Uuid>, played: bool) {
        self.record_update(RunUpdate {
            fact: fact.clone(),
            session,
            played,
            road: None,
        });
    }

    /// Every run sits on the timeline without a step from the DM. The DM's words stay, and so
    /// does the DM's undo, because a new round is not an edit. While the DM has no edit that
    /// waits, the update is kept, to be made again on a file that changed or could not be read.
    fn record_update(&mut self, update: RunUpdate) {
        let alone = !self.unsaved() || self.run.is_some();
        if self.unreadable().is_none() {
            self.apply_run(&update);
        }
        if alone && (self.unsaved() || self.unreadable().is_some()) {
            self.run = Some(update);
        }
    }

    /// The order for what is played or ruled on next.
    pub fn next_order(&self) -> u64 {
        next_order(
            self.events
                .iter()
                .chain(self.removals().map(EventAct::event)),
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
        self.record_update(RunUpdate {
            fact: fact.clone(),
            session,
            played,
            road: road.cloned(),
        });
    }

    fn apply_run(&mut self, update: &RunUpdate) {
        let RunUpdate {
            fact,
            session,
            played,
            road,
        } = update;
        let session = *session;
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
                        self.story.spell(&self.events, &self.session_links);
                        self.story.take_back(index);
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
                if *played {
                    let next = self.next_order();
                    if self.events[index].record_play(session, next) {
                        self.touch();
                    }
                }
            }
            None => {
                let order = self.next_order();
                let road = road
                    .as_ref()
                    .and_then(|within| Some((self.journey_place(within)?, within.clone())));
                let (at, within) = match road {
                    Some((at, within)) => (at, Some(within)),
                    None => (self.session_end(session), None),
                };
                let event = automatic(new_id(), result, order, within);
                self.events.insert(at, event);
                self.touch();
            }
        }
    }

    /// A fight begun from a journey's check goes after that journey and the fights in it at
    /// the same or an earlier check. None when the journey is gone.
    fn journey_place(&self, within: &Within) -> Option<usize> {
        let after = self.position(&within.journey)? + 1;
        let earlier = self.events[after..].iter().take_while(|other| {
            other
                .within
                .as_ref()
                .is_some_and(|other| other.journey == within.journey && other.at <= within.at)
        });
        Some(after + earlier.count())
    }

    /// The event added from this suggestion, even after an edit or a move.
    pub fn suggested_event(&self, source: &RecordedMarker) -> Option<&Event> {
        self.events.get(*self.shape().markers.get(&source.key)?)
    }

    /// A transcript suggestion becomes a normal Timeline add. Both views use this one ticket.
    pub fn add_marker(&mut self, source: &RecordedMarker) -> Option<Ticket> {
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
        Some(self.record(at, How::Add, Act::Added))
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

    /// An outside change under an edit always asks. The draft survives a crash and a moved
    /// folder, and Overwrite needs a comparison of the draft as it is now. Words the file
    /// cannot hold survive a restart whole.
    #[test]
    fn a_conflict_draft_survives_a_restart_and_overwrite_needs_a_fresh_comparison() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        let road = book.add(Kind::Travel, None);
        book.save();
        let path = dir.path().join(FILE);
        let saved = fs::read(&path).unwrap();
        let notes = "Copied: Round 2 %% splat order=1 %% and the words after it.";
        book.edit_event(&road, |event| event.notes = notes.into());
        book.save();
        assert_eq!(fs::read(&path).unwrap(), saved, "the file cannot hold them");
        let mut drafts = splat_content::recovery::Drafts::new(Some(Uuid::from_u128(9)));
        book.recover(&mut drafts);
        drafts.restart();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        assert_eq!(
            book.events[0].notes, notes,
            "the refused words come back whole"
        );
        drafts.restart();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        let restored = &book.events[0].notes;
        assert_eq!(
            restored, notes,
            "until they are written, a restart finds them"
        );
        let more = format!("{notes} More.");
        book.edit_event(&road, |event| event.notes.clone_from(&more));
        book.recover(&mut drafts);
        drafts.restart();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        let restored = &book.events[0].notes;
        assert_eq!(
            restored, &more,
            "an edit of a recovered draft stays drafted"
        );
        book.save();
        assert_eq!(fs::read(&path).unwrap(), saved);

        let dir = tempfile::tempdir().unwrap();
        let mut book = self::book(dir.path());
        book.add(Kind::Travel, None);
        let other = book.add(Kind::Travel, None);
        book.save();
        let path = dir.path().join(FILE);
        let before = fs::read_to_string(&path).unwrap();
        book.events[0].title = "My road".into();
        book.touch();
        let disk = before.replace(
            &format!("- Travel ^{other}"),
            &format!("- Travel: **Their road** ^{other}"),
        );
        assert_ne!(disk, before);
        fs::write(&path, &disk).unwrap();
        book.save();
        assert!(book.conflict(), "another event's change asks too");
        let shown = book.conflict_comparison().unwrap();
        assert_eq!(shown.texts().1.as_ref(), disk);
        let mut drafts = splat_content::recovery::Drafts::new(Some(Uuid::from_u128(7)));
        book.recover(&mut drafts);
        drafts.finish();
        let first = book.events[0].id.clone();
        book.edit_event(&first, |e| e.notes = "A warning on the bridge".into());
        book.recover(&mut drafts);
        book.overwrite(shown.ask_to_overwrite());
        assert!(book.conflict(), "the draft changed after comparison");
        assert_eq!(fs::read_to_string(&path).unwrap(), disk);
        let draft = book.conflict_comparison().unwrap().draft;
        drafts.restart();
        // The campaign moved its session folder before the DM reopened it.
        let moved = tempfile::tempdir().unwrap();
        fs::rename(&path, moved.path().join(FILE)).unwrap();
        let path = moved.path().join(FILE);
        let mut book = self::book(moved.path());
        book.recover(&mut drafts);
        book.save_pending();
        assert!(book.conflict());
        assert_eq!(book.events[0].notes, "A warning on the bridge");
        let shown = book.conflict_comparison().unwrap();
        assert_eq!(shown.draft, draft);
        assert_eq!(shown.disk.as_ref(), disk);
        book.overwrite(shown.ask_to_overwrite());
        assert!(!book.unsaved());
        assert_eq!(fs::read_to_string(&path).unwrap(), draft.as_ref());
        // A crash after Overwrite but before local cleanup does not restore a stale edit.
        drafts.restart();
        let mut again = self::book(moved.path());
        again.recover(&mut drafts);
        assert!(!again.unsaved());
        assert!(drafts.is_empty());
        // A failed write that an older Splat left (the edited rows before and after) is read
        // once, as a draft that waits for the DM.
        #[derive(serde::Serialize)]
        struct Write<'a> {
            before: [&'a Event; 1],
            edited: [Event; 1],
        }
        let mut edited = again.events[0].clone();
        edited.notes = "Older words".into();
        let kind = recovery::Kind::TIMELINE_FAILED;
        let (claim, _) = drafts.claim::<()>(&again.draft_editor, kind);
        let before = [&again.events[0]];
        claim.update(
            &mut drafts,
            Write {
                before,
                edited: [edited],
            },
        );
        drafts.restart();
        let mut old = self::book(moved.path());
        old.recover(&mut drafts);
        assert!(old.conflict(), "the DM chooses");
        assert_eq!(old.events[0].notes, "Older words");
        assert_eq!(old.events.len(), again.events.len());
        assert_eq!(fs::read_to_string(&path).unwrap(), draft.as_ref());
    }

    /// A fight's own update never asks: it is made again on the file as it is now.
    #[test]
    fn a_run_update_is_made_again_on_a_file_that_changed() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        for _ in 0..3 {
            book.add(Kind::Travel, None);
        }
        book.record_run(&fact(RunState::Running), None, true);
        book.save();
        let path = dir.path().join(FILE);
        let mut outside = parse(&fs::read_to_string(&path).unwrap()).unwrap();
        outside.remove(1);
        outside.swap(0, 1);
        let mut added = outside[0].clone();
        added.id = "t-outside".into();
        added.title = "Outside addition".into();
        outside.push(added);
        let text = formats::render(&outside, &BTreeMap::new());
        fs::write(&path, format!("{text}\nOutside prose.\n")).unwrap();
        let next = RunFact {
            round: 4,
            ..fact(RunState::Running)
        };
        book.record_run(&next, None, true);
        book.save();
        let error = &book.error;
        assert!(
            !book.unsaved(),
            "the fight's update saves on the new file: {error:?}"
        );
        outside[2].result = "Round 4".into();
        assert_eq!(book.events, outside);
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
            assert!(formats::render(&[event.clone()], &BTreeMap::new()).contains(stored));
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
        fs::write(&path, formats::render(&[repaired], &BTreeMap::new())).unwrap();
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
            (
                1501,
                book.baseline.as_ref().unwrap().len() + 1500 * note.len()
            )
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
            // The result and Splat's own line of play change; the DM's lines stay.
            let noise = |raw: &str| {
                raw.lines()
                    .filter(|l| !l.starts_with("  - Result:") && !l.starts_with("  %% splat"))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            assert_eq!(noise(&before), noise(&after));
            assert_ne!(before, after);
        }
    }
    #[test]
    fn fights_that_keep_hp_after_a_rest_follow_phase_and_session() {
        use crate::encounter_run::{SavedRunInfo, Standing};
        use crate::saved_runs::{RunsNow, SavedRuns};

        let owner = Some(Uuid::from_u128(1));
        let continued = Some(Uuid::from_u128(2));
        let elsewhere = Some(Uuid::from_u128(3));
        let id = Uuid::from_u128(4);
        let mut fight = event(Kind::Encounter, "");
        fight.title = "Bridge Ambush".into();
        fight.set_own_session(owner);
        fight.run = Some(id);
        fight.record_play(continued, 1);

        let run = |standing, setup, label: &str| SavedRunInfo {
            id: Some(id),
            label: label.into(),
            setup,
            ..SavedRunInfo::fixture("bridge.json", "Bridge Ambush", standing)
        };
        let paused = run(Standing::Unfinished, false, "Round 2 · Paused");
        let running = run(Standing::Unfinished, false, "Round 3");
        let ended = run(Standing::Ended, false, "Ended · Round 1");
        let wrong_id = SavedRunInfo {
            id: Some(Uuid::from_u128(5)),
            ..paused.clone()
        };
        let other_copy = SavedRunInfo {
            path: "bridge-copy.json".into(),
            ..paused.clone()
        };
        let keeps_hp: &[&str] = &["Bridge Ambush"];
        let no_fights: &[&str] = &[];
        let cases = [
            ("no saved run", owner, vec![], None, no_fights),
            ("wrong run ID", owner, vec![wrong_id], None, no_fights),
            (
                "Setup",
                owner,
                vec![run(Standing::Unfinished, true, "Setup · Paused")],
                None,
                no_fights,
            ),
            (
                "copy in Setup",
                owner,
                vec![run(Standing::Unfinished, true, "Copy 2 · Setup · Paused")],
                None,
                no_fights,
            ),
            (
                "outside change in Setup",
                owner,
                vec![run(
                    Standing::Unfinished,
                    true,
                    "Changed on disk · Setup · Paused",
                )],
                None,
                no_fights,
            ),
            (
                "paused in owner",
                owner,
                vec![paused.clone()],
                None,
                keeps_hp,
            ),
            (
                "paused in continued session",
                continued,
                vec![paused.clone()],
                None,
                keeps_hp,
            ),
            (
                "paused elsewhere",
                elsewhere,
                vec![paused.clone()],
                None,
                no_fights,
            ),
            ("ended", owner, vec![ended.clone()], None, no_fights),
            ("live only", owner, vec![], Some(running.clone()), keeps_hp),
            (
                "live did end",
                owner,
                vec![paused],
                Some(ended.clone()),
                no_fights,
            ),
            (
                "live resumed",
                owner,
                vec![ended.clone()],
                Some(running),
                keeps_hp,
            ),
            (
                "live ended with a paused copy",
                owner,
                vec![other_copy],
                Some(ended),
                keeps_hp,
            ),
        ];
        for (name, session, disk, live, expected) in cases {
            let disk = SavedRuns::new(disk);
            let runs = RunsNow::new(live, &disk).as_they_stand();
            let names = fights_that_keep_hp(std::slice::from_ref(&fight), session, &runs);
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            assert_eq!(names.as_slice(), expected, "{name}");
        }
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
    fn the_clock_counts_only_minutes_after_the_first_day() {
        let chunks = [0_u64, 1, 60, 1439, 1440, 1441, 2885];
        let travel = |minutes| event(Kind::Travel, &format!("{minutes} minutes"));
        for before in [0, 61, 1441] {
            for first in chunks {
                for second in chunks {
                    let mut events = vec![
                        travel(before),
                        event(Kind::Day, ""),
                        travel(first),
                        travel(second),
                        event(Kind::Event, ""),
                    ];
                    let total = first + second;
                    let starts = vec![None, Some(0), Some(0), Some(first), Some(total)];
                    let context = format!("{before} before Day, then {first} + {second}");
                    assert_eq!(
                        clock_and_now(&events),
                        (starts.clone(), Some(total)),
                        "{context}"
                    );
                    assert_eq!(
                        clock_now(&[event(Kind::Day, ""), travel(total)]),
                        Some(total),
                        "one journey with the same duration: {context}"
                    );

                    // Day 1 starts at minute zero. The next Day always starts at a
                    // strictly later midnight, even when the journey ends at midnight.
                    let midnight = (total / 1440 + 1) * 1440;
                    events.push(event(Kind::Day, ""));
                    events.push(travel(1));
                    let mut starts = starts;
                    starts.extend([Some(midnight), Some(midnight)]);
                    assert_eq!(
                        clock_and_now(&events),
                        (starts, Some(midnight + 1)),
                        "{context}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_clock_adds_exact_durations_and_a_day_moves_to_the_next_boundary() {
        use Kind::*;
        let days = |list: &[(Kind, &str)]| {
            let events: Vec<_> = list.iter().map(|(k, d)| event(*k, d)).collect();
            (day_numbers(&events), clock_now(&events))
        };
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
        let outside = formats::render(&outside_events, &BTreeMap::new());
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
        // Undo puts back the draft as it was: the outside addition is the file's, to compare.
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Reload);
        assert_eq!(book.events[0].title, "Our edit");
        assert_eq!(book.events[1].id, rest);
        assert!(book.position(&road).is_none());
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
        assert_eq!(book.dropped(), Some(2));
        // A change after the reload stops Undo even before the next poll.
        other.edit_event(&road, |event| event.place = "East gate".into());
        other.save();
        let synced = fs::read(&path).unwrap();
        assert_ne!(synced, with_road);
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Reload);
        let shown = book.results.reloaded.get(&book.file());
        assert!(
            shown.is_some_and(|shown| shown.refusal().is_some()),
            "Undo reload refuses after a change"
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
        let text = fs::read_to_string(&path).unwrap().replace(
            &format!("- Short rest ^{rest}\n"),
            &format!("- Short rest ^{rest}\n  - Place: The ford\n"),
        );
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

    /// Review round 2, finding 5: the road fight's Undo gives back the file's words, with LF or
    /// CRLF and with or without a final line break, after a restart, an act B and an outside
    /// edit. A save writes LF and a final line break.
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
                let place = |text: &str| {
                    let head = format!("- Travel: **Northern road** ^{road}\n");
                    text.replace(&head, &format!("{head}  - Place: The ford\n"))
                };
                let disk = fs::read_to_string(&path).unwrap();
                assert_ne!(place(&disk), disk);
                fs::write(&path, place(&disk)).unwrap();
                b.record_change(Some(&run), &fact(RunState::Setup), session, None);
                b.save();
                assert!(b.error.is_none(), "{:?}", b.error);
                let mut lf = before.replace("\r\n", "\n");
                if !lf.ends_with('\n') {
                    lf.push('\n');
                }
                let expected = place(&lf.replace(
                    &format!("- Travel ^{road}"),
                    &format!("- Travel: **Northern road** ^{road}"),
                ));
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
        // The change lands after Begin read the file: the save makes the fight again on the new
        // file, and the check there sends the fight after the session's last event.
        let within = mark.place(&b.events, session).unwrap();
        let running = fact(RunState::Running);
        b.record_change(
            Some(&fact(RunState::Setup)),
            &running,
            session,
            Some(&within),
        );
        b.save();
        assert!(b.error.is_none(), "the outside edit stays");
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
        assert_eq!(b.undo(&ticket), None);
        assert!(b.added_by(&ticket).unwrap().is_some());
        assert!(!path.exists());
        fs::write(&path, added).unwrap();
        assert_eq!(b.undo(&ticket), Some(id));
        b.save();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        assert!(b.removed().is_none(), "Undo add is not a new removal");

        let first = b.events()[0].id.clone();
        b.remove(&first);
        let other = b.add(Kind::Event, Some(Uuid::from_u128(1)));
        let ticket = b.record_added(&other).unwrap();
        assert_eq!(b.undo(&ticket), Some(other));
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
        assert!(book.retry_message().is_some());
        let mut drafts = splat_content::recovery::Drafts::default();
        book.recover(&mut drafts);
        drafts.restart();
        let expected = book.events.clone();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        book.save_pending();
        assert!(!path.exists(), "recovery waits for an explicit retry");
        assert!(book.not_saved());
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
        // The DM's retry writes the events where the file was.
        book.retry_save();
        let error = &book.error;
        assert!(
            !book.not_saved(),
            "the retry writes where the file was: {error:?}"
        );
        assert_eq!(fs::read(&path).ok(), book.baseline, "restored");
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
                .acts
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
            .acts
            .get(&saved.of_event(&rest))
            .unwrap()
            .ticket_for_caller_test();
        saved.remove(&ferry);
        saved.save();
        saved.undo(&ticket);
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
        let order: Vec<_> = saved.events.iter().map(|event| event.id.clone()).collect();
        let original = fs::read(&path).unwrap();
        for restore in [[2, 1, 3], [3, 2, 1], [1, 3, 2]] {
            for at in [2, 1, 3] {
                saved.remove(&order[at]);
            }
            saved.save();
            for at in restore {
                let ticket = saved
                    .results
                    .acts
                    .get(&saved.of_event(&order[at]))
                    .unwrap()
                    .ticket_for_caller_test();
                saved.undo(&ticket);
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
        assert_eq!(book.act_view(&ticket).unwrap().value().id(), id);
        assert_eq!(
            (event.kind, event.title.as_str(), event.duration.as_str()),
            (Kind::Travel, "To Emberfall", "3 days")
        );
        assert_eq!(event.notes, "Near 00:10:00 in the recording.");
        // A rename does not bring the offer back, and another event does not answer for it.
        book.edit_event(&id, |event| event.title = "The road".into());
        assert!(book.act_view(&ticket).is_none());
        assert!(book.undo(&ticket).is_none(), "a late press keeps the edit");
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
        assert!(book.undo(&added).is_some());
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
        book.set_restores(&history, true);
        let saved = formats::render(&book.events, &BTreeMap::new());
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
        book.touch();
        assert!(book.ruling_shown(&id).is_none());
        crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Ruling);
        assert!(book.event_mut(&id).unwrap().restores);
        book.set_restores(&id, false);
        let other = book.add(Kind::LongRest, session);
        book.set_restores(&other, true);
        let first = book.ruling_shown(&id).unwrap().ticket_for_caller_test();
        book.undo(&first);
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
        let changes = book.changes();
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
            book.changes(),
            changes,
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
        edited.undo(&ticket);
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
        edited.undo(&ticket);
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
        edited.undo(&ticket);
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
        let back = EventChoice::Kind {
            from: Kind::Event,
            to: Kind::Encounter,
        };
        edited.choose(&bridge, back);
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
