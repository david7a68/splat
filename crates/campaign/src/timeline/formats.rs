use super::*;
use crate::content::{
    formats::comments,
    layout::{Cell, Flag, content_lines},
    links::{Edit, Inside, with_edits},
    list_formats::machine,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Place,
    Duration,
    Notes,
    Result,
    Restores,
    Session,
    Checks,
    Other,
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

    fn words(self, event: &mut Event) -> Option<&mut String> {
        Some(match self {
            Self::Place => &mut event.place,
            Self::Duration => &mut event.duration,
            Self::Notes => &mut event.notes,
            Self::Result => &mut event.result,
            _ => return None,
        })
    }

    fn lines(self, event: &Event, bad: &[String], sessions: &BTreeMap<Uuid, String>) -> String {
        let words = |label, value: &str| match value {
            "" => String::new(),
            value => format!("  - {label}: {}\n", value.replace('\n', "\n    ")),
        };
        match self {
            Self::Place => words("Place", &event.place),
            Self::Duration => words("Duration", &event.duration),
            Self::Notes => words("Notes", &event.notes),
            Self::Result => words("Result", &clean(&event.result)),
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
                let ids = event.continued_in.iter().map(Uuid::to_string);
                let ids: Vec<_> = ids.chain(bad.iter().cloned()).collect();
                if !ids.is_empty() {
                    terms.push(format!("continued_in={}", ids.join(",")));
                }
                if event.played_order > 0 || event.has_fight_result() {
                    terms.push(format!("order={}", event.played_order));
                }
                if event.hp_order > 0 {
                    terms.push(format!("hp_order={}", event.hp_order));
                }
                if let Some(within) = &event.within {
                    terms.push(format!("journey={} at={}", within.journey, within.at));
                }
                if !event.marker.is_empty() {
                    terms.push(format!("marker={}", URL_SAFE_NO_PAD.encode(&event.marker)));
                }
                if terms.is_empty() {
                    return String::new();
                }
                let indent = if event.kind == Kind::Day { "" } else { "  " };
                format!("{indent}%% splat {} %%\n", terms.join(" "))
            }
        }
    }
}

fn other_line((key, value): (&serde_yaml_ng::Value, &serde_yaml_ng::Value)) -> Option<String> {
    let yaml = serde_yaml_ng::to_string(value).unwrap_or_default();
    let value = match yaml.trim_end() {
        yaml if yaml.contains('\n') => serde_json::to_string(value).unwrap_or_default(),
        yaml => yaml.to_owned(),
    };
    Some(format!("  - {}: {value}\n", key.as_str()?))
}

fn checks_lines(event: &Event) -> String {
    let mut out = String::new();
    if let Some(key) = &event.checks_table {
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

fn head(event: &Event) -> String {
    let title = clean(&event.title);
    match (event.kind, title.trim()) {
        (Kind::Day, "") => "## Day 0\n".into(),
        (Kind::Day, title) => format!("## Day 0: {title}\n"),
        (kind, "") => format!("- {} ^{}\n", kind.word(), event.id),
        (kind, title) => format!("- {}: **{title}** ^{}\n", kind.word(), event.id),
    }
}

struct Row {
    event: Event,
    head: Cell,
    lines: Vec<(Cell, Field)>,
    end: usize,
    missing_id: bool,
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

    /// Where the id of an event without one goes in the file. A day has no place for it before
    /// it has a line for Splat.
    fn id_place(&self) -> Option<Edit> {
        let id = &self.event.id;
        if self.event.kind != Kind::Day {
            let end = self.head.range.start + self.head.value.len();
            return Some((end..end, format!(" ^{id}")));
        }
        const MARK: &str = "%% splat";
        let line = self.owned(Field::Machine).next()?;
        let at = line.range.start + line.value.find(MARK)? + MARK.len();
        Some((at..at, format!(" id={id}")))
    }

    fn words(&self, text: &str) -> String {
        let mut words = text[self.range()].to_owned();
        if self.missing_id {
            let id = || format!("\n%% splat id={} %%", self.event.id);
            let end = self.head.range.start + self.head.value.len();
            let (at, id) = self.id_place().unwrap_or_else(|| (end..end, id()));
            words.insert_str(at.start - self.head.range.start, &id);
        }
        if let Some((_, digits)) = written_day(&self.head.value) {
            let padded = words[digits.clone()].starts_with('0');
            let width = if padded { digits.len() } else { 1 };
            words.replace_range(digits, &"0".repeat(width));
        }
        words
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

fn stable_id(line: &Cell) -> String {
    use sha2::{Digest, Sha256};
    let line = format!("{}:{}", line.line, line.value);
    format!("t-{:x}", Sha256::digest(line.as_bytes()))[..12].into()
}

fn written_day(head: &str) -> Option<(u64, Range<usize>)> {
    let number = head.strip_prefix("## Day ")?.split(':').next()?.trim();
    let start = head.find(number)?;
    Some((number.parse().ok()?, start..start + number.len()))
}

fn meta(event: &mut Event, line: &Cell, bad: &mut (usize, Vec<String>)) {
    let text = &line.value;
    let number = |key| machine(text, key)?.parse::<u32>().ok().map(u64::from);
    let decoded = |key| {
        let bytes = URL_SAFE_NO_PAD.decode(machine(text, key)?).ok()?;
        String::from_utf8(bytes).ok()
    };
    for (key, target) in [("session", &mut event.session), ("run", &mut event.run)] {
        *target = machine(text, key).and_then(|raw| Uuid::parse_str(&raw).ok());
    }
    if let Some(raw) = machine(text, "continued_in") {
        bad.0 = line.line;
        for id in raw.split(',') {
            match Uuid::parse_str(id) {
                Ok(id) => drop(event.continued_in.insert(id)),
                Err(_) => bad.1.push(id.to_owned()),
            }
        }
    }
    event.played_order = number("order").unwrap_or_default();
    event.hp_order = number("hp_order").unwrap_or_default();
    event.marker = decoded("marker").unwrap_or_default();
    if let (Some(journey), Some(at)) = (machine(text, "journey"), number("at")) {
        event.within = Some(Within { journey, at });
    }
}

fn unknown_value(value: &str) -> serde_yaml_ng::Value {
    serde_yaml_ng::from_str(value).unwrap_or_else(|_| value.into())
}

/// Whether two values read alike: the same kind, and the same parts in each list and mapping. Only
/// the words in the parts can differ, and a key can hold a link too.
fn same_shape(a: &serde_yaml_ng::Value, b: &serde_yaml_ng::Value) -> bool {
    use serde_yaml_ng::Value;
    match (a, b) {
        (Value::Sequence(a), Value::Sequence(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_shape(a, b))
        }
        (Value::Mapping(a), Value::Mapping(b)) => {
            let mut both = a.iter().zip(b);
            a.len() == b.len()
                && both.all(|((a_key, a), (b_key, b))| same_shape(a_key, b_key) && same_shape(a, b))
        }
        (Value::Tagged(a), Value::Tagged(b)) => a.tag == b.tag && same_shape(&a.value, &b.value),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

fn scalar(value: &str) -> String {
    match unknown_value(value) {
        serde_yaml_ng::Value::String(words) => words,
        serde_yaml_ng::Value::Null => String::new(),
        _ => value.to_owned(),
    }
}

fn labelled(raw: &str) -> Option<(&str, &str, usize)> {
    let (label, value) = raw.trim_start().strip_prefix("- ")?.split_once(':')?;
    let start = raw.len() - value.trim_start().len();
    Some((label, value.trim(), start))
}

fn rows(text: &str) -> (Vec<Row>, Vec<Flag>, HashSet<String>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut flags = Vec::new();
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
            meta(event, &line, &mut row.bad);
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
            if line.range.start == row.end && !raw.trim().is_empty() && !raw.starts_with('%') {
                row.end = line.range.end;
            }
            continue;
        };
        row.own(line, field);
    }
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    rows.retain_mut(|row| {
        if row.event.run.is_some() && row.event.kind != Kind::Encounter {
            let words = "This event links to a fight. Record a rest separately.";
            flags.push(Flag::new(row.head.line, words.into()));
            row.event.kind = Kind::Encounter;
        }
        if !row.bad.1.is_empty() {
            flags.push(Flag::new(row.bad.0, "Fix continued_in in Timeline.md. Use session IDs separated by commas without spaces.".into()));
        }
        let first = seen.insert(row.event.id.clone());
        if !first {
            duplicates.insert(row.event.id.clone());
            flags.push(Flag::new(row.head.line, "Duplicate timeline id".into()));
        }
        first
    });
    (rows, flags, duplicates)
}

fn resolve_links(rows: &mut [Row], sessions: &BTreeMap<Uuid, String>, flags: &mut Vec<Flag>) {
    let mut names = HashMap::new();
    for (&id, name) in sessions {
        names
            .entry(name.to_ascii_lowercase())
            .and_modify(|only| *only = None)
            .or_insert(Some(id));
    }
    for row in rows {
        let saved = row.event.session;
        let gone = saved.is_some_and(|saved| !sessions.contains_key(&saved));
        let mut session = saved;
        for line in row.owned(Field::Session) {
            let value = labelled(&line.value).map_or("", |(_, value, _)| value);
            let target = Inside::whole(value).unwrap_or(Inside::of(value)).target;
            let target = target.trim_end_matches(".md");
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

pub struct Read {
    pub story: Story,
    pub events: Vec<Event>,
    pub flags: Vec<Flag>,
    pub days: HashMap<String, u64>,
}

pub fn read_file(text: &str, sessions: Option<&BTreeMap<Uuid, String>>) -> Result<Read, String> {
    check_version(text)?;
    let read = read(text, sessions);
    if let Some(piece) = read.story.pieces.iter().find(|piece| {
        let event = &piece.event;
        event.has_fight_result()
            && event.played_order == 0
            && !piece.words.lines().any(|line| {
                line.trim_start().starts_with("%% splat ")
                    && machine(line, "order").as_deref() == Some("0")
            })
    }) {
        return Err(format!(
            "Give fight “{}” a positive order in its Splat comment.",
            piece.event.label(0)
        ));
    }
    Ok(read)
}

pub fn read(text: &str, sessions: Option<&BTreeMap<Uuid, String>>) -> Read {
    let mut text = splat_content::normalise_line_endings(text);
    if !text.ends_with('\n') {
        text.to_mut().push('\n');
    }
    let (mut rows, mut flags, duplicates) = rows(&text);
    if let Some(sessions) = sessions {
        resolve_links(&mut rows, sessions, &mut flags);
    }
    let events: Vec<_> = rows.iter().map(|row| row.event.clone()).collect();
    let mut days = HashMap::new();
    let mut first = None;
    for (row, day) in rows.iter().zip(day_numbers(&events)) {
        if let Some((typed, _)) = written_day(&row.head.value).filter(|(typed, _)| *typed != day) {
            days.insert(row.event.id.clone(), typed);
            first.get_or_insert((row.head.line, typed, day));
        }
    }
    if let Some((line, typed, day)) = first {
        let message = match days.len() {
            1 => format!("“Day {typed}” is day {day} in order. Splat renumbers it when it saves."),
            count => format!(
                "{count} day numbers differ from the clock, starting here. Splat renumbers them when it saves."
            ),
        };
        flags.push(Flag::new(line, message));
    }
    flags.sort_by_key(|flag| flag.line);
    let mut starts = rows.iter().map(|row| row.range().start);
    let mut story = Story {
        duplicates,
        pieces: Vec::new(),
        gaps: vec![text[..starts.next().unwrap_or(text.len())].to_owned()],
        saved: HashMap::new(),
    };
    let starts: Vec<_> = starts.chain([text.len()]).collect();
    for (row, next) in rows.iter().zip(starts) {
        story.pieces.push(Piece {
            event: row.event.clone(),
            words: row.words(&text).into(),
        });
        story.gaps.push(text[row.range().end..next].to_owned());
    }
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

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub event: Event,
    pub words: Arc<str>,
}

impl Piece {
    /// Splat owns only the single Result line it wrote. A second field can
    /// hide the first one's words in the parsed event.
    pub fn automatic_result(&self, past_outcomes: &BTreeSet<String>) -> Option<&str> {
        let result = self.event.result.as_str();
        let (rows, ..) = rows(&self.words);
        let mut fields = rows.first()?.owned(Field::Result);
        let line = fields.next();
        if fields.next().is_some() {
            return None;
        }
        if result.is_empty() {
            return Some(result);
        }
        if line?.value.strip_prefix("  - Result: ")? != result {
            return None;
        }
        let (words, round) = result.rsplit_once(' ')?;
        if round.parse::<u64>().ok()?.to_string() != round {
            return None;
        }
        // Sync or a missed save can leave the Timeline several rounds behind.
        let automatic = matches!(words, "Round" | "Ended in round")
            || words
                .strip_suffix(", round")
                .is_some_and(|outcome| past_outcomes.contains(outcome));
        automatic.then_some(result)
    }
}

/// The file as pieces and the words between them, which Splat never writes.
#[derive(Clone, Debug)]
pub struct Story {
    pub pieces: Vec<Piece>,
    /// A second event with this id remains in the gaps.
    duplicates: HashSet<String>,
    gaps: Vec<String>,
    saved: HashMap<String, Arc<str>>,
}

/// A removed event, with what its Undo needs to put the file back.
#[derive(Clone, Debug)]
pub struct Removed {
    pub piece: Piece,
    /// The events before it, the nearest first, and the one after it.
    before: Vec<String>,
    next: Option<String>,
    around: [String; 2],
    joined: String,
}

impl Default for Story {
    fn default() -> Self {
        Self {
            pieces: Vec::new(),
            duplicates: HashSet::new(),
            gaps: vec![format!(
                "---\ntimeline_version: {VERSION}\n---\n\n# Timeline\n\nEdit this list in Obsidian or in Splat.\n\n"
            )],
            saved: HashMap::new(),
        }
    }
}

impl Story {
    /// Make the pieces those of `events`. Answers the ids of the events that changed.
    pub fn follow(&mut self, events: &[Event], sessions: &BTreeMap<Uuid, String>) -> Vec<String> {
        let mut changed = Vec::new();
        let wanted: HashSet<&str> = events.iter().map(|event| event.id.as_str()).collect();
        for at in (0..self.pieces.len()).rev() {
            if !wanted.contains(self.pieces[at].event.id.as_str()) {
                changed.push(self.remove(at, false).piece.event.id);
            }
        }
        for (at, event) in events.iter().enumerate() {
            match self.pieces[at..]
                .iter()
                .position(|p| p.event.id == event.id)
            {
                Some(0) => {}
                Some(later) => {
                    let piece = self.pieces.remove(at + later);
                    self.pieces.insert(at, piece);
                }
                None => {
                    let mut new = Event::new(event.id.clone(), event.kind, None);
                    new.title.clone_from(&event.title);
                    let words = head(&new) + &Field::Machine.lines(&new, &[], sessions);
                    let words = words.into();
                    self.insert(at, Piece { event: new, words });
                }
            }
            if self.edit(at, event, sessions) {
                changed.push(event.id.clone());
            }
        }
        changed
    }

    /// Write the fields that differ in event `at`, and leave its other words.
    pub fn edit(&mut self, at: usize, event: &Event, sessions: &BTreeMap<Uuid, String>) -> bool {
        let old = &self.pieces[at];
        if old.event == *event {
            return false;
        }
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for row in rows(&old.words).0.iter().take(1) {
            if (row.event.kind, &row.event.title) != (event.kind, &event.title) {
                edits.push((row.head.range.clone(), head(event)));
            }
            for field in Field::ALL {
                let lines = field.lines(event, &row.bad.1, sessions);
                let before = match field {
                    Field::Session => &old.event,
                    _ => &row.event,
                };
                if lines == field.lines(before, &row.bad.1, sessions) {
                    continue;
                }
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
        self.pieces[at] = Piece {
            event: event.clone(),
            words: words.into(),
        };
        true
    }

    pub fn insert(&mut self, at: usize, piece: Piece) {
        self.pieces.insert(at, piece);
        self.gaps.insert(at.max(1), "\n".into());
    }

    pub fn duplicate_id(&self, id: &str) -> Option<&'static str> {
        self.duplicates
            .contains(id)
            .then_some("Two events in Timeline.md have this id. Nothing changed.")
    }

    pub fn place(&mut self, from: usize, to: usize) -> Result<(), &'static str> {
        // Copies stay in their gaps. Check every row that moves, so the
        // reverse move is safe over the same span.
        if !self.duplicates.is_empty()
            && let Some(why) = self.pieces[from.min(to)..=from.max(to)]
                .iter()
                .find_map(|piece| self.duplicate_id(&piece.event.id))
        {
            return Err(why);
        }
        let piece = self.pieces.remove(from);
        self.pieces.insert(to, piece);
        Ok(())
    }

    /// Take out event `at` and one blank line with it. The words around it join. `added`: this
    /// undoes an `insert`, so the blank line is always its own.
    pub fn remove(&mut self, at: usize, added: bool) -> Removed {
        let id = |piece: &Piece| piece.event.id.clone();
        let before = self.pieces[..at].iter().rev().map(id).take(100).collect();
        let next = self.pieces.get(at + 1).map(id);
        let piece = self.pieces.remove(at);
        let after = self.gaps.remove(at + 1);
        let gap = &mut self.gaps[at];
        let around = [gap.clone(), after.clone()];
        let blank = gap == "\n" || gap.ends_with("\n\n");
        let last = after.is_empty() && at == self.pieces.len();
        if blank && (added || last || after.starts_with('\n')) {
            gap.pop();
        }
        gap.push_str(&after);
        Removed {
            piece,
            before,
            next,
            around,
            joined: gap.clone(),
        }
    }

    /// Put a removed event back after the nearest event that stood before it, and answer the
    /// place.
    pub fn put_back(&mut self, removed: &Removed) -> usize {
        let find = |id: &String| self.pieces.iter().position(|piece| piece.event.id == *id);
        let before = removed.before.iter().find_map(find).map(|at| at + 1);
        let places = [before, removed.next.as_ref().and_then(find)];
        let mut places = places.into_iter().flatten().peekable();
        let first = places.peek().copied().unwrap_or(0);
        let exact = |at: &usize| self.gaps[*at] == removed.joined;
        let at = places.find(exact).unwrap_or(first);
        self.put_back_at(removed, at)
    }

    pub fn put_back_at(&mut self, removed: &Removed, at: usize) -> usize {
        let [before, after] = removed.around.clone();
        // An event that was added here since stands before the words that the delete joined.
        let end = match &removed.next {
            Some(next) => self.pieces.iter().position(|piece| piece.event.id == *next),
            None => Some(self.pieces.len()),
        };
        // An event that stood after it can stand before it now. The words between them split where
        // the delete joined them, so the words after both stay after both.
        if let Some(end) = end.filter(|end| *end < at)
            && self.gaps[end] == removed.joined
        {
            self.gaps[end] = before;
            self.gaps.insert(end + 1, after);
            self.pieces.insert(at, removed.piece.clone());
            return at;
        }
        if let Some(end) = end.filter(|end| *end > at)
            && self.gaps[at] == "\n"
            && removed.joined != "\n"
            && self.gaps[end] == removed.joined
        {
            self.gaps[end] = after;
            self.gaps.insert(at, before);
            self.pieces.insert(at, removed.piece.clone());
            return at;
        }
        let before = if self.gaps[at] == removed.joined {
            Some(before)
        } else {
            // The DM changed the words before it: they stay before it.
            let outside = self.gaps[at].strip_suffix(&*after);
            outside
                .filter(|words| words.ends_with('\n'))
                .map(str::to_owned)
        };
        if let Some(before) = before {
            self.pieces.insert(at, removed.piece.clone());
            self.gaps[at] = before;
            self.gaps.insert(at + 1, after);
        } else {
            self.insert(at, removed.piece.clone());
        }
        at
    }

    pub fn text(&self, days: &[u64]) -> String {
        let mut text = self.gaps[0].clone();
        for ((piece, gap), day) in self.pieces.iter().zip(&self.gaps[1..]).zip(days) {
            let mut rest = &*piece.words;
            if let Some((_, digits)) = written_day(rest.lines().next().unwrap_or_default()) {
                let width = digits.len();
                text.push_str(&rest[..digits.start]);
                text.push_str(&format!("{day:0width$}"));
                rest = &rest[digits.end..];
            }
            text.push_str(rest);
            text.push_str(gap);
        }
        text
    }

    pub fn words(&self, id: &str) -> Option<&Arc<str>> {
        let piece = self.pieces.iter().find(|piece| piece.event.id == id);
        piece.map(|piece| &piece.words)
    }

    pub fn unsaved(&self, at: usize) -> bool {
        let piece = &self.pieces[at];
        self.saved.get(&piece.event.id) != Some(&piece.words)
    }

    /// The pieces are the file's now.
    pub fn saved(&mut self) {
        let words = |piece: &Piece| (piece.event.id.clone(), piece.words.clone());
        self.saved = self.pieces.iter().map(words).collect();
    }

    pub fn compare(&mut self, file: &Self) {
        self.saved.clone_from(&file.saved);
    }
}

pub fn render(events: &[Event], sessions: &BTreeMap<Uuid, String>) -> String {
    let mut story = Story::default();
    story.follow(events, sessions);
    story.text(&day_numbers(events))
}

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

/// The edits that `find` gives for the words of the Timeline, in order, and whether a day keeps its
/// title.
///
/// The link of a `Session` line names a session, so it stays. A check and an own field are read as
/// the words of their value, and only there: `find` gets those words, and where the value starts.
/// For the rest it gets the whole text without these values. An edit goes into the value as the DM
/// wrote it. Where that gives other words (an escape, a quote), the value is written again. The id
/// of an event that has none comes from its title, so the event gets that id with the new title; a
/// day with no line for Splat has no place for one, and its title stays.
/// `None`: a list or a mapping would read in another way after its edit.
pub fn map_words(
    text: &str,
    mut find: impl FnMut(&str, Option<usize>) -> Vec<Edit>,
) -> Option<(Vec<Edit>, bool)> {
    // Text has a way of its own below, and a check is always text. YAML reads `[[Bram]]` as a list,
    // but here it is one link.
    let without_comment = |value: &str| {
        let comment = comments(value).first().map_or(0, |comment| comment.len());
        value[..value.len() - comment].trim_end().len()
    };
    let reads_alike = |value: &str, new: &str| {
        let one_link = Inside::whole(&value[..without_comment(value)]).is_some();
        let before = unknown_value(value);
        one_link || before.is_string() || same_shape(&before, &unknown_value(new))
    };
    let rows = if text.contains('[') {
        rows(text).0
    } else {
        Vec::new()
    };
    let (mut edits, mut values) = (Vec::new(), Vec::new());
    for (line, field) in rows.iter().flat_map(|row| &row.lines) {
        let Some((_, value, at)) = labelled(&line.value) else {
            continue;
        };
        if !matches!(field, Field::Checks | Field::Other) || !value.contains('[') {
            continue;
        }
        let start = line.range.start + at;
        let words = scalar(value);
        let end = match words == value {
            true => value.len(),
            false => without_comment(value),
        };
        values.push((start..start + end, "x".repeat(end)));
        let found = find(&words, Some(start));
        if found.is_empty() {
            continue;
        }
        let after = with_edits(&words, &found);
        let own = as_written(value, &words, found);
        let own = own.filter(|own| scalar(&with_edits(value, own)) == after);
        let own = own.unwrap_or_else(|| {
            let new = serde_json::to_string(&after).unwrap_or_default();
            vec![(0..end, new)]
        });
        if *field == Field::Other && !reads_alike(value, &with_edits(value, &own)) {
            return None;
        }
        let own = own.into_iter();
        edits.extend(own.map(|(at, new)| (start + at.start..start + at.end, new)));
    }
    let mut found = find(&with_edits(text, &values), None)
        .into_iter()
        .peekable();
    let mut before = |end: usize| {
        let next = || found.next_if(|(at, _)| at.start < end);
        std::iter::from_fn(next).collect::<Vec<_>>()
    };
    let mut title_stays = false;
    for row in &rows {
        edits.extend(before(row.head.range.start));
        let title = before(row.head.range.end);
        let id = row.id_place().filter(|_| row.missing_id);
        if title.is_empty() || !row.missing_id || id.is_some() {
            edits.extend(id.filter(|_| !title.is_empty()));
            edits.extend(title);
        } else {
            title_stays = true;
        }
        for (line, _) in row
            .lines
            .iter()
            .filter(|(_, field)| *field == Field::Session)
        {
            if let Some((_, value, at)) = labelled(&line.value) {
                let start = line.range.start + at;
                edits.extend(before(start));
                before(start + value.len());
            }
        }
    }
    edits.extend(before(text.len()));
    edits.sort_by_key(|(at, _)| at.start);
    Some((edits, title_stays))
}

/// The edits of the words of a value, at the same words in the value as the DM wrote it.
fn as_written(value: &str, words: &str, edits: Vec<Edit>) -> Option<Vec<Edit>> {
    if value.starts_with(words) {
        return Some(edits);
    }
    let edits = edits.into_iter().map(|(at, new)| {
        let old = &words[at.clone()];
        let earlier = words[..at.start].matches(old).count();
        let (start, _) = value.match_indices(old).nth(earlier)?;
        Some((start..start + old.len(), new))
    });
    edits.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> BTreeMap<Uuid, String> {
        BTreeMap::new()
    }

    fn edited(
        text: &str,
        sessions: &BTreeMap<Uuid, String>,
        change: impl FnOnce(&mut Vec<Event>),
    ) -> String {
        let mut read = read(text, Some(sessions));
        change(&mut read.events);
        read.story.follow(&read.events, sessions);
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

    #[test]
    fn undo_in_any_order_gives_back_the_dms_words() {
        let text = "---\n# Keep this comment\ntimeline_version: 3\n---\n\nThe road so far.\n\n\
            ## Day 01:   Begins\n  %% My words %%\n%% splat id=t-day %%\n\n\
            - Encounter: **Bridge** ^t-fight\n  - Result: Round 1\n  %% splat order=1 %%\n\n  - weather: rain\n\n\
            A paragraph from the DM.\n- Long rest ^t-rest\n- Travel: Road ^t-road\n  %% Keep this. %%\n  - Notes: Watch.\n    And listen.\n\n\
            ## Day 2\n%% splat id=t-two %%\n\n- Event: **Gate** ^t-gate\n%% Ask about the map. %%\n\nAfter the gate.\n";
        let words = |story: &Story| {
            let events: Vec<_> = story.pieces.iter().map(|p| p.event.clone()).collect();
            story.text(&day_numbers(&events))
        };
        let at = |story: &Story, id: &str| story.pieces.iter().position(|p| p.event.id == id);
        for first in [0, 1] {
            let mut story = read(text, None).story;
            let removed = ["t-gate", "t-rest"].map(|id| {
                let at = at(&story, id).unwrap();
                story.remove(at, false)
            });
            let expected = text
                .replace("- Long rest ^t-rest\n", "")
                .replace("- Event: **Gate** ^t-gate\n", "");
            assert_eq!(words(&story), expected, "a delete keeps the DM's comment");
            let added = event(Kind::Event, "t-torch", "Torch");
            let mut events: Vec<_> = story.pieces.iter().map(|p| p.event.clone()).collect();
            events.insert(2, added);
            story.follow(&events, &none());
            story.put_back(&removed[first]);
            let torch = at(&story, "t-torch").unwrap();
            story.remove(torch, true);
            story.put_back(&removed[1 - first]);
            assert_eq!(words(&story), text);
        }
        // An event that came into the hole is still there when the delete goes back.
        for id in ["t-rest", "t-gate"] {
            let mut story = read(text, None).story;
            let hole = at(&story, id).unwrap();
            let removed = story.remove(hole, false);
            let mut events: Vec<_> = story.pieces.iter().map(|p| p.event.clone()).collect();
            events.insert(hole, event(Kind::Event, "t-torch", "Torch"));
            story.follow(&events, &none());
            story.put_back_at(&removed, hole);
            let torch = at(&story, "t-torch").unwrap();
            story.remove(torch, true);
            assert_eq!(words(&story), text, "{id}");
        }
        let mut story = read(text, None).story;
        let rest = story.remove(at(&story, "t-rest").unwrap(), false);
        let outside = words(&story).replace("A paragraph from the DM.", "New words.");
        let mut story = read(&outside, None).story;
        story.put_back(&rest);
        assert!(words(&story).contains("New words.\n- Long rest ^t-rest\n"));
    }

    #[test]
    fn a_delete_takes_one_blank_line_and_only_its_own() {
        for (text, left) in [
            (
                "Prose.\n\n- Travel ^t-road\n- Event ^t-a\n",
                "Prose.\n\n- Event ^t-a\n",
            ),
            (
                "- Event ^t-a\n\n- Travel ^t-road\n\nProse.\n",
                "- Event ^t-a\n\nProse.\n",
            ),
            ("- Event ^t-a\n\n- Travel ^t-road\n", "- Event ^t-a\n"),
        ] {
            let mut story = read(text, None).story;
            let road = |piece: &Piece| piece.event.id == "t-road";
            let removed = story.remove(story.pieces.iter().position(road).unwrap(), false);
            assert_eq!(story.text(&[1; 2]), left);
            story.put_back(&removed);
            assert_eq!(story.text(&[1; 2]), text);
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
        let (_, flags) = parse(&outside.replace("## Day 2:", "## Day 6:"));
        assert_eq!(flags.len(), 1, "one warning for all day numbers");
        let text = render(&[event(Kind::Day, "t-day", "Day")], &none());
        assert!(text.contains("## Day 1: Day\n"), "{text}");
        let day = &parse(&text).0[0];
        assert_eq!(
            (day.title.as_str(), day.label(1).as_str()),
            ("Day", "Day 1")
        );
        assert!(crate::timeline::reference(day, 1).ends_with("|Day 1]]"));

        let missing = "## Day 1\n%% splat order=3 %%\n";
        let id = &parse(missing).0[0].id;
        assert_eq!(
            edited(missing, &none(), |_| ()),
            format!("## Day 1\n%% splat id={id} order=3 %%\n")
        );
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
        let text = text.replace(&first.to_string(), &gone.to_string());
        assert_eq!(found(&text), (Some(gone), 1));
    }

    #[test]
    fn an_edit_changes_only_its_own_lines() {
        let [second, third, run] = [2, 3, 4].map(Uuid::from_u128);
        let text = format!(
            "- Encounter: **Bridge** ^t-fight\n  - Result: Round 1\n  - weather: rain\n\n  - Session: [[Old]]\n  %% splat run={run} continued_in={second},oops order=1 %%\n\nProse.\n"
        );
        let (events, flags) = parse(&text);
        assert_eq!(flags.len(), 1, "the ID that was not read is named");
        assert!(events[0].is_in(Some(second)));
        let after = edited(&text, &none(), |events| {
            events[0].record_play(Some(third), 3);
            events[0].result = "Round 2".into();
        });
        assert_eq!(
            after,
            text.replace("Round 1", "Round 2")
                .replace("oops order=1", &format!("{third},oops order=3"))
        );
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
        for key in ["", "null", "~", "12"] {
            assert_eq!(parse(&rolled(key)).0[0].checks_table.as_deref(), Some(key));
        }
    }

    #[test]
    fn another_name_in_a_link_leaves_each_other_word_and_each_id() {
        let wolf = |words: &str, _: Option<usize>| {
            let names = words.match_indices("[[Wolf").map(|(at, _)| at + 2..at + 6);
            names.map(|at| (at, "Lynx's".to_owned())).collect()
        };
        let text = "\
At [[Wolf]].

- Travel: **To [[Wolf]]** ^t-road
  - Check at 0h: 3 · [[Wolf]] howls: twice. # Words, because of the colon
  - Check at 6h: 3 · [[Wolf]] howls. # Keep this secret
  - Check at 24h: \"17 · \\\"5 gp\\\" for [[Wolf]].\" # Keep this too
  - Check at 48h: '9 · [[Wolf]].'  # And this
  - Session: [[Wolf]]
  - Notes: By [[Wolf]].
    And [[Wolf]].
  %% splat order=3 %%

## Day 1: By [[Wolf]]
%% splat order=4 %%

- Travel: By [[Wolf]]

My words on [[Wolf]].
";
        let ids = |text: &str| parse(text).0.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let [_, day, travel] = &ids(text)[..] else {
            panic!("three events");
        };
        let expected = text
            .replace("[[Wolf", "[[Lynx's")
            .replace("Session: [[Lynx's", "Session: [[Wolf")
            .replace("'9 · [[Lynx's]].'", "\"9 · [[Lynx's]].\"")
            .replace("%% splat order=4", &format!("%% splat id={day} order=4"))
            .replace(
                "- Travel: By [[Lynx's]]",
                &format!("- Travel: By [[Lynx's]] ^{travel}"),
            );
        let (after, title_stays) = map_words(text, wolf).unwrap();
        assert_eq!(
            (with_edits(text, &after), title_stays),
            (expected.clone(), false)
        );
        assert_eq!(ids(&expected), ids(text));
        assert_eq!(map_words(&expected, wolf), Some((Vec::new(), false)));
        // Without a line for Splat, a day would get one, and that moves the lines below it.
        let day = "## Day 1: By [[Wolf]]\n\n- Travel: [[Wolf]]\n";
        let (after, title_stays) = map_words(day, wolf).unwrap();
        assert!(title_stays);
        assert_eq!(ids(&with_edits(day, &after)), ids(day));
    }

    #[test]
    fn words_the_file_cannot_hold_are_found_before_the_write() {
        let mut road = event(Kind::Travel, "t-road", "Road ");
        road.extra.insert("weather".into(), "rain".into());
        road.notes = "One %% splat order=1 %% \n- Place: not a field\n  two".into();
        let read = |event: &Event| parse(&render(std::slice::from_ref(event), &none())).0;
        assert_eq!(
            not_read_back(std::slice::from_ref(&road), &read(&road)),
            None
        );
        assert_eq!(
            read(&road)[0].notes,
            "One %% splat order=1 %%\n- Place: not a field\ntwo"
        );
        road.title = "*Road*".into();
        assert_eq!(
            not_read_back(std::slice::from_ref(&road), &read(&road)),
            Some(&road)
        );
    }
}
