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
    use splat_content::recovery::Drafts;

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
            round: 3,
            state,
            steps: 1,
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
    }

    #[test]
    fn a_conflict_keeps_both_versions_until_the_dm_chooses_and_each_choice_has_an_undo() {
        let campaign = Campaign::new(Some(STORY));
        let mut book = campaign.book();
        let disk = campaign.replace("**Mill**", "**Windmill**");
        book.edit_event("t-ferry", |event| event.notes = "The bell rings.".into());
        book.save();
        assert!(book.conflict(), "a change of another event asks too");
        assert_eq!(campaign.read(), disk);
        let (draft, shown) = book.compared().unwrap();
        assert_eq!(*shown, *disk);

        let mut drafts = Drafts::new(Some(Uuid::from_u128(7)));
        restart(&campaign, &mut book, &mut drafts);
        assert!(book.conflict(), "a restart finds the draft");
        assert_eq!(book.compared().unwrap(), (draft.clone(), shown.clone()));
        let later = campaign.replace("**Windmill**", "**Old mill**");
        book.overwrite(&draft, shown);
        assert_eq!(campaign.read(), later, "not the file that was compared");
        assert!(book.conflict());

        let (draft, shown) = book.compared().unwrap();
        book.overwrite(&draft, shown);
        assert_eq!(campaign.read(), *draft);
        assert!(!book.unsaved());
        assert_eq!(undo(&mut book, WHOLE_FILE), None);
        assert_eq!(campaign.read(), later, "the replaced file is back");
        assert!(book.conflict() && get(&book, "t-ferry").notes == "The bell rings.");

        book.use_disk();
        assert_eq!(get(&book, "t-mill").title, "Old mill");
        assert!(!book.unsaved());
        assert_eq!(undo(&mut book, WHOLE_FILE), None);
        assert_eq!(*book.compared().unwrap().0, *draft);
        assert_eq!(campaign.read(), later, "Undo writes nothing");
        campaign.write("not a timeline");
        book.use_disk();
        assert!(book.conflict(), "the draft is not lost for a broken file");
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
        book.retry_save();
        assert!(campaign.read().contains("Hold the bridge."));
        assert!(campaign.read().contains("Round 3"));
        assert!(!book.unsaved());
    }

    #[test]
    fn a_second_timeline_file_is_named_and_kept() {
        let campaign = Campaign::new(Some(STORY));
        let copy = campaign.0.path().join("Timeline (conflict).md");
        let mut book = campaign.book();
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

    #[test]
    fn a_fight_records_itself_and_keeps_what_the_dm_wrote() {
        let session = Some(Uuid::from_u128(1));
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
        assert_eq!(book.events[4].own_session(), session);
        book.record_run(&fact(RunState::Setup), session, true);
        assert!(book.position(&id).is_none(), "back in setup, unchanged");
        book.record_run(&running, session, true);
        let id = book.events[4].id.clone();
        book.save();
        let before = campaign.read();
        let next = RunFact {
            round: 4,
            ..running.clone()
        };
        book.record_run(&next, session, true);
        book.save();
        assert_eq!(campaign.read(), before.replace("Round 3", "Round 4"));

        campaign.replace("- Event: **Ferry** ^t-ferry\n", "");
        book.record_run(&running, session, true);
        book.save();
        assert!(!book.conflict(), "a round is made again on the new file");
        assert!(book.position("t-ferry").is_none());
        book.edit_event(&id, |event| event.title = "The bridge at dusk".into());
        book.record_run(&ended, session, true);
        assert_eq!(get(&book, &id).title, "The bridge at dusk");
        assert_eq!(get(&book, &id).result, "Party won, round 3");
        book.record_run(&fact(RunState::Setup), session, true);
        assert_eq!(get(&book, &id).result, "", "the DM's words keep the event");
        let copy = RunFact {
            id: Uuid::new_v4(),
            copied_from: Some(running.id),
            ..running.clone()
        };
        book.record_change(Some(&running), &copy, None, None);
        assert_eq!(get(&book, &id).run, Some(copy.id), "a recovered copy");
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
            assert_eq!(
                sessions.map(|s| !party_state(&book.events, s).fights.is_empty()),
                expected
            );
        };
        book.record_run(&run, sessions[1], false);
        check(&mut book, [true, false, false]);
        run.steps += 1;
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
        let order = |book: &Book| -> Vec<Uuid> {
            let state = party_state(&book.events, sessions[2]);
            state.fights.iter().map(|fight| fight.0).collect()
        };
        assert_eq!(order(&book), [run.id, shrine.id]);
        book.record_run(&run, sessions[2], true);
        assert_eq!(order(&book), [shrine.id, run.id], "the last played is last");
        let rest = book.add_long_rest(session);
        assert!(party_state(&book.events, sessions[2]).rested && order(&book).is_empty());
        book.set_restores(&rest, false);
        assert_eq!(order(&book), [shrine.id, run.id]);
        assert_eq!(undo(&mut book, &rest), None);
        assert!(order(&book).is_empty());
        book.remove(&rest, &[]);
        book.record_run(&run, sessions[2], true);
        assert_eq!(undo(&mut book, &rest), None);
        assert_eq!(order(&book), [run.id], "it was played after the rest");
        let unassigned = book.add(Kind::LongRest, None);
        book.set_restores(&unassigned, true);
        assert!(!get(&book, &unassigned).restores);
    }

    #[test]
    fn a_long_rest_names_the_fights_that_keep_their_hp() {
        use crate::encounter_run::{SavedRunInfo, Standing};
        let mut fight = event(Kind::Encounter, "");
        fight.title = "Bridge Ambush".into();
        fight.result = "Round 1".into();
        fight.run = Some(Uuid::from_u128(4));
        fight.set_own_session(Some(Uuid::from_u128(1)));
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
            let runs = SavedRuns::new(vec![saved(standing, round)]);
            for (session, there) in [(1, true), (2, true), (3, false)] {
                let session = Some(Uuid::from_u128(session));
                let names = fights_that_keep_hp(std::slice::from_ref(&fight), session, &runs);
                assert_eq!(names.len(), usize::from(keeps && there), "{summary}");
            }
            assert_eq!(book.fight_status(&fight, &runs).summary(false), summary);
        }
        let none = SavedRuns::none();
        assert_eq!(book.fight_status(&fight, none).summary(false), "Round 1");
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
        let within = mark.place(&book.events, session).unwrap();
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
        assert_eq!(book.shape().starts(), starts);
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
        assert_eq!(mark.place(&book.events, session), Err(checks::ROAD_CHANGED));
        book.leave_journey(running.id);
        assert_eq!(book.shape().starts()[3], Some(2 * DAY + HOUR));
        assert!(!campaign.read().contains("journey="));
    }

    #[test]
    fn the_clock_reads_lengths_and_numbers_days() {
        for (words, minutes) in [
            ("8 hours", Some(480)),
            ("An hour", Some(60)),
            ("1.5 hours", Some(90)),
            ("2 weeks", Some(14 * DAY)),
            ("1 month", Some(30 * DAY)),
            ("1 year", Some(360 * DAY)),
            ("half a day", Some(720)),
            ("Half an hour", Some(30)),
            ("a few hours", None),
            ("", None),
            ("3", None),
            ("-1 day", None),
            ("3 days and a bit", None),
            ("half a day more", None),
        ] {
            assert_eq!(read_duration(words), minutes, "{words}");
        }
        use Kind::{Day, Encounter, LongRest, ShortRest, Travel};
        for (events, days, now) in [
            (
                vec![(Travel, "1 day"), (Day, ""), (Travel, "1 day"), (Day, "")],
                vec![0, 1, 1, 3],
                2 * DAY,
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
            assert_eq!(clock_now(&events), Some(now));
        }
        assert_eq!(clock_words(DAY - 1), "Day 1, 23:59");
        assert_eq!(clock_words(DAY), "Day 2, 00:00");
        for (kind, length, warns) in [
            (Travel, "soon", true),
            (Travel, "", false),
            (Day, "soon", false),
        ] {
            assert_eq!(event(kind, length).time_warning().is_some(), warns);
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
            clock_now(&events),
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
        let after = |id: &str| Place::After(id.to_owned());
        assert!(book.place("t-day", &after("t-day")).is_err());
        assert!(book.place("t-day", &after("gone")).is_err());
        assert!(book.place("gone", &Place::Start).is_err());
        assert!(!book.unsaved(), "a refused move changes nothing");

        // Each act on A, then an edit of B, a sync of C, and the Undo of A.
        type Act = fn(&mut Book);
        let acts: [Act; 4] = [
            |book| {
                book.place("t-fight", &Place::After("t-mill".into()))
                    .unwrap()
            },
            |book| book.remove("t-fight", &["Session 2".into()]),
            |book| book.set_kind("t-fight", Kind::Event),
            |book| book.set_session("t-fight", Some(Uuid::from_u128(4))),
        ];
        for act in acts {
            campaign.write(STORY);
            let mut book = campaign.book();
            act(&mut book);
            book.save();
            assert_ne!(campaign.read(), STORY);
            book.edit_event("t-ferry", |event| event.notes = "The bell rings.".into());
            book.save();
            campaign.replace("**Mill**", "**Windmill**");
            assert_eq!(undo(&mut book, "t-fight"), None);
            assert_eq!(book.undone.take().as_deref(), Some("t-fight"));
            book.save();
            let expected = STORY
                .replace("**Mill**", "**Windmill**")
                .replace("^t-ferry\n", "^t-ferry\n  - Notes: The bell rings.\n");
            assert_eq!(campaign.read(), expected, "the exact words are back");

            act(&mut book);
            if book.position("t-fight").is_some() {
                assert!(book.replace_text("t-fight", |event| &mut event.place, "", "Ford"));
                assert!(book.acts.of("t-fight").is_none(), "an edit ends the Undo");
            }
        }
        assert!(!book.replace_text("t-fight", |event| &mut event.place, "Stale", "New"));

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
    fn undo_refuses_when_the_event_changed_on_disk() {
        let campaign = Campaign::new(None);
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

        campaign.write(STORY);
        let mut book = campaign.book();
        book.remove("t-mill", &["Session 2".into(), "Session 3".into()]);
        let words = &book.acts.of("t-mill").unwrap().words;
        assert!(
            words.ends_with("still link to it: Session 2, Session 3."),
            "{words}"
        );
        book.save();
        campaign.write(STORY);
        undo(&mut book, "t-mill");
        assert_eq!(
            ids(&book),
            ["t-day", "t-fight", "t-ferry", "t-mill"],
            "no second one"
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
        let reading = markers_for_reading(text);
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
        book.set_session(&id, None);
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
        let (best, count) = names.find("Rest", 1);
        assert_eq!((best, count), (vec![names.place(&mill).unwrap()], 2));
    }
}
