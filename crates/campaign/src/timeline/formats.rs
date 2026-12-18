//! Timeline version 2. `Story` holds the file as pieces: each event keeps the lines the DM
//! wrote, and an edit writes only the lines of the fields it changed.
use super::*;
use crate::{
    content::{
        layout::{Cell, Flag, content_lines},
        list_formats::machine,
    },
    pieces::{Item, Piece, Pieces},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

const NEW_FILE: &str =
    "---\ntimeline_version: 2\n---\n\n# Timeline\n\nEdit this list in Obsidian or in Splat.\n\n";

/// What a line of an event holds, in the order Splat writes them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Place,
    Duration,
    Notes,
    Result,
    Restores,
    Session,
    Checks,
    /// A label this reader does not know, kept with its value.
    Other,
    /// `%% splat … %%`: the values that only Splat reads.
    Machine,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Place,
        Self::Duration,
        Self::Notes,
        Self::Result,
        Self::Restores,
        Self::Session,
        Self::Checks,
        Self::Other,
        Self::Machine,
    ];

    fn of(label: &str) -> Self {
        match label.to_lowercase().as_str() {
            "place" => Self::Place,
            "duration" => Self::Duration,
            "notes" => Self::Notes,
            "result" => Self::Result,
            "restores" => Self::Restores,
            "session" => Self::Session,
            "checks table" => Self::Checks,
            label if Check::read(label, String::new()).is_some() => Self::Checks,
            _ => Self::Other,
        }
    }

    /// The words of a field that can go on over the next lines.
    fn words(self, event: &mut Event) -> Option<&mut String> {
        Some(match self {
            Self::Place => &mut event.place,
            Self::Duration => &mut event.duration,
            Self::Notes => &mut event.notes,
            Self::Result => &mut event.result,
            _ => return None,
        })
    }

    /// The field's lines in the file. `bad`: the session IDs that were not read.
    fn lines(self, event: &Event, bad: &[String], sessions: &BTreeMap<Uuid, String>) -> String {
        let words = |label, value: &str| match value {
            "" => String::new(),
            value => format!("  - {label}: {}\n", value.replace('\n', "\n    ")),
        };
        match self {
            Self::Place => words("Place", &event.place),
            Self::Duration => words("Duration", &event.duration),
            Self::Notes => words("Notes", &event.notes),
            Self::Result if event.result.is_empty() => String::new(),
            Self::Result => {
                let mut terms = Vec::new();
                if event.played_order > 0 {
                    terms.push(format!("order={}", event.played_order));
                }
                terms.extend(continued_in(event, bad));
                if let Some(run) = event.run {
                    if event.continued_in.is_empty() && bad.is_empty() {
                        terms.push("continued_in=none".into());
                    }
                    terms.push(format!("run={run}"));
                }
                let line = format!("  - Result: {} {}", clean(&event.result), comment(&terms));
                line.trim_end().to_owned() + "\n"
            }
            Self::Restores => (if event.restores {
                "  - Restores: yes\n"
            } else {
                ""
            })
            .into(),
            Self::Session => event
                .session
                .and_then(|id| sessions.get(&id))
                .map(|name| format!("  - Session: [[{}]]\n", clean(name)))
                .unwrap_or_default(),
            Self::Checks => checks_lines(event),
            Self::Other => event.extra.iter().filter_map(other_line).collect(),
            Self::Machine => {
                let mut terms = Vec::new();
                if event.kind == Kind::Day {
                    terms.push(format!("id={}", event.id));
                }
                for (key, id) in [("session", event.session), ("run", event.run)] {
                    terms.extend(id.map(|id| format!("{key}={id}")));
                }
                terms.extend(continued_in(event, bad));
                for (key, order) in [("order", event.played_order), ("hp_order", event.hp_order)] {
                    if order > 0 {
                        terms.push(format!("{key}={order}"));
                    }
                }
                if let Some(within) = &event.within {
                    terms.push(format!("journey={} at={}", within.journey, within.at));
                }
                if !event.marker.is_empty() {
                    terms.push(format!("marker={}", URL_SAFE_NO_PAD.encode(&event.marker)));
                }
                let indent = if event.kind == Kind::Day { "" } else { "  " };
                match comment(&terms) {
                    empty if empty.is_empty() => empty,
                    comment => format!("{indent}{comment}\n"),
                }
            }
        }
    }
}

fn comment(terms: &[String]) -> String {
    if terms.is_empty() {
        return String::new();
    }
    format!("%% splat {} %%", terms.join(" "))
}

/// The list as the file holds it, with the IDs that were not read: the DM can still fix them.
fn continued_in(event: &Event, bad: &[String]) -> Option<String> {
    let ids = event.continued_in.iter().map(Uuid::to_string);
    let ids: Vec<_> = ids.chain(bad.iter().cloned()).collect();
    (!ids.is_empty()).then(|| format!("continued_in={}", ids.join(",")))
}

fn other_line((key, value): (&serde_yaml_ng::Value, &serde_yaml_ng::Value)) -> Option<String> {
    let yaml = serde_yaml_ng::to_string(value).unwrap_or_default();
    let value = match yaml.trim_end() {
        yaml if yaml.contains('\n') => serde_json::to_string(value).unwrap_or_default(),
        yaml => yaml.to_owned(),
    };
    Some(format!("  - {}: {value}\n", key.as_str()?))
}

/// A journey's table line and its check lines. Each check's words go in quotes.
fn checks_lines(event: &Event) -> String {
    let mut out = String::new();
    if let Some(key) = &event.checks_table {
        // A key that YAML would read as something else (`null`, `~`, `1`) goes in quotes.
        let key = clean(key);
        let key = if key.is_empty() || scalar(&key) == key {
            key
        } else {
            serde_json::to_string(&key).unwrap_or_default()
        };
        out.push_str(format!("  - Checks table: {key}").trim_end());
        out.push('\n');
    }
    for check in &event.checks {
        let words = serde_json::to_string(&clean(&check.words)).unwrap_or_default();
        out.push_str(&format!("  - {}: {words}\n", clean(&check.label)));
    }
    out
}

fn clean(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

/// An event's first line in the file. It takes the stored fields only, so it cannot write the
/// shown label.
fn head(event: Stored<'_>) -> String {
    let (kind, title) = (event.kind.word(), clean(event.title));
    match title.trim() {
        _ if event.kind == Kind::Day => format!("## {}\n", clean(&event.name(0))),
        "" => format!("- {kind} ^{}\n", event.id),
        title => format!("- {kind}: **{title}** ^{}\n", event.id),
    }
}

/// One event's lines in a text.
struct Row {
    event: Event,
    head: Cell,
    lines: Vec<(Cell, Field)>,
    /// The end of its lines, with the DM's own lines straight after them.
    end: usize,
    missing_id: bool,
    /// The session IDs that were not read, and their line.
    bad: (usize, Vec<String>),
}

impl Row {
    fn range(&self) -> Range<usize> {
        self.head.range.start..self.end
    }

    fn own(&mut self, line: Cell, field: Field) {
        self.end = line.range.end;
        self.lines.push((line, field));
    }

    fn owned(&self, field: Field) -> impl Iterator<Item = &Cell> {
        self.lines
            .iter()
            .filter(move |(_, of)| *of == field)
            .map(|(line, _)| line)
    }

    /// The row's own words, with the id it got when the file gives none. A day's number is its
    /// place in the story, so its digits stand for any number.
    fn words(&self, text: &str) -> String {
        let mut words = text[self.range()].to_owned();
        let end = self.head.value.len();
        if self.missing_id && self.event.kind == Kind::Day {
            words.insert_str(end, &format!("\n%% splat id={} %%", self.event.id));
        } else if self.missing_id {
            words.insert_str(end, &format!(" ^{}", self.event.id));
        }
        if let Some((_, digits)) = written_day(&self.head.value) {
            let padded = words[digits.clone()].starts_with('0');
            let width = if padded { digits.len() } else { 1 };
            words.replace_range(digits, &"0".repeat(width));
        }
        words
    }
}

impl Item for Event {
    fn id(&self) -> &str {
        &self.id
    }
}

fn kind(raw: &str) -> Option<Kind> {
    match raw.trim().to_lowercase().as_str() {
        "fight" | "encounter" => Some(Kind::Encounter),
        "short rest" => Some(Kind::ShortRest),
        "long rest" => Some(Kind::LongRest),
        "travel" => Some(Kind::Travel),
        "major event" | "event" => Some(Kind::Event),
        _ => None,
    }
}

/// The id of an event that the file gives none.
fn stable_id(line: &Cell) -> String {
    use sha2::{Digest, Sha256};
    let line = format!("{}:{}", line.line, line.value);
    format!("t-{:x}", Sha256::digest(line.as_bytes()))[..12].into()
}

/// The day number a `## Day N: …` heading was written with.
fn written_day(head: &str) -> Option<(u64, Range<usize>)> {
    let number = head.strip_prefix("## Day ")?.split(':').next()?.trim();
    let start = head.find(number)?;
    Some((number.parse().ok()?, start..start + number.len()))
}

/// The values in a line's comment. `bad`: the session IDs that were not read.
fn meta(event: &mut Event, line: &Cell, bad: &mut (usize, Vec<String>)) {
    let text = &line.value;
    let number = |key| machine(text, key).and_then(|raw| raw.parse().ok());
    let decoded = |key| {
        let bytes = URL_SAFE_NO_PAD.decode(machine(text, key)?).ok()?;
        String::from_utf8(bytes).ok()
    };
    for (key, target) in [("session", &mut event.session), ("run", &mut event.run)] {
        let id = machine(text, key).and_then(|raw| Uuid::parse_str(&raw).ok());
        *target = id.or(*target);
    }
    if let Some(raw) = machine(text, "continued_in") {
        event.continued_in.clear();
        *bad = (line.line, Vec::new());
        for id in raw.split(',').filter(|_| raw != "none") {
            match Uuid::parse_str(id) {
                Ok(id) => drop(event.continued_in.insert(id)),
                Err(_) => bad.1.push(id.to_owned()),
            }
        }
    }
    event.played_order = number("order").unwrap_or(event.played_order);
    event.hp_order = number("hp_order").unwrap_or(event.hp_order);
    event.marker = decoded("marker").unwrap_or(std::mem::take(&mut event.marker));
    if let (Some(journey), Some(at)) = (machine(text, "journey"), number("at")) {
        event.within = Some(Within { journey, at });
    }
}

/// A value under a label this reader does not know, as YAML.
fn unknown_value(value: &str) -> serde_yaml_ng::Value {
    serde_yaml_ng::from_str(value).unwrap_or_else(|_| value.into())
}

/// A travel check's words or table key, quoted or plain.
fn scalar(value: &str) -> String {
    match unknown_value(value) {
        serde_yaml_ng::Value::String(words) => words,
        serde_yaml_ng::Value::Null => String::new(),
        _ => value.to_owned(),
    }
}

/// A labelled field, without any trailing machine values, and where its value starts.
fn labelled(raw: &str) -> Option<(&str, &str, usize)> {
    let (label, value) = raw.trim_start().strip_prefix("- ")?.split_once(':')?;
    let start = raw.len() - value.trim_start().len();
    let words = value.split("%% splat ").next().unwrap_or(value);
    Some((label, words.trim(), start))
}

/// Read each event's lines. A second event with the same id is the DM's text, not an event.
fn rows(text: &str) -> (Vec<Row>, Vec<Flag>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut flags = Vec::new();
    // While lines belong to the last event: the indent of its fields, and the last field.
    let mut active = false;
    let (mut indent, mut child) = (None, None);
    for line in content_lines(text) {
        let raw = line.value.as_str();
        let mut parsed = None;
        if written_day(raw).is_some() {
            let title = raw.split_once(':').map_or("", |(_, title)| title.trim());
            parsed = Some((Kind::Day, title.to_owned(), None));
        } else if let Some(item) = raw.strip_prefix("- ") {
            let (item, id) = match item.rsplit_once(" ^") {
                Some((item, id)) => (item, Some(id.to_owned())),
                None => (item, None),
            };
            let (label, title) = item.split_once(':').unwrap_or((item, ""));
            parsed = kind(label).map(|kind| (kind, title.trim().trim_matches('*').to_owned(), id));
            if parsed.is_none() {
                flags.push(Flag::new(line.line, "Timeline item not read. Start it with Fight, Travel, Short rest, Long rest or Major event.".into()));
            }
        }
        if let Some((kind, title, id)) = parsed {
            rows.push(Row {
                missing_id: id.is_none(),
                event: Event {
                    title,
                    ..Event::new(id.unwrap_or_else(|| stable_id(&line)), kind, None)
                },
                end: line.range.end,
                head: line,
                lines: Vec::new(),
                bad: Default::default(),
            });
            active = true;
            (indent, child) = (None, None);
            continue;
        }
        active &= raw.is_empty() || raw.starts_with([' ', '\t', '%']);
        let Some(row) = rows.last_mut().filter(|_| active) else {
            continue;
        };
        let event = &mut row.event;
        let depth = raw.len() - raw.trim_start().len();
        let field = if raw.trim_start().starts_with("%% splat ") {
            if event.kind == Kind::Day
                && let Some(id) = machine(raw, "id")
            {
                event.id = id;
                row.missing_id = false;
            }
            Field::Machine
        } else if let Some((label, value, _)) = labelled(raw)
            && depth <= *indent.get_or_insert(depth)
        {
            let field = Field::of(label);
            if let Some(words) = field.words(event) {
                *words = value.into();
            } else if field == Field::Restores {
                match value.to_lowercase().as_str() {
                    "yes" => event.restores = true,
                    "no" => event.restores = false,
                    _ => flags.push(Flag::new(line.line, "Restores: use yes or no".into())),
                }
            } else if field == Field::Checks {
                match Check::read(label, scalar(value)) {
                    Some(check) => event.checks.push(check),
                    None => event.checks_table = Some(scalar(value)),
                }
            } else if field == Field::Other {
                event.extra.insert(label.into(), unknown_value(value));
            }
            child = Some(field).filter(|field| field.words(event).is_some());
            field
        } else if raw.starts_with("    ")
            && let Some(field) = child
            && let Some(words) = field.words(event)
        {
            words.push('\n');
            words.push_str(raw.trim());
            row.own(line, field);
            continue;
        } else {
            // A comment at the left edge is the DM's, between events: it stays when one goes.
            if line.range.start == row.end && !raw.trim().is_empty() && !raw.starts_with('%') {
                row.end = line.range.end;
            }
            continue;
        };
        meta(event, &line, &mut row.bad);
        row.own(line, field);
    }
    let mut seen = HashSet::new();
    rows.retain_mut(|row| {
        // A run's result line is read last, over an older comment below it.
        for (line, _) in row.lines.iter().filter(|(_, of)| *of == Field::Result) {
            meta(&mut row.event, line, &mut row.bad);
        }
        // The run determines the kind. Keep the DM’s original heading on disk.
        if row.event.run.is_some() && row.event.kind != Kind::Encounter {
            let words = "This event links to a fight. Record a rest separately.";
            flags.push(Flag::new(row.head.line, words.into()));
            row.event.kind = Kind::Encounter;
        }
        if !row.bad.1.is_empty() {
            flags.push(Flag::new(row.bad.0, "Fix continued_in in Timeline.md. Use session IDs separated by commas without spaces, or none.".into()));
        }
        let first = seen.insert(row.event.id.clone());
        if !first {
            flags.push(Flag::new(row.head.line, "Duplicate timeline id".into()));
        }
        first
    });
    (rows, flags)
}

/// A session link that the DM edited names the event's session, when its name is one session's.
fn resolve_links(rows: &mut [Row], sessions: &BTreeMap<Uuid, String>, flags: &mut Vec<Flag>) {
    let mut names = HashMap::new();
    for (&id, name) in sessions {
        names
            .entry(name.to_ascii_lowercase())
            .and_modify(|only| *only = None)
            .or_insert(Some(id));
    }
    for row in rows {
        // A saved id of a session with no note (deleted, or not synced yet) stays: a new
        // note that took the old name is another session, and gets none of its events.
        let saved = row.event.session;
        let gone = saved.is_some_and(|saved| !sessions.contains_key(&saved));
        let mut session = saved;
        for line in row.owned(Field::Session) {
            let value = labelled(&line.value).map_or("", |(_, value, _)| value);
            let raw = value.trim_start_matches("[[").trim_end_matches("]]");
            let target = raw.split('|').next().unwrap_or(raw).trim_end_matches(".md");
            match names.get(&target.to_ascii_lowercase()) {
                Some(&Some(id)) if !gone => session = Some(id),
                _ => flags.push(Flag::new(
                    line.line,
                    "Session link not found. The saved session id is used.".into(),
                )),
            }
        }
        row.event.session = session;
    }
}

/// What a read of the file found.
pub struct Read {
    pub story: Story,
    pub events: Vec<Event>,
    pub flags: Vec<Flag>,
    /// Each day whose heading has another number than its place gives, with that number.
    pub days: HashMap<String, u64>,
}

/// Read the file's text. Line ends become `\n`, and the last line gets one. `sessions`: the
/// session notes' names, when the links to them must be found.
pub fn read(text: &str, sessions: Option<&BTreeMap<Uuid, String>>) -> Read {
    let mut text = text.replace("\r\n", "\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let (mut rows, mut flags) = rows(&text);
    if let Some(sessions) = sessions {
        resolve_links(&mut rows, sessions, &mut flags);
    }
    let events: Vec<_> = rows.iter().map(|row| row.event.clone()).collect();
    let mut days = HashMap::new();
    for (row, day) in rows.iter().zip(day_numbers(&events)) {
        if let Some((typed, _)) = written_day(&row.head.value).filter(|(typed, _)| *typed != day) {
            days.insert(row.event.id.clone(), typed);
            flags.push(Flag::new(
                row.head.line,
                format!("“Day {typed}” is day {day} in order. Splat renumbers it when it saves."),
            ));
        }
    }
    flags.sort_by_key(|flag| flag.line);
    let mut starts = rows.iter().map(|row| row.range().start);
    let mut pieces = Pieces::new(&text[..starts.next().unwrap_or(text.len())]);
    let starts: Vec<_> = starts.chain([text.len()]).collect();
    for (row, next) in rows.iter().zip(starts) {
        let piece = Piece {
            item: row.event.clone(),
            words: row.words(&text).into(),
        };
        pieces.push(piece, &text[row.range().end..next]);
    }
    let mut story = Story {
        pieces,
        ..Story::default()
    };
    story.saved();
    Read {
        story,
        events,
        flags,
        days,
    }
}

pub fn parse(text: &str) -> (Vec<Event>, Vec<Flag>) {
    let read = read(text, None);
    (read.events, read.flags)
}

/// The Timeline's events as pieces of its text. `spell` makes it say what a list of events says,
/// so nothing else writes the file's words.
#[derive(Clone, Debug)]
pub struct Story {
    pieces: Pieces<Event>,
    /// The events with words or a place that the file does not have yet.
    unsaved: HashSet<String>,
    /// Each event's words in the file.
    in_file: HashMap<String, Arc<str>>,
}

impl Default for Story {
    fn default() -> Self {
        Self {
            pieces: Pieces::new(NEW_FILE),
            unsaved: HashSet::new(),
            in_file: HashMap::new(),
        }
    }
}

impl Story {
    /// Make the text say `events`, in their order. An event that did not change keeps its piece.
    pub fn spell(&mut self, events: &[Event], sessions: &BTreeMap<Uuid, String>) {
        let wanted: HashSet<&str> = events.iter().map(|event| event.id.as_str()).collect();
        for at in (0..self.pieces.items().len()).rev() {
            if !wanted.contains(self.pieces.items()[at].item.id()) {
                self.pieces.hide(at);
            }
        }
        for (at, event) in events.iter().enumerate() {
            let rest = &self.pieces.items()[at..];
            match rest.iter().position(|piece| piece.item.id == event.id) {
                Some(0) => {}
                Some(later) => self.place(at + later, at),
                None => {
                    // An event with only its kind and title, so `edit` writes its fields.
                    let mut item = Event::new(event.id.clone(), event.kind, None);
                    item.title.clone_from(&event.title);
                    let machine = Field::Machine.lines(&item, &[], sessions);
                    let words = head(Stored::of(&item)) + &machine;
                    let words = words.into();
                    self.unsaved.insert(event.id.clone());
                    self.pieces.insert(at, Piece { item, words });
                }
            }
            self.edit(at, event, sessions);
        }
    }

    /// Write the lines of the fields that changed. The DM's other lines stay.
    pub fn edit(&mut self, at: usize, event: &Event, sessions: &BTreeMap<Uuid, String>) {
        let old = &self.pieces.items()[at];
        if old.item == *event {
            return;
        }
        self.unsaved.insert(event.id.clone());
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut played = false;
        for row in rows(&old.words).0.iter().take(1) {
            if (row.event.kind, &row.event.title) != (event.kind, &event.title) {
                edits.push((row.head.range.clone(), head(Stored::of(event))));
            }
            for field in Field::ALL {
                let lines = field.lines(event, &row.bad.1, sessions);
                // The DM's link can name another session than the saved id does.
                let before = match field {
                    Field::Session => &old.item,
                    _ => &row.event,
                };
                // An old comment below the result would show once the result's own is gone.
                if lines == field.lines(before, &row.bad.1, sessions)
                    && !(field == Field::Machine && played)
                {
                    continue;
                }
                played |= field == Field::Result;
                let mut owned = row.owned(field).map(|line| line.range.clone());
                if let Some(first) = owned.next() {
                    edits.push((first, lines));
                    edits.extend(owned.map(|range| (range, String::new())));
                } else {
                    let later = row.lines.iter().find(|(_, of)| *of > field);
                    let at = later.map_or(old.words.len(), |(line, _)| line.range.start);
                    edits.push((at..at, lines));
                }
            }
        }
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let mut words = String::with_capacity(old.words.len());
        let mut copied = 0;
        for (range, lines) in edits {
            words.push_str(&old.words[copied..range.start]);
            words.push_str(&lines);
            copied = range.end;
        }
        words.push_str(&old.words[copied..]);
        self.pieces.set(
            at,
            Piece {
                item: event.clone(),
                words: words.into(),
            },
        );
    }

    /// Move one event. The words between the events stay where they are.
    pub fn place(&mut self, from: usize, to: usize) {
        let id = self.pieces.items()[from].item.id.clone();
        self.unsaved.insert(id);
        self.pieces.place(from, to);
    }

    /// The file's text. `days`: each event's day, which its heading says.
    pub fn text(&self, days: &[u64]) -> String {
        self.pieces.text(|text, at, piece| {
            let head = piece.words.lines().next().unwrap_or_default();
            let mut rest = &*piece.words;
            if let Some((_, digits)) = written_day(head) {
                let width = digits.len();
                text.push_str(&rest[..digits.start]);
                text.push_str(&format!("{:0width$}", days[at]));
                rest = &rest[digits.end..];
            }
            text.push_str(rest);
        })
    }

    /// An event with the words that spell it: what an Undo keeps.
    pub fn piece(&self, at: usize) -> Option<&Piece<Event>> {
        self.pieces.items().get(at)
    }

    /// Each event with the words that spell it, in story order.
    pub fn pieces(&self) -> &[Piece<Event>] {
        self.pieces.items()
    }

    /// Undo an edit.
    pub fn put_back(&mut self, at: usize, piece: Piece<Event>) {
        self.unsaved.insert(piece.item.id.clone());
        self.pieces.set(at, piece);
    }

    /// Put an event's piece in at `at`, with a blank line: the Undo of a removal whose place in
    /// the text went with a re-read.
    pub fn insert(&mut self, at: usize, piece: Piece<Event>) {
        self.unsaved.insert(piece.item.id.clone());
        self.pieces.insert(at, piece);
    }

    /// Undo an add: the event goes, with the blank line that came with it.
    pub fn take_back(&mut self, at: usize) {
        self.pieces.take_back(at);
    }

    /// Undo a removal: the event's place, when the story still has its words.
    pub fn show(&mut self, id: &str) -> Option<usize> {
        self.unsaved.insert(id.to_owned());
        self.pieces.show(id)
    }

    /// The file was read again in place of `old`.
    pub fn keep_hidden(&mut self, old: Self) {
        self.pieces.keep_hidden(old.pieces);
    }

    pub fn unsaved(&self, id: &str) -> bool {
        self.unsaved.contains(id)
    }

    pub fn saved(&mut self) {
        self.unsaved.clear();
        self.in_file = self.words_by_id();
    }

    /// An Undo gave the event `id` back its words: it waits for a save only if the file has
    /// others.
    pub fn undone(&mut self, id: &str) {
        let now = self.pieces.items().iter().find(|piece| piece.item.id == id);
        if now.map(|piece| &piece.words) == self.in_file.get(id) {
            self.unsaved.remove(id);
        }
    }

    fn words_by_id(&self) -> HashMap<String, Arc<str>> {
        let pieces = self.pieces.items().iter();
        pieces
            .map(|piece| (piece.item.id.clone(), piece.words.clone()))
            .collect()
    }

    /// A draft came back over the file's `saved` story: mark what they do not share.
    pub fn compare(&mut self, saved: &Self) {
        self.in_file = saved.in_file.clone();
        self.unsaved = self
            .pieces
            .items()
            .iter()
            .filter(|piece| self.in_file.get(&piece.item.id) != Some(&piece.words))
            .map(|piece| piece.item.id.clone())
            .collect();
    }
}

/// A new file with these events.
pub fn render(events: &[Event], sessions: &BTreeMap<Uuid, String>) -> String {
    let mut story = Story::default();
    story.spell(events, sessions);
    story.text(&day_numbers(events))
}

/// An event as the file gives it back: without the spaces around each line.
fn as_read(event: &Event) -> Event {
    let mut event = event.clone();
    event.title = clean(&event.title).trim().to_owned();
    event.result = clean(&event.result);
    for field in Field::ALL {
        if let Some(words) = field.words(&mut event) {
            let lines: Vec<_> = words.split('\n').map(str::trim).collect();
            *words = lines.join("\n");
        }
    }
    event
}

/// The text must give back the events it was written from. The first that it does not. A
/// session is not compared: its link follows the name of its note.
pub fn not_read_back<'a>(events: &'a [Event], read: &[Event]) -> Option<&'a Event> {
    let read: HashMap<_, _> = read.iter().map(|event| (&event.id, event)).collect();
    events.iter().find(|event| {
        read.get(&event.id).is_none_or(|read| {
            let same = |read: Event| Event {
                session: event.session,
                ..read
            };
            *read != *event && same(as_read(read)) != as_read(event)
        })
    })
}

/// Change only the words of rolled checks, for a World file that was renamed. Session links
/// belong to the session reader. `None`: nothing changes.
pub fn map_check_words(text: &str, change: impl Fn(&str) -> String) -> Option<String> {
    let mut after = String::new();
    let mut copied = 0;
    for row in rows(text).0 {
        for line in row.owned(Field::Checks) {
            let Some((label, value, at)) = labelled(&line.value) else {
                continue;
            };
            let (old, new) = (scalar(value), change(&scalar(value)));
            if old == new || Check::read(label, String::new()).is_none() {
                continue;
            }
            let start = line.range.start + at;
            after.push_str(&text[copied..start]);
            after.push_str(&serde_json::to_string(&new).unwrap_or_default());
            copied = start + value.len();
        }
    }
    (copied > 0).then(|| after + &text[copied..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> BTreeMap<Uuid, String> {
        BTreeMap::new()
    }

    /// The file after the DM changed its events with `change`.
    fn edited(
        text: &str,
        sessions: &BTreeMap<Uuid, String>,
        change: impl FnOnce(&mut Vec<Event>),
    ) -> String {
        let mut read = read(text, Some(sessions));
        change(&mut read.events);
        read.story.spell(&read.events, sessions);
        let after = read.story.text(&day_numbers(&read.events));
        assert_eq!(
            not_read_back(&read.events, &super::read(&after, Some(sessions)).events),
            None,
            "{after}"
        );
        after
    }

    fn event(kind: Kind, id: &str, title: &str) -> Event {
        Event {
            title: title.into(),
            ..Event::new(id.into(), kind, None)
        }
    }

    /// The order of changes and Undos leaves the DM's words intact, also across a re-read.
    #[test]
    fn undo_of_any_item_in_any_order_gives_back_the_dms_words() {
        let text = "---\n# Keep this comment\ntimeline_version: 2\n---\n\nThe road so far.\n\n\
            ## Day 01:   Begins\n  %% My words %%\n%% splat id=t-day %%\n\n\
            - Encounter: **Bridge** ^t-fight\n  - Result: Round 1 %% splat order=1 %%\n\n  - weather: rain\n\n\
            A paragraph from the DM.\n- Long rest ^t-rest\n- Travel: Road ^t-road\n  %% Keep this. %%\n  - Notes: Watch.\n    And listen.\n\n\
            ## Day 2\n%% splat id=t-two %%\n\n- Event: **Gate** ^t-gate\n%% Ask about the map. %%\n\nAfter the gate.\n";
        let sessions = none();
        // While an event is deleted, the file keeps every word that was not its own, also through
        // a new read of a file whose words around it changed.
        let Read {
            mut story,
            mut events,
            ..
        } = read(text, None);
        events.retain(|event| event.id != "t-gate" && event.id != "t-rest");
        story.spell(&events, &sessions);
        let deleted = story.text(&day_numbers(&events));
        let expected = text
            .replace("- Long rest ^t-rest\n", "")
            .replace("- Event: **Gate** ^t-gate\n", "");
        assert_eq!(deleted, expected, "a delete keeps the DM's comment");
        let outside = deleted.replace("A paragraph from the DM.", "The DM's new paragraph.");
        let old = std::mem::replace(&mut story, read(&outside, None).story);
        story.keep_hidden(old);
        let kept = story.text(&day_numbers(&events));
        assert_eq!(
            kept, outside,
            "keeping a removal changes no word of the file"
        );
        let at = story.show("t-rest").unwrap();
        events.insert(at, story.piece(at).unwrap().item.clone());
        let shown = "The DM's new paragraph.\n- Long rest ^t-rest\n\n- Travel: Road";
        assert!(story.text(&day_numbers(&events)).contains(shown));
        event_changes_match_the_reference(
            &sessions,
            Kind::Travel,
            concat!(
                "- Travel: **Rope bridge** ^t-bridge\n",
                "  - Notes: Changed.\n    - Twice: yes\n  - weather: rain\n",
            ),
        );
        event_changes_match_the_reference(
            &sessions,
            Kind::Day,
            concat!(
                "## Day 1: Rope bridge\n",
                "  - Notes: Changed.\n    - Twice: yes\n  - weather: rain\n",
                "%% splat id=t-bridge %%\n",
            ),
        );
    }

    fn event_changes_match_the_reference(
        sessions: &BTreeMap<Uuid, String>,
        changed_kind: Kind,
        changed_bridge: &str,
    ) {
        #[derive(Clone, Copy, Debug)]
        enum Change {
            Edit,
            Delete,
            Add,
        }
        use Change::{Add, Delete, Edit};

        const ORDERS: [[Change; 3]; 6] = [
            [Edit, Delete, Add],
            [Edit, Add, Delete],
            [Delete, Edit, Add],
            [Delete, Add, Edit],
            [Add, Edit, Delete],
            [Add, Delete, Edit],
        ];
        const INTRO: &str = "---\ntimeline_version: 2\n---\n\nThe road so far.\n\n";
        const TORCH: &str = "- Major event: **Torch** ^t-torch\n\n";
        const BRIDGE: &str = "- Encounter: Bridge ^t-bridge\n  - weather: rain\n";
        const BEFORE_GATE: &str = "\nA paragraph before the gate.\n";
        const GATE: &str = "- Event: **Gate** ^t-gate\n";
        const AFTER_GATE: &str = "\n%% Ask about the map. %%\n\n";
        const FORD: &str = "- Travel: Ford ^t-ford\n";
        const END: &str = "\nAfter the ford.\n";

        // The reference is just the words the DM placed in each part of the file. The
        // optional torch is inserted before the bridge. The gate's neighbours stay put.
        let words = |[edited, deleted, added]: [bool; 3]| {
            [
                INTRO,
                if added { TORCH } else { "" },
                if edited { changed_bridge } else { BRIDGE },
                BEFORE_GATE,
                if deleted { "" } else { GATE },
                AFTER_GATE,
                FORD,
                END,
            ]
            .concat()
        };
        let original = words([false; 3]);
        let position =
            |events: &[Event], id: &str| events.iter().position(|event| event.id == id).unwrap();

        for changes in ORDERS {
            for undos in ORDERS {
                for reread in [false, true] {
                    let Read {
                        mut story,
                        mut events,
                        ..
                    } = read(&original, None);
                    let mut active = [false; 3];
                    let mut before_bridge = None;

                    for (undoing, steps) in [(false, changes), (true, undos)] {
                        for change in steps {
                            active[change as usize] = !undoing;
                            match (change, undoing) {
                                (Edit, false) => {
                                    let at = position(&events, "t-bridge");
                                    before_bridge = story.piece(at).cloned();
                                    events[at].kind = changed_kind;
                                    events[at].title = "Rope bridge".into();
                                    events[at].notes = "Changed.\n- Twice: yes".into();
                                }
                                (Edit, true) => {
                                    let at = position(&events, "t-bridge");
                                    let before = before_bridge.take().unwrap();
                                    events[at] = before.item.clone();
                                    story.put_back(at, before);
                                }
                                (Delete, false) => {
                                    events.remove(position(&events, "t-gate"));
                                }
                                (Delete, true) => {
                                    let at = story.show("t-gate").unwrap();
                                    events.insert(at, story.piece(at).unwrap().item.clone());
                                }
                                (Add, false) => {
                                    events.insert(0, event(Kind::Event, "t-torch", "Torch"));
                                }
                                (Add, true) => {
                                    let at = position(&events, "t-torch");
                                    story.take_back(at);
                                    events.remove(at);
                                }
                            }
                            story.spell(&events, sessions);
                            let context = format!(
                                "{changed_kind:?}, change order {changes:?}, Undo order {undos:?}, \
                                 reread {reread}: {change:?}, undoing {undoing}"
                            );
                            let actual = story.text(&day_numbers(&events));
                            // On the last Undo, all three pieces are back to their original words.
                            let expected = words(active);
                            assert_eq!(actual, expected, "{context}");

                            let read_again = read(&actual, None);
                            let actual_ids: Vec<_> = read_again
                                .events
                                .iter()
                                .map(|event| event.id.as_str())
                                .collect();
                            let [_, deleted, added] = active;
                            let expected_ids: Vec<_> = [
                                added.then_some("t-torch"),
                                Some("t-bridge"),
                                (!deleted).then_some("t-gate"),
                                Some("t-ford"),
                            ]
                            .into_iter()
                            .flatten()
                            .collect();
                            assert_eq!(actual_ids, expected_ids, "{context}");
                            assert_eq!(
                                not_read_back(&events, &read_again.events),
                                None,
                                "{context}"
                            );
                            if reread {
                                let old = std::mem::replace(&mut story, read_again.story);
                                story.keep_hidden(old);
                                events = read_again.events;
                                assert_eq!(
                                    story.text(&day_numbers(&events)),
                                    expected,
                                    "{context}: reread"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn kind_words_read_in_any_case_and_an_item_without_an_id_gets_one() {
        for (label, kind) in [
            ("Fight", Kind::Encounter),
            ("Encounter", Kind::Encounter),
            ("Major event", Kind::Event),
            ("Event", Kind::Event),
            ("Travel", Kind::Travel),
            ("Short rest", Kind::ShortRest),
            ("Long rest", Kind::LongRest),
        ] {
            for label in [label.to_owned(), label.to_uppercase(), label.to_lowercase()] {
                for item in [format!("{label}: **At the bridge**"), label.clone()] {
                    let text = format!("- {item} ^t-one\n");
                    let (events, flags) = parse(&text);
                    assert_eq!((events[0].kind, flags.len()), (kind, 0), "{text}");
                    assert_eq!(edited(&text, &none(), |_| ()), text);
                    let text = format!("- {item}\r\n");
                    let id = parse(&text).0.remove(0).id;
                    assert_eq!(edited(&text, &none(), |_| ()), format!("- {item} ^{id}\n"));
                }
            }
        }
        let text = "- Travel: **Road** ^t-road\n  - Loot: 30 gp\n- Dance: Not read\n- Event: **Duplicate** ^t-road\n\nKeep this prose.\n";
        let (events, flags) = parse(text);
        assert_eq!((events.len(), flags.len()), (1, 2));
        assert_eq!(
            flags[0].message,
            "Line 3: Timeline item not read. Start it with Fight, Travel, Short rest, Long rest or Major event."
        );
        assert_eq!(edited(text, &none(), |_| ()), text);

        // A run says the kind. The DM's heading stays.
        let mut fight = event(Kind::LongRest, "t-linked", "Ford");
        fight.run = Some(Uuid::new_v4());
        fight.restores = true;
        let mixed = render(&[fight], &none());
        let (linked, flags) = parse(&mixed);
        assert_eq!((linked[0].kind, flags.len()), (Kind::Encounter, 1));
        assert_eq!(edited(&mixed, &none(), |_| ()), mixed);
    }

    #[test]
    fn every_write_renumbers_the_days() {
        let days = ["Start", "Bridge", "Storm"].map(|title| event(Kind::Day, title, title));
        let text = render(&days, &none());
        let headings = |text: &str| -> Vec<String> {
            let lines = text.lines().filter(|line| line.starts_with("## Day "));
            lines.map(str::to_owned).collect()
        };
        let removed = edited(&text, &none(), |events| drop(events.remove(1)));
        assert_eq!(headings(&removed), ["## Day 1: Start", "## Day 2: Storm"]);
        let moved = edited(&text, &none(), |events| events.rotate_right(1));
        assert_eq!(
            headings(&moved),
            ["## Day 1: Storm", "## Day 2: Start", "## Day 3: Bridge"]
        );
        let outside = text.replace("## Day 1:", "## Day 5:");
        let read = read(&outside, None);
        assert_eq!(read.days, HashMap::from([("Start".into(), 5)]));
        assert_eq!(
            read.flags[0].message,
            "Line 9: “Day 5” is day 1 in order. Splat renumbers it when it saves."
        );
        assert_eq!(edited(&outside, &none(), |_| ()), text);
        // A day titled `Day` keeps its title. The screen says `Day 1`.
        let text = render(&[event(Kind::Day, "t-day", "Day")], &none());
        assert!(text.contains("## Day 1: Day\n"), "{text}");
        let day = &parse(&text).0[0];
        assert_eq!(
            (day.title.as_str(), day.label(1).as_str()),
            ("Day", "Day 1")
        );
        assert!(crate::timeline::reference(day, 1).ends_with("|Day 1: Day]]"));
    }

    #[test]
    fn a_session_link_wins_over_the_saved_id_when_it_names_one_session() {
        let [first, second, gone] = [1, 2, 3].map(Uuid::from_u128);
        let sessions = BTreeMap::from([(first, "Session 1".into()), (second, "Session 2".into())]);
        let text = format!(
            "- Travel: **Road** ^t-road\n  - Session: [[Session 2]]\n  %% splat session={first} %%\n\nDM prose.\n"
        );
        let found = |text: &str| {
            let read = read(text, Some(&sessions));
            (read.events[0].session, read.flags.len())
        };
        assert_eq!(found(&text), (Some(second), 0));
        for session in [Some(first), None] {
            let after = edited(&text, &sessions, |events| events[0].session = session);
            assert_eq!(found(&after), (session, 0), "{after}");
            assert!(after.ends_with("\nDM prose.\n"));
        }
        assert_eq!(
            found(&text.replace("Session 2]]", "Missing]]")),
            (Some(first), 1)
        );
        // The saved session has no note now, and a new note took its name.
        let text = text.replace(&first.to_string(), &gone.to_string());
        assert_eq!(found(&text), (Some(gone), 1));
    }

    #[test]
    fn an_edit_changes_only_its_own_lines() {
        let [second, third, stale] = [2, 3, 4].map(Uuid::from_u128);
        let text = format!(
            "- Encounter: **Bridge** ^t-fight\n  - Result: Round 1 %% splat order=1 continued_in={second},oops %%\n  - weather: rain\n\n  - Session: [[Old]]\n  %% splat continued_in={stale} %%\n\nProse.\n"
        );
        let (events, flags) = parse(&text);
        assert_eq!(flags.len(), 1, "the ID that was not read is named");
        assert!(events[0].is_in(Some(second)) && !events[0].is_in(Some(stale)));
        let after = edited(&text, &none(), |events| {
            events[0].record_play(Some(third), 3);
            events[0].result = "Round 2".into();
        });
        let line = format!("order=3 continued_in={second},{third},oops");
        assert!(after.contains(&format!("  - Result: Round 2 %% splat {line} %%\n  - weather: rain\n\n  - Session: [[Old]]\n")), "{after}");
        assert!(after.contains("oops order=3 %%\n\nProse.\n"), "{after}");
        assert!(!after.contains(&stale.to_string()));
        // An empty field has no line, and a field goes back in Splat's order.
        let text = "- Travel ^a\n  - Duration: 2 days\n  - Restores: maybe\n";
        let after = edited(text, &none(), |events| {
            events[0].duration.clear();
            events[0].place = "The ford".into();
            events[0].restores = true;
        });
        assert_eq!(
            after,
            "- Travel ^a\n  - Place: The ford\n  - Restores: yes\n"
        );
    }

    #[test]
    fn checks_go_on_their_own_lines_in_quotes() {
        let text = "- Travel: **Road** ^t-road\n  - Duration: 2 days\n  - weather: rain\n  %% splat order=3 %%\n\nDM prose.\n";
        let rolled = |key: &str| {
            edited(text, &none(), |events| {
                events[0].checks_table = Some(key.into());
                events[0].checks = vec![
                    Check::new(0, "3 · Rain.".into()),
                    Check::new(24, "17 · A toll gang: they want \"5 gp\" each.".into()),
                ];
            })
        };
        assert_eq!(
            rolled("road"),
            text.replace(
                "  - weather",
                "  - Checks table: road\n  - Check at 0h: \"3 · Rain.\"\n  - Check at 24h: \"17 · A toll gang: they want \\\"5 gp\\\" each.\"\n  - weather"
            )
        );
        // No table yet, and keys that YAML reads as a null or a number.
        for key in ["", "null", "~", "12"] {
            assert_eq!(parse(&rolled(key)).0[0].checks_table.as_deref(), Some(key));
        }
        // The DM's own plain words, and a rename of a World file inside them.
        let plain = rolled("road").replace("\"3 · Rain.\"", "3 · [[Wolf]] howls: twice.");
        let renamed = map_check_words(&plain, |words| words.replace("[[Wolf]]", "[[Lynx]]"));
        let renamed = renamed.unwrap();
        assert_eq!(
            renamed,
            plain.replace(
                "3 · [[Wolf]] howls: twice.",
                "\"3 · [[Lynx]] howls: twice.\""
            )
        );
        assert_eq!(map_check_words(&renamed, str::to_owned), None);
    }

    /// Words that would read as something else block the save, and are named.
    #[test]
    fn words_the_file_cannot_hold_are_found_before_the_write() {
        let mut road = event(Kind::Travel, "t-road", "Road ");
        road.extra.insert("weather".into(), "rain".into());
        road.notes = "One \n- Place: not a field\n  two".into();
        let read = |event: &Event| parse(&render(std::slice::from_ref(event), &none())).0;
        assert_eq!(
            not_read_back(std::slice::from_ref(&road), &read(&road)),
            None
        );
        assert_eq!(read(&road)[0].notes, "One\n- Place: not a field\ntwo");
        road.title = "*Road*".into();
        assert_eq!(
            not_read_back(std::slice::from_ref(&road), &read(&road)),
            Some(&road)
        );
    }
}
