//! Timeline events, the campaign clock, and the order in which events were played.
pub mod formats;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const FILE: &str = "Timeline.md";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Day,
    Encounter,
    ShortRest,
    LongRest,
    Travel,
    Event,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Day,
        Self::Encounter,
        Self::LongRest,
        Self::ShortRest,
        Self::Travel,
        Self::Event,
    ];

    /// The name in files and in transcript markers.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Encounter => "encounter",
            Self::ShortRest => "short_rest",
            Self::LongRest => "long_rest",
            Self::Travel => "travel",
            Self::Event => "event",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Encounter => "Fight",
            Self::ShortRest => "Short rest",
            Self::LongRest => "Long rest",
            Self::Travel => "Travel",
            Self::Event => "Major event",
        }
    }
}

fn is_zero(number: &u64) -> bool {
    *number == 0
}

fn is_empty(text: &str) -> bool {
    text.is_empty()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub duration: String,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub place: String,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub notes: String,
    /// What the encounter run recorded. Splat keeps this up to date, not the DM.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub result: String,
    /// The session the event was planned or first played in. It is private: a question "is
    /// this event in that session" goes through [`Event::is_in`], which also counts a fight
    /// that went on in a later session. [`Event::own_session`] reads it for the few questions
    /// that are about the first session only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Uuid>,
    /// The original recording suggestion, independent of edits to this event.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub marker: String,
    /// The DM said this long rest brought everyone back to full. It records their ruling.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restores: bool,
    /// Every later session where the DM played this fight.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    continued_in: BTreeSet<Uuid>,
    /// When this was last played, among the others. Zero is before any of them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub played_order: u64,
    /// An explicit starting HP ruling on a historical rest. It can follow a fight
    /// without being a live action that prevents that fight from continuing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hp_order: u64,
    /// A journey's encounter checks roll on the marked table with this key. An empty key holds
    /// the checks while no table is chosen; none means the DM never asked for checks here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_table: Option<String>,
    /// The journey's rolled encounter checks, in the file's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
    /// A fight begun from a journey's check is played inside that journey, at that check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<Within>,
    #[serde(flatten)]
    pub extra: serde_yaml_ng::Mapping,
}

/// The only fields that moving a fight changes. Keep even a continuation that also
/// names the first session, which `Event::sessions` would leave out.
pub struct RunSessions {
    session: Option<Uuid>,
    continued_in: BTreeSet<Uuid>,
}

/// Where a fight inside a journey is played: the journey's event and the check's offset from
/// its start, in hours. The clock puts the fight there; the journey keeps its length.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Within {
    pub journey: String,
    pub at: u64,
}

/// One rolled encounter check of a journey: `- Check at 24h: "16 · [[Wolf Pack]] pick up the
/// trail."`. It belongs to its offset from the journey's start, never to a day's name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    /// The line's label as the file has it. `Clear` finds the line by it.
    pub label: String,
    /// Hours from the journey's start, when the label can be read.
    pub at: Option<u64>,
    /// The result as the file holds it, unquoted: the number, `·`, and the row's words.
    pub words: String,
}

impl Check {
    pub fn new(at: u64, words: String) -> Self {
        Self {
            label: format!("Check at {at}h"),
            at: Some(at),
            words,
        }
    }

    /// A label from the file: `Check at 24h`, in any case. Its offset, when it can be read.
    pub fn read(label: &str, words: String) -> Option<Self> {
        let rest = label.to_lowercase();
        let offset = rest.strip_prefix("check at ")?;
        Some(Self {
            label: label.to_owned(),
            at: offset
                .trim()
                .strip_suffix('h')
                .and_then(|h| h.trim().parse().ok()),
            words,
        })
    }
}

/// What a heading or a link stores for an event: its kind, its id and its title exactly as the
/// DM or the plan wrote it. The file's writer and the link writer take this, never an
/// [`Event`], so they cannot reach the shown [`Event::label`], which drops a title that only says
/// the kind (a day titled `Day` must stay `## Day 1: Day` in the file, or the next save would
/// read it back with no title).
// Its fields are private: outside `timeline` the only way to get one is `Stored::of(&Event)`, so
// no caller can build it from a shown label (a doc test cannot name it: `timeline` is private).
#[derive(Clone, Copy)]
pub struct Stored<'a> {
    kind: Kind,
    id: &'a str,
    title: &'a str,
}

impl<'a> Stored<'a> {
    pub fn of(event: &'a Event) -> Self {
        Self {
            kind: event.kind,
            id: &event.id,
            title: &event.title,
        }
    }

    /// The stored name: a day's number, then the title exactly, when it has one.
    pub fn name(self, day: u64) -> String {
        match (self.kind, self.title.trim()) {
            (Kind::Day, "") => format!("Day {day}"),
            (Kind::Day, title) => format!("Day {day}: {title}"),
            (kind, "") => kind.word().to_owned(),
            (_, title) => title.to_owned(),
        }
    }
}

impl Event {
    /// A new event with no title and no fields yet, in its own session.
    pub fn new(id: String, kind: Kind, session: Option<Uuid>) -> Self {
        Self {
            id,
            kind,
            title: String::new(),
            duration: String::new(),
            place: String::new(),
            notes: String::new(),
            result: String::new(),
            session,
            run: None,
            marker: String::new(),
            restores: false,
            continued_in: BTreeSet::new(),
            played_order: 0,
            hp_order: 0,
            checks_table: None,
            checks: Vec::new(),
            within: None,
            extra: Default::default(),
        }
    }

    /// The session the event was planned or first played in, never a later one it went on in.
    /// To ask whether the event is in a session, use [`Event::is_in`].
    pub fn own_session(&self) -> Option<Uuid> {
        self.session
    }

    /// Fights and live rests also set starting HP. A historical ruling has a
    /// place in this order alone, independent of the order of events on the page.
    pub fn starting_hp_order(&self) -> u64 {
        if self.kind == Kind::LongRest && self.run.is_none() && self.played_order == 0 {
            self.hp_order
        } else {
            self.played_order
        }
    }

    /// Give the event its own session (a new event, or a move to another session).
    pub fn set_own_session(&mut self, session: Option<Uuid>) {
        self.session = session;
    }

    /// The plan's “Move it here” moves the whole fight, including any continuations.
    pub fn move_run_to(&mut self, session: Uuid) -> RunSessions {
        RunSessions {
            session: self.session.replace(session),
            continued_in: std::mem::take(&mut self.continued_in),
        }
    }

    /// Undo the move without replacing any of the fight's other fields.
    pub fn restore_run_sessions(&mut self, previous: RunSessions) {
        self.session = previous.session;
        self.continued_in = previous.continued_in;
    }

    /// Each membership once, even if the DM changes the first session to a later one.
    /// An event without a first session stays in the unassigned group too.
    pub fn sessions(&self) -> impl Iterator<Item = Option<Uuid>> + '_ {
        std::iter::once(self.session).chain(
            self.continued_in
                .iter()
                .copied()
                .map(Some)
                .filter(|id| *id != self.session),
        )
    }

    /// Does this event belong to this session, or go on in it?
    pub fn is_in(&self, session: Option<Uuid>) -> bool {
        self.sessions().any(|id| id == session)
    }

    /// Record a fight played again. An already latest fight keeps its place.
    pub fn record_play(&mut self, session: Option<Uuid>, next_order: u64) -> bool {
        let added =
            session != self.session && session.is_some_and(|id| self.continued_in.insert(id));
        // Zero is from a file older than this order, and is never the latest.
        let changed_order =
            self.played_order == 0 || self.played_order.saturating_add(1) != next_order;
        if changed_order {
            self.played_order = next_order;
        }
        added || changed_order
    }

    /// The event's own name: its title, unless that is empty or only says its kind.
    /// Every place that shows the
    /// kind beside the name asks this one question, so no line says the kind twice (round 28
    /// FL8, FN3, FH7).
    pub fn own_title(&self) -> Option<&str> {
        let title = self.title.trim();
        (!title.is_empty() && !title.eq_ignore_ascii_case(self.kind.word())).then_some(title)
    }

    /// The name people read on screen. A day has its number, and it can also have a name. It
    /// drops a title that only says the kind, so it is never written to a file or a link: the
    /// writers take [`Stored`], which holds the title exactly and has no shown label.
    pub fn label(&self, day: u64) -> String {
        match (self.kind, self.own_title()) {
            (Kind::Day, None) => format!("Day {day}"),
            (Kind::Day, Some(title)) => format!("Day {day}: {title}"),
            (kind, None) => kind.word().to_owned(),
            (_, Some(title)) => title.to_owned(),
        }
    }

    /// How far this event moves the campaign's clock, in minutes.
    pub fn minutes(&self) -> u64 {
        match (self.kind, self.duration.trim()) {
            (Kind::Day, _) => 0,
            (Kind::LongRest, "") => 8 * HOUR,
            (Kind::ShortRest, "") => HOUR,
            (_, text) => read_duration(text).unwrap_or(0),
        }
    }

    /// The DM wrote a length that Splat cannot count, so the clock did not move.
    pub fn time_not_read(&self) -> bool {
        let text = self.duration.trim();
        self.kind != Kind::Day && !text.is_empty() && read_duration(text).is_none()
    }
}

/// What the party's state comes from in one session, as far as the timeline can say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartyState {
    pub rest_order: u64,
    /// A long rest the DM marked brought everyone back.
    pub rested: bool,
    /// The fights since then, oldest first: each run, and its name. A player not in the last
    /// fight stands where an earlier one left them.
    pub fights: Vec<(Uuid, String)>,
}

/// One session's events in order. A marked rest wipes out what came before it.
/// What `party_state` reads of one event: a fight's run, name and play order, or a rest's
/// kind, ruling and order. The carry follows an edit of an event only when this changed
/// (`WordEdit::carry`); it reads no notes, place or result.
#[derive(Debug, PartialEq, Eq)]
pub enum CarryInput<'a> {
    Fight {
        run: Uuid,
        title: &'a str,
        kind: Kind,
        played_order: u64,
    },
    Other {
        kind: Kind,
        restores: bool,
        played_order: u64,
    },
}

impl<'a> CarryInput<'a> {
    pub fn of(event: &'a Event) -> Self {
        match event.run {
            // A fight's name is its label: its title and kind (`Event::label`).
            Some(run) => Self::Fight {
                run,
                title: &event.title,
                kind: event.kind,
                played_order: event.played_order,
            },
            None => Self::Other {
                kind: event.kind,
                restores: event.restores,
                played_order: event.starting_hp_order(),
            },
        }
    }
}

pub fn party_state(events: &[Event], session: Option<Uuid>) -> PartyState {
    let mut state = PartyState::default();
    if session.is_none() {
        return state;
    }
    let days = day_numbers(events);
    // In the order they were played. A fight resumed late is the latest word on the party,
    // wherever the story puts it. The sort keeps list order among events that have no order.
    let mut played: Vec<(&Event, u64)> = events
        .iter()
        .zip(days)
        .filter(|(event, _)| event.is_in(session))
        .collect();
    played.sort_by_key(|(event, _)| event.starting_hp_order());
    for (event, day) in played {
        if let Some(run) = event.run {
            state.fights.push((run, event.label(day)));
        } else if event.kind == Kind::LongRest && event.restores {
            state = PartyState {
                rest_order: event.starting_hp_order(),
                rested: true,
                fights: Vec::new(),
            };
        }
    }
    state
}

/// What a run tells the timeline. A new value of this means something changed.
#[derive(Clone, Debug, PartialEq)]
pub struct RunFact {
    pub id: Uuid,
    pub copied_from: Option<Uuid>,
    pub name: String,
    pub round: u64,
    pub state: RunState,
    /// How many steps the DM has taken since this run opened. It only grows while it stays open.
    pub steps: usize,
}

impl RunFact {
    /// Whether the DM played this run after `old`. A run just opened has only been opened,
    /// even when it opens over its own older copy.
    pub fn played_since(&self, old: &RunFact) -> bool {
        self.id == old.id && self.steps > old.steps
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunState {
    Setup,
    Running,
    Ended(String),
}

pub const HOUR: u64 = 60;
pub const DAY: u64 = 24 * HOUR;
const MONTH: u64 = 30 * DAY;
const YEAR: u64 = 12 * MONTH;

/// A length in the closed form the clock can count, in minutes: `3 days`, `an hour`.
pub fn read_duration(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let number = match words.next()?.to_lowercase().as_str() {
        "a" | "an" => 1.0,
        // Round 26 FD7: `half a day` and `half an hour` are lengths a DM writes.
        "half" => match words.next()?.to_lowercase().as_str() {
            "a" | "an" => 0.5,
            _ => return None,
        },
        number => number.parse::<f64>().ok()?,
    };
    let unit = match words.next()?.to_lowercase().trim_end_matches('s') {
        "minute" => 1,
        "hour" => HOUR,
        "day" => DAY,
        "week" => 7 * DAY,
        "month" => MONTH,
        "year" => YEAR,
        _ => return None,
    };
    if words.next().is_some() || !number.is_finite() || number < 0.0 {
        return None;
    }
    let minutes = number * unit as f64;
    (minutes < u64::MAX as f64 / 2.0).then(|| minutes.round() as u64)
}

/// The campaign's one clock: the minute each event starts, in list order. It is computed and
/// never stored, so moving or removing an event corrects it. `None` means before the first day.
pub fn clock(events: &[Event]) -> Vec<Option<u64>> {
    clock_and_now(events).0
}

/// Each event's start, and the clock after them all.
pub fn clock_and_now(events: &[Event]) -> (Vec<Option<u64>>, Option<u64>) {
    let mut now = None;
    let mut starts: Vec<Option<u64>> = Vec::with_capacity(events.len());
    let mut journeys = std::collections::HashMap::new();
    for event in events {
        if event.kind == Kind::Travel {
            journeys.entry(event.id.as_str()).or_insert(starts.len());
        }
        if let Some(start) = inside_journey(events, &starts, &journeys, event) {
            starts.push(start);
            // The clock after a journey with fights in it is the later of the journey's end
            // and each fight's end, so a long fight never ends after `Now`.
            now = now.max(start.map(|start| start.saturating_add(event.minutes())));
            continue;
        }
        if event.kind == Kind::Day {
            // Always the next boundary, so forgotten durations cannot make the count drift.
            now = Some(now.map_or(0, |minute: u64| minute.saturating_add(DAY - minute % DAY)));
        }
        starts.push(now);
        now = now.map(|minute| minute.saturating_add(event.minutes()));
    }
    (starts, now)
}

/// Whether the journey covers a check at this offset, in hours: before its end, or the one
/// check of a journey whose length the clock cannot read. The checks block, Begin combat and
/// the clock all ask this.
pub fn covers(journey: &Event, at: u64) -> bool {
    journey_offset(journey, at).is_some()
}

fn journey_offset(journey: &Event, at: u64) -> Option<u64> {
    let length = read_duration(journey.duration.trim());
    check_fits(at, 1, length).then(|| at * HOUR)
}

/// Whether a check at this offset is one of the journey's: a whole interval from the start,
/// and before the end.
pub fn check_fits(at: u64, every: u64, length: Option<u64>) -> bool {
    // Compare in hours. A saved offset can be too large to convert to minutes.
    at.is_multiple_of(every) && length.map_or(at == 0, |minutes| at < minutes.div_ceil(HOUR))
}

/// A fight inside a journey starts at its check: while it is a fight that names a journey
/// before it in the list, and that journey still covers the check. Any other event, or a fight
/// whose journey no longer holds it, is an ordinary event in the sequence.
fn inside_journey(
    events: &[Event],
    starts: &[Option<u64>],
    journeys: &std::collections::HashMap<&str, usize>,
    event: &Event,
) -> Option<Option<u64>> {
    let within = event
        .within
        .as_ref()
        .filter(|_| event.kind == Kind::Encounter)?;
    let at = *journeys.get(within.journey.as_str())?;
    let offset = journey_offset(&events[at], within.at)?;
    Some(starts[at].map(|start| start.saturating_add(offset)))
}

/// Round 27 FE10: each fight played at a journey's check, by its ID, with its day on the road in
/// the plan row's words (`Day 2 · Travel`), while its journey is before it and covers the check.
/// One walk, with each journey found by a look-up.
pub fn road_days(events: &[Event]) -> std::collections::HashMap<String, String> {
    let starts = clock(events);
    let mut journeys: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (at, event) in events.iter().enumerate() {
        if event.kind == Kind::Travel {
            journeys.entry(event.id.as_str()).or_insert(at);
        }
    }
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            let within = event.within.as_ref()?;
            let journey = *journeys.get(within.journey.as_str())?;
            Some((event.id.clone(), road_day(events, &starts, index, journey)?))
        })
        .collect()
}

/// The road day of the fight at `fight` (`road_days`), played in the journey at `journey`:
/// none unless it is a fight, the journey is a journey before it that it names, and the journey
/// covers its check. `starts` is the events' clock (`clock`).
pub fn road_day(
    events: &[Event],
    starts: &[Option<u64>],
    fight: usize,
    journey: usize,
) -> Option<String> {
    let event = events.get(fight)?;
    let within = event
        .within
        .as_ref()
        .filter(|_| event.kind == Kind::Encounter)?;
    let road = events.get(journey)?;
    if journey >= fight || road.id != within.journey || road.kind != Kind::Travel {
        return None;
    }
    let minute = starts
        .get(journey)?
        .unwrap_or(0)
        .saturating_add(journey_offset(road, within.at)?);
    Some(format!("Day {} · {}", minute / DAY + 1, road.label(0)))
}

/// The clock after every event, for the page to say where the story is now.
pub fn clock_now(events: &[Event]) -> Option<u64> {
    clock_and_now(events).1
}

/// The Timeline page's words when the file changed on disk under the DM's unsaved edit.
pub const CHANGED_UNDER_DRAFT: &str =
    "Timeline.md changed on disk. Your draft is safe until you choose.";

/// The day the story is on now. Nothing, before the first day.
pub fn day_now(events: &[Event]) -> Option<u64> {
    clock_now(events).map(|minute| minute / DAY + 1)
}

/// A moment on the clock in the words a DM reads: the day, then hours and minutes, so that two
/// events within one hour read apart. Whole hours read the same way (`Day 2, 01:00`).
pub fn clock_words(minute: u64) -> String {
    format!("Day {}, {}", minute / DAY + 1, time_of_day(minute))
}

/// The time under a day heading, on the same clock as the full date.
pub fn time_of_day(minute: u64) -> String {
    let within = minute % DAY;
    format!("{:02}:{:02}", within / HOUR, within % HOUR)
}

/// The day each event falls on, in list order. Zero means before the first day.
pub fn day_numbers(events: &[Event]) -> Vec<u64> {
    clock(events).into_iter().map(day_number).collect()
}

/// The day at an event's start, or zero before the first day.
pub fn day_number(start: Option<u64>) -> u64 {
    start.map_or(0, |minute| minute / DAY + 1)
}

/// A link to one event. Obsidian follows it to the event's block in `Timeline.md`.
pub fn reference_label(event: &Event, day: u64) -> String {
    // A link's words are written into notes and compared with the file's names, so they are
    // the stored name.
    let label: String = Stored::of(event)
        .name(day)
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | '|' | '#' | '^'))
        .collect();
    label.trim().to_owned()
}

pub fn reference(event: &Event, day: u64) -> String {
    format!("[[Timeline#^{}|{}]]", event.id, reference_label(event, day))
}

/// Call `found` with each timeline link in a text: the ID and the label, if it has one.
pub fn each_reference<'a>(
    text: &'a str,
    mut found: impl FnMut(usize, usize, &'a str, Option<&'a str>),
) {
    const START: &str = "[[Timeline#^";
    for (range, inner) in splat_content::content::uses::link_spans(text, START) {
        // The one split of a link's inside: a table's `\|` is a bar, not a letter of the id.
        let inside = splat_content::content::links::Inside::of(inner);
        found(range.start, range.end, inside.target, inside.label);
    }
}

/// The event ids `text` links to, each once: its `[[Timeline#^…]]` links in the order they first
/// appear, then its Markdown block links to the Timeline (`[Rest](Timeline.md#^…)`, read by
/// `links::RelativePath`). The rename writer changes only the first form (`each_reference`).
pub fn referenced_ids(text: &str) -> Vec<String> {
    use splat_content::content::links::RelativePath;
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    let mut found = |id: &str| {
        if seen.insert(id.to_owned()) {
            ids.push(id.to_owned());
        }
    };
    each_reference(text, |_, _, id, _| found(id));
    for destination in splat_content::content::uses::markdown_destinations(text) {
        if let Some(id) = RelativePath::of(&destination)
            .as_ref()
            .and_then(RelativePath::event)
        {
            found(id);
        }
    }
    ids
}

/// An event an LLM found in a transcript. It is only a suggestion until the DM adds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub kind: Kind,
    pub title: String,
    pub at: String,
    pub place: String,
    pub duration: String,
}

impl Marker {
    /// How this marker reads in the Reader.
    pub fn reading_words(&self) -> String {
        let title = if self.title.is_empty() {
            self.kind.word()
        } else {
            &self.title
        };
        format!("**{}: {title}**", self.kind.word())
    }

    /// Which marker this is, across the times a recording's list is read.
    pub fn key(&self, session: Uuid, recording: &str) -> String {
        serde_json::json!([
            session,
            recording,
            self.at,
            self.kind,
            self.title,
            self.place,
            self.duration
        ])
        .to_string()
    }

    /// Older Timeline files only identified a marker by these four fields.
    pub fn legacy_key(&self, recording: &str) -> String {
        format!(
            "{recording} {} {} {}",
            self.at,
            self.kind.wire(),
            self.title
        )
    }
}

const MARKER_START: &str = "<!-- splat:event ";
const MARKER_END: &str = "-->";

fn attribute(text: &str, name: &str) -> String {
    let start = format!("{name}=\"");
    text.match_indices(&start)
        // Not the end of a longer name, such as `format=`.
        .find(|(at, _)| *at == 0 || text[..*at].ends_with(char::is_whitespace))
        .and_then(|(at, _)| {
            let rest = &text[at + start.len()..];
            rest.find('"').map(|end| rest[..end].trim().to_owned())
        })
        .unwrap_or_default()
}

/// Each marker in order, with where it is. One of an unknown kind is left in the text.
fn each_marker(text: &str, mut found: impl FnMut(usize, usize, Marker)) {
    let mut from = 0;
    while let Some(start) = text[from..].find(MARKER_START).map(|at| at + from) {
        let inner = start + MARKER_START.len();
        let Some(end) = text[inner..].find(MARKER_END).map(|at| at + inner) else {
            return;
        };
        let body = &text[inner..end];
        let kind = attribute(body, "kind");
        if let Some(kind) = Kind::ALL.into_iter().find(|known| known.wire() == kind) {
            found(
                start,
                end + MARKER_END.len(),
                Marker {
                    kind,
                    title: attribute(body, "title"),
                    at: attribute(body, "at"),
                    place: attribute(body, "place"),
                    duration: attribute(body, "duration"),
                },
            );
        }
        from = end + MARKER_END.len();
    }
}

pub fn parse_markers(text: &str) -> Vec<Marker> {
    let mut markers = Vec::new();
    each_marker(text, |_, _, marker| markers.push(marker));
    markers
}

/// A marked transcript for the Reader: a comment would not show, so each becomes a line.
pub fn markers_for_reading(text: &str) -> String {
    markers_for_reading_at(text, None).0
}

/// Track a comment by its position among parsed markers. Equal comments can
/// introduce different sentences, so the rendered words cannot identify it.
pub fn markers_for_reading_at(text: &str, wanted: Option<usize>) -> (String, Option<usize>) {
    let mut offset = None;
    let mut index = 0;
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    each_marker(text, |start, end, marker| {
        out.push_str(&text[copied..start]);
        if wanted == Some(index) {
            offset = Some(out.len());
        }
        index += 1;
        // A blank line follows, so that the words stay apart from the marker's line.
        out.push_str(&format!("{}\n", marker.reading_words()));
        copied = end;
    });
    out.push_str(&text[copied..]);
    (out, offset)
}

pub fn parse(text: &str) -> Result<Vec<Event>, String> {
    let (front, _) = crate::note::split_note(text).ok_or("Missing timeline properties.")?;
    let fields: serde_yaml_ng::Value = serde_yaml_ng::from_str(
        front
            .trim()
            .trim_start_matches("---")
            .trim_end_matches("---"),
    )
    .map_err(|e| format!("Invalid YAML: {e}"))?;
    match fields
        .get("timeline_version")
        .and_then(serde_yaml_ng::Value::as_u64)
    {
        Some(2) => {}
        _ => return Err("Unsupported timeline version (expected 2).".into()),
    }
    Ok(formats::parse(text).0)
}

/// What prevents a closed fight from continuing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContinueFault {
    Unreadable,
    MissingEvent,
    LaterPlay,
}

/// The run of the fight played last, by the order of play, or `None` when a long rest came
/// after it in play (even one that restored no HP) or nothing was played. A historical
/// entry can set starting HP without ending the right to continue a live fight.
pub fn last_play(events: &[Event]) -> Option<Uuid> {
    events
        .iter()
        .enumerate()
        .filter(|(_, event)| {
            event.run.is_some() || (event.kind == Kind::LongRest && event.played_order > 0)
        })
        .max_by_key(|(at, event)| (event.played_order, *at))
        .and_then(|(_, event)| event.run)
}

/// Only the last fight played may continue (`last_play`).
pub fn can_continue(events: Option<&[Event]>, run: Uuid) -> Result<(), ContinueFault> {
    let events = events.ok_or(ContinueFault::Unreadable)?;
    if !events.iter().any(|event| event.run == Some(run)) {
        return Err(ContinueFault::MissingEvent);
    }
    if last_play(events) == Some(run) {
        Ok(())
    } else {
        Err(ContinueFault::LaterPlay)
    }
}

/// The next place in the campaign's order of play.
pub fn next_order<'a>(events: impl IntoIterator<Item = &'a Event>) -> u64 {
    events
        .into_iter()
        .map(|event| event.played_order.max(event.hp_order))
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}
