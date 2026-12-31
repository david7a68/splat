pub mod formats;

use serde::{Deserialize, Serialize};
use splat_content::content::{
    links::{LinkText, RelativePath},
    written::Written,
};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

pub const FILE: &str = "Timeline.md";
const VERSION: u64 = 3;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Event {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub duration: String,
    pub place: String,
    pub notes: String,
    pub result: String,
    pub session: Option<Uuid>,
    pub run: Option<Uuid>,
    pub marker: String,
    pub restores: bool,
    continued_in: BTreeSet<Uuid>,
    pub played_order: u64,
    pub hp_order: u64,
    pub checks_table: Option<String>,
    pub checks: Vec<Check>,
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

impl Event {
    pub fn new(id: String, kind: Kind, session: Option<Uuid>) -> Self {
        Self {
            id,
            kind,
            session,
            ..Self::default()
        }
    }

    /// Undoing the start keeps the link if the DM wrote on the event.
    pub fn played_run(&self) -> Option<Uuid> {
        self.run.filter(|_| self.played_order > 0)
    }

    fn has_fight_result(&self) -> bool {
        self.run.is_some() && !self.result.is_empty()
    }

    pub fn starting_hp_order(&self) -> u64 {
        if self.kind == Kind::LongRest && self.run.is_none() && self.played_order == 0 {
            self.hp_order
        } else {
            self.played_order
        }
    }

    /// A rest that counts for starting HP, and that has no order.
    pub fn rests_without_order(&self) -> bool {
        self.kind == Kind::LongRest && self.restores && self.starting_hp_order() == 0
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

    /// Recover a removed event without the links that no longer have a session.
    pub fn unlink_sessions(&mut self, missing: &BTreeSet<Uuid>) {
        if self.session.is_some_and(|id| missing.contains(&id)) {
            self.session = None;
        }
        self.continued_in.retain(|id| !missing.contains(id));
    }

    pub fn is_in(&self, session: Option<Uuid>) -> bool {
        self.sessions().any(|id| id == session)
    }

    /// Take back a play that put the fight in `joined` and moved its order from `before` to `after`.
    pub fn take_back_play(&mut self, joined: Option<Uuid>, [before, after]: [u64; 2]) -> bool {
        let left = joined.is_some_and(|id| self.continued_in.remove(&id));
        let moved = before > 0 && before != after && self.played_order == after;
        if moved {
            self.played_order = before;
        }
        left || moved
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

    /// Its kind, length, place and `result`, without its title.
    pub fn facts(&self, result: &str) -> String {
        let named = self.kind != Kind::Day && self.own_title().is_some();
        let kind = if named { self.kind.word() } else { "" };
        let parts = [kind, &self.duration, &self.place, result].into_iter();
        let parts = parts.filter(|part| !part.trim().is_empty());
        parts.collect::<Vec<_>>().join(" · ")
    }

    pub fn minutes(&self) -> u64 {
        match (self.kind, self.duration.trim()) {
            (Kind::Day, _) => 0,
            (Kind::LongRest, "") => LONG_REST,
            (Kind::ShortRest, "") => HOUR,
            (_, text) => read_duration(text).unwrap_or(0),
        }
    }

    pub fn time_not_read(&self) -> bool {
        let text = self.duration.trim();
        self.kind != Kind::Day && !text.is_empty() && read_duration(text).is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunFact {
    pub id: Uuid,
    pub copied_from: Option<Uuid>,
    pub name: String,
    pub round: u64,
    pub state: RunState,
    pub act: RunAct,
    pub past_outcomes: std::sync::Arc<BTreeSet<String>>,
}

impl RunFact {
    pub fn result(&self) -> String {
        match &self.state {
            RunState::Setup => String::new(),
            RunState::Running => format!("Round {}", self.round),
            RunState::Ended(outcome) if outcome.trim().is_empty() => {
                format!("Ended in round {}", self.round)
            }
            RunState::Ended(outcome) => format!("{outcome}, round {}", self.round),
        }
    }

    pub fn played_since(&self, old: &RunFact) -> bool {
        self.id == old.id && self.act != old.act && matches!(self.act, RunAct::Done(_))
    }
}

/// The last act in a fight since it was opened: a step or a roll. Redo does the same act again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RunAct {
    #[default]
    None,
    Done(u64),
    Undone(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunState {
    Setup,
    Running,
    Ended(String),
}

pub const HOUR: u64 = 60;
pub const DAY: u64 = 24 * HOUR;
const LONG_REST: u64 = 8 * HOUR;
const MONTH: u64 = 30 * DAY;
const YEAR: u64 = 12 * MONTH;

/// Count the whole expression or none of it. Round once, after adding the parts.
pub fn read_duration(text: &str) -> Option<u64> {
    let text = text.trim();
    let text = text
        .strip_suffix('.')
        .unwrap_or(text)
        .to_ascii_lowercase()
        .replace(',', " , ");
    let text = text.strip_prefix('~').unwrap_or(&text);
    let tokens: Vec<_> = text.split_whitespace().collect();
    let mut words = match tokens.as_slice() {
        ["about" | "around" | "roughly", rest @ ..] => rest,
        other => other,
    };
    if matches!(words, ["overnight"] | ["all", "night"]) {
        return Some(LONG_REST);
    }
    let mut minutes = 0.0;
    loop {
        let (&first, rest) = words.split_first()?;
        words = rest;
        let digits = first.trim_end_matches(char::is_alphabetic);
        let mut number = match first {
            "an" | "a" | "one" => 1.0,
            "half" if matches!(words, ["a" | "an", ..]) => {
                words = &words[1..];
                0.5
            }
            "two" => 2.0,
            "three" => 3.0,
            "four" => 4.0,
            "five" => 5.0,
            "six" => 6.0,
            "seven" => 7.0,
            "eight" => 8.0,
            "nine" => 9.0,
            "ten" => 10.0,
            "eleven" => 11.0,
            "twelve" => 12.0,
            "fifteen" => 15.0,
            "twenty" => 20.0,
            "thirty" => 30.0,
            "forty" => 40.0,
            "fifty" => 50.0,
            "sixty" => 60.0,
            "ninety" => 90.0,
            _ => digits.parse::<f64>().ok()?,
        };
        if number < 0.0 {
            return None;
        }
        // “One and a half days” and “a day and a half” have the same unit.
        let unit = if !digits.is_empty() && digits != first {
            &first[digits.len()..]
        } else {
            if let Some(rest) = words.strip_prefix(&["and", "a", "half"]) {
                words = rest;
                number += 0.5;
            }
            let (&unit, rest) = words.split_first()?;
            words = rest;
            unit
        };
        if let Some(rest) = words.strip_prefix(&["and", "a", "half"]) {
            words = rest;
            number += 0.5;
        }
        let scale = match unit.trim_end_matches('s') {
            "min" | "minute" => 1,
            "h" | "hr" | "hour" => HOUR,
            "d" | "day" => DAY,
            "week" => 7 * DAY,
            "month" => MONTH,
            "year" => YEAR,
            _ => return None,
        };
        minutes += number * scale as f64;
        if words.is_empty() {
            break;
        }
        words = words.strip_prefix(&[","]).unwrap_or(words);
        words = words.strip_prefix(&["and"]).unwrap_or(words);
    }
    (0.0..=f64::from(u32::MAX))
        .contains(&minutes)
        .then(|| minutes.round() as u64)
}

/// A day heading sets the day. Only elapsed time sets a time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    Day(u64),
    At(u64),
}

impl Moment {
    pub fn start_day(now: Option<Self>) -> Self {
        Self::Day(match now {
            None => 1,
            Some(Self::Day(day)) => day + 1,
            Some(Self::At(minute)) => minute.div_ceil(DAY) + 1,
        })
    }

    pub fn after(self, minutes: u64) -> Self {
        match minutes {
            0 => self,
            _ => Self::At(self.minute() + minutes),
        }
    }

    pub fn minute(self) -> u64 {
        match self {
            Self::Day(day) => (day - 1) * DAY,
            Self::At(minute) => minute,
        }
    }

    pub fn time(self) -> Option<String> {
        match self {
            Self::Day(_) => None,
            Self::At(minute) => Some(time_of_day(minute)),
        }
    }

    pub fn words(self) -> String {
        match self {
            Self::Day(day) => format!("Day {day}"),
            Self::At(minute) => clock_words(minute),
        }
    }
}

/// Walk the story once. A fight inside a journey can start before the story's current time.
pub fn moments(events: &[Event]) -> impl Iterator<Item = (Option<Moment>, Option<Moment>)> {
    let mut now = None;
    let mut journeys = HashMap::new();
    events.iter().map(move |event| {
        if event.kind == Kind::Day {
            now = Some(Moment::start_day(now));
        }
        if event.kind == Kind::Travel {
            journeys.entry(event.id.as_str()).or_insert((event, now));
        }
        let journey = event
            .within
            .as_ref()
            .and_then(|within| journeys.get(within.journey.as_str()));
        let start = if let Some(&(road, start)) = journey
            && let Some(offset) = inside_journey(road, event)
        {
            start.map(|start| start.after(offset))
        } else {
            now
        };
        let end = start.map(|start| start.after(event.minutes()));
        if end.map(Moment::minute) > now.map(Moment::minute) {
            now = end;
        }
        (start, now)
    })
}

pub fn clock(events: &[Event]) -> Vec<Option<u64>> {
    let starts = moments(events);
    starts.map(|(start, _)| start.map(Moment::minute)).collect()
}

pub fn covers(journey: &Event, at: u64) -> bool {
    check_fits(at, 1, read_duration(journey.duration.trim()))
}

pub fn check_fits(at: u64, every: u64, length: Option<u64>) -> bool {
    at.is_multiple_of(every) && length.map_or(at == 0, |minutes| at < minutes.div_ceil(HOUR))
}

/// The minutes from the start of `journey` to a fight on its road.
fn inside_journey(journey: &Event, fight: &Event) -> Option<u64> {
    let within = fight.within.as_ref()?;
    let on_road = fight.kind == Kind::Encounter
        && journey.kind == Kind::Travel
        && journey.id == within.journey
        && covers(journey, within.at);
    on_road.then(|| within.at * HOUR)
}

pub fn road_day(
    events: &[Event],
    starts: &[Option<u64>],
    fight: usize,
    journey: usize,
) -> Option<String> {
    let (event, road) = (events.get(fight)?, events.get(journey)?);
    let offset = inside_journey(road, event).filter(|_| journey < fight)?;
    road_words(events, starts, journey, offset)
}

pub fn road_words(
    events: &[Event],
    starts: &[Option<u64>],
    journey: usize,
    offset: u64,
) -> Option<String> {
    let when = journey_when(*starts.get(journey)?, offset);
    let road = events[journey].label(0);
    Some(format!("{when} · {road}"))
}

/// A saved check has an offset, but its original table may no longer exist.
/// Keep the hour even when an overnight watch lands exactly at midnight.
pub fn journey_when(start: Option<u64>, offset: u64) -> String {
    match start {
        None => journey_elapsed(offset / HOUR),
        Some(start) if start.is_multiple_of(DAY) && offset.is_multiple_of(DAY) => {
            format!("Day {}", (start + offset) / DAY + 1)
        }
        Some(start) => clock_words(start + offset),
    }
}

pub fn journey_elapsed(hours: u64) -> String {
    match hours {
        0 => "At departure".into(),
        1 => "After 1 hour".into(),
        _ => format!("After {hours} hours"),
    }
}

pub const CHANGED_UNDER_DRAFT: &str =
    "Timeline.md changed on disk. Your draft is safe until you choose.";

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
    let label: String = event
        .label(day)
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | '|' | '#' | '^'))
        .collect();
    label.trim().to_owned()
}

pub fn reference(event: &Event, day: u64) -> String {
    format!("[[Timeline#^{}|{}]]", event.id, reference_label(event, day))
}

pub fn each_reference<'a>(
    body: &'a str,
    found: impl FnMut(usize, usize, &'a str, Option<&'a str>),
) {
    if body.contains("#^") {
        references(&Written::of_body(body), found);
    }
}

fn references<'a>(
    written: &Written<'a>,
    mut found: impl FnMut(usize, usize, &'a str, Option<&'a str>),
) {
    for link in written.links() {
        if let Some(id) = LinkText::of(link.inside.target).event() {
            found(link.at.start, link.at.end, id, link.inside.label);
        }
    }
}

pub fn referenced_ids(body: &str) -> Vec<String> {
    ids_in(body, Written::of_body)
}

/// The events that a whole file names, also in its properties.
pub fn ids_in_file(text: &str) -> Vec<String> {
    ids_in(text, Written::of_note)
}

fn ids_in<'a>(words: &'a str, read: fn(&'a str) -> Written<'a>) -> Vec<String> {
    if !["#^", "](", "]:"].iter().any(|mark| words.contains(mark)) {
        return Vec::new();
    }
    let written = read(words);
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    let mut found = |id: &str| {
        if seen.insert(id.to_owned()) {
            ids.push(id.to_owned());
        }
    };
    references(&written, |_, _, id, _| found(id));
    for path in written.paths() {
        let path = RelativePath::of(&path.to);
        path.as_ref().and_then(RelativePath::event).map(&mut found);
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
        if let Ok(kind) = serde_json::from_value(attribute(body, "kind").into()) {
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

/// The text as the DM reads it, and each marker with the place of its words there.
pub fn markers_for_reading(text: &str) -> (String, Vec<(std::ops::Range<usize>, Marker)>) {
    let mut markers = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    each_marker(text, |start, end, marker| {
        out.push_str(&text[copied..start]);
        let at = out.len();
        out.push_str(&marker.reading_words());
        markers.push((at..out.len(), marker));
        out.push('\n');
        copied = end;
    });
    out.push_str(&text[copied..]);
    (out, markers)
}

pub fn parse(text: &str) -> Result<Vec<Event>, String> {
    Ok(formats::read_file(text, None)?.events)
}

pub fn check_version(text: &str) -> Result<(), String> {
    use serde_yaml_ng::Value;
    let yaml = splat_content::properties_yaml(text).ok_or("Missing timeline properties.")?;
    let fields: Value = serde_yaml_ng::from_str(yaml).map_err(|e| format!("Invalid YAML: {e}"))?;
    let Some(version) = fields.get("timeline_version") else {
        return Err(format!(
            "Missing timeline_version. Splat expects {VERSION}."
        ));
    };
    if version.as_u64() == Some(VERSION) {
        return Ok(());
    }
    let found = match version {
        Value::String(value) => format!("“{value}”"),
        Value::Number(value) => value.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Null => "an empty value".into(),
        Value::Sequence(_) => "a list".into(),
        Value::Mapping(_) => "a mapping".into(),
        Value::Tagged(_) => "a tagged value".into(),
    };
    let line = splat_content::normalise_line_endings(yaml)
        .lines()
        .position(|line| {
            splat_content::content::line_key(line).as_deref() == Some("timeline_version")
        })
        .map_or_else(String::new, |at| format!("Line {}: ", at + 2));
    Err(format!(
        "{line}Unsupported timeline version (expected {VERSION}). Found {found}."
    ))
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
            event.played_run().is_some() || (event.kind == Kind::LongRest && event.played_order > 0)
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
