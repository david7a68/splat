//! The open campaign's Timeline: `Timeline.md` read, edited and saved, each act with its Undo.
#[path = "timeline/checks.rs"]
pub mod checks;

use crate::{
    design::{
        ResultOrder,
        acts::{self, Act, Acts},
        count, icons,
        memo::{Changed, Memo, Revised, Revision},
    },
    encounter_run::{SavedRunInfo, Standing, state_words},
    saved_runs::SavedRuns,
    stamp::Stamp,
    state_context::StateContext,
};
use formats::Story;
use splat_campaign::file_batch::{self, Written};
pub use splat_campaign::timeline::*;
use splat_content::{file_fault::FileFault, recovery};
use splat_content_ui::note_draft::SaveDeadline;
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct SessionLink {
    pub id: Uuid,
    pub label: String,
    pub mentions: Vec<String>,
}

pub fn fights_that_keep_hp(
    events: &[Event],
    session: Option<Uuid>,
    saved_runs: &SavedRuns,
) -> Vec<String> {
    let keeps = |event: &&Event| {
        event.kind == Kind::Encounter
            && event.is_in(session)
            && event.run.is_some_and(|id| saved_runs.keeps_hp(id))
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
    pub fn summary(self, continues: bool) -> String {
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
            state_words(round, false, !continues)
        } else {
            format!("{outcome} · {}", state_words(round, false, false))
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

pub trait EventDisplay {
    fn time_warning(&self) -> Option<String>;
    /// Its kind, length, place and `result`, without its title.
    fn facts(&self, result: &str, warning: bool) -> String;
}

impl EventDisplay for Event {
    fn time_warning(&self) -> Option<String> {
        self.time_not_read()
            .then(|| format!("{} {TIME_NOT_COUNTED}", icons::WARN))
    }

    fn facts(&self, result: &str, warning: bool) -> String {
        let kind = match self.kind != Kind::Day && self.own_title().is_some() {
            true => self.kind.word(),
            false => "",
        };
        let warning = self.time_warning().filter(|_| warning).unwrap_or_default();
        let parts = [kind, &self.duration, &self.place, result, &warning];
        let parts = parts.into_iter().filter(|part| !part.trim().is_empty());
        parts.collect::<Vec<_>>().join(" · ")
    }
}

pub const TIME_NOT_COUNTED: &str = "Not counted in the day’s time";
pub const LENGTH_HELP: &str =
    "A number and a unit move the clock, such as 4 hours, 1 day or half a day.";
pub const TIME_REPAIR: &str = "Write a number and a unit, such as 4 hours, 1 day or half a day.";
pub const REST_RESTORES_WORDS: &str = "Everyone starts the next fight at full HP in Splat.";

/// `restores`: the fights that keep their saved HP, when the event is a rest that restores.
pub fn added_message(label: &str, session: Option<&str>, restores: Option<Vec<String>>) -> String {
    let to = session.map_or_else(String::new, |session| format!(" to {session}"));
    let mut words = format!("Added “{label}”{to}.");
    if let Some(fights) = restores {
        words.push_str(&format!(" {REST_RESTORES_WORDS}"));
        for name in fights {
            words.push_str(&format!(" {name} keeps its saved HP."));
        }
    }
    words
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Start,
    After(String),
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
const FILE_CHANGED: &str = "Timeline.md changed on disk, so nothing was undone.";
const EVENT_CHANGED: &str = "This event changed since, so nothing was undone.";
/// The object of the acts on the whole file.
const WHOLE_FILE: &str = "";

#[derive(Default)]
pub struct Book {
    /// Its objects are the events' ids.
    pub acts: Acts<Book>,
    /// Each event as its last act left it: a removed one is still known here.
    acted: HashMap<String, Event>,
    other_acts: HashMap<PathBuf, (Acts<Book>, HashMap<String, Event>)>,
    /// The event that an Undo changed, for the page to show.
    pub undone: Option<String>,
    path: Option<PathBuf>,
    events: Vec<Event>,
    story: Story,
    baseline: Option<Vec<u8>>,
    pub flags: Vec<splat::content::layout::Flag>,
    pub days_written: HashMap<String, u64>,
    read: FileRead,
    edits: Edits,
    run: Option<RunUpdate>,
    pub error: Option<String>,
    pub open_fight: Option<RunFact>,
    pub duplicate: Option<PathBuf>,
    copies: HashMap<PathBuf, (Stamp, bool)>,
    last_check: Option<f64>,
    checked: Option<Stamp>,
    pub renamed_links: BTreeMap<String, Vec<String>>,
    link_titles: BTreeMap<String, String>,
    pub session_links: BTreeMap<Uuid, String>,
    draft_editor: recovery::Editor,
    drafted: Option<Revision>,
    draft: Option<Draft>,
    any: Revised<u64>,
    /// Which events there are, their order and their time. A change of words keeps it.
    shape: Revised<u64>,
    made_shape: OnceLock<Arc<Shape>>,
    words_edited: Vec<usize>,
    names: Memo<Revision, Arc<EventNames>>,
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
        let now = Duration::from_secs_f64(splat_design::frame_clock::now().max(0.0));
        Self::Waiting(SaveDeadline::edited(previous, now))
    }
}

#[derive(Default)]
enum FileRead {
    #[default]
    Read,
    Unreadable(String),
    /// The last look at the file failed under an unsaved edit.
    Unchecked(String),
    Gone(String),
}

/// The names of the events, to find one by its words.
pub struct EventNames {
    names: splat_content::matching::NameList,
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
            names: splat_content::matching::NameList::new(events.iter().map(|e| e.name.as_str())),
            by_id,
            events,
        }
    }

    /// The `best` places that hold `words`, and how many hold them.
    pub fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize) {
        let words = words.trim().to_lowercase();
        if words.is_empty() {
            return (Vec::new(), 0);
        }
        let shown = self.names.holding(&words);
        let ranked = |row| {
            let at = shown.at(row)?;
            Some((self.names.name_rank(at, &words)?, std::cmp::Reverse(at)))
        };
        let mut found: Vec<_> = (0..shown.len()).filter_map(ranked).collect();
        if found.len() > best {
            found.select_nth_unstable(best);
            found.truncate(best);
        }
        found.sort_unstable();
        let found = found.into_iter().map(|(_, at)| at.0).collect();
        (found, shown.len())
    }

    pub fn event(&self, at: usize) -> Option<&EventName> {
        self.events.get(at)
    }

    pub fn place(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }
}

#[derive(Clone, Copy)]
pub struct RunEvents<'a> {
    events: &'a [Event],
    shape: &'a Shape,
}

impl<'a> RunEvents<'a> {
    pub fn of_run(&self, run: Uuid) -> impl DoubleEndedIterator<Item = (usize, &'a Event)> + 'a {
        let events = self.events;
        let of_run = self.shape.runs.get(&run).map_or(&[][..], Vec::as_slice);
        of_run.iter().map(move |&at| (at, &events[at]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedMarker {
    session: Uuid,
    key: String,
    marker: Marker,
}

impl RecordedMarker {
    pub fn session(&self) -> Uuid {
        self.session
    }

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

/// What the order and the times of the events make, by place in the list.
#[derive(Debug, Default)]
pub struct Shape {
    starts: Vec<Option<u64>>,
    days: Vec<u64>,
    now: Option<u64>,
    at: HashMap<String, usize>,
    sessions: HashMap<Option<Uuid>, Vec<usize>>,
    runs: HashMap<Uuid, Vec<usize>>,
    markers: HashMap<String, usize>,
}

impl Shape {
    fn new(events: &[Event]) -> Self {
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
            for session in event.sessions() {
                shape.sessions.entry(session).or_default().push(at);
            }
        }
        shape
    }

    pub fn starts(&self) -> &[Option<u64>] {
        &self.starts
    }

    pub fn days(&self) -> &[u64] {
        &self.days
    }

    pub fn now(&self) -> Option<u64> {
        self.now
    }

    pub fn of_session(&self, session: Option<Uuid>) -> &[usize] {
        self.sessions.get(&session).map_or(&[], Vec::as_slice)
    }
}

fn settled_stamp(path: &Path, now: SystemTime) -> Option<Stamp> {
    let stamp = Stamp::of(&fs::metadata(path).ok()?);
    stamp.settled(now).then_some(stamp)
}

/// The file.
impl Book {
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn open(&mut self, folder: Option<&Path>) {
        let path = folder.map(|folder| folder.join(FILE));
        if self.path == path {
            return;
        }
        self.save();
        if self.unsaved() {
            let words = "Choose what to do with the unsaved timeline before changing folders.";
            self.error.get_or_insert_with(|| words.to_owned());
            return;
        }
        let mut other_acts = std::mem::take(&mut self.other_acts);
        if let Some(path) = self.path.take() {
            let acts = std::mem::take(&mut self.acts);
            other_acts.insert(path, (acts, std::mem::take(&mut self.acted)));
        }
        let acts = path.as_ref().and_then(|path| other_acts.remove(path));
        let (acts, acted) = acts.unwrap_or_default();
        *self = Self {
            path,
            acts,
            acted,
            other_acts,
            session_links: std::mem::take(&mut self.session_links),
            ..Default::default()
        };
        self.read_now();
    }

    pub fn missing_copy(&mut self, path: &Path) -> bool {
        let gone =
            self.duplicate.as_deref() == Some(path) && matches!(path.try_exists(), Ok(false));
        if gone {
            self.check_copies(SystemTime::now());
        }
        gone
    }

    /// Find a second timeline file in the folder. A file that did not change is not read again.
    fn check_copies(&mut self, now: SystemTime) {
        self.duplicate = None;
        let previous = std::mem::take(&mut self.copies);
        let Some(path) = &self.path else {
            return;
        };
        let Some(files) = path.parent().and_then(|folder| fs::read_dir(folder).ok()) else {
            return;
        };
        for file in files.flatten() {
            let other = file.path();
            if other == *path || !splat::content::is_note_file(&other) {
                continue;
            }
            let stamp = settled_stamp(&other, now);
            let copy = match previous.get(&other) {
                Some(&(old, copy)) if Some(old) == stamp => copy,
                _ => {
                    let Ok(text) = fs::read_to_string(&other) else {
                        continue;
                    };
                    let mut lines = text.lines();
                    lines.any(|line| line.starts_with("timeline_version:"))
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
            Some(path) => self.load(fs::read(&path), settled_stamp(&path, now)),
            None => self.load(Err(io::ErrorKind::NotFound.into()), None),
        }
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
        self.acts.changed(WHOLE_FILE);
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
        self.events = read.events;
        self.flags = read.flags;
        self.days_written = read.days;
        self.read = FileRead::Read;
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

    fn resume(&mut self, draft: Draft) {
        if self.baseline.as_deref() == Some(draft.text.as_bytes()) {
            return;
        }
        let goes_on = !draft.waits && draft.base == self.base();
        let mine = formats::read(&draft.text, Some(&self.session_links));
        self.hold(mine.story, draft.events);
        if goes_on {
            self.edits = Edits::Saved.edited();
        } else if self.baseline.is_none() {
            self.went();
        }
    }

    /// Show a draft over the file, and let the DM choose.
    fn hold(&mut self, draft: Story, events: Vec<Event>) {
        let file = std::mem::replace(&mut self.story, draft);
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
            };
            claim.update(drafts, draft);
            self.drafted = now;
        } else {
            claim.resolved(drafts);
        }
    }

    fn text(&self) -> String {
        self.story.text(self.made_shape().days())
    }

    fn write(&mut self, expected: Option<Vec<u8>>, text: String) {
        if let Err(error) = self.try_write(expected, text) {
            self.error = Some(format!("The timeline was not saved. {error}"));
        }
    }

    fn try_write(&mut self, expected: Option<Vec<u8>>, text: String) -> Result<(), String> {
        let path = self.path.clone().ok_or("No campaign is open.")?;
        let read = formats::read_file(&text, Some(&self.session_links))?;
        if let Some(event) = formats::not_read_back(&self.events, &read.events) {
            return Err(format!(
                "{FILE} cannot hold the words of “{}”. Check its line breaks and remove any “*” at the ends of its title.",
                event.label(0)
            ));
        }
        let folder = path.parent().unwrap_or(&path);
        if !folder.is_dir() {
            return Err(format!(
                "Session folder is gone: {}. Edit the session folder in Session.",
                folder.display()
            ));
        }
        match file_batch::write(&path, expected.as_deref(), text.as_bytes()) {
            Written::Done(()) => {}
            Written::Refused(refusal) if let Some(fault) = refusal.fault(&path) => {
                return Err(fault.message());
            }
            Written::Refused(_) => {
                self.edits = Edits::Conflict;
                return Err(format!(
                    "{FILE} changed again on disk. Compare it before saving."
                ));
            }
            outcome => {
                self.edits = Edits::Conflict;
                return Err(outcome.words(&path).unwrap_or_default());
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
        if self.gone() {
            self.save_again();
        } else {
            self.save();
        }
    }

    /// Write the file again where it is gone.
    pub fn save_again(&mut self) {
        if !self.gone() {
            return;
        }
        if let Some(draft) = self.draft.take() {
            self.story = formats::read(&draft.text, Some(&self.session_links)).story;
            self.events = draft.events;
            self.story.follow(&self.events, &self.session_links);
            self.advance();
        }
        self.edits = Edits::Saved.edited();
        if let Some(run) = self.run.take() {
            self.apply_run(&run);
        }
        self.write(None, self.text());
    }

    /// The draft and the file on disk, to compare in a conflict.
    pub fn compared(&self) -> Result<(Arc<str>, Arc<str>), String> {
        let path = self.path.as_ref().ok_or("No campaign is open.")?;
        let disk = fs::read_to_string(path).map_err(|e| FileFault::read(FILE, &e).message())?;
        Ok((self.text().into(), disk.into()))
    }

    /// Replace the compared file with the compared draft.
    pub fn overwrite(&mut self, draft: &str, disk: Arc<str>) {
        if !self.conflict() || self.text() != draft {
            return;
        }
        let mine = (self.story.clone(), self.events.clone());
        self.write(Some(disk.as_bytes().to_vec()), draft.to_owned());
        if self.unsaved() {
            return;
        }
        let words = "Replaced Timeline.md with your draft.";
        let undo = move |book: &mut Self| {
            let path = book.path.clone().unwrap_or_default();
            file_batch::write(&path, book.baseline.as_deref(), disk.as_bytes()).done(&path)?;
            book.load(Ok(disk.as_bytes().to_vec()), None);
            book.hold(mine.0.clone(), mine.1.clone());
            Ok(())
        };
        self.acts
            .done(WHOLE_FILE, words, "Undo replace Timeline.md", undo);
    }

    /// Drop the draft of a conflict for the file on disk.
    pub fn use_disk(&mut self) {
        let Some(Ok(bytes)) = self.path.as_deref().map(fs::read) else {
            return;
        };
        if !std::str::from_utf8(&bytes).is_ok_and(|text| parse(text).is_ok()) {
            return;
        }
        let mine = (self.story.clone(), self.events.clone());
        self.load(Ok(bytes), None);
        let words = format!(
            "Reloaded. Your version, with {}, is gone unless you undo.",
            count(mine.1.len(), "event", "events")
        );
        let undo = move |book: &mut Self| {
            if !book.file_unchanged().unwrap_or(false) {
                return Err(FILE_CHANGED.into());
            }
            book.hold(mine.0.clone(), mine.1.clone());
            Ok(())
        };
        self.acts
            .done(WHOLE_FILE, words, "Undo reload Timeline.md", undo);
    }

    pub fn unsaved(&self) -> bool {
        self.edits != Edits::Saved
    }

    pub fn conflict(&self) -> bool {
        self.edits == Edits::Conflict
    }

    pub fn not_saved(&self) -> bool {
        match self.edits {
            Edits::Saved => false,
            Edits::Waiting(_) => self.error.is_some() || self.unreadable().is_some(),
            Edits::Conflict => true,
        }
    }

    pub fn event_unsaved(&self, id: &str) -> bool {
        self.unsaved() && self.position(id).is_some_and(|at| self.story.unsaved(at))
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
            true => (icons::WARN, "Timeline changed on disk", colors.external),
            false => (icons::ERROR, "Timeline not saved", colors.invalid),
        };
        self.not_saved()
            .then_some(crate::design::Status { icon, word, color })
    }

    pub fn rail_word(&self) -> &'static str {
        match self.conflict() {
            true => "Timeline changed",
            false => "Timeline not saved",
        }
    }

    pub fn unreadable(&self) -> Option<&str> {
        match &self.read {
            FileRead::Read => None,
            FileRead::Unreadable(why) | FileRead::Unchecked(why) | FileRead::Gone(why) => Some(why),
        }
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
        if self
            .last_check
            .is_none_or(|at| now - at >= CHECK_DISK_EVERY)
        {
            self.last_check = Some(now);
            let now = SystemTime::now();
            self.check_copies(now);
            if !self.unsaved() {
                self.follow(Some(now));
            }
        }
    }

    pub fn read_if_changed(&mut self) -> bool {
        self.check_copies(SystemTime::now());
        self.follow(None);
        let missed = matches!(self.read, FileRead::Unchecked(_) | FileRead::Gone(_));
        !self.conflict() && !(missed && self.unsaved())
    }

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

    #[cfg(any(test, feature = "test-support"))]
    pub fn on_disk(&self) -> Option<Vec<Event>> {
        let text = fs::read_to_string(self.path.as_ref()?).ok()?;
        let read = formats::read_file(&text, Some(&self.session_links));
        Some(read.ok()?.events)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn edited_over_disk(&mut self) {
        self.touch();
        self.edits = Edits::Conflict;
    }
}

/// What the events are.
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

    /// The places whose words changed since `shape_revision` was new, oldest first.
    pub fn words_edited(&self) -> &[usize] {
        &self.words_edited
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

    pub fn run_events(&self) -> RunEvents<'_> {
        RunEvents {
            events: &self.events,
            shape: self.made_shape(),
        }
    }

    pub fn event_names_made(&self) -> Option<Arc<EventNames>> {
        self.names.get(self.shape_revision()).cloned()
    }

    pub fn event_names(&mut self) -> Arc<EventNames> {
        let (revision, shape) = (self.shape_revision(), self.shape());
        let make = || Arc::new(EventNames::new(&self.events, shape.days()));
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
        self.run_events().of_run(run).next().map(|(at, _)| at)
    }

    pub fn run_session(&self, run: Uuid) -> Option<Uuid> {
        self.events[self.run_position(run)?].own_session()
    }

    pub fn knows_run(&self, fact: &RunFact) -> bool {
        let known = |run| self.run_position(run).is_some();
        known(fact.id) || fact.copied_from.is_some_and(known)
    }

    /// The place after the last event of `session`.
    fn session_end(&self, session: Option<Uuid>) -> usize {
        let own = |event: &Event| event.own_session() == session;
        let last = session.and_then(|_| self.events.iter().rposition(own));
        last.map_or(self.events.len(), |last| last + 1)
    }

    pub fn next_order(&self) -> u64 {
        let gone = |event: &&Event| self.position(&event.id).is_none();
        next_order(self.events.iter().chain(self.acted.values().filter(gone)))
    }

    /// The results of the acts on the events of `session`, newest first.
    pub fn acts_in(&self, session: Option<Uuid>) -> impl Iterator<Item = &Act<Self>> {
        self.acts.newest_first().filter(move |act| {
            self.acted
                .get(&act.object)
                .is_some_and(|event| event.is_in(session))
        })
    }

    pub fn act(&self, id: ResultOrder) -> Option<&Act<Self>> {
        self.acts.newest_first().find(|act| act.id == id)
    }

    pub fn suggested_event(&self, source: &RecordedMarker) -> Option<&Event> {
        self.events
            .get(*self.made_shape().markers.get(&source.key)?)
    }
}

/// Changes of the events.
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
        for (at, &day) in shape.days().iter().enumerate() {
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

    /// Change an event as typed: its last act ends, and no Undo is kept.
    pub fn edit_event(&mut self, id: &str, edit: impl FnOnce(&mut Event)) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let before = self.events[at].clone();
        edit(&mut self.events[at]);
        let after = &self.events[at];
        if *after == before {
            return true;
        }
        let mut other = after.clone();
        other.title.clone_from(&before.title);
        other.place.clone_from(&before.place);
        other.notes.clone_from(&before.notes);
        other.result.clone_from(&before.result);
        if other != before {
            self.touch();
            return true;
        }
        if before.title != after.title {
            self.names.forget();
        }
        self.any.revise(Self::next);
        if self.words_edited.last() != Some(&at) {
            self.words_edited.push(at);
        }
        self.story.edit(at, after, &self.session_links);
        self.acts.changed(id);
        self.noted_edit();
        let day = self.made_shape().days[at];
        self.follow_link_title(at, day);
        true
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

    /// Keep the result of an act on `event`. Its Undo reads the file again first.
    fn done(
        &mut self,
        event: Event,
        words: String,
        label: String,
        undo: impl Fn(&mut Self) -> Result<(), &'static str> + 'static,
    ) {
        let id = event.id.clone();
        self.acted.insert(id.clone(), event);
        self.acts
            .done(id.clone(), words, format!("Undo {label}"), move |book| {
                if !book.read_if_changed() || book.unreadable().is_some() {
                    return Err(FILE_CHANGED.into());
                }
                undo(book)?;
                book.touch();
                book.undone = Some(id.clone());
                Ok(())
            });
    }

    /// Change event `at` as one act.
    pub(crate) fn change(
        &mut self,
        at: usize,
        words: impl Into<String>,
        label: impl Into<String>,
        change: impl FnOnce(&mut Event),
    ) {
        let before = self.story.piece(at).clone();
        change(&mut self.events[at]);
        self.touch();
        let after = self.story.piece(at).clone();
        let undo = move |book: &mut Self| {
            let at = book.position(&after.event.id);
            let at = at.filter(|&at| *book.story.piece(at) == after);
            let at = at.ok_or(EVENT_CHANGED)?;
            book.events[at] = before.event.clone();
            book.story.set(at, before.clone());
            Ok(())
        };
        self.done(self.events[at].clone(), words.into(), label.into(), undo);
    }

    pub fn undo(&mut self, id: ResultOrder) -> bool {
        acts::undo(self, |book| &mut book.acts, id);
        self.act(id).is_none()
    }

    pub fn set_kind(&mut self, id: &str, kind: Kind) {
        if let Some(at) = self.position(id)
            && let event = &self.events[at]
            && event.run.is_none()
            && event.kind != kind
        {
            let words = format!("Changed “{}” to {}.", self.label(at), kind.word());
            self.change(at, words, "change Kind", |event| event.kind = kind);
        }
    }

    pub fn set_session(&mut self, id: &str, session: Option<Uuid>) {
        if let Some(at) = self.position(id)
            && self.events[at].own_session() != session
        {
            let words = format!("Changed Session for “{}”.", self.label(at));
            self.change(at, words, "change Session", |event| {
                event.set_own_session(session)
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

    /// Whether a long rest counts for the starting HP of its session.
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
        let order = match event.starting_hp_order() {
            0 if restores => self.next_order(),
            _ => event.hp_order,
        };
        let words = match restores {
            true => "This long rest counts for starting HP in its session.",
            false => "This long rest no longer counts for starting HP.",
        };
        self.change(at, words, "change starting HP", |event| {
            event.restores = restores;
            event.hp_order = order;
        });
    }

    fn label(&self, at: usize) -> String {
        self.events[at].label(self.made_shape().days[at])
    }

    pub fn start_clock(&mut self, session: Option<Uuid>) -> Option<String> {
        (!self.events.is_empty() && self.made_shape().now.is_none())
            .then(|| self.add_at(0, Event::new(new_id(), Kind::Day, session)))
    }

    pub fn add(&mut self, kind: Kind, session: Option<Uuid>) -> String {
        let event = Event::new(new_id(), kind, session);
        self.add_at(self.session_end(session), event)
    }

    pub fn rest_after_fight(&mut self, id: &str, session: Option<Uuid>) -> Option<String> {
        let at = self.position(id)?;
        self.events[at].run?;
        Some(self.add_at(at + 1, Event::new(new_id(), Kind::LongRest, session)))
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
        let at = self.position(id)?;
        let after = self.story.piece(at).clone();
        let (event, label) = (after.event.clone(), self.label(at));
        let session = event.own_session();
        let restores = (event.restores && session.is_some())
            .then(|| fights_that_keep_hp(&self.events, session, saved_runs));
        let words = added_message(&label, to, restores);
        self.done(event, words, format!("add {label}"), move |book| {
            let at = book.position(&after.event.id);
            let at = at.filter(|&at| *book.story.piece(at) == after);
            let at = at.ok_or(EVENT_CHANGED)?;
            book.story.remove(at, true);
            book.events.remove(at);
            Ok(())
        });
        self.acts.of(id).map(|act| act.id)
    }

    pub fn add_marker(&mut self, source: &RecordedMarker, to: Option<&str>) -> bool {
        if self.suggested_event(source).is_some() {
            return false;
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
        let id = self.add_at(self.session_end(session), event);
        self.record_added(&id, to, SavedRuns::none()).is_some()
    }

    fn place_of(&self, at: usize) -> Place {
        match at.checked_sub(1) {
            Some(before) => Place::After(self.events[before].id.clone()),
            None => Place::Start,
        }
    }

    fn move_to(&mut self, at: usize, place: &Place) -> Result<usize, &'static str> {
        let to = match place {
            Place::Start => 0,
            Place::After(after) if *after == self.events[at].id => {
                return Err("An event cannot go after itself. Nothing moved.");
            }
            Place::After(after) => {
                let gone = "That event is no longer in the timeline. Nothing moved.";
                let before = self.position(after).ok_or(gone)?;
                if before < at { before + 1 } else { before }
            }
        };
        let event = self.events.remove(at);
        self.events.insert(to, event);
        self.story.place(at, to);
        Ok(to)
    }

    pub fn place(&mut self, id: &str, place: &Place) -> Result<(), &'static str> {
        let gone = "This event is no longer in the timeline. Nothing moved.";
        let from = self.position(id).ok_or(gone)?;
        let (label, before) = (self.label(from), self.place_of(from));
        let to = self.move_to(from, place)?;
        if to == from {
            return Ok(());
        }
        self.touch();
        let (now, id) = (self.place_of(to), id.to_owned());
        let way = if to < from { "up" } else { "down" };
        let words = format!("Moved “{label}” {way}.");
        let event = self.events[to].clone();
        self.done(event, words, format!("move {label}"), move |book| {
            let at = book.position(&id).filter(|&at| book.place_of(at) == now);
            let at = at.ok_or("The order of the events changed since, so nothing was undone.")?;
            book.move_to(at, &before).map(drop)
        });
        Ok(())
    }

    /// Delete an event. `notes`: the session notes that link to it.
    pub fn remove(&mut self, id: &str, notes: &[String]) {
        let Some(at) = self.position(id) else {
            return;
        };
        let label = self.label(at);
        let event = self.events.remove(at);
        let removed = self.story.remove(at, false);
        self.touch();
        let facts = match event.run {
            Some(_) => event.result.clone(),
            None => event.facts(&event.result, false),
        };
        let mut words = match facts.trim() {
            "" => format!("Deleted “{label}”."),
            facts => format!("Deleted “{label}” ({facts})."),
        };
        if !notes.is_empty() {
            words.push_str(&format!(
                " These notes still link to it: {}.",
                notes.join(", ")
            ));
        }
        self.done(event, words, format!("delete {label}"), move |book| {
            let event = &removed.piece.event;
            let known = event
                .run
                .is_some_and(|run| book.run_position(run).is_some());
            if known || book.position(&event.id).is_some() {
                return Err(EVENT_CHANGED);
            }
            let at = book.story.put_back(&removed);
            book.events.insert(at, event.clone());
            Ok(())
        });
    }
}

/// The fights that Splat records by itself.
impl Book {
    pub fn leave_journey(&mut self, run: Uuid) {
        let Some(from) = self.run_position(run) else {
            return;
        };
        let session = self.events[from].own_session();
        let last = self.session_end(session) - 1;
        self.events[from].within = None;
        let event = self.events.remove(from);
        self.events.insert(last, event);
        self.story.place(from, last);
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
        if self.unreadable().is_none() {
            self.apply_run(&update);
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

    fn apply_run(&mut self, update: &RunUpdate) {
        let RunUpdate {
            fact,
            session,
            played,
            road,
        } = update;
        let session = *session;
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
        let result = match &fact.state {
            RunState::Setup => {
                let Some(index) = index else {
                    return;
                };
                let event = &mut self.events[index];
                let mut plain = new_event(event.id.clone());
                plain.result.clone_from(&event.result);
                plain.played_order = event.played_order;
                plain.within.clone_from(&event.within);
                if *event == plain {
                    self.story.remove(index, true);
                    self.events.remove(index);
                    self.touch();
                } else if !event.result.is_empty() {
                    event.result.clear();
                    self.touch();
                }
                return;
            }
            RunState::Running => format!("Round {}", fact.round),
            RunState::Ended(outcome) if outcome.trim().is_empty() => {
                format!("Ended in round {}", fact.round)
            }
            RunState::Ended(outcome) => format!("{outcome}, round {}", fact.round),
        };
        let next = self.next_order();
        if let Some(index) = index {
            let event = &mut self.events[index];
            let same = event.result == result;
            event.result = result;
            if *played && event.record_play(session, next) || !same {
                self.touch();
            }
            return;
        }
        let mut event = new_event(new_id());
        event.result = result;
        event.played_order = next;
        let on_road = road.as_ref().and_then(|within| {
            event.within = Some(within.clone());
            self.journey_place(within)
        });
        if on_road.is_none() {
            event.within = None;
        }
        self.add_at(on_road.unwrap_or_else(|| self.session_end(session)), event);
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
    fn a_conflict_draft_survives_a_restart_and_overwrite_needs_a_fresh_comparison() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = book(dir.path());
        let road = book.add(Kind::Travel, None);
        book.save();
        let path = dir.path().join(FILE);
        let saved = fs::read(&path).unwrap();
        let notes = "Copied: Round 2 %% splat order=1 %% and the words after it.";
        book.edit_event(&road, |event| {
            event.title = "*Road*".into();
            event.notes = notes.into();
        });
        book.save();
        assert_eq!(fs::read(&path).unwrap(), saved, "the file cannot hold them");
        let mut drafts = splat_content::recovery::Drafts::new(Some(Uuid::from_u128(9)));
        book.recover(&mut drafts);
        drafts.restart();
        let mut book = self::book(dir.path());
        book.recover(&mut drafts);
        assert_eq!(book.events[0].title, "*Road*");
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
        drafts.restart();
        let mut again = self::book(moved.path());
        again.recover(&mut drafts);
        assert!(!again.unsaved());
        assert!(drafts.is_empty());
    }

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
        use crate::encounter_run::{SavedRunInfo, Standing};
        use crate::saved_runs::SavedRuns;

        let live = fact(RunState::Running);
        event.run = Some(live.id);
        event.result = "Round 1".into();
        let mut book = Book::default();
        let paused = SavedRunInfo {
            id: event.run,
            round: 5,
            ..SavedRunInfo::fixture("bridge.json", "Bridge", Standing::Unfinished)
        };
        let ended = SavedRunInfo {
            path: "other.json".into(),
            standing: Standing::Ended,
            outcome: "Held the bridge, round 1".into(),
            ..paused.clone()
        };
        let saved = SavedRuns::new(vec![paused.clone()]);
        let copies = SavedRuns::new(vec![ended.clone(), paused]);
        let summary =
            |book: &Book, runs: &SavedRuns| book.fight_status(&event, runs).summary(false);
        assert_eq!(summary(&book, &saved), "Round 5 · Paused");
        assert_eq!(summary(&book, &copies), "Round 1");
        assert_eq!(summary(&book, SavedRuns::none()), "Round 1");
        let result = summary(&book, &SavedRuns::new(vec![ended.clone()]));
        assert_eq!(result, "Held the bridge, round 1 · Round 5");
        assert!(event.summary_with_result(None, &result).contains(&result));
        let unnamed = SavedRuns::new(vec![SavedRunInfo {
            outcome: String::new(),
            ..ended
        }]);
        assert_eq!(summary(&book, &unnamed), "Ended · Round 5");
        assert_eq!(book.fight_status(&event, &unnamed).summary(true), "Round 5");
        book.open_fight = Some(RunFact { round: 6, ..live });
        assert_eq!(summary(&book, &saved), "Round 6");
        assert_eq!(summary(&book, &copies), "Round 6");
        assert!(event.summary(None).contains("Round 1"));
        assert!(
            formats::render(std::slice::from_ref(&event), &BTreeMap::new()).contains("Round 1")
        );
        book.open_fight = None;
        event.result = "A custom result".into();
        assert_eq!(
            book.fight_status(&event, SavedRuns::none()).summary(false),
            "A custom result"
        );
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
        let marker = "timeline_version: 3";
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

        let running = fact(RunState::Running);
        book.record_change(None, &running, None, None);
        assert_eq!(book.events.len(), 1);
        book.record_change(Some(&running), &ended, None, None);
        assert!(book.events[0].result.starts_with("Party won"));
        let event = book.events[0].clone();
        book.record_change(Some(&ended), &loot, today, None);
        assert_eq!(book.events[0], event, "the fight stays in its own session");

        let copy = RunFact {
            id: Uuid::new_v4(),
            ..ended.clone()
        };
        book.record_change(Some(&ended), &copy, None, None);
        assert_eq!(book.events.len(), 2);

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
        event.played_order = 1;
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
            assert_eq!(
                after,
                before.replace(&format!("Round {}", round - 1), &format!("Round {round}"))
            );
            assert_eq!(after.matches("%% splat ").count(), 1);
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

        let run = |standing, round, label: &str| SavedRunInfo {
            id: Some(id),
            label: label.into(),
            round,
            ..SavedRunInfo::fixture("bridge.json", "Bridge Ambush", standing)
        };
        let paused = run(Standing::Unfinished, 2, "Round 2 · Paused");
        let running = run(Standing::Unfinished, 3, "Round 3");
        let ended = run(Standing::Ended, 1, "Ended · Round 1");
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
        let check = |name: &str, session, disk, live, expected: &[&str]| {
            let disk = SavedRuns::new(disk);
            let runs = RunsNow::new(live, &disk).as_they_stand();
            let names = fights_that_keep_hp(std::slice::from_ref(&fight), session, &runs);
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            assert_eq!(names.as_slice(), expected, "{name}");
        };
        check("no saved run", owner, vec![], None, no_fights);
        check("wrong run ID", owner, vec![wrong_id], None, no_fights);
        for label in [
            "Setup · Paused",
            "Copy 2 · Setup · Paused",
            "Changed on disk · Setup · Paused",
        ] {
            let setup = run(Standing::Unfinished, 0, label);
            check(label, owner, vec![setup], None, no_fights);
        }
        for (name, session, expected) in [
            ("paused in owner", owner, keeps_hp),
            ("paused in continued session", continued, keeps_hp),
            ("paused elsewhere", elsewhere, no_fights),
        ] {
            check(name, session, vec![paused.clone()], None, expected);
        }
        check("ended", owner, vec![ended.clone()], None, no_fights);
        check("live only", owner, vec![], Some(running.clone()), keeps_hp);
        for (name, saved, live, expected) in [
            ("live did end", paused, ended.clone(), no_fights),
            ("live resumed", ended.clone(), running, keeps_hp),
            ("live ended with a paused copy", other_copy, ended, keeps_hp),
        ] {
            check(name, owner, vec![saved], Some(live), expected);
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
        assert_eq!(
            days(&[(Day, ""), (Travel, "1 day"), (Day, "")]),
            (vec![1, 1, 3], Some(2880))
        );
        assert_eq!(days(&[(Day, ""), (LongRest, ""), (Day, "")]).0, [1, 1, 2]);
        assert_eq!(
            days(&[(Day, ""), (Travel, "30 hours"), (Day, "")]).0,
            [1, 1, 3]
        );
        assert_eq!(days(&[(Day, ""), (ShortRest, "")]).1, Some(60));
        assert_eq!(days(&[(Day, ""), (LongRest, "2 hours")]).1, Some(120));
        assert_eq!(days(&[(Day, ""), (Encounter, "")]).1, Some(0));
        assert_eq!(clock_words(1500), "Day 2, 01:00");
        assert_eq!(clock_words(0), "Day 1, 00:00");
        assert_eq!(clock_words(10), "Day 1, 00:10");
        assert_eq!(clock_words(DAY - 1), "Day 1, 23:59");
        assert_eq!(clock_words(DAY), "Day 2, 00:00");
    }

    #[test]
    fn a_length_the_clock_cannot_read_says_so() {
        assert!(event(Kind::Travel, "a few hours").time_not_read());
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
        let outside = "---\ntimeline_version: 3\n---\n";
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
        let path = dir.path().join(FILE);
        book.save_pending();
        book.save();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            outside,
            "Undo reload must not write"
        );
        assert!(book.conflict());

        let mut other = self::book(dir.path());
        let road = other.add(Kind::Travel, None);
        other.save();
        let with_road = fs::read(&path).unwrap();
        book.reload_keeping_undo();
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

        fs::write(&path, "not a timeline").unwrap();
        book.reload_keeping_undo();
        assert!(book.conflict() && book.dropped().is_none());
        assert_eq!(book.events, recovered.events);
        fs::write(&path, &with_road).unwrap();
        book.reload_keeping_undo();
        assert_eq!(book.dropped(), Some(2));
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
    fn a_wrong_version_or_missing_play_order_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        let run = Uuid::from_u128(7);
        for (version, reason) in [
            (2, "Unsupported timeline version (expected 3)."),
            (
                3,
                "Give fight “Ford” a positive order in its Splat comment.",
            ),
        ] {
            let text = format!(
                "---\ntimeline_version: {version}\n---\n- Fight: **Ford** ^ford\n  - Result: Round 2 %% splat order=3 %%\n  %% splat run={run} %%\n"
            );
            assert_eq!(parse(&text).unwrap_err(), reason);
            fs::write(&path, &text).unwrap();
            let book = book(dir.path());
            assert!(book.events.is_empty());
            assert!(book.unreadable().unwrap().contains(reason));
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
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
        let text = fs::read_to_string(&path).unwrap().replace(
            &format!("- Short rest ^{rest}\n"),
            &format!("- Short rest ^{rest}\n  - Place: The ford\n"),
        );
        fs::write(&path, &text).unwrap();
        book.read_if_changed();
        let before = fs::read_to_string(&path).unwrap();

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
        let again = self::book(dir.path());
        assert_eq!(again.events, book.events);
        assert_eq!(clock(&again.events)[2], Some(DAY));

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
    }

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
        book.record_run(&run, later, false);
        assert!(book.events[0].sessions().eq([first]));
        assert_eq!(party_state(&book.events, later), PartyState::default());
        book.record_run(&run, later, true);
        assert!(book.events[0].sessions().eq([first, later]));
        assert_eq!(book.events[0].own_session(), first);
        book.save();
        book.reload();
        assert_eq!(book.shape().of_session(later), &[0]);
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
        book.record_run(&bridge, session, false);
        assert_eq!(order(&book), vec![bridge.id, shrine.id]);
        bridge.steps += 1;
        book.record_run(&bridge, session, true);
        assert_eq!(order(&book), vec![shrine.id, bridge.id]);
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
        book.add(Kind::Travel, Some(Uuid::from_u128(1)));
        assert_eq!(book.removed(), Some("Long rest"));
        assert_eq!(
            crate::timeline::press_footer_undo(&mut book, crate::timeline::TestUndo::Remove),
            Some(rest.clone())
        );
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
        assert_eq!(book.events[1].result, "Round 3");
        assert!(fs::read_to_string(&path).unwrap().contains("Round 3"));
        assert!(!book.not_saved());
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
        book.poll(&StateContext::new());
        assert!(book.gone(), "the next look is after the pause");
        book.last_check = None;
        book.poll(&StateContext::new());
        assert!(book.unreadable().is_none());
        assert_eq!(book.events[1].result, "Round 4");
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

        let text =
            "---\ntimeline_version: 3\n---\n\n- Encounter: **Bridge** ^t-a\n  - Restores: maybe\n";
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
        let added = book.add_long_rest(played);
        assert!(party_state(&book.events, session).rested);
        book.remove(&added);
        assert_eq!(party_state(&book.events, session), before);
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
        events.push(event(Kind::LongRest, None, false));
        assert_eq!(party_state(&events, session).fights.len(), 1);
        events.push(event(Kind::LongRest, None, true));
        let rested = party_state(&events, session);
        assert!(rested.rested && rested.fights.is_empty());
        let second = Uuid::new_v4();
        events.push(event(Kind::Encounter, Some(second), false));
        let state = party_state(&events, session);
        assert!(state.rested);
        assert_eq!(state.fights[0].0, second);
        let later = Some(Uuid::new_v4());
        assert_eq!(party_state(&events, later), PartyState::default());
        events.last_mut().unwrap().record_play(later, 1);
        assert_eq!(party_state(&events, later).fights[0].0, second);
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
        book.place_with_undo(&second, &Place::After(third.clone()))
            .unwrap();
        let order = |book: &Book| -> Vec<String> {
            book.events.iter().map(|event| event.id.clone()).collect()
        };
        assert_eq!(order(&book), [first.clone(), third.clone(), second.clone()]);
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
        let added = book.add(Kind::Event, None);
        book.record_added(&added);
        book.place_with_undo(&added, &Place::Start).unwrap();
        assert!(
            book.added_shown().is_none() && book.placed_shown().count() == 1,
            "one act for the event: its move"
        );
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

        let text = "---\ntimeline_version: 3\n---\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Notes: Hold the bridge.\n\n- Event: **Ferry** ^t-ferry\n\n- Event: **Mill** ^t-mill\n";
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
