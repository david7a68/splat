pub mod formats;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub const FILE: &str = "Timeline.md";
const VERSION: u64 = 3;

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
    #[serde(default, skip_serializing_if = "is_empty")]
    pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Uuid>,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub marker: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restores: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    continued_in: BTreeSet<Uuid>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub played_order: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hp_order: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_table: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<Within>,
    #[serde(flatten)]
    pub extra: serde_yaml_ng::Mapping,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Within {
    pub journey: String,
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub label: String,
    pub at: Option<u64>,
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

    pub fn read(label: &str, words: String) -> Option<Self> {
        let rest = label.to_lowercase();
        let offset = rest.strip_prefix("check at ")?;
        Some(Self {
            label: label.to_owned(),
            at: offset
                .trim()
                .strip_suffix('h')
                .and_then(|h| h.trim().parse::<u32>().ok())
                .map(u64::from),
            words,
        })
    }
}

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

    pub fn own_session(&self) -> Option<Uuid> {
        self.session
    }

    pub fn starting_hp_order(&self) -> u64 {
        if self.kind == Kind::LongRest && self.run.is_none() && self.played_order == 0 {
            self.hp_order
        } else {
            self.played_order
        }
    }

    pub fn set_own_session(&mut self, session: Option<Uuid>) {
        self.session = session;
    }

    pub fn move_run_to(&mut self, session: Uuid) {
        self.session = Some(session);
        self.continued_in.clear();
    }

    pub fn sessions(&self) -> impl Iterator<Item = Option<Uuid>> + '_ {
        std::iter::once(self.session).chain(
            self.continued_in
                .iter()
                .copied()
                .map(Some)
                .filter(|id| *id != self.session),
        )
    }

    pub fn is_in(&self, session: Option<Uuid>) -> bool {
        self.sessions().any(|id| id == session)
    }

    pub fn record_play(&mut self, session: Option<Uuid>, next_order: u64) -> bool {
        let added =
            session != self.session && session.is_some_and(|id| self.continued_in.insert(id));
        let changed_order = self.played_order == 0 || self.played_order + 1 != next_order;
        if changed_order {
            self.played_order = next_order;
        }
        added || changed_order
    }

    pub fn own_title(&self) -> Option<&str> {
        let title = self.title.trim();
        (!title.is_empty() && !title.eq_ignore_ascii_case(self.kind.word())).then_some(title)
    }

    pub fn label(&self, day: u64) -> String {
        match (self.kind, self.own_title()) {
            (Kind::Day, None) => format!("Day {day}"),
            (Kind::Day, Some(title)) => format!("Day {day}: {title}"),
            (kind, None) => kind.word().to_owned(),
            (_, Some(title)) => title.to_owned(),
        }
    }

    pub fn minutes(&self) -> u64 {
        match (self.kind, self.duration.trim()) {
            (Kind::Day, _) => 0,
            (Kind::LongRest, "") => 8 * HOUR,
            (Kind::ShortRest, "") => HOUR,
            (_, text) => read_duration(text).unwrap_or(0),
        }
    }

    pub fn time_not_read(&self) -> bool {
        let text = self.duration.trim();
        self.kind != Kind::Day && !text.is_empty() && read_duration(text).is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartyState {
    pub rest_order: u64,
    pub rested: bool,
    pub fights: Vec<(Uuid, String)>,
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct RunFact {
    pub id: Uuid,
    pub copied_from: Option<Uuid>,
    pub name: String,
    pub round: u64,
    pub state: RunState,
    pub steps: usize,
}

impl RunFact {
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

pub fn read_duration(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let number = match words.next()?.to_lowercase().as_str() {
        "a" | "an" => 1.0,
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
    if words.next().is_some() {
        return None;
    }
    let minutes = number * unit as f64;
    (0.0..=f64::from(u32::MAX))
        .contains(&minutes)
        .then(|| minutes.round() as u64)
}

pub fn clock(events: &[Event]) -> Vec<Option<u64>> {
    clock_and_now(events).0
}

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
            now = now.max(start.map(|start| start + event.minutes()));
            continue;
        }
        if event.kind == Kind::Day {
            now = Some(now.map_or(0, |minute: u64| minute + (DAY - minute % DAY)));
        }
        starts.push(now);
        now = now.map(|minute| minute + event.minutes());
    }
    (starts, now)
}

pub fn covers(journey: &Event, at: u64) -> bool {
    journey_offset(journey, at).is_some()
}

fn journey_offset(journey: &Event, at: u64) -> Option<u64> {
    let length = read_duration(journey.duration.trim());
    check_fits(at, 1, length).then(|| at * HOUR)
}

pub fn check_fits(at: u64, every: u64, length: Option<u64>) -> bool {
    at.is_multiple_of(every) && length.map_or(at == 0, |minutes| at < minutes.div_ceil(HOUR))
}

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
    Some(starts[at].map(|start| start + offset))
}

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
    let minute = starts.get(journey)?.unwrap_or(0) + journey_offset(road, within.at)?;
    Some(format!("Day {} · {}", minute / DAY + 1, road.label(0)))
}

pub fn clock_now(events: &[Event]) -> Option<u64> {
    clock_and_now(events).1
}

pub const CHANGED_UNDER_DRAFT: &str =
    "Timeline.md changed on disk. Your draft is safe until you choose.";

pub fn day_now(events: &[Event]) -> Option<u64> {
    clock_now(events).map(|minute| minute / DAY + 1)
}

pub fn clock_words(minute: u64) -> String {
    format!("Day {}, {}", minute / DAY + 1, time_of_day(minute))
}

pub fn time_of_day(minute: u64) -> String {
    let within = minute % DAY;
    format!("{:02}:{:02}", within / HOUR, within % HOUR)
}

pub fn day_numbers(events: &[Event]) -> Vec<u64> {
    clock(events).into_iter().map(day_number).collect()
}

pub fn day_number(start: Option<u64>) -> u64 {
    start.map_or(0, |minute| minute / DAY + 1)
}

pub fn reference_label(event: &Event, day: u64) -> String {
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

pub fn each_reference<'a>(
    text: &'a str,
    mut found: impl FnMut(usize, usize, &'a str, Option<&'a str>),
) {
    const START: &str = "[[Timeline#^";
    for (range, inner) in splat_content::content::uses::link_spans(text, START) {
        let inside = splat_content::content::links::Inside::of(inner);
        found(range.start, range.end, inside.target, inside.label);
    }
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub kind: Kind,
    pub title: String,
    pub at: String,
    pub place: String,
    pub duration: String,
}

impl Marker {
    pub fn reading_words(&self) -> String {
        let title = if self.title.is_empty() {
            self.kind.word()
        } else {
            &self.title
        };
        format!("**{}: {title}**", self.kind.word())
    }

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
}

const MARKER_START: &str = "<!-- splat:event ";
const MARKER_END: &str = "-->";

fn attribute(text: &str, name: &str) -> String {
    let start = format!("{name}=\"");
    text.match_indices(&start)
        .find(|(at, _)| *at == 0 || text[..*at].ends_with(char::is_whitespace))
        .and_then(|(at, _)| {
            let rest = &text[at + start.len()..];
            rest.find('"').map(|end| rest[..end].trim().to_owned())
        })
        .unwrap_or_default()
}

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

pub fn markers_for_reading(text: &str) -> String {
    markers_for_reading_with_ranges(text).0
}

pub fn markers_for_reading_with_ranges(text: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let mut ranges = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    each_marker(text, |start, end, marker| {
        out.push_str(&text[copied..start]);
        let at = out.len();
        out.push_str(&marker.reading_words());
        ranges.push(at..out.len());
        out.push('\n');
        copied = end;
    });
    out.push_str(&text[copied..]);
    (out, ranges)
}

pub fn parse(text: &str) -> Result<Vec<Event>, String> {
    Ok(formats::read_file(text, None)?.events)
}

pub fn check_version(text: &str) -> Result<(), String> {
    let (front, _) = crate::note::split_note(text).ok_or("Missing timeline properties.")?;
    let front = front.trim_start_matches('\u{feff}').trim();
    let front = front.trim_start_matches("---").trim_end_matches("---");
    let fields: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(front).map_err(|e| format!("Invalid YAML: {e}"))?;
    let version = fields.get("timeline_version");
    if version.and_then(serde_yaml_ng::Value::as_u64) != Some(VERSION) {
        return Err(format!(
            "Unsupported timeline version (expected {VERSION})."
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContinueFault {
    Unreadable,
    MissingEvent,
    LaterPlay,
}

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

pub fn next_order<'a>(events: impl IntoIterator<Item = &'a Event>) -> u64 {
    events
        .into_iter()
        .map(|event| event.played_order.max(event.hp_order))
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}
