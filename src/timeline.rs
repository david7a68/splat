//! The open campaign's Timeline: `Timeline.md` read, edited and saved, each act with its Undo.
#[path = "timeline/checks.rs"]
pub mod checks;
#[cfg(test)]
#[path = "timeline/party_hp_tests.rs"]
mod party_hp_tests;

use crate::{
    design::{
        HasUndo, ResultOrder,
        acts::{self, Act, Acts, Redo},
        count, icons,
        memo::{Changed, Memo, Revised, Revision},
    },
    encounter_run::{SavedRunInfo, Standing, state_words},
    saved_runs::SavedRuns,
    stamp::Stamp,
    state_context::StateContext,
};
use formats::Story;
pub use splat_campaign::timeline::*;
use splat_campaign::{
    campaign::{Campaign, CampaignFiles},
    file_batch, history, party_hp,
};
use splat_content::{file_fault::FileFault, recovery};
use splat_content_ui::note_draft::SaveDeadline;
use splat_content_ui::requests::Ask;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct SessionLink {
    pub id: Uuid,
    pub label: String,
}

/// The session writer owns the one set of IDs that other work must leave alone.
#[derive(Default)]
pub struct RemovingSessions(HashSet<Uuid>);

impl RemovingSessions {
    pub const WAIT: &str = "Wait for Undo to finish with this session.";

    pub fn blocked(&self, session: Uuid) -> Option<&'static str> {
        self.0.contains(&session).then_some(Self::WAIT)
    }
}

pub fn fights_that_keep_hp(
    events: &[Event],
    session: Option<Uuid>,
    saved_runs: &SavedRuns,
) -> Vec<String> {
    let keeps = |event: &&Event| {
        event.kind == Kind::Encounter
            && event.is_in(session)
            && event.played_run().is_some_and(|id| saved_runs.keeps_hp(id))
    };
    let kept = events.iter().filter(keeps);
    kept.map(|event| event.title.clone()).collect()
}

#[derive(Clone, Copy)]
pub enum FightStatus<'a> {
    Live(&'a RunFact),
    Saved(&'a SavedRunInfo),
    History(&'a str),
}

impl FightStatus<'_> {
    pub fn summary(self) -> String {
        let (round, outcome) = match self {
            Self::Live(fact) => match &fact.state {
                RunState::Ended(outcome) => (fact.round, outcome),
                _ => return state_words(fact.round, false, false),
            },
            Self::Saved(saved) if saved.standing == Standing::Ended => {
                (saved.round, &saved.outcome)
            }
            Self::Saved(saved) => return saved.state_words(true),
            Self::History(words) => return words.to_owned(),
        };
        if outcome.trim().is_empty() {
            state_words(round, false, true)
        } else {
            format!("{outcome} · {}", state_words(round, false, false))
        }
    }
}

/// Where a manual entry goes.
#[derive(Clone, Copy)]
pub enum Insertion<'a> {
    Here(Kind, Option<&'a str>),
    FirstDay(Option<&'a str>),
    DayHere(Option<&'a str>),
    FightRest(&'a str),
}

impl<'a> Insertion<'a> {
    pub fn after(self) -> Option<&'a str> {
        match self {
            Self::Here(_, id) | Self::FirstDay(id) | Self::DayHere(id) => id,
            Self::FightRest(id) => Some(id),
        }
    }
}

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

pub fn time_warning(event: &Event) -> Option<String> {
    let words = || format!("{} Not counted in the day’s time", icons::WARN);
    event.time_not_read().then(words)
}

pub const TIME_REPAIR: &str = "Try 3h or 2 days.";

pub fn duration_words(minutes: u64) -> String {
    if minutes == 0 {
        return "0 minutes".into();
    }
    [
        count((minutes / DAY) as usize, "day", "days"),
        count((minutes % DAY / HOUR) as usize, "hour", "hours"),
        count((minutes % HOUR) as usize, "minute", "minutes"),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

pub const REST_RESTORES_WORDS: &str = "Everyone starts the next fight at full HP in Splat.";

/// `restores`: the saved fights that the rest did not change, when the event is a rest that restores.
pub fn added_message(label: &str, session: Option<&str>, restores: Option<Vec<String>>) -> String {
    let to = session.map_or_else(String::new, |session| format!(" to {session}"));
    let mut words = format!("Added “{label}”{to}.");
    if let Some(fights) = restores {
        words.push_str(&format!(" {REST_RESTORES_WORDS}"));
        for name in fights {
            words.push_str(&format!(" The saved fight “{name}” was not changed."));
        }
    }
    words
}

pub fn rest_blocked_by_run(open: bool) -> Option<&'static str> {
    open.then_some("Close the open fight before a rest.")
}

fn new_id() -> String {
    let id = crate::hermetic::new_uuid().simple().to_string();
    format!("t-{}", &id[id.len() - 10..])
}

#[cfg(any(test, feature = "test-support"))]
pub fn fixture_event() -> Event {
    Event::new(new_id(), Kind::Event, None)
}

const CHECK_DISK_EVERY: f64 = 1.0;
const CHOOSE_VERSION: &str = "Choose a version of Timeline.md first.";
const REPAIR_FILE: &str = "The timeline file must be repaired first.";
const DISK_NOT_READ: &str = "Timeline.md on disk cannot be read. Your version stays.";
const FILE_CHANGED: &str = "Timeline.md changed on disk. Splat left the file as it is.";
const EVENT_GONE: &str = "The event is no longer in the Timeline.";
const RECOVER_EVENT: &str = "Restore without missing links";
const EVENT_CHANGED: &str = "This event changed. Splat left it as it is.";
const WHOLE_FILE: &str = "";

#[derive(Clone, Copy)]
enum Addition {
    Event,
    PartyRest,
}

enum Presence {
    Here(Box<formats::Piece>),
    Gone(Arc<formats::Piece>, u64, Detached),
}

/// The session name and relative file at the time this step removed the link.
type Detached = BTreeMap<Uuid, String>;

/// Play gives a waiting rest its place even while a change or a deletion keeps it out of the
/// Timeline. The place belongs to the Undo and gives no HP until that Undo puts the rest back.
struct HeldRest {
    id: String,
    session: Uuid,
    order: Cell<u64>,
}

/// The rests that waited when play started. Once a rest counts, the start has to stand.
pub struct WaitingRests {
    owners: Vec<(String, Option<Uuid>)>,
    held: Vec<Weak<HeldRest>>,
}

impl WaitingRests {
    pub fn counted(&self, book: &Book) -> bool {
        self.owners.iter().any(|(id, held_in)| {
            book.position(id).is_some_and(|at| {
                let event = &book.events[at];
                event.hp_order > 0 && (held_in.is_none() || *held_in == event.session)
            })
        })
    }

    /// Taking the start back also cancels its reservations.
    pub fn undo_start(self) {
        for rest in self.held.iter().filter_map(Weak::upgrade) {
            rest.order.set(0);
        }
    }
}

enum Rest {
    Here(usize),
    Held(Rc<HeldRest>),
}

/// The words that the DM types in a new event belong to its add, so one Undo takes both.
enum PresenceAct {
    Added,
    Typed,
    Deleted,
}

struct PresenceStep {
    state: Weak<RefCell<Presence>>,
    act: PresenceAct,
}

#[derive(Default)]
pub struct Book {
    /// Its objects are the events' ids.
    pub acts: Acts<Book>,
    /// Only deleted events have no live row for their session and play order.
    removed: HashMap<String, Arc<formats::Piece>>,
    held_rests: Vec<Weak<HeldRest>>,
    /// Only the latest add can take more words. Each Undo keeps the words it already took.
    presence: HashMap<ResultOrder, PresenceStep>,
    /// The event that Rename opened, and its title before that.
    renaming: Option<(String, String)>,
    /// The Timelines that were open before, with their acts.
    shelved: HashMap<(Option<Uuid>, PathBuf), Book>,
    /// The last event requested by a link, a change or its Undo, even off the page.
    pub reveal: Option<String>,
    /// The session note to open, from a result.
    pub asks: Vec<Ask>,
    campaign: Option<CampaignFiles>,
    path: Option<PathBuf>,
    events: Vec<Event>,
    story: Story,
    baseline: Option<Vec<u8>>,
    /// Splat made the file, and nothing else changed it.
    made: bool,
    pub flags: Vec<splat::content::layout::Flag>,
    pub days_written: HashMap<String, u64>,
    read: FileRead,
    edits: Edits,
    run: Option<RunUpdate>,
    plays: Vec<Play>,
    pub error: Option<String>,
    pub open_fight: Option<RunFact>,
    /// The highest order that a number of the DM remembers. Its event can be gone.
    pub remembered_order: u64,
    /// The session on the page, and the sessions whose rests take their order when the DM plays it.
    /// The oldest is first.
    pub plays_next: (Option<Uuid>, Vec<Uuid>),
    /// The sessions that are not to come, of those with a rest that waits.
    over: HashSet<Uuid>,
    pub duplicate: Option<PathBuf>,
    copies: Copies,
    last_check: Option<f64>,
    checked: Option<Stamp>,
    pub renamed_links: BTreeMap<String, Vec<String>>,
    link_titles: BTreeMap<String, String>,
    pub session_links: BTreeMap<Uuid, String>,
    session_files: BTreeMap<Uuid, String>,
    removing_sessions: Weak<RemovingSessions>,
    draft_editor: recovery::Editor,
    drafted: Option<Revision>,
    draft: Option<Draft>,
    any: Revised<u64>,
    /// Which events there are, their order and their time. A change of words keeps it.
    shape: Revised<u64>,
    made_shape: OnceLock<Arc<Shape>>,
    words_edited: Vec<usize>,
    session_words: HashMap<Uuid, Revision>,
    names: Memo<Revision, Arc<EventNames>>,
}

/// What an act in a fight changed on its event. The Undo of that act puts it back.
#[derive(Clone, Copy)]
struct Play {
    fight: Uuid,
    act: u64,
    /// The session that the act put the fight in.
    joined: Option<Uuid>,
    /// The played order before and after the act.
    orders: [u64; 2],
}

/// A fight's change that waits for a file that Splat cannot write now.
#[derive(Clone)]
struct RunUpdate {
    fact: RunFact,
    session: Option<Uuid>,
    played: bool,
    road: Option<Within>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    text: String,
    events: Vec<Event>,
    base: Option<String>,
    waits: bool,
    #[serde(default)]
    placed: HashSet<String>,
    /// The words of the events and between them. `text` does not say which is which in all cases.
    #[serde(default)]
    parts: Option<formats::Parts>,
}

impl Draft {
    fn story(&mut self, sessions: &BTreeMap<Uuid, String>) -> Story {
        let story = formats::read(&self.text, Some(sessions)).story;
        // An older draft has no parts. Its text can read as other words of the same events.
        let read = story.pieces.iter().map(|piece| &piece.event.id);
        let same = read.eq(self.events.iter().map(|event| &event.id));
        let parts = self.parts.take().or_else(|| same.then(|| story.parts()));
        let mut story = match parts {
            Some(parts) => story.of_parts(&self.events, parts),
            None => story,
        };
        story.placed = std::mem::take(&mut self.placed);
        story
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Edits {
    #[default]
    Saved,
    Waiting(SaveDeadline<Duration>),
    Conflict,
}

impl Edits {
    fn edited(self) -> Self {
        let previous = match self {
            Self::Conflict => return self,
            Self::Waiting(timer) => Some(timer),
            Self::Saved => None,
        };
        Self::Waiting(SaveDeadline::edited_now(previous))
    }
}

#[derive(Default)]
enum FileRead {
    #[default]
    Read,
    Unreadable(String),
    Unchecked(String),
    Gone(String),
}

/// The names of the events, to find one by its words.
pub struct EventNames {
    names: splat_content::matching::Labels,
    events: Vec<EventName>,
    by_id: HashMap<String, usize>,
}

pub struct EventName {
    pub id: String,
    pub name: String,
    pub day: u64,
    pub link: String,
    pub block: bool,
}

impl EventNames {
    fn new(events: &[Event], days: &[u64]) -> Self {
        let name = |(event, &day): (&Event, &u64)| EventName {
            id: event.id.clone(),
            name: event.label(day),
            day,
            link: reference(event, day),
            block: event.kind != Kind::Day,
        };
        let by_id = events.iter().enumerate();
        let by_id = by_id.map(|(at, event)| (event.id.clone(), at)).collect();
        let events: Vec<_> = events.iter().zip(days).map(name).collect();
        Self {
            names: splat_content::matching::Labels::new(
                events.iter().map(|e| vec![e.name.to_lowercase()]),
            ),
            by_id,
            events,
        }
    }

    /// Matching events, best name first and latest event first on a tie.
    pub fn find(&self, words: &str) -> impl Iterator<Item = ((u8, usize), usize)> + use<> {
        self.names.latest(words)
    }

    pub fn event(&self, at: usize) -> Option<&EventName> {
        self.events.get(at)
    }

    pub fn place(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedMarker {
    pub session: Uuid,
    key: String,
    pub marker: Marker,
}

impl RecordedMarker {
    pub fn new(session: Uuid, recording: &str, marker: Marker) -> Self {
        Self {
            session,
            key: marker.key(session, recording),
            marker,
        }
    }
}

/// What the order and the times of the events make, by place in the list.
#[derive(Debug, Default)]
pub struct Shape {
    pub starts: Vec<Option<u64>>,
    pub days: Vec<u64>,
    pub times: Vec<Option<Moment>>,
    /// Day marks belong to a heading, or to the journey or rest that reached the day.
    reached: BTreeMap<u64, usize>,
    pub now: Option<Moment>,
    /// Continue fight follows the latest play across sessions, including long rests.
    pub last_play: Option<Uuid>,
    session_ends: HashMap<Uuid, (usize, Option<Moment>)>,
    at: HashMap<String, usize>,
    sessions: HashMap<Option<Uuid>, Vec<usize>>,
    by_hand: HashSet<Option<Uuid>>,
    /// Only a fight played in Splat fixes the order of earlier rests.
    played: HashSet<Option<Uuid>>,
    /// The sessions with an event of any kind but a new day.
    eventful: HashSet<Option<Uuid>>,
    runs: HashMap<Uuid, Vec<usize>>,
    markers: HashMap<String, usize>,
}

impl Shape {
    fn new(events: &[Event]) -> Self {
        let mut shape = Self {
            last_play: last_play(events),
            ..Self::default()
        };
        for (at, (event, (start, now))) in events.iter().zip(moments(events)).enumerate() {
            let minute = start.map(Moment::minute);
            shape.days.push(day_number(minute));
            shape.starts.push(minute);
            shape.times.push(start);
            let last_day = shape.day_now().unwrap_or(0);
            shape.now = now;
            if event.kind == Kind::Day {
                shape.reached.insert(shape.days[at], at);
            } else if shape.day_now().is_some_and(|day| day > last_day) {
                shape.reached.insert(last_day + 1, at);
            }
            if let Some(session) = event.session {
                shape.session_ends.insert(session, (at + 1, now));
            }
            shape.at.insert(event.id.clone(), at);
            if let Some(run) = event.run {
                shape.runs.entry(run).or_default().push(at);
            }
            if event.played_run().is_some() {
                shape.played.extend(event.sessions());
            } else if event.run.is_none() && event.kind == Kind::Encounter {
                shape.by_hand.extend(event.sessions());
            }
            if event.kind != Kind::Day {
                shape.eventful.extend(event.sessions());
            }
            if !event.marker.is_empty() {
                shape.markers.entry(event.marker.clone()).or_insert(at);
            }
            for session in event.sessions() {
                shape.sessions.entry(session).or_default().push(at);
            }
        }
        shape
    }

    pub fn day_mark_row(&self, day: u64) -> Option<usize> {
        self.reached.range(..=day).next_back().map(|(_, &at)| at)
    }

    pub fn day_now(&self) -> Option<u64> {
        self.now.map(|now| day_number(Some(now.minute())))
    }

    pub fn of_session(&self, session: Option<Uuid>) -> &[usize] {
        self.sessions.get(&session).map_or(&[], Vec::as_slice)
    }

    /// An event of the session is a fight, also one that the DM recorded by hand.
    pub fn fought(&self, session: Uuid) -> bool {
        self.played.contains(&Some(session)) || self.by_hand.contains(&Some(session))
    }

    pub fn eventful(&self, session: Uuid) -> bool {
        self.eventful.contains(&Some(session))
    }
}

#[cfg(test)]
thread_local! {
    static FOLDERS_LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static COPIES_OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn settled_stamp(path: &Path, now: SystemTime) -> Option<Stamp> {
    let stamp = Stamp::at(path)?;
    stamp.settled(now).then_some(stamp)
}

#[derive(Default)]
struct Copies {
    folder: Option<Stamp>,
    // An edit in place can change a candidate without changing its folder.
    files: BTreeMap<PathBuf, Option<(Stamp, bool)>>,
}

impl Copies {
    /// Find a second timeline in the folder, as a sync conflict names it.
    /// Only a timed poll can reuse the names or the answer from a settled file.
    fn first(&mut self, folder: &Path, poll: Option<SystemTime>) -> Option<PathBuf> {
        let stamp = |path: &Path| poll.and_then(|now| settled_stamp(path, now));
        let listed = stamp(folder);
        if listed.is_none() || listed != self.folder {
            self.folder = None;
            self.files.clear();
            #[cfg(test)]
            FOLDERS_LISTED.set(FOLDERS_LISTED.get() + 1);
            let entries = fs::read_dir(folder).ok()?;
            self.folder = listed;
            for entry in entries {
                let Ok(file) = entry else {
                    self.folder = None;
                    continue;
                };
                let name = file.file_name().to_string_lossy().to_lowercase();
                if file.file_name() != FILE && name.contains("timeline") && name.ends_with(".md") {
                    self.files.insert(file.path(), None);
                }
            }
        }
        self.files.iter_mut().find_map(|(path, checked)| {
            let current = stamp(path);
            if let Some((seen, found)) = *checked
                && Some(seen) == current
            {
                return found.then(|| path.clone());
            }
            *checked = None;
            #[cfg(test)]
            COPIES_OPENED.set(COPIES_OPENED.get() + 1);
            let text = fs::read_to_string(path).ok()?;
            let found = text
                .lines()
                .any(|line| line.starts_with("timeline_version:"));
            *checked = current.map(|stamp| (stamp, found));
            found.then(|| path.clone())
        })
    }
}

impl Book {
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn open(&mut self, folder: Option<&Path>) {
        self.open_campaign(folder, None);
    }

    pub fn open_campaign(&mut self, folder: Option<&Path>, campaign: Option<&Campaign>) {
        let path = folder.map(|folder| folder.join(FILE));
        let campaign = campaign.map(|c| c.files_in(folder.unwrap_or(&c.path)));
        if self.path == path && self.campaign == campaign {
            return;
        }
        self.save();
        if self.unsaved() || self.draft.is_some() {
            let words = "Choose what to do with the unsaved timeline before changing folders.";
            self.error.get_or_insert_with(|| words.to_owned());
            return;
        }
        let mut old = std::mem::take(self);
        let mut shelved = std::mem::take(&mut old.shelved);
        let (session_links, any) = (std::mem::take(&mut old.session_links), old.any.clone());
        let session_files = std::mem::take(&mut old.session_files);
        old.acts.clear();
        if let Some(path) = old.path.clone() {
            let kept = Self {
                draft_editor: Default::default(),
                drafted: None,
                draft: None,
                open_fight: None,
                reveal: None,
                ..old
            };
            shelved.insert((kept.campaign.as_ref().map(|c| c.id), path), kept);
        }
        let back = path
            .as_ref()
            .and_then(|path| shelved.remove(&(campaign.as_ref().map(|c| c.id), path.clone())));
        *self = Self {
            campaign,
            path,
            shelved,
            session_links,
            session_files,
            any,
            ..back.unwrap_or_default()
        };
        self.read_now();
    }

    pub fn missing_copy(&mut self, path: &Path) -> bool {
        let gone =
            self.duplicate.as_deref() == Some(path) && matches!(path.try_exists(), Ok(false));
        if gone {
            self.check_copies(None);
        }
        gone
    }

    fn check_copies(&mut self, poll: Option<SystemTime>) {
        let folder = self.path.as_deref().and_then(Path::parent);
        self.duplicate = folder.and_then(|folder| self.copies.first(folder, poll));
    }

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
        if !self.check_owner() {
            return;
        }
        self.check_copies(None);
        match self.path.clone() {
            Some(path) => {
                let stamp = settled_stamp(&path, SystemTime::now());
                self.load(fs::read(&path), stamp);
            }
            None => self.load(Err(io::ErrorKind::NotFound.into()), None),
        }
    }

    fn check_owner(&mut self) -> bool {
        if let (Some(campaign), Some(path)) = (&self.campaign, &self.path)
            && let Err(why) = campaign.check_note(path)
        {
            self.checked = None;
            if self.unsaved() {
                self.error = Some(format!("The timeline was not saved. {why}"));
            }
            if matches!(self.read, FileRead::Read | FileRead::Unchecked(_)) {
                self.read = FileRead::Unchecked(why);
            }
            return false;
        }
        true
    }

    /// The file now, and whether it is what Splat last read or wrote.
    fn look(&self, path: &Path) -> (io::Result<Vec<u8>>, bool) {
        let read = fs::read(path);
        let same = match &read {
            Ok(bytes) => self.baseline.as_ref() == Some(bytes),
            Err(error) => error.kind() == io::ErrorKind::NotFound && self.baseline.is_none(),
        };
        (read, same)
    }

    /// Take in an outside change. A `poll` skips a file whose stamp did not change. Answers
    /// whether Splat can write the file.
    fn follow(&mut self, poll: Option<SystemTime>) -> bool {
        if !self.check_owner() {
            return false;
        }
        if let Some(path) = self.path.clone() {
            let stamp = poll.and_then(|now| settled_stamp(&path, now));
            if stamp.is_none() || stamp != self.checked {
                match self.look(&path) {
                    (_, true) => {
                        self.checked = stamp;
                        if matches!(self.read, FileRead::Unchecked(_)) {
                            self.read = FileRead::Read;
                        }
                    }
                    (read, false) if !self.unsaved() || self.run.is_some() => {
                        self.load(read, stamp);
                    }
                    (Err(error), false) if error.kind() == io::ErrorKind::NotFound => self.went(),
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

    fn went(&mut self) {
        self.baseline = None;
        if self.conflict() {
            self.edits = Edits::Saved.edited();
        }
        self.read = FileRead::Gone(format!(
            "{FILE} is gone from the folder. It may have been moved or renamed. Splat will not start another by itself."
        ));
    }

    fn load(&mut self, read: io::Result<Vec<u8>>, stamp: Option<Stamp>) {
        if self.baseline.as_ref() != read.as_ref().ok() {
            self.made = false;
            self.acts.changed(WHOLE_FILE);
        }
        self.edits = Edits::Saved;
        self.error = None;
        self.checked = stamp;
        self.advance();
        let had = self.baseline.take().is_some() || self.gone();
        let found = match read {
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string());
                let read =
                    text.and_then(|text| formats::read_file(text, Some(&self.session_links)));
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
        let read = match found {
            Ok(read) => read,
            Err(error) => {
                self.events.clear();
                self.read = FileRead::Unreadable(error);
                return;
            }
        };
        let old = std::mem::replace(&mut self.story, read.story);
        self.story.carry(&old);
        self.events = read.events;
        self.flags = read.flags;
        self.days_written = read.days;
        self.read = FileRead::Read;
        self.end_add_blocked();
        let acted = self.acts.newest_first().map(|act| act.object.clone());
        for id in acted.collect::<Vec<_>>() {
            if old.words(&id) != self.story.words(&id) {
                self.acts.changed(id);
            }
        }
        self.link_titles.clear();
        self.follow_link_titles();
        if let Some(draft) = self.draft.take() {
            self.resume(draft);
        }
        if let Some(run) = self.run.take() {
            self.record_update(run);
        }
    }

    fn base(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let bytes = self.baseline.as_ref()?;
        Some(format!("{:x}", Sha256::digest(bytes)))
    }

    fn resume(&mut self, mut draft: Draft) {
        if self.baseline.as_deref() == Some(draft.text.as_bytes()) {
            return;
        }
        let goes_on = !draft.waits && draft.base == self.base();
        let mine = draft.story(&self.session_links);
        self.hold(mine, draft.events);
        if goes_on {
            self.edits = Edits::Saved.edited();
        } else if self.baseline.is_none() {
            self.went();
        }
    }

    fn hold(&mut self, draft: Story, events: Vec<Event>) {
        let file = std::mem::replace(&mut self.story, draft);
        self.story.carry(&file);
        self.story.compare(&file);
        self.events = events;
        self.story.follow(&self.events, &self.session_links);
        self.advance();
        self.edits = Edits::Conflict;
    }

    /// Keep unsaved events that Splat cannot write now as a local draft, and take one back.
    pub fn recover(&mut self, drafts: &mut recovery::Drafts) {
        if self.path.is_none() {
            return;
        }
        let (claim, left) =
            drafts.claim::<Draft>(&self.draft_editor, recovery::Kind::TIMELINE_FAILED);
        let mut resumed = false;
        if let Some(left) = left {
            if self.unreadable().is_some() {
                self.draft = Some(left);
            } else {
                self.resume(left);
                (self.drafted, resumed) = (Some(self.revision()), true);
            }
        }
        let now = Some(self.revision());
        let drafted = self.drafted == now && (resumed || claim.is_open(drafts));
        if self.draft.is_some() || (self.unsaved() && drafted) {
            claim.unchanged(drafts);
        } else if self.unsaved() && (self.not_saved() || self.gone() || claim.is_open(drafts)) {
            let draft = Draft {
                text: self.text(),
                events: self.events.clone(),
                base: self.base(),
                waits: self.conflict() || self.gone(),
                placed: self.story.placed.clone(),
                parts: Some(self.story.parts()),
            };
            claim.update(drafts, draft);
            self.drafted = now;
        } else {
            claim.resolved(drafts);
        }
    }

    fn text(&self) -> String {
        self.story.text(&self.made_shape().days)
    }

    fn write(&mut self, expected: Option<Vec<u8>>, text: String) {
        if let Err(error) = self.try_write(expected, text) {
            self.error = Some(format!("The timeline was not saved. {error}"));
        }
    }

    fn try_write(&mut self, expected: Option<Vec<u8>>, text: String) -> Result<(), String> {
        let path = self.path.clone().ok_or("No campaign is open.")?;
        if let Some(campaign) = &self.campaign {
            campaign.check_note(&path)?;
        }
        let read = formats::read_file(&text, Some(&self.session_links))?;
        let proposed = self
            .story
            .with_session_changes(&self.events, &read, &self.session_links);
        let hidden = self
            .story
            .pieces
            .iter()
            .find(|piece| piece.displaced_link());
        let lost = hidden
            .map(|piece| &piece.event)
            .or_else(|| formats::not_read_back(&proposed, &read.events));
        if let Some(event) = lost {
            let after = read.events.iter().find(|e| e.id == event.id);
            let label = event.label(0);
            let piece = self
                .story
                .pieces
                .iter()
                .find(|piece| piece.event.id == event.id);
            if hidden.is_none() && after.is_some_and(|e| e.session != event.session) {
                return Err(format!(
                    "The Session link for “{label}” in {FILE} would change its session. Check the link and the session file name."
                ));
            }
            let title = event.title.trim();
            let stars = title != title.trim_matches('*');
            const CODE: &str = "Code marks (``` or ~~~) in its text hide the lines below them. Close them in Timeline.md, and put a line of words before the first one.";
            let why = match (piece.is_some_and(formats::Piece::open_code), stars) {
                (true, false) => CODE.into(),
                (true, true) => format!("{CODE} Also remove any “*” at the ends of its title."),
                (false, false)
                    if let Some(hint) = piece
                        .zip(after)
                        .and_then(|(piece, read)| piece.indent_problem(read)) =>
                {
                    hint
                }
                (false, _) => {
                    "Check its line breaks and remove any “*” at the ends of its title.".to_owned()
                }
            };
            return Err(format!("{FILE} cannot hold the words of “{label}”. {why}"));
        }
        let folder = path.parent().unwrap_or(&path);
        if !folder.is_dir() {
            return Err(format!(
                "Restore the missing session folder at {} and try again.",
                folder.display()
            ));
        }
        // A timeline with no words of the DM needs no file, and the file that Splat made goes.
        let blank = text == Story::default().text(&[]);
        let ours = self.made && expected == self.baseline;
        let written = match &expected {
            None if blank => Ok(()),
            Some(read) if blank && ours => file_batch::remove_read(&path, read).map(drop),
            read => file_batch::write(&path, read.as_deref(), text.as_bytes()),
        };
        if let Err(why) = written {
            return Err(why.fault(&path).map_or_else(
                || {
                    self.edits = Edits::Conflict;
                    format!("{FILE} changed again on disk. Compare it before saving.")
                },
                |fault| fault.message(),
            ));
        }
        if let Some(campaign) = &self.campaign {
            campaign.note_written(&path);
        }
        if let std::borrow::Cow::Owned(events) = proposed {
            self.events = events;
            for (piece, event) in self.story.pieces.iter_mut().zip(&self.events) {
                piece.event.session = event.session;
            }
        }
        self.story.saved();
        self.read = FileRead::Read;
        self.flags = read.flags;
        self.days_written = read.days;
        self.made = expected.is_none() || ours;
        self.baseline = (!blank || !self.made).then(|| text.into_bytes());
        self.checked = None;
        self.edits = Edits::Saved;
        self.run = None;
        self.error = None;
        self.end_add_blocked();
        self.advance();
        Ok(())
    }

    fn deadline(&self) -> Option<Duration> {
        match self.edits {
            Edits::Waiting(timer) if self.error.is_none() => Some(timer.due),
            _ => None,
        }
    }

    pub fn save_pending(&mut self) {
        if self.deadline().is_some() {
            self.save();
        }
    }

    pub fn save(&mut self) {
        if self.unsaved() && self.path.is_some() && self.follow(None) && self.unsaved() {
            self.write(self.baseline.clone(), self.text());
        }
    }

    pub fn retry_save(&mut self) {
        self.error = None;
        self.save();
    }

    /// Write the file again where it is gone.
    pub fn save_again(&mut self) {
        if !self.gone() || !self.check_owner() {
            return;
        }
        if let Some(mut draft) = self.draft.take() {
            let mine = draft.story(&self.session_links);
            let old = std::mem::replace(&mut self.story, mine);
            self.story.carry(&old);
            self.events = draft.events;
            self.story.follow(&self.events, &self.session_links);
            self.advance();
        }
        self.edits = Edits::Saved.edited();
        if let Some(run) = self.run.take() {
            self.apply_run(run);
        }
        self.write(None, self.text());
    }

    /// A recovered draft waits outside the live events until the file can be read.
    pub fn waiting_draft(&self) -> Option<&str> {
        self.draft.as_ref().map(|draft| draft.text.as_str())
    }

    pub fn draft_text(&self) -> String {
        self.waiting_draft()
            .map_or_else(|| self.text(), str::to_owned)
    }

    pub fn compared(&self) -> Result<(Arc<str>, Arc<str>), String> {
        let path = self.path.as_ref().ok_or("No campaign is open.")?;
        if let Some(campaign) = &self.campaign {
            campaign.check_note(path)?;
        }
        let disk = fs::read_to_string(path).map_err(|e| FileFault::read(FILE, &e).message())?;
        Ok((self.draft_text().into(), disk.into()))
    }

    /// Write the draft over the file that the DM compared it with, after the DM confirmed it.
    pub fn overwrite(&mut self, draft: &str, disk: &str) {
        if self.conflict() && self.text() == draft {
            let kept = self.path.as_deref().map_or(Ok(()), history::keep_first);
            if let Err(why) = kept {
                return self.acts.refuse(why);
            }
            self.write(Some(disk.as_bytes().to_vec()), draft.to_owned());
        }
    }

    pub fn use_disk(&mut self) {
        if !self.check_owner() {
            return;
        }
        let Some(path) = &self.path else { return };
        let read = fs::read(path).map_err(|error| FileFault::read(FILE, &error).message());
        let read = read.and_then(|bytes| {
            let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
            formats::read_file(text, None)?;
            Ok(bytes)
        });
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(why) => {
                return self.acts.refuse(format!("{DISK_NOT_READ} {why}"));
            }
        };
        let mine = (self.story.clone(), self.events.clone());
        self.load(Ok(bytes), None);
        let words = format!(
            "Reloaded. Your version, with {}, is gone unless you undo.",
            count(mine.1.len(), "event", "events")
        );
        // The DM's version, while it stands again in place of the file.
        let mut back = None;
        self.acts.swap(
            WHOLE_FILE,
            words,
            "Undo reload Timeline.md",
            Redo::NoWords,
            move |book| {
                if let Some(draft) = &back {
                    if !book.conflict() || book.text() != *draft || !book.file_unchanged()? {
                        return Err(
                            "Timeline.md changed again. Both versions stay as they are.".into()
                        );
                    }
                    book.load(Ok(book.baseline.clone().ok_or(FILE_CHANGED)?), None);
                    back = None;
                    return Ok(());
                }
                // What goes from the screen must be in the file first, also an event that came back
                // and waits for its save. Then the DM chooses between their version and the file.
                book.save();
                if !book.follow(None) || book.unsaved() {
                    let why = book.error.as_deref().or(book.unreadable());
                    return Err(why.unwrap_or(CHOOSE_VERSION).into());
                }
                book.hold(mine.0.clone(), mine.1.clone());
                back = Some(book.text());
                Ok(())
            },
        );
    }

    pub fn unsaved(&self) -> bool {
        self.edits != Edits::Saved
    }

    pub fn conflict(&self) -> bool {
        self.edits == Edits::Conflict
    }

    pub fn not_saved(&self) -> bool {
        match self.edits {
            Edits::Saved => self.draft.is_some(),
            Edits::Waiting(_) => self.error.is_some() || self.unreadable().is_some(),
            Edits::Conflict => true,
        }
    }

    /// The event has words that are not in the file.
    pub fn event_unsaved(&self, id: &str) -> bool {
        self.unsaved() && self.position(id).is_some_and(|at| self.story.unsaved(at))
    }

    /// The event has words, or a place, that the file does not have. This is only a mark: a move
    /// alone holds no words that can be lost.
    pub fn event_marked(&self, id: &str) -> bool {
        let moved = |at| self.unsaved() && self.story.moved(at);
        self.event_unsaved(id) || self.position(id).is_some_and(moved)
    }

    pub fn event_not_saved(&self, id: &str) -> Option<String> {
        (self.not_saved() && self.event_unsaved(id)).then(|| {
            let error = self.error.clone().filter(|_| !self.conflict());
            error.unwrap_or_else(|| "Timeline changed on disk.".into())
        })
    }

    pub fn attention_status(&self) -> Option<crate::design::Status<'static>> {
        let colors = crate::design::colors().document;
        let (icon, word, color) = match self.conflict() {
            true => (icons::WARN, "Timeline changed", colors.external),
            false => (icons::ERROR, "Timeline not saved", colors.invalid),
        };
        self.not_saved()
            .then_some(crate::design::Status { icon, word, color })
    }

    pub fn unreadable(&self) -> Option<&str> {
        match &self.read {
            FileRead::Read => None,
            FileRead::Unreadable(why) | FileRead::Unchecked(why) | FileRead::Gone(why) => Some(why),
        }
    }

    /// Splat could open this file and read the bytes, but could not parse them.
    pub fn invalid_file(&self) -> Option<&Path> {
        self.path()
            .filter(|_| matches!(self.read, FileRead::Unreadable(_)) && self.baseline.is_some())
    }

    /// Why the DM cannot add or move an event now.
    pub fn add_blocked(&self) -> Option<&'static str> {
        match self.conflict() {
            true => Some(CHOOSE_VERSION),
            false => self.unreadable().map(|_| REPAIR_FILE),
        }
    }

    /// The file is good again, so its reason does not stay on the page.
    fn end_add_blocked(&mut self) {
        let reasons = [CHOOSE_VERSION, REPAIR_FILE, DISK_NOT_READ];
        let of_file = |why: &str| reasons.iter().any(|of| why.starts_with(of));
        if self.add_blocked().is_none() && self.acts.refusal().is_some_and(of_file) {
            self.acts.take_refusal();
        }
    }

    /// The DM's words wait, and the file is not there to take them.
    fn misses_unsaved(&self) -> bool {
        let missed = matches!(self.read, FileRead::Unchecked(_) | FileRead::Gone(_));
        missed && self.unsaved()
    }

    pub fn gone(&self) -> bool {
        matches!(self.read, FileRead::Gone(_))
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
        let due = |at: f64| now - at >= CHECK_DISK_EVERY;
        if self.last_check.is_none_or(due) {
            self.last_check = Some(now);
            self.poll_files(SystemTime::now());
        }
    }

    fn poll_files(&mut self, now: SystemTime) {
        self.check_copies(Some(now));
        if !self.unsaved() || self.conflict() {
            self.follow(Some(now));
        }
    }

    pub fn read_if_changed(&mut self) -> bool {
        self.check_copies(None);
        self.follow(None);
        !self.conflict() && !self.misses_unsaved()
    }

    pub fn file_unchanged(&self) -> Result<bool, String> {
        let Some(path) = self.path() else {
            return Ok(true);
        };
        if let Some(campaign) = &self.campaign {
            campaign.check_note(path)?;
        }
        match self.look(path) {
            (Err(error), false) if error.kind() != io::ErrorKind::NotFound => {
                Err(FileFault::read(FILE, &error).message())
            }
            (_, same) => Ok(same && self.unreadable().is_none()),
        }
    }

    /// Would the events still belong to the same sessions after a change of identity?
    /// Read both versions of a conflict. A handwritten link can find its first session.
    pub fn keeps_sessions(
        &self,
        folder: &Path,
        after: &BTreeMap<Uuid, String>,
    ) -> Result<bool, String> {
        let path = folder.join(FILE);
        if self.path() != Some(&path) {
            return Err(format!("Open {FILE} in the session folder first."));
        }
        if let Some(campaign) = &self.campaign {
            campaign.check_note(&path)?;
        }
        let removed = |id: Uuid| self.session_links.contains_key(&id) && !after.contains_key(&id);
        let lost = |events: &[Event]| {
            events
                .iter()
                .flat_map(Event::sessions)
                .flatten()
                .any(removed)
        };
        if lost(&self.events)
            || self
                .run
                .as_ref()
                .and_then(|run| run.session)
                .is_some_and(removed)
        {
            return Ok(false);
        }
        let unchanged = |words: &str, open: &[Event]| -> Result<bool, String> {
            let read = |links| {
                formats::read_file(words, Some(links))
                    .map(|file| file.events)
                    .map_err(|why| format!("Check {FILE} first. {why}"))
            };
            let before = read(&self.session_links)?;
            let proposed = read(after)?;
            // A rename can leave a handwritten link unresolved on disk while the same
            // event in the open Book still has its session. Keep that owner too.
            Ok(!lost(&before)
                && before
                    .iter()
                    .zip(proposed)
                    .enumerate()
                    .all(|(at, (old, new))| {
                        let active = open.get(at).filter(|event| event.id == old.id);
                        let owner = old.session.or_else(|| active?.session);
                        old.session == new.session || owner.is_none() || owner == new.session
                    }))
        };
        if (self.unsaved() || self.gone()) && !unchanged(&self.text(), &self.events)? {
            return Ok(false);
        }
        if let Some(draft) = &self.draft
            && (lost(&draft.events) || !unchanged(&draft.text, &draft.events)?)
        {
            return Ok(false);
        }
        match fs::read_to_string(&path) {
            Ok(words) => {
                let open = !self.unsaved() && self.baseline.as_deref() == Some(words.as_bytes());
                unchanged(&words, if open { &self.events } else { &[] })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(FileFault::read(FILE, &error).message()),
        }
    }
}

impl Book {
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn revision(&self) -> Revision {
        self.any.revision()
    }

    pub fn changes(&self) -> u64 {
        *self.any
    }

    pub fn shape_revision(&self) -> Revision {
        self.shape.revision()
    }

    /// The place of each edit of words since `shape_revision` was new, oldest first.
    pub fn words_edited(&self) -> &[usize] {
        &self.words_edited
    }

    /// The places that changed after the first `seen` edits.
    pub fn edited_since(&self, seen: usize) -> BTreeSet<usize> {
        self.words_edited[seen..].iter().copied().collect()
    }

    fn made_shape(&self) -> &Arc<Shape> {
        self.made_shape
            .get_or_init(|| Arc::new(Shape::new(&self.events)))
    }

    pub fn shape(&self) -> Arc<Shape> {
        self.made_shape().clone()
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        let at = *self.made_shape().at.get(id)?;
        self.events
            .get(at)
            .is_some_and(|event| event.id == id)
            .then_some(at)
    }

    pub fn is_played_fight(&self, id: &str) -> bool {
        self.position(id)
            .and_then(|at| self.events[at].played_run())
            .is_some()
    }

    /// The order and clock of the book, and this session's latest word edit.
    pub fn session_revision(&self, session: Uuid) -> Revision {
        self.session_words
            .get(&session)
            .copied()
            .unwrap_or_else(|| self.shape_revision())
    }

    /// Includes a fight continued in the session, in the order of the book.
    pub fn of_session(&self, session: Option<Uuid>) -> impl Iterator<Item = (usize, &Event)> {
        self.made_shape()
            .of_session(session)
            .iter()
            .map(|&at| (at, &self.events[at]))
    }

    /// The places of a run's events, and the events.
    pub fn of_run(&self, run: Uuid) -> impl DoubleEndedIterator<Item = (usize, &Event)> {
        let of_run = self.made_shape().runs.get(&run);
        let of_run = of_run.map_or(&[][..], Vec::as_slice);
        of_run.iter().map(|&at| (at, &self.events[at]))
    }

    /// The only way from the Timeline to the HP of the party. `with_page`: the sessions that the
    /// play of `session` orders.
    pub fn play_story<'s>(
        &mut self,
        session: Option<Uuid>,
        (over, with_page): (HashSet<Uuid>, Vec<Uuid>),
        rest_id: fn(&str) -> Uuid,
        saved: impl Fn(Uuid) -> Option<party_hp::Saved<'s>>,
    ) -> party_hp::Story {
        self.over = over;
        self.plays_next = (session, with_page);
        self.hp_story(session, rest_id, saved)
    }

    /// What gave the party HP, as it is when the DM plays `session` now.
    pub fn hp_story<'s>(
        &self,
        session: Option<Uuid>,
        rest_id: fn(&str) -> Uuid,
        saved: impl Fn(Uuid) -> Option<party_hp::Saved<'s>>,
    ) -> party_hp::Story {
        self.story_for(
            session,
            (&self.over, &self.ordered_with(session)),
            rest_id,
            saved,
        )
    }

    /// Preview a possible order of play without recording it as the choice on the page.
    pub fn story_for<'s>(
        &self,
        session: Option<Uuid>,
        (over, ordered): (&HashSet<Uuid>, &[Uuid]),
        rest_id: fn(&str) -> Uuid,
        saved: impl Fn(Uuid) -> Option<party_hp::Saved<'s>>,
    ) -> party_hp::Story {
        let days = &self.made_shape().days;
        let next = self.next_rests(ordered);
        let next: HashMap<_, _> = next
            .into_iter()
            .filter_map(|(rest, order)| match rest {
                Rest::Here(at) => Some((at, order)),
                Rest::Held(_) => None,
            })
            .collect();
        let over = |event: &Event| event.session.is_some_and(|id| over.contains(&id));
        let acts = self.events.iter().enumerate().filter_map(|(at, event)| {
            let order = match next.get(&at) {
                Some(order) => *order,
                None if self.waits(event) && !over(event) => return None,
                None => event.starting_hp_order(),
            };
            let here = session.is_some() && event.is_in(session);
            party_hp::Act::of(event, days[at], order, here)
        });
        party_hp::Story::new(acts, rest_id, saved)
    }

    /// A rest without an order takes one when the DM plays its session. In a session that has a
    /// fight it waits for nothing: it came before the fights, so it keeps 0.
    fn waits(&self, event: &Event) -> bool {
        event.rests_without_order() && !self.made_shape().played.contains(&event.session)
    }

    fn waiting_rests(&self) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(|event| self.waits(event))
    }

    fn held_rests(&self) -> impl Iterator<Item = Rc<HeldRest>> {
        self.held_rests.iter().filter_map(Weak::upgrade)
    }

    fn held_without_order(&self) -> impl Iterator<Item = Rc<HeldRest>> {
        self.held_rests().filter(|rest| rest.order.get() == 0)
    }

    pub fn before_play(&self) -> WaitingRests {
        let mut rests = WaitingRests {
            owners: self
                .waiting_rests()
                .map(|rest| (rest.id.clone(), None))
                .collect(),
            held: Vec::new(),
        };
        for rest in self.held_without_order() {
            rests.owners.push((rest.id.clone(), Some(rest.session)));
            rests.held.push(Rc::downgrade(&rest));
        }
        rests
    }

    pub fn waiting_sessions(&self) -> impl Iterator<Item = Uuid> {
        let here = self.waiting_rests().filter_map(|event| event.session);
        here.chain(self.held_without_order().map(|rest| rest.session))
    }

    fn hold_rest(&mut self, event: &Event) -> Option<Rc<HeldRest>> {
        let session = event.session?;
        if event.hp_order > 0 {
            // A rest can go back to a second Undo before the DM takes back the same start.
            return self.held_rests().find(|rest| {
                rest.id == event.id && rest.session == session && rest.order.get() == event.hp_order
            });
        }
        if !self.waits(event) {
            return None;
        }
        let rest = Rc::new(HeldRest {
            id: event.id.clone(),
            session,
            order: Cell::new(0),
        });
        self.held_rests.retain(|rest| rest.strong_count() > 0);
        self.held_rests.push(Rc::downgrade(&rest));
        Some(rest)
    }

    fn finish_restore(&mut self, at: usize, held: &mut Option<Rc<HeldRest>>) {
        if let Some(rest) = held {
            self.events[at].hp_order = rest.order.get();
            // The live row takes over a wait. Keep an assigned place for Redo.
            held.take_if(|rest| rest.order.get() == 0);
        }
        // Write the links and the order together before touch can end this Undo.
        self.story.edit(at, &self.events[at], &self.session_links);
        self.touch();
    }

    /// The sessions whose rests take their order when the DM plays `session`.
    fn ordered_with(&self, session: Option<Uuid>) -> Vec<Uuid> {
        match &self.plays_next {
            (next, sessions) if *next == session => sessions.clone(),
            _ => session.into_iter().collect(),
        }
    }

    /// The rests of `sessions` that wait, each with the order that it takes now.
    fn next_rests(&self, sessions: &[Uuid]) -> Vec<(Rest, u64)> {
        if sessions.is_empty() {
            return Vec::new();
        }
        let mut held = HashMap::<_, Vec<_>>::new();
        for rest in self.held_without_order() {
            held.entry(rest.session).or_default().push(Rest::Held(rest));
        }
        let shape = self.made_shape();
        let waits = sessions.iter().flat_map(|&id| {
            let own = shape.of_session(Some(id)).iter().copied();
            let here = own.filter(|&at| self.waits(&self.events[at]));
            here.map(Rest::Here)
                .chain(held.remove(&id).into_iter().flatten())
        });
        let mut waits = waits.peekable();
        if waits.peek().is_none() {
            return Vec::new();
        }
        waits.zip(self.next_order()..).collect()
    }

    pub fn event_names_made(&self) -> Option<Arc<EventNames>> {
        self.names.get(self.shape_revision()).cloned()
    }

    pub fn event_names(&mut self) -> Arc<EventNames> {
        let (revision, shape) = (self.shape_revision(), self.shape());
        let make = || Arc::new(EventNames::new(&self.events, &shape.days));
        self.names.get_or(revision, make).clone()
    }

    pub fn open_id(&self) -> Option<Uuid> {
        self.open_fight.as_ref().map(|fact| fact.id)
    }

    pub fn fight_status<'a>(&'a self, event: &'a Event, runs: &'a SavedRuns) -> FightStatus<'a> {
        let open = self.open_fight.as_ref();
        if let Some(fact) = open.filter(|fact| event.run == Some(fact.id)) {
            FightStatus::Live(fact)
        } else if let Some(file) = event.run.and_then(|id| runs.unique(id)) {
            FightStatus::Saved(file)
        } else {
            FightStatus::History(&event.result)
        }
    }

    fn run_position(&self, run: Uuid) -> Option<usize> {
        self.of_run(run).next().map(|(at, _)| at)
    }

    pub fn run_session(&self, run: Uuid) -> Option<Uuid> {
        self.events[self.run_position(run)?].session
    }

    /// Whether the fight started in `session` or went on in it.
    pub fn run_is_in(&self, run: Uuid, session: Option<Uuid>) -> bool {
        self.of_run(run).any(|(_, event)| event.is_in(session))
    }

    pub fn knows_run(&self, fact: &RunFact) -> bool {
        let known = |run| self.run_position(run).is_some();
        known(fact.id) || fact.copied_from.is_some_and(known)
    }

    fn insertion(&self, session: Option<Uuid>) -> (usize, Option<Moment>) {
        let shape = self.made_shape();
        session
            .and_then(|id| shape.session_ends.get(&id).copied())
            .unwrap_or((self.events.len(), shape.now))
    }

    fn session_end(&self, session: Option<Uuid>) -> usize {
        self.insertion(session).0
    }

    pub fn start_day_label(&self, session: Option<Uuid>) -> String {
        let day = Moment::start_day(self.insertion(session).1);
        format!("Start {}", day.words())
    }

    pub fn next_order(&self) -> u64 {
        // The Undo of a delete can bring an event back.
        let shown = self.acts.newest_first().filter(|act| !act.dismissed);
        let removed = shown.filter_map(|act| Some(&self.removed.get(&act.object)?.event));
        let held = self
            .held_rests()
            .map(|rest| rest.order.get())
            .max()
            .unwrap_or(0);
        next_order(self.events.iter().chain(removed)).max(self.remembered_order.max(held) + 1)
    }

    /// The results of the acts on the events of `session`, newest first.
    pub fn acts_in(&self, session: Option<Uuid>) -> impl Iterator<Item = &Act<Self>> {
        self.acts.shown(move |id| self.shows_act(id, session))
    }

    pub fn shows_act(&self, id: &str, session: Option<Uuid>) -> bool {
        self.position(id)
            .map(|at| &self.events[at])
            .or_else(|| self.removed.get(id).map(|piece| &piece.event))
            .is_some_and(|event| event.is_in(session))
    }

    pub fn act(&self, id: ResultOrder) -> Option<&Act<Self>> {
        self.acts.newest_first().find(|act| act.id == id)
    }

    pub fn suggested_event(&self, source: &RecordedMarker) -> Option<&Event> {
        self.events
            .get(*self.made_shape().markers.get(&source.key)?)
    }
}

impl Book {
    fn next(count: &mut u64) -> Changed {
        *count += 1;
        Changed::Yes
    }

    fn advance(&mut self) {
        self.any.revise(Self::next);
        self.shape.revise(Self::next);
        self.made_shape = OnceLock::new();
        self.words_edited.clear();
        self.session_words.clear();
    }

    /// `events` changed: make the file's words follow.
    pub fn touch(&mut self) {
        self.advance();
        for id in self.story.follow(&self.events, &self.session_links) {
            self.acts.changed(id);
        }
        self.noted_edit();
        self.follow_link_titles();
    }

    fn noted_edit(&mut self) {
        self.acts.changed(WHOLE_FILE);
        self.run = None;
        self.edits = self.edits.edited();
    }

    fn follow_link_titles(&mut self) {
        let shape = self.shape();
        for (at, &day) in shape.days.iter().enumerate() {
            self.follow_link_title(at, day);
        }
    }

    /// Note an old label of an event, so that the links in the session notes can follow.
    fn follow_link_title(&mut self, at: usize, day: u64) {
        let event = &self.events[at];
        let label = reference_label(event, day);
        if let Some(old) = self.link_titles.insert(event.id.clone(), label.clone())
            && old != label
        {
            let labels = self.renamed_links.entry(event.id.clone()).or_default();
            if !labels.contains(&old) {
                labels.push(old);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn events_mut(&mut self) -> &mut Vec<Event> {
        self.advance();
        &mut self.events
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn event_mut(&mut self, id: &str) -> Option<&mut Event> {
        self.events_mut().iter_mut().find(|event| event.id == id)
    }

    /// Change an event as typed: its last act ends, and no Undo is kept. In a new event the words
    /// go with its add.
    pub fn edit_event(&mut self, id: &str, edit: impl FnOnce(&mut Event)) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let (was, label) = (self.story.pieces[at].clone(), self.label(at));
        self.type_in(at, edit);
        if self
            .renaming
            .as_ref()
            .is_none_or(|(renamed, _)| renamed != id)
        {
            self.typed_in_new(at, &was, &label);
        }
        true
    }

    /// The next words of the title are one act, which `end_rename` records.
    pub fn start_rename(&mut self, id: &str) {
        self.renaming = self
            .position(id)
            .map(|at| (id.to_owned(), self.events[at].title.clone()));
    }

    /// The DM left the title of this event.
    pub fn end_rename(&mut self, id: &str) {
        let renaming = self.renaming.take_if(|(renamed, _)| renamed == id);
        let (Some((_, mut before)), Some(at)) = (renaming, self.position(id)) else {
            return;
        };
        let mut after = self.events[at].title.clone();
        if before == after {
            return;
        }
        let mut old = self.events[at].clone();
        old.title.clone_from(&before);
        let (old, new) = (old.label(self.made_shape().days[at]), self.label(at));
        let words = format!("Renamed “{old}” to “{new}”.");
        let owner = id.to_owned();
        let label = format!("rename {new}");
        let redo = Redo::copy(after.as_str());
        self.swap_event(owner.clone(), words, label, redo, move |book, _| {
            let at = book.position(&owner).ok_or(EVENT_GONE)?;
            if book.events[at].title != after {
                return Err(EVENT_CHANGED.into());
            }
            std::mem::swap(&mut before, &mut after);
            book.type_in(at, |event| event.title.clone_from(&after));
            Ok(())
        });
    }

    /// Another act with an Undo ends this. So does an outside change: `was` is not as the add left it.
    fn typed_in_new(&mut self, at: usize, was: &formats::Piece, label: &str) {
        let now = &self.story.pieces[at];
        let add = ResultOrder::latest_with_undo();
        let Some(new) = self.presence.get_mut(&add) else {
            return;
        };
        if now == was || matches!(new.act, PresenceAct::Deleted) {
            return;
        }
        if let Some(state) = new.state.upgrade()
            && let Presence::Here(left) = &mut *state.borrow_mut()
            && **left == *was
        {
            **left = now.clone();
            new.act = PresenceAct::Typed;
        } else {
            return;
        }
        let renamed = self.label(at);
        self.acts.rename(add, label, &renamed);
    }

    /// The DM typed in the event after this add.
    fn typed_since(&self, add: ResultOrder) -> bool {
        self.presence
            .get(&add)
            .is_some_and(|step| matches!(step.act, PresenceAct::Typed))
    }

    /// A typed add carries the DM’s words both ways. Redo of a deletion takes them again.
    pub fn needs_open_event(&self, id: ResultOrder) -> bool {
        self.presence.get(&id).is_some_and(|step| match step.act {
            PresenceAct::Added => false,
            PresenceAct::Typed => true,
            PresenceAct::Deleted => self.acts.applied(id) == Some(false),
        })
    }

    fn type_in(&mut self, at: usize, edit: impl FnOnce(&mut Event)) {
        let before = self.events[at].clone();
        edit(&mut self.events[at]);
        let after = &self.events[at];
        if *after == before {
            return;
        }
        let mut other = after.clone();
        other.title.clone_from(&before.title);
        other.place.clone_from(&before.place);
        other.notes.clone_from(&before.notes);
        other.result.clone_from(&before.result);
        let time = |event: &Event| (event.minutes(), read_duration(event.duration.trim()));
        if time(after) == time(&before) {
            other.duration.clone_from(&before.duration);
        }
        if other != before {
            self.touch();
            return;
        }
        if before.title != after.title {
            self.names.forget();
        }
        self.any.revise(Self::next);
        self.words_edited.push(at);
        for session in after.sessions().flatten() {
            self.session_words.insert(session, self.any.revision());
        }
        self.story.edit(at, after, &self.session_links);
        self.acts.changed(&before.id);
        self.noted_edit();
        let day = self.made_shape().days[at];
        self.follow_link_title(at, day);
    }

    /// Replace the words of a field, while it still holds `before`.
    pub fn replace_text(
        &mut self,
        id: &str,
        field: fn(&mut Event) -> &mut String,
        before: &str,
        after: &str,
    ) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        field(&mut self.events[at]) == before
            && self.edit_event(id, |event| after.clone_into(field(event)))
    }

    /// Undo and Redo check the file first and show the same event afterwards.
    fn swap_event(
        &mut self,
        id: String,
        words: impl Into<String>,
        label: impl Into<String>,
        redo: Redo,
        mut swap: impl FnMut(&mut Self, ResultOrder) -> Result<(), String> + 'static,
    ) -> ResultOrder {
        let order = ResultOrder::step(HasUndo::Now);
        self.acts.swap_at(
            order,
            id.clone(),
            words,
            format!("Undo {}", label.into()),
            redo,
            move |book| {
                if let (Some(campaign), Some(path)) = (&book.campaign, book.path()) {
                    campaign.check_files([path])?;
                }
                if !book.read_if_changed() || book.unreadable().is_some() {
                    return Err(FILE_CHANGED.into());
                }
                swap(book, order)?;
                book.reveal = Some(id.clone());
                Ok(())
            },
        );
        order
    }

    /// The place of an event that still is as its act left it.
    fn as_left(&self, piece: &formats::Piece) -> Result<usize, &'static str> {
        let at = self.position(&piece.event.id).ok_or(EVENT_GONE)?;
        piece
            .still_matches(&self.story.pieces[at], &self.session_links)
            .then_some(at)
            .ok_or(EVENT_CHANGED)
    }

    /// Keep display names separate from the stems used to resolve handwritten links.
    pub fn link_sessions(&mut self, notes: impl Iterator<Item = (Uuid, String, String)>) {
        (self.session_links, self.session_files) = notes
            .map(|(id, stem, file)| ((id, stem), (id, file)))
            .unzip();
    }

    /// A change or delete can take a link away. Undo must check just those links,
    /// leaving a missing ID already in the DM's words as it was.
    fn detached_sessions(&self, before: &Event, after: Option<&Event>) -> Detached {
        let mut links = Detached::new();
        for id in before.sessions().flatten() {
            if let Some(stem) = self.session_links.get(&id) {
                links.insert(id, self.session_files.get(&id).unwrap_or(stem).clone());
            }
        }
        if let Some(after) = after {
            for id in after.sessions().flatten() {
                links.remove(&id);
            }
        }
        links
    }

    /// The session writer drops this set when it hands back the files.
    pub fn removing_sessions(&mut self, ids: BTreeSet<Uuid>) -> Rc<RemovingSessions> {
        let removing = Rc::new(RemovingSessions(ids.into_iter().collect()));
        self.removing_sessions = Rc::downgrade(&removing);
        removing
    }

    /// Wait for the writer before deciding which links the DM can recover.
    fn missing_event_links(
        &self,
        ids: impl IntoIterator<Item = Uuid>,
    ) -> Result<BTreeSet<Uuid>, &'static str> {
        let removing = self.removing_sessions.upgrade();
        let mut missing = BTreeSet::new();
        for id in ids {
            if let Some(why) = removing.as_ref().and_then(|set| set.blocked(id)) {
                return Err(why);
            }
            if !self.session_links.contains_key(&id) {
                missing.insert(id);
            }
        }
        Ok(missing)
    }

    fn check_event_links(&self, ids: impl IntoIterator<Item = Uuid>) -> Result<(), &'static str> {
        self.missing_event_links(ids)?
            .is_empty()
            .then_some(())
            .ok_or("Restore the session with its original ID, then try again.")
    }

    fn missing_session_warning(
        &mut self,
        order: ResultOrder,
        links: &Detached,
        missing: &BTreeSet<Uuid>,
        can_unlink: bool,
    ) -> String {
        let several = missing.len() > 1;
        let mut why = match (several, can_unlink) {
            (false, false) => "Restore the session with its original ID, then try again.",
            (false, true) => "Restore the session with its original ID or keep the event without the missing links.",
            (true, false) => "Restore the sessions with their original IDs, then try again.",
            (true, true) => "Restore the sessions with their original IDs or keep the event without the missing links.",
        }.to_owned();
        let mut copies = Vec::new();
        for (at, id) in missing.iter().enumerate() {
            let file = &links[id];
            let label = if several {
                let number = at + 1;
                why.push_str(&format!(" {number}. {file}."));
                format!("Copy session ID {number}")
            } else {
                why.push_str(&format!(" {file}."));
                "Copy session ID".to_owned()
            };
            copies.push((label, id.to_string()));
        }
        if let Some(act) = self.acts.show_result(order) {
            act.refusal_copies = copies;
        }
        why
    }

    /// Change event `at` as one act.
    pub(crate) fn change(
        &mut self,
        at: usize,
        words: impl Into<String>,
        label: impl Into<String>,
        change: impl FnOnce(&mut Event),
    ) {
        let mut before = self.story.pieces[at].clone();
        let mut held = self.hold_rest(&before.event);
        let mut here = None;
        change(&mut self.events[at]);
        self.touch();
        let mut after = self.story.pieces[at].clone();
        let mut links = self.detached_sessions(&before.event, Some(&after.event));
        self.swap_event(
            after.event.id.clone(),
            words,
            label,
            Redo::NoWords,
            move |book, order| {
                let at = book.as_left(&after)?;
                let missing = book.missing_event_links(links.keys().copied())?;
                if !missing.is_empty() {
                    return Err(book.missing_session_warning(order, &links, &missing, false));
                }
                before.keep_link_owner(&after, book.events[at].session);
                links = book.detached_sessions(&book.events[at], Some(&before.event));
                std::mem::swap(&mut before, &mut book.story.pieces[at]);
                if here.is_none() {
                    here = book.hold_rest(&before.event);
                }
                std::mem::swap(&mut held, &mut here);
                book.events[at] = book.story.pieces[at].event.clone();
                book.finish_restore(at, &mut here);
                after = book.story.pieces[at].clone();
                Ok(())
            },
        );
    }

    pub fn undo(&mut self, id: ResultOrder) -> bool {
        acts::undo(self, |book| &mut book.acts, id).is_none()
    }

    pub fn set_kind(&mut self, id: &str, kind: Kind) {
        if let Some(at) = self.position(id)
            && let event = &self.events[at]
            && event.run.is_none()
            && event.kind != kind
        {
            let words = format!("Changed “{}” to {}.", self.label(at), kind.word());
            self.change(at, words, "change to Kind", |event| event.kind = kind);
        }
    }

    /// `to_come`: `Sessions::is_to_come` of the new session.
    pub fn set_session(&mut self, id: &str, session: Option<Uuid>, to_come: bool) {
        if let Err(why) = self.check_event_links(session) {
            return self.acts.refuse(why);
        }
        if let Some(at) = self.position(id)
            && self.events[at].session != session
        {
            let words = format!("Changed Session for “{}”.", self.label(at));
            let event = &self.events[at];
            let order = match session {
                Some(_) if event.restores => self.rest_order(event, to_come),
                _ => event.hp_order,
            };
            self.change(at, words, "change to Session", |event| {
                event.session = session;
                event.hp_order = order;
            });
        }
    }

    pub fn move_run_to_session(&mut self, run: Uuid, session: Uuid, name: &str) -> bool {
        let at = self.run_position(run);
        if let Some(at) = at {
            let label = self.label(at);
            let words = format!("{label} moved to {name}.");
            self.change(at, words, format!("move {label}"), |event| {
                event.move_run_to(session)
            });
        }
        at.is_some()
    }

    /// The order of a rest that counts. In a session that is still to come it waits, with 0.
    fn rest_order(&self, rest: &Event, to_come: bool) -> u64 {
        match rest.hp_order {
            order if rest.played_order > 0 => order,
            _ if to_come => 0,
            0 => self.next_order(),
            order => order,
        }
    }

    /// Whether a long rest counts for the starting HP of its session. `to_come`:
    /// `Sessions::is_to_come` of that session.
    pub fn set_restores(&mut self, id: &str, restores: bool, to_come: bool) {
        let Some(at) = self.position(id) else {
            return;
        };
        let event = &self.events[at];
        if event.kind != Kind::LongRest
            || event.restores == restores
            || (restores && event.session.is_none())
        {
            return;
        }
        let order = match restores {
            true => self.rest_order(event, to_come),
            false => event.hp_order,
        };
        let words = match restores {
            true => "The party starts the next fight of this session at full HP.",
            false => "The party’s HP stays as it is after this long rest.",
        };
        self.change(at, words, "change to starting HP", |event| {
            event.restores = restores;
            event.hp_order = order;
        });
    }

    fn label(&self, at: usize) -> String {
        self.events[at].label(self.made_shape().days[at])
    }

    pub fn needs_first_day(&self) -> bool {
        !self.events.is_empty() && self.made_shape().now.is_none()
    }

    pub fn start_clock(&mut self, session: Option<Uuid>) -> Option<String> {
        self.needs_first_day()
            .then(|| self.add_at(0, Event::new(new_id(), Kind::Day, session)))
    }

    pub fn add(&mut self, kind: Kind, session: Option<Uuid>) -> String {
        let event = Event::new(new_id(), kind, session);
        self.add_at(self.session_end(session), event)
    }

    /// A gap is named by the event above it, even if filters hide the next one.
    fn gap(&self, after: Option<&str>) -> Result<usize, &'static str> {
        match after {
            None => Ok(0),
            Some(id) => self
                .position(id)
                .map(|at| at + 1)
                .ok_or("That event is no longer in the timeline. Nothing changed."),
        }
    }

    /// The successor in the file must have been the successor on screen too.
    /// A save, a rename or moving the pair together leaves the gap intact.
    pub fn check_gap(&self, drawn: &Shape, after: Option<&str>) -> Result<(), &'static str> {
        let now = self.gap(after)?;
        let changed = "The timeline changed. Nothing moved.";
        let then = match after {
            Some(id) => drawn.at.get(id).ok_or(changed)? + 1,
            None => 0,
        };
        let same = match self.events.get(now) {
            Some(next) => drawn.at.get(&next.id) == Some(&then),
            None => then == drawn.days.len(),
        };
        same.then_some(()).ok_or(changed)
    }

    pub fn insert(
        &mut self,
        entry: Insertion<'_>,
        session: Option<Uuid>,
    ) -> Result<String, &'static str> {
        use Insertion::*;
        self.check_event_links(session)?;
        let anchor = entry.after();
        let changed = "The timeline changed. Check where Day 1 starts.";
        let (kind, gap) = match entry {
            FirstDay(_) => return self.start_clock(session).ok_or(changed),
            DayHere(_) if !self.needs_first_day() => return Err(changed),
            DayHere(None) => (Kind::Day, self.events.len()),
            DayHere(_) => (Kind::Day, self.gap(anchor)?),
            Here(Kind::Day, _) if self.needs_first_day() => return Err(changed),
            Here(kind, None) => return Ok(self.add(kind, session)),
            Here(kind, _) => (kind, self.gap(anchor)?),
            FightRest(_) => {
                let gap = self.gap(anchor)?;
                self.events[gap - 1]
                    .run
                    .ok_or("This event is no longer a linked fight. No rest added.")?;
                (Kind::LongRest, gap)
            }
        };
        Ok(self.add_at(gap, Event::new(new_id(), kind, session)))
    }

    pub fn add_long_rest(&mut self, session: Uuid) -> String {
        let mut event = Event::new(new_id(), Kind::LongRest, Some(session));
        event.restores = true;
        event.played_order = self.next_order();
        self.add_at(self.session_end(Some(session)), event)
    }

    fn add_at(&mut self, at: usize, event: Event) -> String {
        let id = event.id.clone();
        self.events.insert(at, event);
        self.touch();
        id
    }

    /// Give a new event its result, with its Undo. `to`: its session's name.
    pub fn record_added(
        &mut self,
        id: &str,
        to: Option<&str>,
        saved_runs: &SavedRuns,
    ) -> Option<ResultOrder> {
        self.record_addition(id, to, saved_runs, Addition::Event)
    }

    /// A long rest that the DM only writes down heals nobody. Its result says so, with the way to
    /// change that. Play can start or end before the press, so the press asks for its order.
    pub fn offer_full_hp(&mut self, id: &str) {
        let event = self.position(id).map(|at| &self.events[at]);
        if event.is_some_and(|e| e.kind == Kind::LongRest && e.session.is_some() && !e.restores)
            && self.acts.add_words(id, "The party’s HP stays as it is.")
        {
            let rest = id.to_owned();
            self.acts.offer_on(id, "Start at full HP", move |book| {
                book.asks.push(Ask::FullHp(rest.clone()));
            });
        }
    }

    pub fn record_party_rest(
        &mut self,
        id: &str,
        to: Option<&str>,
        saved_runs: &SavedRuns,
    ) -> Option<ResultOrder> {
        self.record_addition(id, to, saved_runs, Addition::PartyRest)
    }

    fn record_addition(
        &mut self,
        id: &str,
        to: Option<&str>,
        saved_runs: &SavedRuns,
        source: Addition,
    ) -> Option<ResultOrder> {
        let at = self.position(id)?;
        let after = self.story.pieces[at].clone();
        let label = self.label(at);
        let session = after.event.session;
        let restores = (after.event.restores && session.is_some())
            .then(|| fights_that_keep_hp(&self.events, session, saved_runs));
        let words = added_message(&label, to, restores);
        let state = Rc::new(RefCell::new(Presence::Here(Box::new(after))));
        Some(self.swap_presence(words, format!("add {label}"), state, Some(source)))
    }

    fn gone_event(&self, removed: Arc<formats::Piece>, hole: u64) -> Presence {
        let links = self.detached_sessions(&removed.event, None);
        Presence::Gone(removed, hole, links)
    }

    fn swap_presence(
        &mut self,
        words: String,
        label: String,
        state: Rc<RefCell<Presence>>,
        added: Option<Addition>,
    ) -> ResultOrder {
        let (id, mut held) = match &*state.borrow() {
            Presence::Here(piece) => (piece.event.id.clone(), None),
            Presence::Gone(removed, ..) => {
                (removed.event.id.clone(), self.hold_rest(&removed.event))
            }
        };
        // The offer authorizes just this press and just the missing links it saw.
        let choice = Rc::<Cell<Option<BTreeSet<Uuid>>>>::default();
        let step = PresenceStep {
            state: Rc::downgrade(&state),
            act: match added {
                Some(_) => PresenceAct::Added,
                None => PresenceAct::Deleted,
            },
        };
        let redo = if added.is_some() {
            Redo::OnUndo
        } else {
            Redo::NoWords
        };
        let order = self.swap_event(id, words, label, redo, move |book, order| {
            let approved = choice.take();
            let mut state = state.borrow_mut();
            *state = match &*state {
                Presence::Here(piece) => {
                    if let Some(why) = book.delete_blocked(&piece.event.id) {
                        return Err(why.into());
                    }
                    let at = book.as_left(piece)?;
                    let (removed, hole) = if added.is_some() {
                        let removed = book.undo_add(at)?;
                        if book.typed_since(order) {
                            let words = acts::RedoWords::Retry(removed.0.words.clone());
                            book.acts.keep_redo_at(order, words);
                        }
                        removed
                    } else {
                        book.delete(at)
                    };
                    if held.is_none() {
                        held = book.hold_rest(&removed.event);
                    }
                    book.gone_event(removed, hole)
                }
                Presence::Gone(removed, hole, links) => {
                    let event = &removed.event;
                    if book.position(&event.id).is_some()
                        || event
                            .run
                            .is_some_and(|run| book.run_position(run).is_some())
                        || book.made_shape().markers.contains_key(&event.marker)
                    {
                        return Err(EVENT_CHANGED.into());
                    }
                    if matches!(added, Some(Addition::PartyRest))
                        && let Some(why) = rest_blocked_by_run(book.open_fight.is_some())
                    {
                        return Err(why.into());
                    }
                    if added.is_none()
                        && let Some(act) = book.acts.show_result(order)
                    {
                        act.offers.retain(|(label, _)| label != RECOVER_EVENT);
                    }
                    let missing = book.missing_event_links(links.keys().copied())?;
                    // Undo of Delete needs approval to omit missing links.
                    // Redo of Add already has permission to restore the event without them.
                    if !missing.is_empty() && added.is_none() && approved.as_ref() != Some(&missing)
                    {
                        let why = book.missing_session_warning(order, links, &missing, true);
                        let choice = choice.clone();
                        let restore = move |book: &mut Book| {
                            if let Some(act) = book.act(order)
                                && act.refused.is_some()
                                && act.offers.iter().any(|(label, _)| label == RECOVER_EVENT)
                            {
                                choice.set(Some(missing.clone()));
                                book.undo(order);
                                choice.set(None);
                            }
                        };
                        if let Some(act) = book.acts.show_result(order) {
                            act.offers.push((RECOVER_EVENT.into(), Rc::new(restore)));
                        }
                        return Err(why);
                    }
                    let at = book.story.put_back((**removed).clone(), *hole);
                    book.removed.remove(&event.id);
                    let mut restored = event.clone();
                    if !missing.is_empty() {
                        restored.unlink_sessions(&missing);
                    }
                    book.events.insert(at, restored);
                    book.finish_restore(at, &mut held);
                    if !missing.is_empty() && added.is_some() {
                        let label = book.label(at);
                        if let Some(act) = book.acts.show_result(order) {
                            act.words =
                                format!("Restored “{label}” without the missing session links.");
                            act.attention = Some(crate::design::Tone::Warning);
                            act.offers.clear();
                        }
                    }
                    Presence::Here(Box::new(book.story.pieces[at].clone()))
                }
            };
            Ok(())
        });
        self.presence
            .retain(|_, step| step.state.strong_count() > 0);
        self.presence.insert(order, step);
        order
    }

    fn undo_add(&mut self, at: usize) -> Result<(Arc<formats::Piece>, u64), String> {
        let before = self.story.clone();
        let (removed, hole) = self.story.remove(at, true);
        let event = self.events.remove(at);
        // A draft keeps its usual save deadline. A saved event stays until
        // the file accepts its removal, so the same button can retry it.
        if self.unsaved() || self.path.is_none() {
            self.touch();
        } else {
            self.advance();
            if let Err(why) = self.try_write(self.baseline.clone(), self.text()) {
                self.story = before;
                self.events.insert(at, event);
                self.advance();
                return Err(format!("The timeline was not saved. {why}"));
            }
            self.acts.changed(WHOLE_FILE);
            self.follow_link_titles();
        }
        Ok((Arc::new(removed), hole))
    }

    pub fn add_marker(&mut self, source: &RecordedMarker, to: Option<&str>) -> bool {
        if self.suggested_event(source).is_some() {
            return false;
        }
        let marker = &source.marker;
        let session = Some(source.session);
        let mut event = Event::new(new_id(), marker.kind, session);
        event.title.clone_from(&marker.title);
        event.place.clone_from(&marker.place);
        event.duration.clone_from(&marker.duration);
        event.marker.clone_from(&source.key);
        if !marker.at.is_empty() {
            event.notes = format!("Near {} in the recording.", marker.at);
        }
        let id = self.add_at(self.session_end(session), event);
        self.record_added(&id, to, SavedRuns::none()).is_some()
    }

    fn before(&self, at: usize) -> Option<String> {
        Some(self.events[at.checked_sub(1)?].id.clone())
    }

    /// The new place, and the hole at the old one. `into`: the hole that an Undo goes back to.
    fn move_to(
        &mut self,
        at: usize,
        after: Option<&str>,
        into: Option<u64>,
    ) -> Result<(usize, u64), &'static str> {
        let id = self.events[at].id.clone();
        if after == Some(&id) {
            return Err("An event cannot go after itself. Nothing moved.");
        }
        let (to, hole) = self.story.place(at, after, into)?;
        let event = self.events.remove(at);
        self.events.insert(to, event);
        Ok((to, hole))
    }

    pub fn place(&mut self, id: &str, after: Option<&str>) -> Result<(), &'static str> {
        let gone = "This event is no longer in the timeline. Nothing moved.";
        let from = self.position(id).ok_or(gone)?;
        let (label, mut before) = (self.label(from), self.before(from));
        if after == before.as_deref() {
            return Ok(());
        }
        let (to, mut hole) = self.move_to(from, after, None)?;
        self.touch();
        let (mut now, id) = (self.before(to), id.to_owned());
        let mut stand = self.story.mark(to);
        // Whether the event is after the one that it goes back to.
        let side =
            |book: &Self, old: &Option<String>, at| Some(book.position(old.as_deref()?)? < at);
        let mut left = side(self, &before, to);
        let way = if to < from { "up" } else { "down" };
        let words = format!("Moved “{label}” {way}.");
        let action = format!("move {label}");
        self.swap_event(id.clone(), words, action, Redo::NoWords, move |book, _| {
            let stood = book.story.marked(stand).unwrap_or(now.as_deref());
            // The event that it goes back to can be deleted now.
            let kept = |at| side(book, &before, at).is_none_or(|side| Some(side) == left);
            let same = |at: &usize| book.before(*at).as_deref() == stood && kept(*at);
            let at = book.position(&id).filter(same);
            let at = at.ok_or("The order of the events changed. Nothing moved.")?;
            let (to, left_hole) = book.move_to(at, before.as_deref(), Some(hole))?;
            book.touch();
            hole = left_hole;
            book.story.end_mark(stand);
            stand = book.story.mark(to);
            before = std::mem::replace(&mut now, book.before(to));
            left = side(book, &before, to);
            Ok(())
        });
        Ok(())
    }

    pub fn delete_blocked(&self, id: &str) -> Option<&'static str> {
        if let Some(why) = self.story.duplicate_id(id) {
            return Some(why);
        }
        let run = self.events[self.position(id)?].run;
        (run.is_some() && run == self.open_id()).then_some("This fight is open. Close it first.")
    }

    fn delete(&mut self, at: usize) -> (Arc<formats::Piece>, u64) {
        let event = self.events.remove(at);
        let (removed, hole) = self.story.remove(at, false);
        let removed = Arc::new(removed);
        self.touch();
        self.removed.retain(|_, r| Arc::strong_count(r) > 1);
        self.removed.insert(event.id, removed.clone());
        (removed, hole)
    }

    /// `notes`: the session notes that link to the event.
    pub fn remove(&mut self, id: &str, notes: &[(Uuid, String)]) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        if let Some(why) = self.delete_blocked(id) {
            self.acts.refuse(why);
            return false;
        }
        let label = self.label(at);
        let (removed, hole) = self.delete(at);
        let event = &removed.event;
        let facts = match event.run {
            Some(_) => event.result.clone(),
            None => event.facts(&event.result),
        };
        let mut words = match facts.trim() {
            "" => format!("Deleted “{label}”."),
            facts => format!("Deleted “{label}” ({facts})."),
        };
        if removed.has_own_text() {
            words.push_str(" The text below it in Timeline.md went with it.");
        }
        let (offered, more) = notes.split_at(notes.len().min(3));
        if !notes.is_empty() {
            words.push_str(" Notes linked to it.");
        }
        if !more.is_empty() {
            let more: Vec<_> = more.iter().map(|(_, label)| label.as_str()).collect();
            words.push_str(&format!(" Also: {}.", more.join(", ")));
        }
        self.swap_presence(
            words,
            format!("delete {label}"),
            Rc::new(RefCell::new(self.gone_event(removed, hole))),
            None,
        );
        for &(note, ref label) in offered {
            self.acts.offer(format!("Open “{label}”"), move |book| {
                book.asks.push(Ask::Session(note));
            });
        }
        true
    }
}

/// The fights and the play that Splat records by itself.
impl Book {
    /// Play ends the wait of these sessions: their rests take their order. False when the file
    /// cannot take it now, or cannot say which rests wait.
    pub fn play(&mut self, sessions: &[Uuid]) -> bool {
        let ready = self.read_if_changed() && self.unreadable().is_none();
        if ready && !sessions.is_empty() {
            self.order_rests(sessions);
            self.save();
        }
        ready
    }

    fn order_rests(&mut self, sessions: &[Uuid]) {
        let rests = self.next_rests(sessions);
        let mut written = false;
        for (rest, order) in rests {
            match rest {
                Rest::Here(at) => {
                    self.events[at].hp_order = order;
                    written = true;
                }
                Rest::Held(rest) => rest.order.set(order),
            }
        }
        if written {
            self.touch();
        }
    }

    pub fn leave_journey(&mut self, run: Uuid) {
        let Some(from) = self.run_position(run) else {
            return;
        };
        let session = self.events[from].session;
        let last = self.session_end(session) - 1;
        let after = match from == last {
            true => self.before(from),
            false => Some(self.events[last].id.clone()),
        };
        if let Err(why) = self.story.place(from, after.as_deref(), None) {
            return self.acts.refuse(why);
        }
        self.events[from].within = None;
        let event = self.events.remove(from);
        self.events.insert(last, event);
        self.touch();
        self.save();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn record_run(&mut self, fact: &RunFact, session: Option<Uuid>, played: bool) {
        self.record_update(RunUpdate {
            fact: fact.clone(),
            session,
            played,
            road: None,
        });
    }

    fn record_update(&mut self, update: RunUpdate) {
        let alone = !self.unsaved() || self.run.is_some();
        self.run = None;
        // The events of a file that is gone stay, and `save_again` writes them.
        if self.unreadable().is_none() || self.gone() {
            self.apply_run(update.clone());
        }
        if alone && (self.unsaved() || self.unreadable().is_some()) {
            self.run = Some(update);
        }
    }

    pub fn record_change(
        &mut self,
        before: Option<&RunFact>,
        fact: &RunFact,
        session: Option<Uuid>,
        road: Option<&Within>,
    ) {
        let ended = |fact: &RunFact| matches!(fact.state, RunState::Ended(_));
        let history = ended(fact) && before.is_none_or(|old| old.id == fact.id && ended(old));
        if history && !self.knows_run(fact) {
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

    fn apply_run(&mut self, update: RunUpdate) {
        let RunUpdate { fact, session, .. } = update;
        let index = self.run_position(fact.id).or_else(|| {
            let at = self.run_position(fact.copied_from?)?;
            self.events[at].run = Some(fact.id);
            self.touch();
            Some(at)
        });
        let new_event = |id| {
            let mut event = Event::new(id, Kind::Encounter, session);
            event.title = fact.name.clone();
            event.run = Some(fact.id);
            event
        };
        let result = fact.result();
        let setup = fact.state == RunState::Setup;
        let starts = index.is_none_or(|index| self.events[index].played_order == 0);
        if !setup && (update.played || starts) {
            self.order_rests(&self.ordered_with(session));
        }
        let next = self.next_order();
        let of_act = |play: &&Play| play.fight == fact.id && fact.act == RunAct::Undone(play.act);
        let undone = self.plays.iter().rfind(of_act).copied();
        if let Some(index) = index {
            let event = &mut self.events[index];
            let piece = &self.story.pieces[index];
            if setup && event.played_order == 0 {
                return;
            }
            let automatic = if setup || event.result != result {
                piece.automatic_result(&fact.past_outcomes)
            } else {
                None
            };
            if setup
                && let Some(old) = automatic
                && self.story.duplicate_id(&event.id).is_none()
            {
                // A line written by hand can be in the piece without being a field.
                let mut plain = new_event(event.id.clone());
                plain.result = old.to_owned();
                plain.played_order = event.played_order;
                plain.within.clone_from(&event.within);
                let mut generated = Story::default();
                generated.follow(&[plain], &self.session_links);
                if piece == &generated.pieces[0] {
                    self.story.remove(index, true);
                    self.events.remove(index);
                    self.touch();
                    return;
                }
            }
            let back = undone.is_some_and(|play| event.take_back_play(play.joined, play.orders));
            let order = event.played_order;
            let new = session.filter(|_| !setup && !event.is_in(session));
            let changed = if setup {
                event.played_order = 0;
                true
            } else {
                (update.played || event.played_order == 0) && event.record_play(session, next)
            };
            if let RunAct::Done(act) = fact.act
                && changed
            {
                self.plays.push(Play {
                    fight: fact.id,
                    act,
                    joined: new,
                    orders: [order, event.played_order],
                });
            }
            let replace = automatic.is_some();
            if replace {
                event.result = result;
            }
            if changed || replace || back {
                self.touch();
            }
            return;
        }
        if setup {
            return;
        }
        let mut event = new_event(new_id());
        event.result = result;
        event.played_order = next;
        let place = update.road.as_ref();
        let place = place.and_then(|within| self.journey_place(within));
        event.within = update.road.filter(|_| place.is_some());
        let at = place.unwrap_or_else(|| self.session_end(session));
        self.add_at(at, event);
    }

    fn journey_place(&self, within: &Within) -> Option<usize> {
        let after = self.position(&within.journey)? + 1;
        let earlier = |event: &&Event| {
            let of = event.within.as_ref();
            of.is_some_and(|of| of.journey == within.journey && of.at <= within.at)
        };
        Some(after + self.events[after..].iter().take_while(earlier).count())
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use splat_content::recovery::Drafts;

    /// The party's HP is the id of the fight that gave it, and 99 after a rest. Each fight has a
    /// member of its own too.
    fn story(book: &Book, session: Option<Uuid>) -> party_hp::Story {
        let file = |run: Uuid| {
            let hp = (run.as_u128() as i64, 0);
            (run, BTreeMap::from([(Uuid::nil(), hp), (run, hp)]))
        };
        let runs = book.events.iter().filter_map(Event::played_run);
        let files: BTreeMap<_, _> = runs.map(file).collect();
        let saved = |run| Some((None, files.get(&run)?));
        book.hp_story(session, |_| Uuid::max(), saved)
    }

    fn hp(book: &Book, session: Option<Uuid>) -> Option<i64> {
        let sheet = party_hp::Sheet {
            max: Some(99),
            ..Default::default()
        };
        story(book, session).start(Uuid::nil(), sheet, [None; 2]).hp
    }

    struct Campaign(tempfile::TempDir);

    impl Campaign {
        fn new(text: Option<&str>) -> Self {
            let campaign = Self(tempfile::tempdir().unwrap());
            if let Some(text) = text {
                campaign.write(text);
            }
            campaign
        }

        fn file(&self) -> PathBuf {
            self.0.path().join(FILE)
        }

        fn write(&self, text: &str) {
            fs::write(self.file(), text).unwrap();
        }

        fn read(&self) -> String {
            fs::read_to_string(self.file()).unwrap()
        }

        /// Change the file as another program does.
        fn replace(&self, from: &str, to: &str) -> String {
            let text = self.read();
            assert!(text.contains(from), "{from} in {text}");
            let text = text.replace(from, to);
            self.write(&text);
            text
        }

        fn book(&self) -> Book {
            let mut book = Book::default();
            book.open(Some(self.0.path()));
            book
        }

        /// Refuse writes while `act` runs.
        fn locked(&self, act: impl FnOnce()) {
            use std::os::unix::fs::PermissionsExt;
            let open = fs::metadata(self.0.path()).unwrap().permissions();
            fs::set_permissions(self.0.path(), fs::Permissions::from_mode(0o555)).unwrap();
            act();
            fs::set_permissions(self.0.path(), open).unwrap();
        }
    }

    const STORY: &str = "---\ntimeline_version: 3\n---\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Notes: Hold the bridge.\n\n- Event: **Ferry** ^t-ferry\n\n- Event: **Mill** ^t-mill\n";

    fn ids(book: &Book) -> Vec<&str> {
        book.events.iter().map(|event| event.id.as_str()).collect()
    }

    fn get<'a>(book: &'a Book, id: &str) -> &'a Event {
        &book.events[book.position(id).unwrap()]
    }

    /// Each order of `take` of the numbers below `of`.
    fn orders(of: usize, take: usize) -> Vec<Vec<usize>> {
        if take == 0 {
            return vec![Vec::new()];
        }
        let shorter = orders(of, take - 1).into_iter();
        let longer = shorter.flat_map(|order| {
            let next = (0..of).filter(|n| !order.contains(n)).collect::<Vec<_>>();
            next.into_iter().map(move |n| [&*order, &[n]].concat())
        });
        longer.collect()
    }

    #[derive(Debug)]
    enum Step {
        Delete(usize),
        Move(usize, Option<usize>),
        /// A new event after this one.
        Add(usize),
    }

    /// Undo the last act on an object. Answers why not, when it refuses.
    fn undo(book: &mut Book, object: &str) -> Option<String> {
        let act = book.acts.of(object).expect("a result with an Undo").id;
        book.undo(act);
        book.act(act)?.refused.clone()
    }

    /// What a restart finds of the unsaved words.
    fn restart(campaign: &Campaign, book: &mut Book, drafts: &mut Drafts) {
        book.recover(drafts);
        drafts.restart();
        *book = campaign.book();
        book.recover(drafts);
    }

    fn fact(state: RunState) -> RunFact {
        RunFact {
            id: Uuid::from_u128(7),
            copied_from: None,
            name: "Bridge Ambush".into(),
            past_outcomes: Default::default(),
            round: 3,
            state,
            act: RunAct::Done(1),
        }
    }

    fn event(kind: Kind, duration: &str) -> Event {
        let mut event = Event::new(format!("t-{}", kind.word()), kind, None);
        event.duration = duration.to_owned();
        event
    }

    #[test]
    fn words_save_after_a_pause_and_at_least_every_ten_seconds() {
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        let id = book.add(Kind::Travel, None);
        book.save();
        let ctx = StateContext::new();
        let read = || parse(&campaign.read()).unwrap()[0].notes.len();
        for tick in 0..=21 {
            splat_design::frame_clock::set(f64::from(tick) / 2.0);
            assert!(book.edit_event(&id, |event| event.notes.push('x')));
            book.poll(&ctx);
            assert_eq!(read(), if tick < 20 { 0 } else { 21 });
        }
        for (time, saved) in [(12.49, 21), (12.5, 22)] {
            splat_design::frame_clock::set(time);
            book.poll(&ctx);
            assert_eq!(read(), saved);
        }
        let words = "  ```\n    Deep.\n\n  More.\n```";
        assert!(book.edit_event(&id, |event| event.notes = words.into()));
        splat_design::frame_clock::set(14.5);
        book.poll(&ctx);
        assert_eq!(book.error, None);
        assert_eq!(get(&campaign.book(), &id).notes, read_again(words));
    }

    /// Text of the DM below an event, which no field shows. It stays whole and in one place through
    /// new Notes, a save, a refused save with a restart, and a delete with its Undo.
    #[test]
    fn text_below_an_event_stays_apart_from_its_fields() {
        const NOTES: &str = "New.\n\nOne.\n\nTwo.\n\nThree.";
        let events = [
            "- Event: **Ferry** ^t-ferry\n",
            "- Event: **Ferry** ^t-ferry\n  %% splat order=2 %%\n",
            "- Event: **Ferry** ^t-ferry\n  - Restores: yes\n",
            "## Day 1: Ferry\n%% splat id=t-ferry %%\n",
        ];
        let below = [
            "\n    Look here.\n",
            "\n\n    Look here.\n",
            "    Look here.\n",
            "\n    Look here.\n\n    And here.\n",
            "\n%% Mine. %%\n\n    Look here.\n",
            "\n    ```\n    Look here.\n    ```\n",
            "\n    <!-- Look here.\n",
            "\n  Look here.\n\n    And here.\n",
            "\n    - Look here.\n\n      And here.\n",
        ];
        for text in events
            .iter()
            .flat_map(|event| below.map(|below| format!("{event}{below}")))
        {
            let mill = "\n- Event: **Mill** ^t-mill\n  - Notes: Loud.\n\nThe end.\n";
            let file = format!("---\ntimeline_version: 3\n---\n\n{text}{mill}");
            let campaign = Campaign::new(Some(&file));
            let mut book = campaign.book();
            book.touch();
            book.save();
            assert_eq!(campaign.read(), file, "a save with no act");
            let own = |text: &str| {
                let own = ["Look here.", "And here.", "Mine."];
                own.map(|own| text.matches(own).count())
            };
            let whole = |book: &Book, text: &str| {
                assert_eq!(own(text), own(&file), "{file}\n---\n{text}");
                assert_eq!(get(book, "t-ferry").notes, NOTES, "{text}");
                assert_eq!(get(book, "t-mill").notes, "Loud.", "{text}");
            };
            // Splat writes an empty line in Notes as spaces.
            for notes in ["N", "Ne", NOTES] {
                assert!(book.edit_event("t-ferry", |event| event.notes = notes.into()));
            }
            assert_eq!(own(&book.text()), own(&file), "while the DM types: {file}");
            campaign.locked(|| book.save());
            assert!(book.not_saved());
            let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
            restart(&campaign, &mut book, &mut drafts);
            whole(&book, &book.text());
            book.retry_save();
            assert_eq!(book.error, None, "{file}\n---\n{}", book.text());
            whole(&campaign.book(), &campaign.read());

            // The delete says what goes with the event.
            let before = campaign.read();
            assert!(book.remove("t-ferry", &[]));
            let said = &book.acts.of("t-ferry").unwrap().words;
            assert!(
                said.ends_with("The text below it in Timeline.md went with it."),
                "{said}"
            );
            book.save();
            assert_eq!(own(&campaign.read()), [0; 3]);
            assert_eq!(get(&campaign.book(), "t-mill").notes, "Loud.");
            assert_eq!(undo(&mut book, "t-ferry"), None);
            book.save();
            assert_eq!(campaign.read(), before);
        }
    }

    /// The file cannot hold these words so: the text reads as Notes, or the Notes read as code. The
    /// save says it, and a restart keeps the event and the text apart.
    #[test]
    fn a_restart_reads_no_text_into_another_field() {
        type Edit = fn(&mut Event);
        let open: Edit = |event| event.notes = "New.".into();
        let starred: Edit = |event| {
            event.title = "Camp*".into();
            event.notes = "New.".into();
        };
        let cases: [(&str, Edit); 4] = [
            (
                "  - Notes: Cold.\n  - Restores: yes\n\n    Look here.\n",
                |event| event.restores = false,
            ),
            (
                "   - Notes: Cold.\n   - Restores: yes\n\n    Look here.\n",
                |event| event.restores = false,
            ),
            ("\n    ```\n    Look here.\n", open),
            ("\n    ```\n    Look here.\n", starred),
        ];
        for (below, edit) in cases {
            let campaign = Campaign::new(Some(&format!(
                "---\ntimeline_version: 3\n---\n\n- Long rest: **Camp** ^t-camp\n{below}"
            )));
            let mut book = campaign.book();
            assert!(book.edit_event("t-camp", edit));
            assert!(book.edit_event("t-camp", |event| event.notes.push('!')));
            book.save();
            let why = book.error.as_ref().expect("a refused save");
            assert!(why.contains("cannot hold the words"), "{why}");
            assert_eq!(why.contains("Code marks"), below.contains("```"), "{why}");
            let indented = below.starts_with("   - Notes:");
            if indented {
                assert!(why.contains("indent") && why.contains("Notes"), "{why}");
            }
            let title = book.events[0].title.contains('*') || !below.contains("```") && !indented;
            assert_eq!(why.contains("of its title"), title, "{why}");
            let (text, events) = (book.text(), book.events.clone());
            assert!(text.contains("    Look here.\n"));
            let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
            for _ in 0..2 {
                restart(&campaign, &mut book, &mut drafts);
                assert_eq!((book.text(), &book.events), (text.clone(), &events));
            }
        }
    }

    /// The words of a field after a save. Only code between marks keeps its indent.
    fn read_again(words: &str) -> String {
        let mut open = None;
        let lines = words.trim_start_matches(' ').split('\n').map(|line| {
            let own = line.trim();
            let marks = own.trim_end_matches(char::is_alphabetic);
            let near = line.len() - line.trim_start().len() < 4;
            let marks = Some(marks)
                .filter(|marks| near && (marks.starts_with("```") || marks.starts_with("~~~")));
            let code = open.or(marks).is_some();
            open = match (open, marks) {
                (None, marks) => marks,
                (Some(first), Some(marks)) if own == marks && marks.starts_with(first) => None,
                (open, _) => open,
            };
            if code { line.trim_end() } else { own }
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn code_in_a_field_is_saved_at_each_pause() {
        let file = "---\ntimeline_version: 3\n---\n- Travel ^a\n  - Notes: Cold.\n\n  Look here.\n";
        let campaign = Campaign::new(Some(file));
        let mut book = campaign.book();
        for (at, notes) in [
            "Cold.\n```",
            "Cold.\n```\n  Camp.",
            "Cold.\n```\n  Camp.\n```",
        ]
        .into_iter()
        .enumerate()
        {
            let time = (at * 3) as f64;
            splat_design::frame_clock::set(time);
            assert!(book.edit_event("a", |event| event.notes = notes.into()));
            assert!(book.deadline().is_some());
            splat_design::frame_clock::set(time + 2.0);
            book.poll(&StateContext::new());
            assert_eq!(book.error, None, "{notes}");
            assert!(!book.unsaved());
            assert_eq!(
                campaign.read(),
                file.replace("Cold.", &notes.replace('\n', "\n    "))
            );
            assert_eq!(get(&campaign.book(), "a").notes, notes);
        }
        type Words = fn(&mut Event) -> &mut String;
        let fields: [Words; 3] = [
            |of| &mut of.notes,
            |of| &mut of.place,
            |of| &mut of.duration,
        ];
        for (start, field) in ["", "Map:\n"]
            .iter()
            .flat_map(|start| fields.map(|of| (start, of)))
        {
            for marks in ["```", "~~~", "````", "```txt"] {
                let campaign = Campaign::new(Some(
                    "---\ntimeline_version: 3\n---\n\n- Event: **Ferry** ^t-ferry\n\n- Event: **Mill** ^t-mill\n",
                ));
                let mut book = campaign.book();
                let end = marks.trim_end_matches("txt");
                let words = format!("{start}{marks}\n  One.\n\n    Two.\n{end}\nEnd.");
                for at in 1..=words.len() {
                    let typed = &words[..at];
                    book.edit_event("t-ferry", |event| *field(event) = typed.into());
                    book.save();
                    assert_eq!(book.error, None, "{typed}");
                    let saved = campaign.book();
                    let mut event = get(&saved, "t-ferry").clone();
                    assert_eq!(*field(&mut event), read_again(typed), "{}", campaign.read());
                    assert_eq!(saved.events.len(), 2);
                }
            }
        }
    }

    #[test]
    fn hand_indented_fields_keep_the_whole_code_block_across_saves() {
        let mut state = 0x42fe_9357_9327_bca7_u64;
        let mut pick = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ["    ", "      ", "\t", "\t  ", "\t\t  ", "  \t", "  ", " "][state as usize % 8]
        };
        let mut files = vec![
            "\t\t- Notes: g0\n\t\t  ~~~\n\t\t    g1\n\t\t  g2\n\t\t    g3\n    ~~~\n".to_owned(),
            "\t- Notes: g0\n\t  ~~~\n\tg1\n\t    g2\n\t  g3\n\t  ~~~\n".to_owned(),
        ];
        let spaces = (2..=9).map(|n| " ".repeat(n));
        for indent in spaces.chain(["\t", "\t\t", "  \t", "\t "].map(str::to_owned)) {
            for _ in 0..8 {
                let [start, one, two, three, end] = std::array::from_fn(|_| pick());
                files.push(format!(
                    "{indent}- Notes: g0\n{start}~~~\n{one}g1\n\n{two}g2\n{three}g3\n{end}~~~\n"
                ));
            }
        }
        for (case, fields) in files.into_iter().enumerate() {
            let mut file = format!(
                "---\ntimeline_version: 3\n---\n- Travel ^b\n\n- Travel ^a\n{fields}\n- Travel ^c\n"
            );
            let campaign = Campaign::new(Some(&file));
            let original = campaign.book();
            if case < 2 {
                // The opening mark starts with a tab, outside the field's four-space margin.
                assert_eq!(get(&original, "a").notes, "g0");
                assert!(original.story.pieces[1].has_own_text());
            }
            for word in ["one", "two", "three"] {
                let mut book = campaign.book();
                let notes = &get(&book, "a").notes;
                let inside = notes.contains("g1");
                assert_eq!(
                    notes.matches("~~~").count(),
                    if inside { 2 } else { 0 },
                    "{file}"
                );
                for word in ["g2", "g3"] {
                    assert_eq!(notes.contains(word), inside, "{file}");
                }
                let wanted = notes.replace("g0", &format!("g0{word}"));
                assert!(book.edit_event("a", |event| event.notes.clone_from(&wanted)));
                book.save();
                assert_eq!(book.error, None, "{file}");
                file = file.replace("g0", &format!("g0{word}"));
                assert_eq!(campaign.read(), file);
                let saved = campaign.book();
                assert_eq!(ids(&saved), ids(&original), "{file}");
                assert_eq!(get(&saved, "a").notes, wanted, "{file}");
            }
            let mut book = campaign.book();
            assert!(book.remove("a", &[]));
            assert!(book.edit_event("b", |event| event.place = "Ford".into()));
            assert_eq!(undo(&mut book, "a"), None);
            book.save();
            assert_eq!(
                campaign.read(),
                file.replace("^b\n", "^b\n  - Place: Ford\n")
            );
        }
    }

    /// Code that is open below an event can take a new field into it.
    /// Each key starts from the last words that read back.
    #[test]
    fn each_key_leaves_one_line_of_a_field() {
        const CODE: &str = "New.\n```\n  One.\n\n  Two.\n```\nMore.";
        let file = "---\ntimeline_version: 3\n---\n- Travel ^a\n\t- Notes: A\n\t- Session: [[Session 2]]\n";
        let campaign = Campaign::new(Some(file));
        let mut book = campaign.book();
        let session = Uuid::from_u128(2);
        book.session_links.insert(session, "Session 2".into());
        book.reload();
        assert_eq!(get(&book, "a").session, Some(session));
        assert!(book.edit_event("a", |event| event.notes = CODE[5..].into()));
        book.save();
        let why = book.error.as_deref().expect("code hides the Session line");
        assert!(
            why.contains("Code marks") && !why.contains("file name"),
            "{why}"
        );
        assert_eq!(campaign.read(), file);
        assert_eq!(get(&book, "a").notes, &CODE[5..]);
        assert!(book.edit_event("a", |event| event.notes = CODE.into()));
        book.retry_save();
        assert_eq!(book.error, None);
        book.reload();
        assert_eq!(get(&book, "a").session, Some(session));
        assert_eq!(get(&book, "a").notes, CODE);
        for (below, saves) in [
            ("\n  ```\n  Look here.\n", true),
            ("  ```\n  Look here.\n", true),
            ("\t- Place: Ford\n", true),
            ("    Look here.\n\n  ```\n  And here.\n", true),
            ("\n    ```\n    Look here.\n", false),
            ("\n    ````\n    Look here.\n    ```\n", false),
        ] {
            let file = format!(
                "---\ntimeline_version: 3\n---\n\n- Event: **Ferry** ^t-ferry\n{below}\n- Event: **Mill** ^t-mill\n  - Notes: Loud.\n"
            );
            let campaign = Campaign::new(Some(&file));
            let mut book = campaign.book();
            let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
            // Where the save is refused, only the draft knows the last words that read back.
            for (notes, restarts) in [
                ("N", 0),
                ("Ne", 1),
                ("New.\n```\nMore.", 2),
                ("", 0),
                (&CODE[5..], 0),
                (CODE, 0),
            ] {
                assert!(book.edit_event("t-ferry", |event| event.notes = notes.into()));
                assert!(!notes.is_empty() || book.text() == file, "{}", book.text());
                let words = book.story.words("t-ferry").unwrap();
                let lines = words.matches("- Notes:").count();
                assert_eq!(lines, usize::from(!notes.is_empty()), "{words}");
                assert!(below.lines().all(|own| words.contains(own)), "{words}");
                if notes.starts_with("```") {
                    book.save();
                    let said = book.error.as_deref().unwrap_or_default();
                    assert_eq!(said.is_empty(), saves, "{below} {said}");
                    assert_eq!(said.contains("“Ferry”. Code marks"), !saves, "{said}");
                    if below.starts_with('\t') {
                        let added =
                            format!("{below}\t- Notes: {}\n", notes.replace('\n', "\n    "));
                        assert_eq!(campaign.read(), file.replace(below, &added));
                        let saved = campaign.book();
                        let ferry = get(&saved, "t-ferry");
                        assert_eq!(ferry.place, "Ford");
                        assert_eq!(ferry.notes, notes);
                        assert_eq!(get(&saved, "t-mill").notes, "Loud.");
                    }
                }
                for _ in 0..restarts {
                    let text = book.text();
                    campaign.locked(|| book.save());
                    restart(&campaign, &mut book, &mut drafts);
                    assert_eq!(book.text(), text);
                }
            }
            book.save();
            assert_eq!(
                book.error.is_none(),
                saves,
                "{:?}\n{}",
                book.error,
                book.text()
            );
            if saves {
                let saved = campaign.book();
                assert_eq!(get(&saved, "t-ferry").notes, CODE);
                assert_eq!(get(&saved, "t-mill").notes, "Loud.");
            }
            let said = book.error.as_deref().unwrap_or_default();
            assert_eq!(said.contains("“Ferry”. Code marks"), !saves, "{said}");
            assert!(book.edit_event("t-ferry", |event| event.notes.clear()));
            assert_eq!(book.text(), file);
            book.save();
            assert_eq!(book.error, None);
            assert_eq!(campaign.read(), file);
        }
    }

    #[test]
    fn clearing_a_field_does_not_hide_an_unresolved_session_link() {
        let file = "---\ntimeline_version: 3\n---\n- Travel ^a\n    - Notes: Cold.\n   - Mood: calm\n    - Session: [[Session 2]]\n";
        for session in [None, Some(Uuid::from_u128(2))] {
            let campaign = Campaign::new(Some(file));
            let mut book = campaign.book();
            if let Some(id) = session {
                book.session_links.insert(id, "Session 2".into());
                book.reload();
            }
            assert_eq!(get(&book, "a").session, session);
            assert_eq!(book.flags.len(), usize::from(session.is_none()));
            assert!(book.edit_event("a", |event| event.notes.clear()));
            book.save();
            assert!(book.not_saved());
            assert_eq!(campaign.read(), file);
            assert!(get(&book, "a").notes.is_empty());
            let why = book.error.as_deref().unwrap();
            assert!(
                why.contains("indent") && !why.contains("file name"),
                "{why}"
            );
            assert!(book.edit_event("a", |event| event.notes = "Warm.".into()));
            book.save();
            assert_eq!(book.error, None);
            assert_eq!(campaign.read(), file.replace("Cold.", "Warm."));
            assert_eq!(campaign.book().flags.len(), 1);
            book.reload();
            assert_eq!(get(&book, "a").session, session);
        }
    }

    const FORD_AND_INN: &str = "---\ntimeline_version: 3\n---\n- Travel: **Ford** ^a\n  - Session: [[Session 2]]\n- Event: **Inn** ^b\n  - Notes: Before.\n";

    #[test]
    fn undo_kind_keeps_the_session_an_unchanged_link_found() {
        let file = FORD_AND_INN;
        let owner = Uuid::from_u128(2);
        for (start, end) in [(None, Some(owner)), (Some(owner), None)] {
            let campaign = Campaign::new(Some(file));
            let mut book = campaign.book();
            if let Some(id) = start {
                book.session_links.insert(id, "Session 2".into());
                book.reload();
            }
            assert_eq!(get(&book, "a").session, start);
            book.set_kind("a", Kind::Event);
            let order = book.acts.of("a").unwrap().id;
            book.save();
            assert_eq!(book.error, None);
            if let Some(id) = end {
                book.session_links.insert(id, "Session 2".into());
            } else {
                book.session_links.remove(&owner);
            }
            assert!(book.edit_event("b", |event| event.notes = "Kept.".into()));
            book.save();
            assert_eq!(book.error, None);
            assert_eq!(get(&book, "a").session, end);
            let changed = campaign.read();
            for kind in [Kind::Travel, Kind::Event] {
                assert!(book.undo(order), "the handwritten link did not change");
                assert_eq!(get(&book, "a").kind, kind);
                assert_eq!(get(&book, "a").session, end);
                assert_eq!(get(&book, "b").notes, "Kept.");
                book.save();
                assert_eq!(book.error, None);
                let expected = if kind == Kind::Travel {
                    file.replace("Before.", "Kept.")
                } else {
                    changed.clone()
                };
                assert_eq!(campaign.read(), expected);
            }
            if end.is_some() {
                // A later read gives the same words a different owner. Undo must refuse.
                book.session_links.clear();
                let other = Uuid::from_u128(3);
                book.session_links.insert(other, "Session 2".into());
                let synced = campaign.replace("Kept.", "Later.");
                assert!(!book.undo(order));
                assert_eq!(get(&book, "a").session, Some(other));
                assert_eq!(get(&book, "b").notes, "Later.");
                assert_eq!(campaign.read(), synced);
            }
        }
    }

    #[test]
    fn undo_restores_the_handwritten_link_that_now_has_a_session() {
        let file = FORD_AND_INN;
        let [owner, other] = [2, 3].map(Uuid::from_u128);
        for delete in [false, true] {
            let campaign = Campaign::new(Some(file));
            let mut book = campaign.book();
            book.session_links.insert(other, "Session 3".into());
            assert_eq!(get(&book, "a").session, None);
            if delete {
                assert!(book.remove("a", &[]));
            } else {
                book.set_session("a", Some(other), false);
                assert_eq!(get(&book, "a").session, Some(other));
            }
            let order = book.acts.of("a").unwrap().id;
            book.save();
            assert_eq!(book.error, None);
            book.session_links.insert(owner, "Session 2".into());
            assert!(book.edit_event("b", |event| event.notes = "Kept.".into()));
            book.save();
            assert_eq!(book.error, None);
            let changed = campaign.read();
            assert!(!changed.contains("[[Session 2]]"));

            assert!(book.undo(order));
            campaign.locked(|| book.save());
            assert!(book.not_saved());
            assert_eq!(get(&book, "a").session, None);
            assert_eq!(campaign.read(), changed);
            book.retry_save();
            assert_eq!(book.error, None, "restored link after delete = {delete}");
            assert_eq!(get(&book, "a").session, Some(owner), "delete = {delete}");
            assert_eq!(campaign.read(), file.replace("Before.", "Kept."));
            assert!(book.undo(order), "redo with the new owner");
            if delete {
                assert_eq!(ids(&book), ["b"]);
            } else {
                assert_eq!(get(&book, "a").session, Some(other));
            }
            assert_eq!(get(&book, "b").notes, "Kept.");
            book.save();
            assert_eq!(book.error, None);
            assert_eq!(campaign.read(), changed);
        }
    }

    #[test]
    fn a_recovered_link_follows_creation_and_deletion_but_never_switches_sessions() {
        let file = "---\ntimeline_version: 3\n---\n- Travel ^a\n  - Notes: A\n  - Session: [[Session 2]]\n";
        let campaign = Campaign::new(Some(file));
        let mut book = campaign.book();
        assert_eq!(get(&book, "a").session, None);
        assert!(book.edit_event("a", |event| event.notes = "B".into()));
        campaign.locked(|| book.save());
        assert!(book.not_saved());
        let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
        book.recover(&mut drafts);
        drafts.restart();
        let owner = Uuid::from_u128(2);
        let mut book = campaign.book();
        book.session_links.insert(owner, "Session 2".into());
        book.reload();
        book.recover(&mut drafts);
        assert_eq!(get(&book, "a").notes, "B");
        book.save();
        assert_eq!(book.error, None);
        assert_eq!(get(&book, "a").session, Some(owner));
        let saved = file.replace("Notes: A", "Notes: B");
        assert_eq!(campaign.read(), saved);
        assert!(book.edit_event("a", |event| event.notes = "C".into()));
        for (id, name) in [(Uuid::from_u128(3), "Session 2"), (owner, "Moved")] {
            book.session_links.clear();
            book.session_links.insert(id, name.into());
            book.retry_save();
            assert!(book.error.as_deref().unwrap().contains("Session link"));
            assert_eq!(get(&book, "a").session, Some(owner));
            assert_eq!(get(&book, "a").notes, "C");
            assert_eq!(campaign.read(), saved);
        }
        book.session_links.insert(owner, "Session 2".into());
        book.retry_save();
        assert_eq!(book.error, None);
        assert_eq!(campaign.read(), saved.replace("Notes: B", "Notes: C"));
        book.reload();
        assert_eq!(get(&book, "a").session, Some(owner));

        book.recover(&mut drafts);
        assert!(book.edit_event("a", |event| event.notes = "D".into()));
        book.session_links.clear();
        campaign.locked(|| book.save());
        assert!(book.not_saved());
        assert_eq!(get(&book, "a").session, Some(owner));
        assert_eq!(campaign.read(), saved.replace("Notes: B", "Notes: C"));
        book.recover(&mut drafts);
        drafts.restart();
        let mut book = campaign.book();
        book.recover(&mut drafts);
        assert_eq!(get(&book, "a").session, Some(owner));
        assert_eq!(get(&book, "a").notes, "D");
        book.save();
        assert_eq!(book.error, None);
        assert_eq!(get(&book, "a").session, None);
        assert_eq!(book.flags.len(), 1);
        assert_eq!(campaign.read(), saved.replace("Notes: B", "Notes: D"));
        assert_eq!(campaign.book().events(), book.events());
    }

    /// The drafts of an earlier version, which held the text alone. An event is deleted, one moved,
    /// and one has new Notes. In the second draft they stand above the indented text.
    #[test]
    fn an_older_draft_opens_with_all_its_words() {
        let file = "---\ntimeline_version: 3\n---\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Notes: Hold the bridge.\n\nThey rest here.\n\n- Event: **Ferry** ^t-ferry\n\n    Ask the ferryman.\n\n    He knows the road.\n\n- Event: **Gate** ^t-gate\n\nThe gate is shut.\n\n- Event: **Mill** ^t-mill\n%% Old mill. %%\n\n- Event: **Dock** ^t-dock\n";
        let drafts = [
            include_str!("../tests/fixtures/timeline/draft-1.json"),
            include_str!("../tests/fixtures/timeline/draft-2.json"),
        ];
        for (draft, (moved, noted, saves)) in drafts
            .into_iter()
            .zip([("t-fight", "t-mill", true), ("t-dock", "t-ferry", false)])
        {
            let read: serde_yaml_ng::Value = serde_yaml_ng::from_str(draft).unwrap();
            let kept = &read["entries"][recovery::Kind::TIMELINE_FAILED];
            let campaign = Campaign::new(Some(file));
            let mut drafts: Drafts = serde_yaml_ng::from_str(draft).unwrap();
            let mut book = campaign.book();
            book.recover(&mut drafts);
            assert!(book.unsaved() && !book.conflict());
            for _ in 0..2 {
                assert_eq!(book.text(), kept["text"].as_str().unwrap());
                let events = serde_yaml_ng::to_value(&*book.events).unwrap();
                assert_eq!(events, kept["events"]);
                assert_eq!(get(&book, noted).notes, "New.");
                assert!(book.event_marked(moved) && book.event_unsaved(noted));
                restart(&campaign, &mut book, &mut drafts);
            }
            let text = book.text();
            assert!(book.remove(noted, &[]));
            let said = &book.acts.of(noted).unwrap().words;
            // Ferry has text of the DM below its new Notes. The line below Mill is not indented.
            assert_eq!(said.contains("The text below it"), !saves, "{said}");
            assert_eq!(undo(&mut book, noted), None);
            assert_eq!(book.text(), text);
            book.save();
            assert_eq!(book.error.is_none(), saves, "{:?}", book.error);
            assert_eq!(campaign.read(), if saves { &*text } else { file });
            // The next words of the DM save.
            for notes in ["", "Newer."] {
                assert!(book.edit_event(noted, |event| event.notes = notes.into()));
            }
            book.save();
            assert_eq!(book.error, None);
            let saved = campaign.read();
            for words in ["They rest here.", "Ask the ferryman.", "He knows the road."] {
                assert_eq!(saved.matches(words).count(), 1, "{words}: {saved}");
            }
            assert_eq!(get(&campaign.book(), noted).notes, "Newer.");
        }
    }

    /// A move changes no words. In a conflict the moved event has the mark, and the events that it
    /// passed have none, also after a restart and after the Undo of a reload.
    #[test]
    fn a_moved_event_keeps_its_mark_in_a_conflict() {
        type Moves<'a> = &'a [(&'a str, &'a str)];
        let cases: [(Moves, &[&str]); 5] = [
            // One order of the events, from two moves.
            (&[("t-fight", "t-ferry")], &["t-fight"]),
            (&[("t-ferry", "t-day")], &["t-ferry"]),
            (&[("t-fight", "t-mill")], &["t-fight"]),
            (
                &[("t-mill", "t-day"), ("t-ferry", "t-day")],
                &["t-ferry", "t-mill"],
            ),
            (&[("t-fight", "t-ferry"), ("t-fight", "t-day")], &[]),
        ];
        for (moves, expected) in cases {
            let campaign = Campaign::new(Some(STORY));
            let mut book = campaign.book();
            for (id, after) in moves {
                book.place(id, Some(after)).unwrap();
            }
            let marks = |book: &Book| {
                let events = ["t-day", "t-fight", "t-ferry", "t-mill"].into_iter();
                let marked = events.filter(|id| book.event_marked(id));
                marked.collect::<Vec<_>>()
            };
            // The mark goes with the event that the moved one passed, and it comes back with it.
            if moves == [("t-fight", "t-ferry")] {
                assert!(book.remove("t-ferry", &[]));
                assert!(marks(&book).is_empty());
                assert_eq!(undo(&mut book, "t-ferry"), None);
                assert_eq!(marks(&book), expected);
            }
            campaign.write(&format!("{STORY}\nThey rest here.\n"));
            book.save();
            assert!(book.conflict());
            assert_eq!(marks(&book), expected, "{moves:?}");
            let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
            restart(&campaign, &mut book, &mut drafts);
            assert!(book.conflict());
            assert_eq!(marks(&book), expected, "{moves:?}, after a restart");
            book.use_disk();
            assert!(marks(&book).is_empty());
            let reload = book.acts.next(false).expect("Undo reload").id;
            assert!(book.undo(reload));
            assert_eq!(marks(&book), expected, "{moves:?}, after Undo reload");
            let (draft, shown) = book.compared().unwrap();
            book.overwrite(&draft, &shown);
            assert!(marks(&book).is_empty(), "the file has the new order");
        }
    }

    #[test]
    fn a_conflict_keeps_both_versions_until_the_dm_chooses() {
        // Notes update the row. A new length also changes the clock.
        check_conflict("The bell rings.", "");
        check_conflict("", "about 3h");
    }

    /// Random acts on random files, some thousand times. No word of the DM goes or comes twice, a
    /// restart keeps each event, a save with no act changes no byte, and the Undos give back the
    /// file. A file reads back as the same events, or the save is refused.
    #[test]
    fn random_acts_keep_each_word_of_the_dm() {
        const BLOCKS: [&str; 20] = [
            "@\n",
            "@\n@\n",
            "### @\n",
            "%% @ %%\n",
            "- Dance: @\n",
            "* @\n\n    @\n",
            "```\n@\n- Event: **@** ^t-code\n```\n",
            "<!-- @ -->\n",
            "<!-- @\n\n@ -->\n",
            "    @\n",
            "\n    @\n",
            "\n  @\n\n    @\n",
            "\n\t@\n",
            "\n    ```\n    @\n    ```\n",
            "\n    ```\n    @\n",
            "\n  ```\n  @\n",
            "  ```\n  @\n",
            "\n  <!-- @\n",
            "\n    <!-- @\n    @\n",
            "\n%% @ %%\n\n    @\n",
        ];
        const EVENTS: [&str; 7] = [
            "## Day 0: Day\n%% splat id=t-? %%\n",
            "- Event: **Stop** ^t-?\n",
            "- Event: **Stop** ^t-?\n  - notes: Old.\n    More.\n",
            "- Travel: **Road** ^t-?\n  - Duration: 3h\n  %% splat order=1 %%\n",
            "- Long rest: **Camp** ^t-?\n  - weather: Rain.\n",
            "- Event: **Stop** ^t-?\n  - notes: @\n    @\n  - Place: @\n  - notes: @\n",
            "- Travel: **Road** ^t-?\n  - Place: @\n  - notes: Old.\n  - Place: @\n  - Mood: @\n  - Mood: @\n",
        ];
        let words = |text: &str| {
            let word = |word: &&str| word.starts_with('g') && word[1..].parse::<u32>().is_ok();
            let words = text.split(|c: char| !c.is_alphanumeric()).filter(word);
            let mut words: Vec<_> = words.map(str::to_owned).collect();
            words.sort_unstable();
            words
        };
        const OUTSIDE: [&str; 6] = ["@\n", "\n@\n\n", "\n\n\n@\n", "\n", "\n\n\n", "@\n\n\n"];
        let (mut saves, mut taken_back, mut outside) = ([0; 2], 0, 0);
        for seed in 1..=2000_u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut roll = |sides: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 33) as usize % sides
            };
            let mut file = String::from("---\ntimeline_version: 3\n---\n");
            let mut count = 0;
            // In some files only blank lines stand between the events, so deletes stand side by side.
            let blocks = [1, 3, 3][roll(3)];
            for id in 0..1 + roll(blocks + 2) {
                let mut write = |words: &str| {
                    for part in words.split_inclusive('@') {
                        file += &part.replace('@', &format!("g{count}"));
                        count += 1;
                    }
                };
                for _ in 0..roll(blocks) {
                    write(["", "\n"][roll(2)]);
                    write(BLOCKS[roll(BLOCKS.len())]);
                }
                write(["", "\n", "\n\n"][roll(3)]);
                write(&EVENTS[roll(EVENTS.len())].replace('?', &id.to_string()));
            }
            let campaign = Campaign::new(Some(&file));
            let mut book = campaign.book();
            book.touch();
            let start = book.text();
            book.save();
            assert_eq!(campaign.read(), start, "a save with no act");
            assert_eq!(
                start.replace(|c: char| c.is_ascii_digit(), ""),
                file.replace(|c: char| c.is_ascii_digit(), "")
            );
            let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
            // A refused Undo of a move can leave another order.
            let mut exact = true;
            // With no edit, no restart and no other program, all acts go back.
            let acts: &[usize] = match roll(3) {
                0 => &[0, 1, 2, 3, 4, 5, 6],
                1 => &[0, 0, 1, 1, 2, 5, 10, 11, 12],
                _ => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
            };
            let (only_places, mut log) = (acts.len() == 7, format!("seed {seed}\n{file}\n"));
            let mut last = String::new();
            for _ in 0..3 + roll(8) {
                let events = ids(&book)
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                // Some acts take the event of the act before.
                let same = events.iter().position(|id| *id == last && roll(3) == 0);
                let at = same.unwrap_or_else(|| roll(events.len().max(1)));
                let Some(id) = events.get(at) else {
                    break;
                };
                last.clone_from(id);
                let after = events.get(roll(events.len() + 1)).map(String::as_str);
                let gone = words(&book.text());
                match acts[roll(acts.len())] {
                    0 | 1 => {
                        log += &format!("delete {id}\n");
                        let own = words(book.story.words(id).unwrap());
                        let text = book.text();
                        let own_text = book.story.pieces[at].has_own_text();
                        if !book.remove(id, &[]) {
                            // After an open comment two code blocks can read as two events with one id.
                            assert!(id == "t-code" && book.text() == text, "{log}");
                            continue;
                        }
                        let said = &book.acts.of(id).unwrap().words;
                        let says = said.contains("The text below it in Timeline.md went with it.");
                        assert_eq!(says, own_text, "{said}: {log}");
                        assert!(!says || !own.is_empty(), "{said}: {log}");
                        let left = words(&book.text());
                        assert_eq!(left.len() + own.len(), gone.len(), "{log}");
                    }
                    2 | 3 => {
                        log += &format!("move {id} after {after:?}\n");
                        let _ = book.place(id, after);
                    }
                    4 => {
                        log += &format!("add after {id}\n");
                        let new = book.insert(Insertion::Here(Kind::Event, Some(id)), None);
                        book.record_added(&new.unwrap(), None, SavedRuns::none());
                    }
                    5 | 6 => {
                        let acts: Vec<_> = book.acts.newest_first().map(|act| act.id).collect();
                        if let Some(act) = acts.get(roll(acts.len().max(1))) {
                            let (text, mut done) = (book.text(), false);
                            match roll(8) {
                                0 => campaign.locked(|| done = book.undo(*act)),
                                _ => done = book.undo(*act),
                            }
                            assert!(done || book.text() == text, "a refused Undo: {log}");
                            log += &format!("undo: {done}\n");
                            exact &= done;
                        }
                    }
                    7 | 8 => {
                        log += &format!("notes of {id}\n");
                        const LINES: [&str; 12] = [
                            "New.",
                            "New.",
                            "  In.",
                            "    Deep.",
                            "    Deep.",
                            "",
                            "",
                            "   ",
                            "```",
                            "```",
                            "  ~~~",
                            "````",
                        ];
                        let lines = (0..roll(9)).map(|_| LINES[roll(LINES.len())]);
                        let notes = lines.collect::<Vec<_>>().join("\n");
                        // One line of blanks is no text.
                        let notes = Some(&*notes)
                            .filter(|notes| *notes != "   ")
                            .unwrap_or_default();
                        // The DM changes the words that the fields show, and no other ones.
                        let event = get(&book, id);
                        let old = words(&format!("{} {}", event.notes, event.place));
                        if get(&book, id).notes.is_empty() {
                            let text = book.text();
                            for key in ["N", "Ne", notes, ""] {
                                book.edit_event(id, |event| event.notes = key.into());
                            }
                            assert_eq!(book.text(), text, "typed and cleared: {log}");
                        }
                        book.edit_event(id, |event| event.notes = notes.into());
                        let place = ["", "Ford"][notes.len() % 2];
                        book.edit_event(id, |event| event.place = place.into());
                        let left = words(&book.text());
                        let kept = |word: &String| left.contains(word) || old.contains(word);
                        assert!(gone.iter().all(kept), "{log}\n{}", book.text());
                    }
                    9 => {
                        log += "save\n";
                        let read = formats::read(&book.text(), None);
                        let lost = formats::not_read_back(&book.events, &read.events).is_some();
                        book.save();
                        assert_eq!(book.error.is_some(), lost, "{log}");
                        let disk = campaign.read().replace("\r\n", "\n");
                        assert!(lost || disk == book.text(), "{log}");
                        for (event, read) in book.events.iter().zip(&read.events) {
                            let same = lost || read.notes == read_again(&event.notes);
                            assert!(same, "{:?} {:?}: {log}", event.notes, read.notes);
                        }
                        saves[usize::from(lost)] += 1;
                    }
                    10..=12 => {
                        book.save();
                        let (old, clean) = (campaign.read(), !book.unsaved());
                        // A deleted or moved event stood before another one or at the end.
                        let heads = old.match_indices("\n- ").map(|(at, _)| at + 1);
                        let places: Vec<_> = heads.chain([old.len()]).collect();
                        let at = places[roll(places.len())];
                        let new = OUTSIDE[roll(OUTSIDE.len())].replace('@', &format!("g{count}"));
                        count += 1;
                        let new = match roll(12) {
                            0 => old.replace("\n\n\n", "\n\n"),
                            1 => old.replace('\n', "\r\n"),
                            // The draft of unsaved work waits until Splat can read the file.
                            2 if clean => new,
                            _ => old[..at].to_owned() + &new + &old[at..],
                        };
                        log += &format!("another program writes\n{new}\n");
                        campaign.write(&new);
                        let mine = book.text();
                        book.read_if_changed();
                        if clean && book.unreadable().is_some() {
                            book.save();
                            assert_eq!(campaign.read(), new, "{log}");
                            campaign.write(&old);
                            book.read_if_changed();
                            assert_eq!(book.text(), mine, "{log}");
                        } else {
                            let want = if clean { &new } else { &mine };
                            assert_eq!(words(&book.text()), words(want), "{log}");
                            outside += usize::from(clean);
                        }
                    }
                    _ => {
                        log += "refused save, restart\n";
                        campaign.locked(|| book.save());
                        let (text, events) = (book.text(), book.events.clone());
                        restart(&campaign, &mut book, &mut drafts);
                        assert_eq!((book.text(), &*book.events), (text, &*events), "{log}");
                    }
                }
                for piece in &book.story.pieces {
                    // The lines of the DM say "notes".
                    let notes = piece.words.matches("- Notes:").count();
                    assert!(notes < 2, "{log}\n{piece:?}");
                    // A delete names the words that no field shows.
                    let shown = words(&format!("{:?}", piece.event).replace("\\n", " "));
                    let hidden = words(&piece.words).iter().any(|word| !shown.contains(word));
                    assert!(piece.has_own_text() || !hidden, "{log}\n{piece:?}");
                }
                let mut now = words(&book.text());
                let all = now.len();
                now.dedup();
                assert_eq!(now.len(), all, "a word comes twice: {log}\n{}", book.text());
            }
            while only_places
                && exact
                && let Some(act) = book.acts.next(false).map(|act| act.id)
            {
                exact = book.undo(act);
            }
            if only_places && exact {
                assert_eq!(book.text(), start, "{log}");
                taken_back += 1;
            }
        }
        assert!(taken_back > 500, "{taken_back}");
        assert!(outside > 500, "{outside}");
        let [written, refused] = saves;
        assert!(written > 20 * refused, "{written} saves, {refused} refused");
    }

    fn check_conflict(notes: &str, length: &str) {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        let disk = campaign.replace("**Mill**", "**Windmill**");
        book.edit_event("t-ferry", |event| {
            event.notes = notes.into();
            event.duration = length.into();
        });
        book.save();
        assert!(book.conflict(), "a change of another event asks too");
        assert_eq!(campaign.read(), disk);
        let (draft, shown) = book.compared().unwrap();
        assert_eq!(*shown, *disk);

        let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
        restart(&campaign, &mut book, &mut drafts);
        assert!(book.conflict(), "a restart finds the draft");
        let check = |book: &Book| {
            let ferry = get(book, "t-ferry");
            assert_eq!(ferry.notes, notes);
            assert_eq!(ferry.duration, length);
        };
        check(&book);
        assert_eq!(book.compared().unwrap(), (draft.clone(), shown.clone()));
        let later = campaign.replace("**Windmill**", "**Old mill**");
        book.overwrite(&draft, &shown);
        assert_eq!(campaign.read(), later, "not the file that was compared");
        assert!(book.conflict());

        let draft = book.compared().unwrap().0;
        book.use_disk();
        assert_eq!(get(&book, "t-mill").title, "Old mill");
        assert!(!book.unsaved());
        let reload = book.acts.next(false).expect("Undo reload").id;
        assert!(book.remove("t-mill", &[]));
        book.save();
        assert!(!campaign.read().contains("Old mill"));
        let delete = book.acts.next(false).expect("Undo delete").id;
        assert!(book.undo(delete), "the event waits for its save");
        campaign.locked(|| assert!(!book.undo(reload)));
        let refused = book.act(reload).and_then(|act| act.refused.as_deref());
        assert!(refused.unwrap().contains("permission"));
        assert_eq!(get(&book, "t-mill").title, "Old mill");
        assert!(book.undo(reload));
        assert_eq!(*book.compared().unwrap().0, *draft);
        assert_eq!(campaign.read(), later, "the file has the event again");
        assert!(book.undo(reload));
        assert!(!book.unsaved());
        assert_eq!(book.text(), later);
        assert!(book.undo(reload));
        let (draft, shown) = book.compared().unwrap();
        book.overwrite(&draft, &shown);
        assert_eq!(campaign.read(), *draft);
        assert!(!book.undo(reload), "the draft is in the file");
        assert!(!book.conflict());

        campaign.replace("**Mill**", "**Sawmill**");
        book.edit_event("t-fight", |event| event.notes = "Mine.".into());
        book.save();
        let draft = book.compared().unwrap().0;
        book.use_disk();
        let reload = book.acts.next(false).expect("Undo reload").id;
        fs::remove_file(campaign.file()).unwrap();
        assert!(!book.undo(reload), "only the screen has these events");
        let refused = book.act(reload).and_then(|act| act.refused.as_deref());
        assert!(refused.unwrap().contains("is gone"));
        assert_eq!(get(&book, "t-mill").title, "Sawmill");
        book.save_again();
        let later = campaign.replace("**Sawmill**", "**Watermill**");
        assert!(book.undo(reload), "an outside change keeps the way back");
        let (mine, disk) = book.compared().unwrap();
        assert_eq!((&*mine, &*disk), (&*draft, &*later));
        campaign.write("not a timeline");
        assert!(!book.undo(reload), "Redo must keep the draft after a sync");
        assert_eq!(*book.compared().unwrap().0, *draft);
        book.use_disk();
        assert!(book.conflict(), "the draft is not lost for a broken file");
        let why = book.acts.refusal().expect("the reason");
        assert!(why.contains("Timeline.md on disk cannot be read"), "{why}");
        let (draft, shown) = book.compared().unwrap();
        book.overwrite(&draft, &shown);
        assert_eq!(campaign.read(), *draft);
        assert!(!book.unsaved());
        assert_eq!(
            book.acts.refusal(),
            None,
            "the DM chose, so the reason ends"
        );
        check(&campaign.book());
    }

    #[test]
    fn words_that_the_file_cannot_hold_stay_in_a_draft() {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        let mut drafts = Drafts::new(Some(Uuid::from_u128(9)));
        let notes = "Copied: Round 2 %% splat order=1 %% and the words after it.";
        for more in ["", " More."] {
            let notes = format!("{notes}{more}");
            book.edit_event("t-ferry", |event| {
                event.title = "*Ferry*".into();
                event.notes.clone_from(&notes);
            });
            book.save();
            assert_eq!(campaign.read(), STORY);
            assert!(
                book.error
                    .as_ref()
                    .unwrap()
                    .contains("cannot hold the words")
            );
            for _ in 0..2 {
                restart(&campaign, &mut book, &mut drafts);
                assert_eq!(get(&book, "t-ferry").notes, notes);
            }
        }
        campaign.locked(|| {
            book.edit_event("t-ferry", |event| {
                event.title = "Ferry".into();
                event.notes = "Short".into();
            });
            book.save();
            assert!(
                book.event_not_saved("t-ferry")
                    .unwrap()
                    .contains("permission")
            );
            assert_eq!(book.event_not_saved("t-mill"), None);
        });
        book.retry_save();
        restart(&campaign, &mut book, &mut drafts);
        assert!(!book.unsaved() && drafts.is_empty());
        assert!(campaign.read().contains("Short"));
    }

    #[test]
    fn a_file_that_splat_cannot_read_stays_and_its_repair_is_found() {
        for text in [
            "written by hand".to_owned(),
            STORY.replace("version: 3", "version: 2"),
            STORY.replace(" ^t-fight", " ^t-fight\n  - Result: Round 2 %% splat order=3 %%\n  %% splat run=00000000-0000-0000-0000-000000000007 %%"),
        ] {
            let campaign = Campaign::new(Some(&text));
            let mut book = campaign.book();
            assert!(book.unreadable().is_some() && book.events.is_empty(), "{text}");
            book.record_change(None, &fact(RunState::Running), None, None);
            book.save();
            assert_eq!(campaign.read(), text);
            campaign.write(STORY);
            book.poll(&StateContext::new());
            assert!(book.unreadable().is_none());
            assert_eq!(book.events.len(), 5, "with the round that waited");
            assert_eq!(book.events[4].result, "Round 3");
        }
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        book.edit_event("t-mill", |event| event.title = "Windmill".into());
        campaign.write("broken");
        let other = Campaign::new(None);
        book.open(Some(other.0.path()));
        assert_eq!(book.path(), Some(campaign.file().as_path()));
        assert!(book.not_saved(), "the unsaved words keep the folder open");
        assert_eq!(get(&book, "t-mill").title, "Windmill");
    }

    #[test]
    fn a_broken_event_stops_only_itself() {
        let broken = "- Dance: **Not a kind** ^t-dance\n  - Notes: Keep me.\n\n\
            - Long rest: **Camp** ^t-camp\n  - Restores: maybe\n  - Mood: calm\n  %% splat session=oops order=many %%\n\n\
            - Event: **A copy** ^t-ferry\n  - Notes: Keep me too.\n\n";
        let text = STORY
            .replace("_version: 3\n", "_version: 3\nweather: rain\n")
            .replace("- Event: **Mill**", &format!("{broken}- Event: **Mill**"));
        let campaign = Campaign::new(Some(&text));
        let mut book = campaign.book();
        assert!(book.unreadable().is_none());
        assert_eq!(
            ids(&book),
            ["t-day", "t-fight", "t-ferry", "t-camp", "t-mill"]
        );
        let flags =
            |book: &Book| -> Vec<usize> { book.flags.iter().map(|flag| flag.line).collect() };
        assert_eq!(
            flags(&book),
            [14, 18, 22],
            "each wrong line has its own flag"
        );
        book.edit_event("t-ferry", |event| event.place = "North bank".into());
        book.edit_event("t-mill", |event| event.title = "Windmill".into());
        book.save();
        let expected = text
            .replacen("^t-ferry\n", "^t-ferry\n  - Place: North bank\n", 1)
            .replace("- Event: **Mill**", "- Major event: **Windmill**");
        assert_eq!(campaign.read(), expected);
        assert_eq!(flags(&book), [15, 19, 23]);
        book.edit_event("t-camp", |event| event.place = "Ford".into());
        book.save();
        let expected = expected.replace(
            "  - Restores: maybe",
            "  - Place: Ford\n  - Restores: maybe",
        );
        assert_eq!(campaign.read(), expected, "an edit keeps the wrong words");
        let why = "Two events in Timeline.md have this id. Nothing changed.";
        assert!(!book.remove("t-ferry", &[]));
        assert_eq!(book.acts.refusal(), Some(why));
        assert_eq!(book.place("t-ferry", Some("t-mill")), Err(why));
        assert_eq!(book.place("t-fight", Some("t-camp")), Err(why));
        assert_eq!(book.place("t-camp", Some("t-fight")), Err(why));
        book.edit_event("t-mill", |event| event.notes = "A draft.".into());
        campaign.locked(|| book.save());
        assert!(book.not_saved());
        restart(&campaign, &mut book, &mut Drafts::default());
        book.retry_save();
        let expected = expected.replace("^t-mill\n", "^t-mill\n  - Notes: A draft.\n");
        assert_eq!(
            campaign.read(),
            expected,
            "the copy keeps its notes after recovery"
        );
        book.remove("t-camp", &[]);
        book.save();
        assert_eq!(undo(&mut book, "t-camp"), None);
        book.save();
        assert_eq!(campaign.read(), expected);

        // A sync adds a second copy after the step was recorded.
        for redo in [false, true] {
            campaign.write(STORY);
            let mut book = campaign.book();
            if redo {
                assert!(book.remove("t-ferry", &[]));
                assert_eq!(undo(&mut book, "t-ferry"), None);
            } else {
                book.record_added("t-ferry", None, SavedRuns::none());
            }
            book.save();
            let step = book.acts.next(redo).unwrap().id;
            campaign.write(&text);
            assert!(!book.undo(step));
            let reason = book
                .act(step)
                .and_then(|act| act.refused.as_deref())
                .or_else(|| book.acts.refusal());
            assert_eq!(reason, Some(why));
            assert_eq!(get(&book, "t-ferry").title, "Ferry");
            book.save();
            assert_eq!(campaign.read(), text);

            campaign.write(STORY);
            let mut book = campaign.book();
            book.place("t-ferry", None).unwrap();
            if redo {
                assert_eq!(undo(&mut book, "t-ferry"), None);
            }
            book.save();
            let step = book.acts.next(redo).unwrap().id;
            let both = campaign.replace(
                "^t-ferry\n",
                "^t-ferry\n\n- Event: **Copy** ^t-ferry\n  - Notes: Keep me.\n",
            );
            assert!(!book.undo(step), "a move cannot cross the copy");
            assert_eq!(book.place("t-mill", None), Err(why));
            book.save();
            assert_eq!(campaign.read(), both);
        }
    }

    #[test]
    fn a_file_that_goes_keeps_the_events_and_splat_starts_no_other_by_itself() {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        fs::remove_file(campaign.file()).unwrap();
        book.reload();
        assert!(book.gone());
        book.record_run(&fact(RunState::Running), None, true);
        book.save();
        assert!(!campaign.file().exists());
        campaign.locked(|| book.save_again());
        assert!(book.not_saved(), "the folder refused it");
        let mut drafts = Drafts::default();
        restart(&campaign, &mut book, &mut drafts);
        book.save_pending();
        assert!(!campaign.file().exists() && book.not_saved());
        assert_eq!(ids(&book)[..4], ["t-day", "t-fight", "t-ferry", "t-mill"]);
        book.save_again();
        assert!(campaign.read().contains("Hold the bridge."));
        assert!(campaign.read().contains("Round 3"));
        assert!(!book.unsaved());
    }

    #[test]
    fn a_second_timeline_file_is_named_and_kept() {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        for name in ["Timeline (conflict).md", "timeline.md"] {
            let copy = campaign.0.path().join(name);
            for text in [STORY, "# A note", STORY] {
                fs::write(&copy, text).unwrap();
                splat_design::frame_clock::advance(Duration::from_secs(5));
                book.poll(&StateContext::new());
                let shown = book.duplicate.as_deref();
                assert_eq!(shown, (text == STORY).then_some(copy.as_path()));
            }
            assert!(!book.missing_copy(&copy) && copy.exists());
            fs::remove_file(&copy).unwrap();
            assert!(book.missing_copy(&copy) && book.duplicate.is_none());
        }

        let first = campaign.0.path().join("A timeline draft.md");
        let last = campaign.0.path().join("Z timeline conflict.MD");
        fs::write(campaign.0.path().join("Session.md"), STORY).unwrap();
        fs::write(&first, "An outline").unwrap();
        fs::write(&last, STORY).unwrap();
        let scan = |book: &mut Book, found: &Path| {
            FOLDERS_LISTED.set(0);
            COPIES_OPENED.set(0);
            book.poll_files(SystemTime::now() + Duration::from_secs(5));
            assert_eq!(book.duplicate.as_deref(), Some(found));
            (FOLDERS_LISTED.get(), COPIES_OPENED.get())
        };
        assert_eq!(scan(&mut book, &last), (1, 2));
        assert_eq!(scan(&mut book, &last), (0, 0), "a quiet poll read siblings");
        // An edit in place does not change the parent folder.
        fs::write(&first, STORY).unwrap();
        assert_eq!(scan(&mut book, &first), (0, 1));
        fs::write(&first, "A revised outline").unwrap();
        assert_eq!(scan(&mut book, &last), (0, 1));
        let next = campaign.0.path().join("B timeline.md");
        fs::rename(&last, &next).unwrap();
        assert_eq!(scan(&mut book, &next).0, 1);
        assert_eq!(scan(&mut book, &next), (0, 0));
        assert!(book.read_if_changed());
        assert_eq!(
            (FOLDERS_LISTED.get(), COPIES_OPENED.get()),
            (1, 2),
            "an explicit read checks the files again"
        );
        assert_eq!(book.duplicate.as_deref(), Some(next.as_path()));
    }

    #[test]
    fn a_fight_records_itself_and_keeps_what_the_dm_wrote() {
        let session_id = Uuid::from_u128(1);
        let session = Some(session_id);
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        let ended = fact(RunState::Ended("Party won".into()));
        book.record_change(None, &ended, session, None);
        book.record_run(&fact(RunState::Setup), session, true);
        assert_eq!(book.events.len(), 4, "nothing played yet");
        let running = fact(RunState::Running);
        book.record_run(&running, session, true);
        let id = book.events[4].id.clone();
        assert_eq!(book.events[4].result, "Round 3");
        assert_eq!(book.events[4].session, session);
        let setup = fact(RunState::Setup);
        book.record_change(Some(&running), &setup, session, None);
        assert!(book.position(&id).is_none(), "back in setup, unchanged");
        book.record_run(&running, session, true);
        let id = book.events[4].id.clone();
        book.save();
        let before = campaign.read();
        let next = RunFact {
            round: 4,
            ..running.clone()
        };
        book.record_change(Some(&running), &next, session, None);
        book.save();
        assert_eq!(campaign.read(), before.replace("Round 3", "Round 4"));

        campaign.replace("- Event: **Ferry** ^t-ferry\n", "");
        book.record_change(Some(&next), &ended, session, None);
        let after_end = |fact: &RunFact| RunFact {
            past_outcomes: Arc::new(BTreeSet::from(["Party won".into()])),
            ..fact.clone()
        };
        book.record_change(Some(&ended), &after_end(&running), session, None);
        book.save();
        assert!(!book.conflict(), "a round is made again on the new file");
        assert!(book.position("t-ferry").is_none());
        assert_eq!(get(&book, &id).result, "Round 3");
        book.edit_event(&id, |event| event.title = "The bridge at dusk".into());
        book.record_change(Some(&running), &ended, session, None);
        assert_eq!(get(&book, &id).title, "The bridge at dusk");
        assert_eq!(get(&book, &id).result, "Party won, round 3");
        book.record_change(Some(&ended), &after_end(&setup), session, None);
        assert_eq!(get(&book, &id).result, "", "the DM's words keep the event");
        let copy = RunFact {
            id: Uuid::new_v4(),
            copied_from: Some(running.id),
            ..running.clone()
        };
        book.record_change(Some(&running), &copy, None, None);
        assert_eq!(get(&book, &id).run, Some(copy.id), "a recovered copy");

        let result = "  - Result: Round 3\n";
        // Splat adds a Result beside the DM's fields. On the next round it must still
        // recognise its own line, including after a restart.
        for by in ["   ", "    ", "\t"] {
            let notes = format!("{by}- Notes: Track the scouts.\n");
            let file = before.replace(result, &notes);
            campaign.write(&file);
            let mut book = campaign.book();
            book.record_change(Some(&running), &next, session, None);
            book.save();
            let written = file.replace(&notes, &format!("{notes}{by}- Result: Round 4\n"));
            assert_eq!(campaign.read(), written);
            let mut book = campaign.book();
            book.record_change(Some(&next), &ended, session, None);
            book.save();
            assert_eq!(
                campaign.read(),
                written.replace("Round 4", "Party won, round 3")
            );
        }
        let note = "  - The orcs fled.\n";
        let other = "  - Result: The orcs fled.\n";
        let named = "  - Result: Party won, round 1\n";
        for (file, old, automatic) in [
            (before.clone(), named, false),
            (before.clone(), result, true),
            (before.clone(), "  - Result: Round 2\n", true),
            (before.clone(), "  - Result: Ended in round 1\n", true),
            (
                before.clone(),
                "  - Result: Party won with losses, round 3\n",
                false,
            ),
            (before.clone(), other, false),
            (
                before.replace(result, &format!("{result}    - The orcs fled.\n")),
                result,
                false,
            ),
            (before.replace(result, &format!("\n{result}")), result, true),
            (format!("{before}{note}"), result, true),
            (
                before.replace(result, &format!("{note}{result}")),
                result,
                true,
            ),
            (
                before.replace(result, &format!("{other}{result}")),
                result,
                false,
            ),
            (
                format!("{before}\n- Event: **Copy** ^{id}\n  - Notes: Keep me.\n"),
                result,
                true,
            ),
        ] {
            let written = file.replace(result, old);
            for previous in [Some(&running), Some(&ended), None] {
                let automatic = automatic || (old == named && previous == Some(&ended));
                for (change, after) in [
                    (&setup, ""),
                    (&next, "  - Result: Round 4\n"),
                    (&ended, "  - Result: Party won, round 3\n"),
                ] {
                    campaign.write(&before);
                    let mut book = campaign.book();
                    campaign.write(&written);
                    assert!(book.read_if_changed());
                    let continued = (previous == Some(&ended)).then(|| after_end(change));
                    book.record_change(
                        previous,
                        continued.as_ref().unwrap_or(change),
                        session,
                        None,
                    );
                    book.save();
                    let mut expected = if automatic {
                        written.replace(old, after)
                    } else {
                        written.clone()
                    };
                    if change == &setup {
                        expected = if file == before && automatic {
                            STORY.into()
                        } else {
                            expected.replace(" order=1", if automatic { "" } else { " order=0" })
                        };
                        if file != before && automatic {
                            assert_eq!(get(&book, &id).result, "");
                        }
                    }
                    assert_eq!(campaign.read(), expected, "{change:?} on {written}");
                    let mut reopened = campaign.book();
                    assert_eq!(reopened.events, book.events);
                    if change == &setup {
                        assert_eq!(last_play(&reopened.events), None);
                        assert!(!reopened.shape().fought(session_id));
                    }
                    if change == &setup && !automatic {
                        reopened.record_change(Some(&setup), &running, session, None);
                        reopened.save();
                        assert_eq!(campaign.read(), written, "restart with the DM’s Result");
                    }
                }
            }
        }
    }

    #[test]
    fn a_fight_goes_on_in_the_session_that_plays_it() {
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        let sessions = [1, 2, 3].map(|at| Some(Uuid::from_u128(at)));
        let mut run = fact(RunState::Running);
        book.record_run(&run, sessions[0], true);
        let check = |book: &mut Book, expected: [bool; 3]| {
            book.save();
            book.reload();
            let shape = book.shape();
            assert_eq!(sessions.map(|s| !shape.of_session(s).is_empty()), expected);
            assert_eq!(sessions.map(|s| hp(book, s).is_some()), expected);
        };
        book.record_run(&run, sessions[1], false);
        check(&mut book, [true, false, false]);
        run.act = RunAct::Done(2);
        book.record_change(Some(&fact(RunState::Running)), &run, sessions[1], None);
        check(&mut book, [true, true, false]);
        assert!(book.move_run_to_session(run.id, Uuid::from_u128(3), "Session 3"));
        check(&mut book, [false, false, true]);

        let session = Uuid::from_u128(3);
        let shrine = RunFact {
            id: Uuid::from_u128(8),
            ..fact(RunState::Running)
        };
        book.record_run(&shrine, sessions[2], true);
        let last = |book: &Book| hp(book, sessions[2]);
        assert_eq!(last(&book), Some(8));
        book.record_run(&run, sessions[2], true);
        assert_eq!(last(&book), Some(7), "the last played is last");
        let rest = book.add_long_rest(session);
        assert_eq!((last(&book), hp(&book, sessions[0])), (Some(99), None));
        book.set_restores(&rest, false, false);
        assert_eq!(last(&book), Some(7));
        assert_eq!(undo(&mut book, &rest), None);
        assert_eq!(last(&book), Some(99));
        book.remove(&rest, &[]);
        book.record_run(&run, sessions[2], true);
        assert_eq!(undo(&mut book, &rest), None);
        assert_eq!(last(&book), Some(7), "it was played after the rest");
        let unassigned = book.add(Kind::LongRest, None);
        book.set_restores(&unassigned, true, false);
        assert!(!get(&book, &unassigned).restores);
    }

    /// The DM can count a rest in a session that is still to come.
    #[test]
    fn a_rest_takes_its_order_when_its_session_is_played() {
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        let [last, next, later] = [1, 2, 3].map(|at| {
            let id = Uuid::from_u128(at);
            book.session_links.insert(id, format!("Session {at}"));
            Some(id)
        });
        let fight = |book: &mut Book, id, session| {
            let id = Uuid::from_u128(id);
            let fact = RunFact {
                id,
                ..fact(RunState::Running)
            };
            book.record_run(&fact, session, true);
            let (_, event) = book.of_run(id).next().unwrap();
            event.played_order
        };
        // The order of the last rest that counts, and how many fights came after it.
        let history = |book: &Book, session| {
            let story = story(book, session);
            let order = |member| story.own(member, None).order();
            let rest = order(Uuid::max());
            let runs = book.events.iter().filter_map(Event::played_run);
            (rest, runs.filter(|run| order(*run) > rest).count())
        };
        // A fight that the DM records has no order.
        book.add(Kind::Encounter, next);
        assert_eq!(fight(&mut book, 7, last), 1);
        // The DM wrote this one by hand, so it has no order. The fight stays later, and a number that
        // the DM sets now is newer than both.
        let by_hand = book.add(Kind::LongRest, last);
        book.edit_event(&by_hand, |event| event.restores = true);
        book.play(last.as_slice());
        let now = story(&book, last);
        assert!(now.holds(Uuid::max()), "it counts");
        let fighter = Uuid::from_u128(7);
        assert_eq!(now.fight_of(fighter), Some(fighter));
        assert_eq!(now.own(fighter, None).order(), 2);
        assert_eq!(get(&book, &by_hand).hp_order, 0);
        assert!(book.remove(&by_hand, &[]));
        let rest = book.add(Kind::LongRest, next);
        book.set_restores(&rest, true, true);
        assert_eq!(history(&book, last), (0, 1), "the rest waits");
        assert_eq!(history(&book, next), (2, 0), "its own session has it");
        assert_eq!(fight(&mut book, 8, last), 2);
        assert_eq!(history(&book, next), (3, 0));
        book.play(next.as_slice());
        assert_eq!(history(&book, last), (3, 0), "it keeps the order it had");
        assert!(campaign.read().contains("hp_order=3"));

        // The DM moves it to a session that starts with a fight.
        book.set_session(&rest, later, true);
        assert_eq!(history(&book, next), (0, 2), "it waits again");
        assert_eq!(fight(&mut book, 9, later), 4);
        assert_eq!(history(&book, None), (3, 1));
        // A move to a session that was played, a move to none and back, and a new tick.
        book.set_session(&rest, next, false);
        assert_eq!(history(&book, last), (3, 1), "a move keeps the order");
        book.set_session(&rest, None, false);
        assert_eq!(history(&book, last), (0, 3), "it is in no session");
        book.set_session(&rest, last, false);
        book.set_restores(&rest, false, false);
        book.set_restores(&rest, true, false);
        assert_eq!(history(&book, last), (3, 1));
        // The DM records this one after the play.
        let late = book.add(Kind::LongRest, next);
        book.set_restores(&late, true, false);
        assert_eq!(history(&book, last), (5, 0));
        // The DM's HP came after a fight that is gone.
        book.remembered_order = 9;
        assert_eq!(fight(&mut book, 10, later), 10);

        // A rest of an older session counts in the next one, and comes before its first fight.
        let [talk, page] = [4, 5].map(|at| Some(Uuid::from_u128(at)));
        let [own, _] = [page, talk].map(|session| {
            let rest = book.add(Kind::LongRest, session);
            book.set_restores(&rest, true, true);
            rest
        });
        assert_eq!(history(&book, page), (11, 0), "only its own");
        book.plays_next = (page, [talk, page].into_iter().flatten().collect());
        assert_eq!(history(&book, page), (12, 0));
        assert_eq!(history(&book, later), (5, 1), "another session has neither");
        assert_eq!(fight(&mut book, 11, page), 13);
        assert_eq!(history(&book, later), (12, 1));
        assert_eq!(get(&book, &own).hp_order, 12, "the last rest is its own");

        // A rest that only Undo remembers takes its place at play, before the next fight.
        let [camp, inn] = [6, 7].map(Uuid::from_u128);
        let first = book.add(Kind::LongRest, Some(camp));
        book.set_restores(&first, true, true);
        book.start_rename(&first);
        book.edit_event(&first, |event| event.title = "An early night".into());
        book.end_rename(&first);
        let mut remove = |session| {
            let rest = book.add(Kind::LongRest, Some(session));
            book.set_restores(&rest, true, true);
            assert!(book.remove(&rest, &[]));
            let delete = book.acts.of(&rest).unwrap().id;
            (rest, delete)
        };
        let (rest, delete) = remove(camp);
        let (away, at_inn) = remove(inn);
        let (last, at_camp) = remove(camp);
        assert!(book.play(&[camp, inn]));
        let later = fight(&mut book, 12, Some(camp));
        assert!(book.undo(delete));
        let order = get(&book, &rest).hp_order;
        assert!(order > 0 && order < later, "the rest came before the fight");
        assert!(book.undo(delete) && book.position(&rest).is_none());
        assert!(book.undo(delete));
        assert_eq!(
            get(&book, &rest).hp_order,
            order,
            "the same place after Redo"
        );
        assert!(book.undo(at_inn) && book.undo(at_camp));
        let orders = [&first, &rest, &last, &away].map(|id| get(&book, id).hp_order);
        assert_eq!(
            orders,
            [14, 15, 16, 17],
            "each session in order, live rest first"
        );
        assert_eq!(later, 18, "the rename took no extra place");
    }

    #[test]
    fn a_refused_undo_keeps_the_rest_in_order() {
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        let session = Uuid::from_u128(1);
        book.session_links.insert(session, "Session 1".into());
        let [moved, deleted, unlinked] =
            ["First watch", "Second watch", "Third watch"].map(|title| {
                let id = book.add(Kind::LongRest, Some(session));
                book.edit_event(&id, |event| event.title = title.into());
                book.set_restores(&id, true, true);
                id
            });
        book.set_session(&moved, None, false);
        assert!(book.remove(&deleted, &[]));
        assert!(book.remove(&unlinked, &[]));
        assert!(book.play(&[session]));
        let saved = campaign.read();
        let blocked = |book: &mut Book, change: &str, delete: &str| {
            assert_eq!(undo(book, &moved).as_deref(), Some(change));
            for id in [&deleted, &unlinked] {
                assert_eq!(undo(book, id).as_deref(), Some(delete));
                assert!(book.position(id).is_none());
            }
            let here = get(book, &moved);
            assert_eq!((here.session, here.hp_order), (None, 0));
            book.save();
            assert_eq!(campaign.read(), saved);
        };
        let removing = book.removing_sessions(BTreeSet::from([session]));
        let wait = "Wait for Undo to finish with this session.";
        blocked(&mut book, wait, wait);
        drop(removing);
        let name = book.session_links.remove(&session).unwrap();
        blocked(
            &mut book,
            "Restore the session with its original ID, then try again. Session 1.",
            "Restore the session with its original ID or keep the event without the missing links. Session 1.",
        );
        let recover = book
            .acts
            .of(&unlinked)
            .unwrap()
            .offers
            .iter()
            .find(|(label, _)| label == "Restore without missing links")
            .unwrap()
            .1
            .clone();
        recover(&mut book);
        assert_eq!(get(&book, &unlinked).session, None);
        assert_eq!(hp(&book, Some(session)), None, "no HP without a session");
        book.session_links.insert(session, name);
        assert_eq!(undo(&mut book, &deleted), None);
        assert_eq!(undo(&mut book, &moved), None);
        book.save();
        let restored = campaign.book();
        let orders = [&moved, &deleted].map(|id| {
            let event = get(&restored, id);
            (event.session, event.hp_order)
        });
        assert_eq!(
            orders,
            [(Some(session), 1), (Some(session), 2)],
            "retry restores each rest at its original place"
        );
        let rest = get(&restored, &unlinked);
        assert_eq!(rest.title, "Third watch");
        assert_eq!((rest.session, rest.hp_order), (None, 3));
    }

    #[test]
    fn a_long_rest_names_the_fights_that_keep_their_hp() {
        use crate::encounter_run::{SavedRunInfo, Standing};
        let mut fight = event(Kind::Encounter, "");
        fight.title = "Bridge Ambush".into();
        fight.result = "Round 1".into();
        fight.run = Some(Uuid::from_u128(4));
        fight.session = Some(Uuid::from_u128(1));
        fight.record_play(Some(Uuid::from_u128(2)), 1);
        let saved = |standing, round| SavedRunInfo {
            id: fight.run,
            round,
            ..SavedRunInfo::fixture("bridge.json", "Bridge Ambush", standing)
        };
        let book = Book::default();
        for (standing, round, keeps, summary) in [
            (Standing::Unfinished, 0, false, "Setup · Paused"),
            (Standing::Unfinished, 5, true, "Round 5 · Paused"),
            (Standing::Ended, 5, false, "Ended · Round 5"),
        ] {
            // The run is found by its id, not by its encounter.
            let of = |id| SavedRunInfo {
                id: Some(Uuid::from_u128(id)),
                ..saved(Standing::Unfinished, 9)
            };
            let twice = SavedRuns::new(vec![of(4), saved(standing, round)]);
            assert_eq!(book.fight_status(&fight, &twice).summary(), "Round 1");
            let runs = SavedRuns::new(vec![of(5), saved(standing, round)]);
            for (session, there) in [(1, true), (2, true), (3, false)] {
                let session = Some(Uuid::from_u128(session));
                let names = fights_that_keep_hp(std::slice::from_ref(&fight), session, &runs);
                assert_eq!(names.len(), usize::from(keeps && there), "{summary}");
            }
            assert_eq!(book.fight_status(&fight, &runs).summary(), summary);
        }
        let none = SavedRuns::none();
        assert_eq!(book.fight_status(&fight, none).summary(), "Round 1");
    }

    #[test]
    fn a_fight_from_a_check_is_played_at_its_hour() {
        let session = Some(Uuid::from_u128(1));
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        book.add(Kind::Day, session);
        let road = book.add(Kind::Travel, session);
        book.add(Kind::ShortRest, session);
        let check = Check::new(24, "16 · [[Bridge Ambush]] waits.".into());
        book.edit_event(&road, |event| {
            event.duration = "2 days".into();
            event.checks = vec![check.clone()];
        });
        book.save();
        let before = campaign.read();
        let mark = checks::RoadMark::new(&road, &check).unwrap();
        let within = mark.place(&book, session).unwrap();
        let running = fact(RunState::Running);
        book.record_change(
            Some(&fact(RunState::Setup)),
            &running,
            session,
            Some(&within),
        );
        book.save();
        assert_eq!(book.events[2].run, Some(running.id));
        let starts = [Some(0), Some(0), Some(DAY), Some(2 * DAY)];
        assert_eq!(book.shape().starts, starts);
        assert_eq!(campaign.book().events, book.events);
        book.record_change(Some(&running), &fact(RunState::Setup), session, None);
        book.save();
        assert_eq!(campaign.read(), before, "taken back whole");

        book.record_change(
            Some(&fact(RunState::Setup)),
            &running,
            session,
            Some(&within),
        );
        book.save();
        campaign.replace("16 · [[Bridge Ambush]] waits.", "17 · Nothing happens.");
        assert!(book.read_if_changed());
        assert_eq!(mark.place(&book, session), Err(checks::ROAD_CHANGED));
        book.leave_journey(running.id);
        assert_eq!(book.shape().starts[3], Some(2 * DAY + HOUR));
        assert!(!campaign.read().contains("journey="));
    }

    #[test]
    fn the_clock_sums_whole_parts_in_any_order() {
        let parts = [
            ("1d", DAY),
            ("two days", 2 * DAY),
            ("half an hour", 30),
            ("an hour and a half", 90),
            ("1.5 hr", 90),
            ("one and a half days", 2160),
            ("3h", 180),
            ("fifteen minutes", 15),
            ("20 min", 20),
        ];
        let joins = [" ", " and ", ",", ", and "];
        let mut seed = 42_u64;
        let mut pick = |n| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 32) as usize % n
        };
        for _ in 0..1000 {
            let mut text = String::new();
            let mut expected = 0;
            for _ in 0..=pick(6) {
                if !text.is_empty() {
                    text.push_str(joins[pick(joins.len())]);
                }
                let (part, minutes) = parts[pick(parts.len())];
                text.push_str(part);
                expected += minutes;
            }
            let text = text.replace(' ', [" ", "   ", "\t"][pick(3)]);
            let text: String = text
                .chars()
                .map(|c| [c, c.to_ascii_uppercase()][pick(2)])
                .collect();
            assert_eq!(read_duration(&text), Some(expected), "{text}");
            assert_eq!(read_duration(&format!("{text} and")), None, "{text}");
        }
    }

    #[test]
    fn the_clock_reads_lengths_and_numbers_days() {
        for (words, minutes) in [
            ("", None),
            ("10 minutes", Some(10)),
            ("half a day", Some(720)),
            ("8 hours", Some(480)),
            ("An hour", Some(60)),
            ("1.5 hours", Some(90)),
            ("1.5 days", Some(2160)),
            ("a week", Some(7 * DAY)),
            ("2 weeks", Some(14 * DAY)),
            ("1 month", Some(30 * DAY)),
            ("1 year", Some(360 * DAY)),
            ("90 min", Some(90)),
            ("three hours", Some(180)),
            ("about 3 hours", Some(180)),
            ("around 2h", Some(120)),
            ("roughly a day", Some(DAY)),
            ("~3h", Some(180)),
            ("one minute", Some(1)),
            ("two minutes", Some(2)),
            ("four minutes", Some(4)),
            ("five minutes", Some(5)),
            ("six minutes", Some(6)),
            ("seven minutes", Some(7)),
            ("eight minutes", Some(8)),
            ("nine minutes", Some(9)),
            ("ten minutes", Some(10)),
            ("eleven minutes", Some(11)),
            ("twelve hrs", Some(720)),
            ("twenty minutes", Some(20)),
            ("thirty minutes", Some(30)),
            ("forty minutes", Some(40)),
            ("fifty minutes", Some(50)),
            ("sixty minutes", Some(60)),
            ("ninety minutes", Some(90)),
            ("overnight", Some(480)),
            (" All  NIGHT. ", Some(480)),
            ("1d, 4hr", Some(DAY + 240)),
            ("0 min", Some(0)),
            ("0.4 min and 0.4 min", Some(1)),
            ("a tenday", None),
            ("2-3 days", None),
            ("2 to 3 days", None),
            ("1,5 days", None),
            ("3 miles", None),
            ("2 days and", None),
            ("3h of travel", None),
            ("2h,", None),
            ("-1h", None),
            ("2h and -1h", None),
            ("4294967295 minutes and 1 min", None),
            ("a few hours", None),
            ("3", None),
            ("-1 day", None),
            ("3 days and a bit", None),
            ("half a day more", None),
        ] {
            assert_eq!(read_duration(words), minutes, "{words}");
            let journey = event(Kind::Travel, words);
            assert_eq!(journey.minutes(), minutes.unwrap_or(0), "{words}");
            assert_eq!(
                journey.time_not_read(),
                !words.is_empty() && minutes.is_none(),
                "{words}"
            );
        }
        use Kind::{Day, Encounter, LongRest, ShortRest, Travel};
        for (events, days, now) in [
            (
                vec![(Travel, "1 day"), (Day, ""), (Travel, "1 day"), (Day, "")],
                vec![0, 1, 1, 2],
                DAY,
            ),
            (
                vec![(Day, ""), (LongRest, ""), (Day, "")],
                vec![1, 1, 2],
                DAY,
            ),
            (
                vec![(Day, ""), (Travel, "1439 minutes"), (ShortRest, "")],
                vec![1, 1, 1],
                DAY + 59,
            ),
            (
                vec![(Day, ""), (LongRest, "2 hours"), (Encounter, "")],
                vec![1, 1, 1],
                120,
            ),
            (vec![(Day, ""), (Travel, "soon")], vec![1, 1], 0),
        ] {
            let events: Vec<_> = events
                .iter()
                .map(|(kind, length)| event(*kind, length))
                .collect();
            assert_eq!(day_numbers(&events), days);
            assert_eq!(Shape::new(&events).now.map(Moment::minute), Some(now));
        }
        let mut book = Book::default();
        let [rest, road] = [LongRest, Travel].map(|kind| book.add(kind, None));
        for (id, length, moves) in [
            (&rest, "x", true),
            (&road, "3", false),
            (&road, "3 day", true),
            (&road, "3 days", false),
            (&road, "30 days", true),
        ] {
            let before = book.shape_revision();
            book.edit_event(id, |event| event.duration = length.into());
            assert_eq!(book.shape_revision() != before, moves, "{length}");
        }
        assert_eq!(clock_words(DAY - 1), "Day 1, 23:59");
        assert_eq!(clock_words(DAY), "Day 2, 00:00");
        for (kind, length, warns) in [
            (Travel, "soon", true),
            (Travel, "", false),
            (Day, "soon", false),
        ] {
            assert_eq!(time_warning(&event(kind, length)).is_some(), warns);
        }
        let road = event(Travel, "2 days");
        let mut fight = event(Encounter, "2 days");
        fight.within = Some(Within {
            journey: road.id.clone(),
            at: 24,
        });
        let events = [event(Day, ""), road.clone(), fight.clone()];
        assert_eq!(clock(&events)[2], Some(DAY));
        assert_eq!(
            Shape::new(&events).now.map(Moment::minute),
            Some(3 * DAY),
            "it ends after the journey"
        );
        assert_eq!(
            clock(&[event(Day, ""), fight, road])[1],
            Some(0),
            "before its journey"
        );
    }

    #[test]
    fn events_go_where_the_dm_puts_them_and_each_act_has_its_own_undo() {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        assert!(book.place("t-day", Some("t-day")).is_err());
        assert!(book.place("t-day", Some("gone")).is_err());
        assert!(book.place("gone", None).is_err());
        assert!(!book.unsaved(), "a refused move changes nothing");

        // Each act on A, then an edit of B, a sync of C, and the Undo of A.
        type Act = fn(&mut Book);
        let acts: [Act; 4] = [
            |book| book.place("t-fight", Some("t-mill")).unwrap(),
            |book| assert!(book.remove("t-fight", &[])),
            |book| book.set_kind("t-fight", Kind::Event),
            |book| book.set_session("t-fight", Some(Uuid::from_u128(4)), false),
        ];
        for act in acts {
            campaign.write(STORY);
            let mut book = campaign.book();
            book.session_links
                .insert(Uuid::from_u128(4), "Session 4".into());
            act(&mut book);
            book.save();
            assert_ne!(campaign.read(), STORY);
            book.edit_event("t-ferry", |event| event.notes = "The bell rings.".into());
            book.save();
            campaign.replace("**Mill**", "**Windmill**");
            let after = campaign.read();
            assert_eq!(undo(&mut book, "t-fight"), None);
            assert_eq!(book.reveal.take().as_deref(), Some("t-fight"));
            book.save();
            let expected = STORY
                .replace("**Mill**", "**Windmill**")
                .replace("^t-ferry\n", "^t-ferry\n  - Notes: The bell rings.\n");
            assert_eq!(campaign.read(), expected, "the exact words are back");
            let redo = book.acts.next(true).expect("Redo the event change").id;
            assert!(book.undo(redo));
            book.save();
            assert_eq!(campaign.read(), after, "Redo keeps the other changes");
            assert!(book.undo(redo));
            book.save();
            assert_eq!(campaign.read(), expected);

            act(&mut book);
            if book.position("t-fight").is_some() {
                assert!(book.replace_text("t-fight", |event| &mut event.place, "", "Ford"));
                assert!(book.acts.of("t-fight").is_none(), "an edit ends the result");
            }
        }
        assert!(!book.replace_text("t-fight", |event| &mut event.place, "Stale", "New"));

        campaign.write(STORY);
        let mut book = campaign.book();
        book.place("t-fight", Some("t-mill")).unwrap();
        book.place("t-ferry", Some("t-mill")).unwrap();
        let after = ["t-day", "t-mill", "t-ferry", "t-fight"];
        let refused = undo(&mut book, "t-fight").unwrap();
        assert!(refused.contains("order of the events changed"), "{refused}");
        assert_eq!(ids(&book), after, "a refused Undo changes nothing");
        assert!(book.acts.of("t-ferry").is_some() && book.reveal.is_none());
        assert_eq!(undo(&mut book, "t-ferry"), None);
        assert_eq!(undo(&mut book, "t-fight"), None);
        assert_eq!(ids(&book), ["t-day", "t-fight", "t-ferry", "t-mill"]);

        // A move names the event that it goes after. A delete names none. The DM's words between
        // two events keep their place too.
        let words = STORY.replace("- Event: **Mill**", "They rest here.\n\n- Event: **Mill**");
        for (story, (acts, undone, refuses, after)) in [
            (
                &[("ferry", None), ("fight", None), ("mill", None)][..],
                "ferry",
                false,
                "day ferry",
            ),
            (
                &[("fight", Some("mill")), ("day", Some("fight"))],
                "fight",
                true,
                "ferry mill fight day",
            ),
            (
                &[("fight", Some("mill")), ("day", Some("ferry"))],
                "fight",
                false,
                "fight ferry day mill",
            ),
            (
                &[("ferry", None), ("fight", Some("mill"))],
                "ferry",
                false,
                "day ferry mill fight",
            ),
            (
                &[("fight", Some("ferry")), ("ferry", None)],
                "fight",
                false,
                "day fight mill",
            ),
            (
                &[("mill", Some("fight")), ("ferry", None)],
                "mill",
                false,
                "day fight mill",
            ),
        ]
        .into_iter()
        .flat_map(|case| [(STORY, case), (&*words, case)])
        {
            campaign.write(story);
            let mut book = campaign.book();
            for (id, after) in acts {
                let id = format!("t-{id}");
                match after.map(|after| format!("t-{after}")) {
                    Some(after) => book.place(&id, Some(&after)).unwrap(),
                    None => assert!(book.remove(&id, &[])),
                }
            }
            let refused = undo(&mut book, &format!("t-{undone}"));
            assert_eq!(refused.is_some(), refuses, "{refused:?}");
            assert_eq!(ids(&book).join(" ").replace("t-", ""), after);
            let left = acts.iter().rev().filter(|(id, _)| refuses || *id != undone);
            for (id, _) in left {
                assert_eq!(undo(&mut book, &format!("t-{id}")), None);
            }
            assert_eq!(book.text(), story, "all is taken back: {acts:?}");
        }

        // Each order of two and three acts, with each order of their Undos. The file depends only on
        // the events that are gone, and it is the same again after the last Undo.
        let spoken = |before: &str| STORY.replace(before, &format!("They rest here.\n\n{before}"));
        let events = ["day", "fight", "ferry", "mill"].map(|id| format!("t-{id}"));
        for story in [
            STORY.to_owned(),
            spoken("- Event: **Ferry**"),
            spoken("- Event: **Mill**"),
            STORY.replace("\n\n- ", "\n- ") + "\nThey rest here.\n",
            STORY.replace("^t-ferry\n", "^t-ferry\n%% Mine. %%\n"),
            STORY.replace("^t-ferry\n", "^t-ferry\nThey rest here.\n"),
        ] {
            campaign.write(&story);
            let mut seen = HashMap::from([(BTreeSet::new(), story.clone())]);
            for order in orders(4, 3).into_iter().chain(orders(4, 2)) {
                for back in orders(order.len(), order.len()) {
                    let mut book = campaign.book();
                    let mut gone = BTreeSet::new();
                    for n in &order {
                        assert!(book.remove(&events[*n], &[]));
                        gone.insert(*n);
                        let text = seen.entry(gone.clone()).or_insert_with(|| book.text());
                        assert_eq!(book.text(), *text, "{order:?} {gone:?}");
                    }
                    for n in back {
                        assert_eq!(undo(&mut book, &events[order[n]]), None);
                        gone.remove(&order[n]);
                        let text = seen.entry(gone.clone()).or_insert_with(|| book.text());
                        assert_eq!(book.text(), *text, "{order:?} back to {gone:?}");
                    }
                }
            }
            // Each pair of a delete, a move and an add. An Undo that is refused comes after the
            // others. The newest act always goes back.
            let after = [None, Some(0), Some(1), Some(2), Some(3)];
            let places = (0..4).flat_map(|of| after.map(|after| Step::Move(of, after)));
            let steps = (0..4).flat_map(|of| [Step::Delete(of), Step::Add(of)]);
            let steps: Vec<_> = steps.chain(places).collect();
            let pairs = steps
                .iter()
                .flat_map(|one| steps.iter().map(move |two| [one, two]));
            for (pair, newest_first) in pairs.flat_map(|pair| [(pair, true), (pair, false)]) {
                let mut book = campaign.book();
                let mut made = Vec::new();
                for step in pair {
                    match step {
                        Step::Delete(of) if book.remove(&events[*of], &[]) => {
                            made.push(events[*of].clone());
                        }
                        Step::Move(of, after) => {
                            let after = after.map(|after| &*events[after]);
                            if book.place(&events[*of], after).is_ok() {
                                made.push(events[*of].clone());
                            }
                        }
                        Step::Add(after) => {
                            let after = Insertion::Here(Kind::Event, Some(&events[*after]));
                            let added = book.insert(after, None);
                            made.extend(added.inspect(|id| {
                                book.record_added(id, None, SavedRuns::none());
                            }));
                        }
                        Step::Delete(_) => {}
                    }
                }
                let [one, two] = &made[..] else { continue };
                if one == two {
                    continue;
                }
                let first = if newest_first { two } else { one };
                let mut refused = None;
                for id in [first, two, one] {
                    if book.acts.of(id).is_some_and(|act| act.applied()) {
                        refused = undo(&mut book, id);
                    }
                }
                let deletes = pair.iter().any(|step| matches!(step, Step::Delete(_)));
                let can = !deletes && !newest_first;
                assert!(refused.is_none() || can, "{pair:?}: {refused:?}");
                if refused.is_none() {
                    assert_eq!(book.text(), story, "{pair:?}, newest first: {newest_first}");
                }
            }
        }

        // The event before the moved one comes back, or goes away: the move still has its Undo.
        campaign.write(STORY);
        let mut book = campaign.book();
        assert!(book.remove("t-day", &[]));
        book.place("t-mill", None).unwrap();
        assert_eq!(undo(&mut book, "t-day"), None);
        assert_eq!(undo(&mut book, "t-mill"), None);
        assert_eq!(book.text(), STORY);
        book.place("t-mill", Some("t-fight")).unwrap();
        assert!(book.remove("t-fight", &[]));
        assert_eq!(undo(&mut book, "t-mill"), None);
        assert_eq!(undo(&mut book, "t-fight"), None);
        assert_eq!(book.text(), STORY);

        // Two events with one id: the move is refused, and each Undo still finds its place.
        campaign.write(&format!(
            "{STORY}\n- Event: **One** ^t-two\n\n- Event: **Two** ^t-two\n"
        ));
        let mut book = campaign.book();
        assert!(book.remove("t-mill", &[]));
        let before = book.story.clone();
        assert!(book.place("t-ferry", Some("t-two")).is_err());
        assert_eq!(book.story, before, "a refused move leaves no hole");

        let (one, two) = (Some(Uuid::from_u128(1)), Some(Uuid::from_u128(2)));
        let mut book = Book::default();
        let first = book.add(Kind::Day, one);
        let second = book.add(Kind::Day, two);
        let late = book.add(Kind::LongRest, one);
        assert_eq!(ids(&book), [&*first, &*late, &*second], "after its session");
        let start = book.start_clock(None);
        assert_eq!(start, None, "the clock runs");
    }

    #[test]
    fn restoring_a_deleted_fight_keeps_the_other_links_and_words() {
        let [ford, mill, lost, unknown, replacement] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
        let active = BTreeMap::from([
            (ford, "Ford".to_owned()),
            (mill, "Mill".to_owned()),
            (lost, "Tower".to_owned()),
        ]);
        let mut fight = Event::new("t-fight".into(), Kind::Encounter, Some(ford));
        fight.run = Some(Uuid::from_u128(41));
        fight.notes = "First  watch.\nA bell rings.".into();
        for session in [mill, lost, unknown] {
            fight.record_play(Some(session), 1);
        }
        let words = formats::render(std::slice::from_ref(&fight), &active)
            + "  - Weather: Cold  rain.\n\n- Event: **Mill** ^t-mill\n";
        for missing in [vec![ford], vec![lost], vec![ford, lost]] {
            let campaign = Campaign::new(Some(&words));
            let mut book = campaign.book();
            book.session_links.clone_from(&active);
            book.reload();
            assert_eq!(ids(&book), ["t-fight", "t-mill"]);
            assert!(book.remove("t-fight", &[]));
            let delete = book.acts.of("t-fight").unwrap().id;
            book.edit_event("t-mill", |event| event.notes = "Keep  me.".into());
            book.save();
            let kept = campaign.read();
            for id in &missing {
                book.session_links.remove(id);
            }
            if missing.contains(&ford) {
                book.session_links.insert(replacement, "Ford".into());
            }
            let recover = |book: &Book| {
                book.act(delete)
                    .unwrap()
                    .offers
                    .iter()
                    .find(|(label, _)| label == "Restore without missing links")
                    .expect("offer a way to keep the words")
                    .1
                    .clone()
            };
            assert!(!book.undo(delete));
            let why = book.act(delete).unwrap().refused.as_deref().unwrap();
            for (id, name) in &active {
                assert_eq!(why.contains(name), missing.contains(id), "{why}");
            }
            let first = recover(&book);
            let writing = book.removing_sessions(BTreeSet::from([mill]));
            first(&mut book);
            assert_eq!(ids(&book), ["t-mill"]);
            assert_eq!(campaign.read(), kept);
            drop(writing);
            assert!(!book.undo(delete));
            let restore = recover(&book);
            restore(&mut book);
            assert_eq!(ids(&book), ["t-fight", "t-mill"]);
            let restored = get(&book, "t-fight");
            assert_eq!(restored.notes, fight.notes);
            assert_eq!(restored.run, fight.run);
            assert_eq!(restored.session, (!missing.contains(&ford)).then_some(ford));
            for id in [mill, unknown, lost] {
                assert_eq!(restored.is_in(Some(id)), !missing.contains(&id));
            }
            assert!(!restored.is_in(Some(replacement)));
            assert_eq!(get(&book, "t-mill").notes, "Keep  me.");
            book.save();
            assert!(campaign.read().contains("  - Weather: Cold  rain.\n"));
            let mut reopened = campaign.book();
            reopened.session_links.clone_from(&book.session_links);
            reopened.reload();
            assert_eq!(reopened.events(), book.events());
            first(&mut book);
            assert_eq!(
                book.events(),
                reopened.events(),
                "a stale button cannot delete"
            );
            assert!(book.undo(delete));
            assert_eq!(ids(&book), ["t-mill"]);
            assert!(book.undo(delete));
            assert_eq!(book.events(), reopened.events());
        }
    }

    #[test]
    fn undo_refuses_when_the_event_changed_on_disk() {
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        // The first event comes and goes: before its save, after it, and with words of the DM.
        for step in ["draft", "saved", "words"] {
            let id = book.add(Kind::Day, None);
            book.record_added(&id, None, SavedRuns::none());
            if step != "draft" {
                book.save();
                assert!(campaign.file().exists());
            }
            if step == "words" {
                campaign.write(&(campaign.read() + "\nThe DM's words.\n"));
            }
            assert_eq!(undo(&mut book, &id), None);
            book.save();
            assert_eq!(campaign.file().exists(), step == "words", "{step}");
        }
        assert!(campaign.read().ends_with("\nThe DM's words.\n"));
        fs::remove_file(campaign.file()).unwrap();
        let mut book = campaign.book();
        book.add(Kind::Day, None);
        book.save();
        let before = campaign.read();
        let id = book.add(Kind::ShortRest, None);
        book.record_added(&id, Some("Session 4"), SavedRuns::none());
        let words = &book.acts.of(&id).unwrap().words;
        assert_eq!(words, "Added “Short rest” to Session 4.");
        book.save();
        let added = campaign.read();
        fs::remove_file(campaign.file()).unwrap();
        assert_eq!(undo(&mut book, &id).as_deref(), Some(FILE_CHANGED));
        assert!(!campaign.file().exists());
        campaign.write(&added);
        assert_eq!(undo(&mut book, &id), None);
        book.save();
        assert_eq!(campaign.read(), before);
        let redo = book.acts.next(true).expect("Redo add").id;
        assert!(book.undo(redo));
        book.save();
        assert_eq!(campaign.read(), added);
        assert!(book.undo(redo));
        campaign.write(&added);
        assert!(!book.undo(redo), "the id is already in use");
        assert_eq!(book.events().len(), 2);

        // The words typed in a new event go and come back with it, until another act starts.
        let typed = campaign.book().text();
        let id = book.add(Kind::Travel, None);
        let add = book.record_added(&id, Some("Session 4"), SavedRuns::none());
        book.edit_event(&id, |event| event.title = "To the sea".into());
        book.save();
        book.edit_event(&id, |event| event.duration = "3 days".into());
        assert!(book.typed_since(add.unwrap()));
        let named = book.acts.next(false).unwrap();
        assert_eq!(named.label, "Added “To the sea” to Session 4.");
        // This Undo leaves the file to the next save, which goes on without the history.
        let saved = campaign.read();
        let config = tempfile::tempdir().unwrap();
        let history = splat_campaign::history::broken(config.path(), config.path());
        assert!(!book.undo(named.id));
        let why = book.act(named.id).unwrap().refused.clone().unwrap();
        assert!(why.contains("history.sqlite"), "{why}");
        assert!(saved.contains("To the sea") && campaign.read() == saved);
        assert_eq!(get(&book, &id).duration, "3 days", "the typed words stay");
        drop(history);
        assert!(book.undo(named.id));
        book.save();
        assert_eq!(campaign.read(), typed);
        fs::remove_file(campaign.file()).unwrap();
        assert!(!book.undo(named.id));
        assert!(!campaign.file().exists());
        assert_eq!(book.acts.applied(named.id), Some(false));
        assert!(
            book.acts.next(true).is_none(),
            "outside the normal key order"
        );
        book.acts.take_refusal().unwrap();
        campaign.write(&typed);
        book.reload();
        assert!(book.position(&id).is_none(), "a repair never submits Redo");
        assert!(book.undo(named.id));
        let sea = get(&book, &id);
        assert_eq!((&*sea.title, &*sea.duration), ("To the sea", "3 days"));
        book.edit_event(&id, |event| event.place = "Low Quay".into());
        assert!(book.undo(named.id) && book.undo(named.id));
        assert_eq!(get(&book, &id).place, "Low Quay");
        book.save();
        campaign.replace("To the sea", "To the lake");
        book.reload();
        book.edit_event(&id, |event| event.notes = "It rains.".into());
        assert!(!book.undo(named.id), "the words of the sync stay");

        // A rename is one act, and its Undo keeps the words typed later.
        book.start_rename(&id);
        for title in ["The", "The long road"] {
            book.edit_event(&id, |event| event.title = title.into());
        }
        book.end_rename(&id);
        book.edit_event(&id, |event| event.notes = "It snows.".into());
        let rename = book.acts.next(false).unwrap();
        assert_eq!(rename.label, "Renamed “To the lake” to “The long road”.");
        for title in ["To the lake", "The long road"] {
            assert!(book.undo(rename.id));
            let road = get(&book, &id);
            assert_eq!((&*road.title, &*road.notes), (title, "It snows."));
        }
        book.edit_event(&id, |event| event.title.push('s'));
        assert!(!book.undo(rename.id), "a later title stays");

        let id = book.add(Kind::Travel, None);
        let add = book.record_added(&id, None, SavedRuns::none()).unwrap();
        book.set_kind(&id, Kind::Event);
        book.edit_event(&id, |event| event.title = "Later words".into());
        assert!(!book.undo(add), "another act came between");
        assert_eq!(get(&book, &id).title, "Later words");

        campaign.write(STORY);
        let mut book = campaign.book();
        let notes = [1, 2, 3, 4, 5].map(|at| (Uuid::from_u128(at), format!("Session {at}")));
        book.remove("t-mill", &notes);
        let act = book.acts.of("t-mill").unwrap();
        let (words, offers) = (&act.words, act.offers.clone());
        assert!(
            words.ends_with("Notes linked to it. Also: Session 4, Session 5."),
            "{words}"
        );
        assert_eq!(offers.len(), 3);
        assert_eq!(offers[1].0, "Open “Session 2”");
        offers[1].1(&mut book);
        assert!(matches!(book.asks[..], [Ask::Session(id)] if id == notes[1].0));
        book.save();
        campaign.write(STORY);
        undo(&mut book, "t-mill");
        assert_eq!(
            ids(&book),
            ["t-day", "t-fight", "t-ferry", "t-mill"],
            "no second one"
        );

        // The read before the Undo finds the change and leaves the reason on the result.
        book.set_kind("t-fight", Kind::Event);
        book.save();
        let act = book.acts.of("t-fight").unwrap().id;
        let newer = campaign.replace("**Bridge**", "**Tower**");
        assert!(!book.undo(act));
        assert_eq!(campaign.read(), newer);
        assert!(
            book.act(act).is_some_and(|a| a.refused.is_some()),
            "the result says why"
        );
    }

    #[test]
    fn a_marker_becomes_an_event_only_when_the_dm_adds_it() {
        let text = "## 01:00:00\n\n<!-- splat:event kind=\"long_rest\" at=\"01:00:00\" title=\"Rest at the mill\" duration=\"8 hours\" place=\"Old mill\" -->\nWe sleep.\n<!-- splat:event kind=\"dance\" title=\"Not a kind\" -->\n<!-- other comment -->\n<!-- splat:event kind=\"day\" -->\nMorning.\n";
        let markers = parse_markers(text);
        assert_eq!(markers.len(), 2);
        assert_eq!(
            (markers[1].kind, markers[1].title.as_str()),
            (Kind::Day, "")
        );
        let reading = markers_for_reading(text).0;
        assert!(
            reading.contains("**Long rest: Rest at the mill**\n\nWe sleep."),
            "{reading}"
        );
        assert!(reading.contains("**Day: Day**\n\nMorning."), "{reading}");
        assert!(parse_markers("<!-- splat:event kind=\"day\"").is_empty());

        let session = Uuid::from_u128(2);
        let source = RecordedMarker::new(session, "night", markers[0].clone());
        let campaign = Campaign::new(None);
        let mut book = campaign.book();
        assert!(book.suggested_event(&source).is_none());
        assert!(book.add_marker(&source, Some("Session 2")));
        let event = book.suggested_event(&source).unwrap();
        let facts = [&event.title, &event.duration, &event.place, &event.notes];
        let near = "Near 01:00:00 in the recording.";
        assert_eq!(facts, ["Rest at the mill", "8 hours", "Old mill", near]);
        let id = event.id.clone();
        book.edit_event(&id, |event| event.title = "The mill".into());
        book.set_session(&id, None, false);
        book.save();
        book.reload();
        assert_eq!(book.suggested_event(&source).unwrap().id, id);
        assert!(!book.add_marker(&source, None), "it is there already");
        for (session, recording) in [(Uuid::from_u128(3), "night"), (session, "day")] {
            let other = RecordedMarker::new(session, recording, markers[0].clone());
            assert!(book.suggested_event(&other).is_none());
        }
    }

    #[test]
    fn a_link_names_its_event_and_follows_a_new_title() {
        let mut book = Book::default();
        let day = book.add(Kind::Day, None);
        let id = book.add(Kind::LongRest, None);
        book.edit_event(&id, |event| event.title = "Rest at [the mill]".into());
        assert_eq!(book.renamed_links[&id], ["Long rest"]);
        let link = reference(&book.events[1], 1);
        assert_eq!(link, format!("[[Timeline#^{id}|Rest at the mill]]"));
        let note = format!("At {link}, on [[Timeline#^{day}]]. Then [[Timeline#^gone]], {link}.");
        assert_eq!(referenced_ids(&note), [id.clone(), day, "gone".into()]);
        let mill = book.add(Kind::Travel, None);
        book.edit_event(&mill, |event| event.title = "Rest".into());
        let names = book.event_names();
        let places = [&mill, &id].map(|id| names.place(id).unwrap());
        let found: Vec<_> = names.find("rest").collect();
        assert_eq!(found, [((0, 4), places[0]), ((1, 18), places[1])]);
    }

    #[test]
    fn an_event_link_reads_the_newest_page_of_equal_names() {
        use splat_content::matching::{NAMES_TESTED, POSTINGS_READ};
        let reads = [3_000, 30_000].map(|size| {
            let events: Vec<_> = (0..size)
                .map(|n| {
                    let mut row = event(Kind::Travel, "");
                    row.id = format!("t-{n}");
                    row.title = "Rest at the mill".into();
                    row
                })
                .collect();
            let names = EventNames::new(&events, &vec![1; size]);
            ["r", "re", "rest"].map(|words| {
                POSTINGS_READ.set(0);
                NAMES_TESTED.set(0);
                let rows = names.find(words).take(9).map(|(_, at)| at);
                let expected = (size - 9..size).rev();
                assert!(rows.eq(expected));
                (POSTINGS_READ.get(), NAMES_TESTED.get())
            })
        });
        assert!(
            reads
                .iter()
                .flatten()
                .all(|&(rows, names)| rows == 9 && names == 0),
            "places and names to show nine event links at both sizes: {reads:?}"
        );
    }

    #[test]
    fn typed_words_keep_a_fight_that_ends_while_the_file_is_gone() {
        for typed_first in [false, true] {
            let campaign = Campaign::new(Some(STORY));
            let mut book = campaign.book();
            fs::remove_file(campaign.file()).unwrap();
            book.reload();
            assert!(book.gone());
            let types = |book: &mut Book| {
                assert!(book.edit_event("t-mill", |event| {
                    event.notes = "The wheel turns.".into();
                }));
            };
            if typed_first {
                types(&mut book);
            }
            let ended = fact(RunState::Ended("Party won".into()));
            book.record_run(&ended, None, true);
            if !typed_first {
                types(&mut book);
            }
            book.save_again();
            let saved = campaign.read();
            assert!(saved.contains("The wheel turns."), "{saved}");
            assert!(
                saved.contains("Party won"),
                "typed first: {typed_first}. The saved timeline has the result of the fight: {saved}"
            );
        }
    }
}
