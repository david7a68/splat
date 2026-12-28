use super::*;
use crate::content::{
    layout::{Cell, Flag, content_lines, lines_and_code},
    links::{Edit, Inside, with_edits},
    list_formats::machine,
    written::{Fenced, fence_closed},
    yaml,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    borrow::Cow,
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

    fn lines(
        self,
        event: &Event,
        bad: &[String],
        sessions: &BTreeMap<Uuid, String>,
        indent: &str,
        depth: usize,
    ) -> String {
        let words = |label, value: &str| match value {
            "" => String::new(),
            value => format!("{indent}- {label}: {}\n", continued(value, depth)),
        };
        match self {
            Self::Place => words("Place", &event.place),
            Self::Duration => words("Duration", &event.duration),
            Self::Notes => words("Notes", &event.notes),
            Self::Result => words("Result", &clean(&event.result)),
            Self::Restores => words("Restores", if event.restores { "yes" } else { "" }),
            Self::Session => event
                .session
                .and_then(|id| sessions.get(&id))
                .map(|name| format!("{indent}- Session: [[{}]]\n", clean(name)))
                .unwrap_or_default(),
            Self::Checks => checks_lines(event, indent),
            Self::Other => event
                .extra
                .iter()
                .filter_map(|item| other_line(item, indent))
                .collect(),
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
                let indent = if event.kind == Kind::Day { "" } else { indent };
                format!("{indent}%% splat {} %%\n", terms.join(" "))
            }
        }
    }
}

/// A literal list item such as “- Place: …” in Notes must be deeper than the first
/// field. Code already protects its contents and keeps its own indent.
fn continued(value: &str, depth: usize) -> String {
    if depth < 4 || !value.contains("- ") {
        return value.replace('\n', "\n    ");
    }
    let code = Fenced::of(value);
    let mut lines = value.split('\n');
    let mut words = lines.next().unwrap_or_default().to_owned();
    let mut at = words.len() + 1;
    for line in lines {
        words.push_str("\n    ");
        if labelled(line).is_some() && !code.holds(at) {
            words.extend(std::iter::repeat_n(' ', depth - 3));
        }
        words.push_str(line);
        at += line.len() + 1;
    }
    words
}

fn other_line(
    (key, value): (&serde_yaml_ng::Value, &serde_yaml_ng::Value),
    indent: &str,
) -> Option<String> {
    let yaml = yaml::words(value).unwrap_or_default();
    let value = match yaml.trim_end() {
        yaml if yaml.contains('\n') => serde_json::to_string(value).unwrap_or_default(),
        yaml => yaml.to_owned(),
    };
    Some(format!("{indent}- {}: {value}\n", key.as_str()?))
}

fn checks_lines(event: &Event, indent: &str) -> String {
    let mut out = String::new();
    if let Some(key) = &event.checks_table {
        let key = clean(key);
        let key = if key.is_empty() || scalar(&key) == key {
            key
        } else {
            serde_json::to_string(&key).unwrap_or_default()
        };
        out.push_str(format!("{indent}- Checks table: {key}").trim_end());
        out.push('\n');
    }
    for check in &event.checks {
        let words = serde_json::to_string(&clean(&check.words)).unwrap_or_default();
        out.push_str(&format!("{indent}- {}: {words}\n", clean(&check.label)));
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
    /// Where the lines start that a later line of the same field took the place of. They are text
    /// of the DM.
    earlier: HashSet<usize>,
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

    /// One more line of a field with text. It keeps its indent until the row has all its lines.
    fn own_words(&mut self, line: Cell, field: Field) {
        if let Some(words) = field.words(&mut self.event) {
            words.push('\n');
            words.push_str(in_field(&line.value).unwrap_or_default());
        }
        self.own(line, field);
    }

    /// Text that is indented below the event goes with it, also after a blank line. So the words
    /// between the events can never read as words of another event.
    fn own_below(&mut self, text: &str, range: Range<usize>) {
        let mut end = range.start;
        for line in text[range].split_inclusive('\n') {
            end += line.len();
            if line.trim().is_empty() {
                continue;
            }
            if !line.starts_with([' ', '\t']) {
                break;
            }
            self.end = end;
        }
    }

    /// The lines of the DM: each one that is not blank and belongs to no field.
    fn own_text<'a>(&self, text: &'a str) -> Vec<&'a str> {
        let fields = self.lines.iter().map(|(line, _)| line);
        let fields = fields.chain([&self.head]).map(|line| line.range.start);
        let fields: HashSet<usize> = fields.filter(|at| !self.earlier.contains(at)).collect();
        let mut end = self.head.range.start;
        let lines = text[self.range()].split_inclusive('\n').filter(|line| {
            let start = end;
            end += line.len();
            !line.trim().is_empty() && !fields.contains(&start)
        });
        lines.collect()
    }

    fn owned(&self, field: Field) -> impl Iterator<Item = &Cell> {
        self.lines
            .iter()
            .filter(move |(line, of)| *of == field && !self.earlier.contains(&line.range.start))
            .map(|(line, _)| line)
    }

    fn session_line<'a>(&self, text: &'a str) -> Option<&'a str> {
        let line = self.owned(Field::Session).next()?;
        Some(&text[line.range.clone()])
    }

    /// In a field with one value the last line counts. Notes, a result and the checks take all.
    /// Gives whether an earlier line of the field stands above.
    fn last_counts(&mut self, field: Field, label: &str) -> bool {
        let one = |line: &Cell| match field {
            Field::Place | Field::Duration | Field::Restores | Field::Session => true,
            Field::Checks | Field::Other => {
                Check::read(label, String::new()).is_none() && has_label(&line.value, label)
            }
            Field::Notes | Field::Result | Field::Machine => false,
        };
        let lines = self.lines.iter();
        let lines = lines.filter(|(line, of)| *of == field && one(line));
        let lines: Vec<_> = lines.map(|(line, _)| line.range.start).collect();
        self.earlier.extend(&lines);
        !lines.is_empty()
    }

    /// Where a field replaces an old value. After a repeated label, clearing the field must
    /// leave the last label in place or the previous value will come back.
    fn replaced(&self, field: Field) -> Option<(&Cell, Option<&str>)> {
        let earlier =
            |(line, of): &&(Cell, Field)| *of == field && self.earlier.contains(&line.range.start);
        let mut earlier = self.lines.iter().filter(earlier).map(|(line, _)| line);
        // The first one has the label. The words of a field can go on below its line.
        let Some(first) = earlier.next() else {
            return Some((self.owned(field).next()?, None));
        };
        let above = earlier.next_back().unwrap_or(first).range.end;
        let line = self.owned(field).find(|line| line.range.start >= above)?;
        let (label, ..) = labelled(&first.value)?;
        Some((line, Some(label)))
    }

    /// When each line still has the same place, keep the other lines byte for byte,
    /// including a tab or an empty line in the middle of code.
    fn changed_lines(&self, field: Field, before: &str, after: &str) -> Option<Vec<Edit>> {
        let mut before = before.split_inclusive('\n');
        let mut after = after.split_inclusive('\n');
        let mut edits = Vec::new();
        for line in self.owned(field) {
            let (old, new) = (before.next()?, after.next()?);
            if !line.value.trim().eq_ignore_ascii_case(old.trim()) {
                return None;
            }
            if old != new {
                edits.push((line.range.clone(), new.to_owned()));
            }
        }
        (before.next().is_none() && after.next().is_none()).then_some(edits)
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

fn indent(line: &Cell) -> &str {
    &line.value[..line.value.len() - line.value.trim_start().len()]
}

fn labelled(raw: &str) -> Option<(&str, &str, usize)> {
    let (label, value) = raw.trim_start().strip_prefix("- ")?.split_once(':')?;
    let start = raw.len() - value.trim_start().len();
    Some((label, value.trim(), start))
}

fn has_label(line: &str, label: &str) -> bool {
    labelled(line).is_some_and(|(of, ..)| of.eq_ignore_ascii_case(label))
}

/// A line of a field, without the indent that puts it there. The other blanks are the DM's.
fn in_field(line: &str) -> Option<&str> {
    line.strip_prefix("    ").or(line.strip_prefix('\t'))
}

/// The words of a field as Splat shows them. Only the lines of code between marks keep an indent.
fn shown(words: &str) -> String {
    let code = Fenced::of(words);
    let mut end = 0;
    let lines = words.split('\n').map(|line| {
        let own = line.trim_start();
        end += line.len() + 1;
        match code.holds(end - 1 - own.len()) {
            true => line.trim_end(),
            false => own.trim_end(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

enum Below {
    Words(usize),
    Text(usize),
}

/// The lines below a field. Markdown can split one fenced block where its indent changes.
/// Give the whole block to the field, or keep all of it as text below the event.
fn below_field(text: &str, code: &[Range<usize>], line: &Cell, inline: bool) -> Option<Below> {
    let raw = line.value.trim_start();
    // When code starts on the label line, its closing mark can look like a new block in
    // the surrounding Markdown. It must not take in text below the field.
    let marks = !inline && Fenced::of(raw).holds(0);
    let mut words = line.value.starts_with("    ");
    if !words && !marks {
        return None;
    }
    let next = code.partition_point(|code| code.end <= line.range.start);
    let code = code.get(next).filter(|code| code.start < line.range.end);
    let limit = code.map_or(line.range.end, |code| code.end);
    let start = line.range.start;
    let (mut at, mut end) = (start, line.range.end);
    let mut markdown = None;
    for raw in text[start..].split_inclusive('\n') {
        if at >= limit {
            if !marks
                || !raw.starts_with([' ', '\t']) && !raw.trim().is_empty()
                || labelled(raw).is_some()
                || raw.trim_start().starts_with("%% splat ")
            {
                break;
            }
            // Look past a change of indent only for the end of this block. While the DM
            // is still typing it, the text below the Markdown block stays separate.
            markdown.get_or_insert((words, end));
        }
        at += raw.len();
        if in_field(raw).is_some() {
            end = at;
        } else if !raw.trim().is_empty() {
            words = false;
            end = at;
        }
        if marks && raw.trim_start().starts_with(['~', '`']) && fence_closed(&text[start..at]) {
            markdown = None;
            break;
        }
    }
    let (words, end) = markdown.unwrap_or((words, end));
    Some(if words {
        Below::Words(end)
    } else {
        Below::Text(end)
    })
}

fn rows(text: &str) -> (Vec<Row>, Vec<Flag>, HashSet<String>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut flags = Vec::new();
    let mut active = false;
    let (mut indent, mut child) = (None, None);
    let mut read = 0;
    let (lines, code) = lines_and_code(text);
    for line in lines {
        if line.range.start < read {
            continue;
        }
        // Indented code below an event, which no field takes, belongs to the event as other
        // indented text does.
        if let Some(row) = rows.last_mut().filter(|_| active) {
            row.own_below(text, read..line.range.start);
        }
        read = line.range.end;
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
                earlier: HashSet::new(),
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
        let depth = raw.len() - raw.trim_start().len();
        let field = if raw.trim_start().starts_with("%% splat ") {
            let event = &mut row.event;
            if event.kind == Kind::Day
                && let Some(id) = machine(raw, "id")
            {
                event.id = id;
                row.missing_id = false;
            }
            meta(event, &line, &mut row.bad);
            Field::Machine
        } else if let Some((label, value, at)) = labelled(raw)
            && depth <= *indent.get_or_insert(depth)
        {
            let field = Field::of(label);
            let follows = row.last_counts(field, label);
            let event = &mut row.event;
            if let Some(words) = field.words(event) {
                if words.is_empty() || matches!(field, Field::Place | Field::Duration) {
                    *words = value.into();
                } else if !value.is_empty() {
                    words.push('\n');
                    words.push_str(value);
                }
            } else if field == Field::Restores {
                match value.to_lowercase().as_str() {
                    "yes" => event.restores = true,
                    "no" => event.restores = false,
                    "" if follows => event.restores = false,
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
            child = field.words(event).map(|_| {
                let inline = Fenced::of(value).holds(0).then_some(line.range.start + at);
                (field, inline)
            });
            field
        } else if let Some((field, inline)) = child
            && let Some(block) = below_field(text, &code, &line, inline.is_some())
        {
            if inline.is_some_and(|start| fence_closed(&text[start..line.range.end])) {
                child = Some((field, None));
            }
            let end = match block {
                Below::Words(end) => end,
                Below::Text(end) => {
                    row.own_below(text, line.range.start..end);
                    read = end;
                    continue;
                }
            };
            read = line.range.start;
            for (below, raw) in text[read..end].split_inclusive('\n').enumerate() {
                let start = read;
                read += raw.len();
                let line = Cell {
                    range: start..read,
                    line: line.line + below,
                    value: raw.trim_end_matches('\n').into(),
                };
                row.own_words(line, field);
            }
            continue;
        } else {
            row.own_below(text, line.range);
            continue;
        };
        row.own(line, field);
    }
    if let Some(row) = rows.last_mut().filter(|_| active) {
        row.own_below(text, read..text.len());
    }
    let mut seen = HashSet::new();
    let mut duplicates = HashSet::new();
    rows.retain_mut(|row| {
        for field in Field::ALL {
            let words = field.words(&mut row.event);
            if let Some(words) = words.filter(|words| words.contains('\n')) {
                *words = shown(words);
            }
        }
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

/// The file name, without its folder and extension, as Timeline compares it.
pub fn session_link_key(stem: &str) -> String {
    stem.to_ascii_lowercase()
}

fn resolve_links(rows: &mut [Row], sessions: &BTreeMap<Uuid, String>, flags: &mut Vec<Flag>) {
    let mut names = HashMap::new();
    for (&id, name) in sessions {
        names
            .entry(session_link_key(name))
            .and_modify(|only| *only = None)
            .or_insert(Some(id));
    }
    for row in rows {
        let saved = row.event.session;
        let gone = saved.is_some_and(|saved| !sessions.contains_key(&saved));
        let mut session = saved;
        for line in row.owned(Field::Session) {
            let value = labelled(&line.value).map_or("", |(_, value, _)| value);
            if value.is_empty() && saved.is_none() {
                continue;
            }
            let target = Inside::whole(value).unwrap_or(Inside::of(value)).target;
            let target = target.trim_end_matches(".md");
            match names.get(&session_link_key(target)) {
                Some(&Some(id)) if !gone => session = Some(id),
                _ => {
                    let why = if saved.is_some() {
                        "Session link not found. The saved session id is used.".into()
                    } else {
                        format!("Session link {value} has no unique match. No session is linked.")
                    };
                    flags.push(Flag::new(line.line, why));
                }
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
        added: HashMap::new(),
        holes: Vec::new(),
        last_hole: 0,
        saved: HashMap::new(),
        placed: HashSet::new(),
        moved: HashSet::new(),
    };
    let starts: Vec<_> = starts.chain([text.len()]).collect();
    for (row, next) in rows.iter().zip(starts) {
        let words = row.words(&text).into();
        story.pieces.push(Piece::new(row.event.clone(), words));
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
    /// The last event and words that agreed, while `words` do not read back as `event`.
    base: Base,
}

type Base = Option<Arc<(Event, Arc<str>)>>;

/// Where a field that has no line goes.
#[derive(Clone, Copy)]
enum NewField {
    InOrder,
    BelowAll,
    /// Before code that has no end.
    BelowText,
    BelowHead,
}

/// What a draft keeps of a `Story`: the words of each event, and the words around them.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Parts {
    pieces: Vec<(Arc<str>, Base)>,
    between: Vec<String>,
}

impl Piece {
    fn new(event: Event, words: Arc<str>) -> Self {
        Self {
            event,
            words,
            base: None,
        }
    }

    /// The words with the fields of `event`. They start from the last words that read back, so
    /// words that do not read back leave nothing behind in the next ones.
    fn with(&self, event: &Event, sessions: &BTreeMap<Uuid, String>) -> Self {
        let known = || Arc::new((self.event.clone(), self.words.clone()));
        let base = self.base.clone().unwrap_or_else(known);
        let words = |new| edited(&base, event, sessions, new);
        // Indented text or code below an event can take a new field into it. A place is right when
        // the words read back as the event, and the lines of the DM are the same ones.
        let own = contents_as(&base.1, &base.0);
        let right = |words: &String| {
            let Some((now, link)) = contents_as(words, event) else {
                return false;
            };
            own.as_ref().is_none_or(|(old, line)| {
                now == *old && (base.0.session != event.session || link == *line)
            })
        };
        use NewField::{BelowAll, BelowHead, BelowText, InOrder};
        let ways = [InOrder, BelowAll, BelowText, BelowHead];
        let read = ways.into_iter().map(words).find(right);
        Self {
            event: event.clone(),
            base: read.is_none().then(|| base.clone()),
            words: read.unwrap_or_else(|| words(BelowHead)).into(),
        }
    }

    fn last_read(&self) -> (&Event, &str) {
        match self.base.as_deref() {
            Some((event, words)) => (event, words),
            None => (&self.event, &self.words),
        }
    }

    /// Whether the words hold text that no field shows. An older draft can have words that do not
    /// read back as its event, so there a field can have more lines than the event shows.
    pub fn has_own_text(&self) -> bool {
        let (event, words) = self.last_read();
        contents_as(words, event).is_none_or(|(own, _)| !own.is_empty())
    }

    /// Whether the text below the event, or its fields with it, has code marks with no end. They can
    /// hide each field.
    pub fn open_code(&self) -> bool {
        let (event, words) = self.last_read();
        let (own, _) = contents_as(words, event).unwrap_or_default();
        let own: String = own.into_iter().map(str::trim_start).collect();
        let open = |text: &str| Fenced::of(text).is_open(text);
        open(&own) || open(&self.words)
    }

    /// An unresolved link or a saved id can hide a Session line turning into plain text.
    pub fn displaced_link(&self) -> bool {
        fn line(text: &str) -> Option<&str> {
            session_line(text).map(|(line, _)| line)
        }
        self.base.as_deref().is_some_and(|(old, words)| {
            old.session == self.event.session && line(words) != line(&self.words)
        })
    }

    /// A hand-indented field whose words would change on the next read.
    pub fn indent_problem(&self, read: &Event) -> Option<String> {
        let (old, words) = self.last_read();
        let (rows, ..) = rows(words);
        let want = if read == &self.event || self.displaced_link() {
            old
        } else {
            &self.event
        };
        let (mut want, mut got) = (want.clone(), read.clone());
        for (line, field) in &rows.first()?.lines {
            let Some((name, ..)) = labelled(&line.value) else {
                continue;
            };
            let by = indent(line);
            if by == "  " || field.words(&mut want) == field.words(&mut got) {
                continue;
            }
            let depth = match by {
                " " => "one space".into(),
                "\t" => "a tab".into(),
                _ if by.contains('\t') => "an indent that includes a tab".into(),
                _ => format!("{} spaces", by.len()),
            };
            return Some(format!(
                "Check the indent below {name}. Its line starts with {depth}. Use two spaces before each field and any separate text."
            ));
        }
        None
    }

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
        if line?.value.trim_start().strip_prefix("- Result: ")? != result {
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
#[derive(Clone, Debug, PartialEq)]
pub struct Story {
    pub pieces: Vec<Piece>,
    /// A second event with this id remains in the gaps.
    duplicates: HashSet<String>,
    /// The words before the first piece and after each one. Where a deleted event stood, they stay
    /// in two parts, so its Undo gives back the file in any order of the Undos.
    gaps: Vec<String>,
    /// The part that holds the blank line of each event that Splat added. A move leaves it there.
    added: HashMap<String, usize>,
    /// The places that moved and deleted events left, and the places where moved events stand.
    holes: Vec<Hole>,
    last_hole: u64,
    /// The place and the words of each event in the file.
    saved: HashMap<String, (usize, Arc<str>)>,
    /// The events that the DM put at another place since the last save.
    pub placed: HashSet<String>,
    /// Those of them that are not in the order of the file now.
    moved: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Hole {
    id: u64,
    /// The event before it. The holes after one event stand in their order in the file.
    after: Option<String>,
    /// A deleted event stood here, between two parts of the words. At another hole, of a move or of
    /// an add that went back, the words are whole.
    split: bool,
}

/// The words between two events from their parts, and where each part but the last one ends in
/// them. A deleted event takes one blank line with it. `last`: no event comes after them.
fn joined(parts: &[String], last: bool) -> (String, Vec<usize>) {
    let (mut words, mut ends) = (parts[0].clone(), Vec::new());
    for at in 1..parts.len() {
        let next = parts[at..].iter().find(|part| !part.is_empty());
        let blank = words == "\n" || words.ends_with("\n\n");
        if blank && next.map_or(last, |next| next.starts_with('\n')) {
            words.pop();
        }
        ends.push(words.len());
        // The blank line can come from a part before the last one.
        ends.iter_mut().for_each(|end| *end = words.len().min(*end));
        words.push_str(&parts[at]);
    }
    (words, ends)
}

/// The parts of `words`, which another program can have written in place of the joined `parts`: at
/// most one part changed. The parts give exactly `words` again.
fn parts_of(words: &str, (parts, was_last): (&[String], bool), last: bool) -> Option<Vec<String>> {
    let (was, ends) = joined(parts, was_last);
    let fits = |parts: &[String]| joined(parts, last).0 == words;
    if fits(parts) {
        return Some(parts.to_vec());
    }
    (0..parts.len()).find_map(|at| {
        // A place that is not in the words is not known, and must not stop Splat.
        let from = if at == 0 { 0 } else { *ends.get(at - 1)? };
        let to = ends.get(at).copied().unwrap_or(was.len());
        let own = words.strip_prefix(was.get(..from)?)?;
        let own = own.strip_suffix(was.get(to..)?)?;
        let own = Some(own).filter(|own| own.is_empty() || own.ends_with('\n'))?;
        ["", "\n"].iter().find_map(|blank| {
            let mut parts = parts.to_vec();
            parts[at] = format!("{own}{blank}");
            fits(&parts).then_some(parts)
        })
    })
}

impl Default for Story {
    fn default() -> Self {
        Self {
            pieces: Vec::new(),
            duplicates: HashSet::new(),
            gaps: vec![format!(
                "---\ntimeline_version: {VERSION}\n---\n\n# Timeline\n\nEdit this list in Obsidian or in Splat.\n\n"
            )],
            added: HashMap::new(),
            holes: Vec::new(),
            last_hole: 0,
            saved: HashMap::new(),
            placed: HashSet::new(),
            moved: HashSet::new(),
        }
    }
}

/// The active link as written, and the id the event would have without resolving links.
fn session_line(text: &str) -> Option<(&str, Option<Uuid>)> {
    let (rows, ..) = rows(text);
    let row = rows.first()?;
    Some((row.session_line(text)?, row.event.session))
}

fn same_handwritten_link(was: &str, now: &str) -> bool {
    matches!(session_line(was), Some((line, None)) if session_line(now) == Some((line, None)))
}

impl Piece {
    /// A handwritten link can find its first session or lose a deleted one. Undo can restore
    /// words that are no longer in the file, so compare with this piece's last good reading.
    fn follows_link(&self, now: &Self, sessions: &BTreeMap<Uuid, String>) -> bool {
        match (self.event.session, now.event.session) {
            (None, Some(_)) => {}
            (Some(id), None) if !sessions.contains_key(&id) => {}
            _ => return false,
        }
        same_handwritten_link(self.last_read().1, &now.words)
    }

    /// Nothing but the resolution of the link can differ from what the act left.
    pub fn still_matches(&self, now: &Self, sessions: &BTreeMap<Uuid, String>) -> bool {
        if self == now {
            return true;
        }
        if !self.follows_link(now, sessions) {
            return false;
        }
        let mut expected = self.clone();
        expected.event.session = now.event.session;
        *now == expected
    }

    /// Carry a new reading across a change to another field, never across a Session change.
    pub fn keep_link_owner(&mut self, left: &Self, owner: Option<Uuid>) {
        if left.event.session != owner
            && self.event.session == left.event.session
            && same_handwritten_link(&self.words, &left.words)
        {
            self.event.session = owner;
        }
    }
}

impl Story {
    /// A hand-written link follows creation and deletion. A rename or reassignment still needs
    /// the DM's decision. Keep the old owner in memory until the write succeeds.
    pub fn with_session_changes<'a>(
        &self,
        events: &'a [Event],
        read: &Read,
        sessions: &BTreeMap<Uuid, String>,
    ) -> Cow<'a, [Event]> {
        let mut expected = Cow::Borrowed(events);
        for (at, event) in events.iter().enumerate() {
            let Some((index, _)) = read.story.saved.get(&event.id) else {
                continue;
            };
            let now = &read.story.pieces[*index];
            if self.pieces[at].follows_link(now, sessions) {
                expected.to_mut()[at].session = now.event.session;
            }
        }
        expected
    }

    /// Make the pieces those of `events`. Answers the ids of the events that changed.
    pub fn follow(&mut self, events: &[Event], sessions: &BTreeMap<Uuid, String>) -> Vec<String> {
        let mut changed = Vec::new();
        let wanted: HashSet<&str> = events.iter().map(|event| event.id.as_str()).collect();
        for at in (0..self.pieces.len()).rev() {
            if !wanted.contains(self.pieces[at].event.id.as_str()) {
                changed.push(self.remove(at, false).0.event.id);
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
                    let words = head(&new) + &Field::Machine.lines(&new, &[], sessions, "  ", 2);
                    let words = words.into();
                    self.insert(at, Piece::new(new, words));
                }
            }
            if self.edit(at, event, sessions) {
                changed.push(event.id.clone());
            }
        }
        self.find_moved();
        changed
    }

    /// Write the fields that differ in event `at`, and leave its other words.
    pub fn edit(&mut self, at: usize, event: &Event, sessions: &BTreeMap<Uuid, String>) -> bool {
        let old = &self.pieces[at];
        if old.event == *event {
            return false;
        }
        self.pieces[at] = old.with(event, sessions);
        true
    }

    /// A new event stands directly after the event before it, or in the hole there.
    pub fn insert(&mut self, at: usize, piece: Piece) {
        let id = piece.event.id.clone();
        self.pieces.insert(at, piece);
        let part = self.part(at.max(1), at);
        self.set_parts(part..part, vec!["\n".into()]);
        self.added.insert(id, part);
    }

    fn set_parts(&mut self, range: Range<usize>, parts: Vec<String>) {
        for part in self.added.values_mut().filter(|part| **part >= range.end) {
            *part = *part + parts.len() - range.len();
        }
        self.gaps.splice(range, parts);
    }

    /// The part of the words that is part `n` when no event is deleted. The splits up to `slot`
    /// come before it.
    fn part(&self, n: usize, slot: usize) -> usize {
        let split = self.holes.iter().filter(|hole| hole.split);
        n + split
            .filter(|hole| self.slot(hole.after.as_deref()) <= Some(slot))
            .count()
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.pieces.iter().position(|piece| piece.event.id == id)
    }

    /// The place directly after an event.
    fn slot(&self, after: Option<&str>) -> Option<usize> {
        after.map_or(Some(0), |id| Some(self.position(id)? + 1))
    }

    fn before(&self, at: usize) -> Option<String> {
        Some(self.pieces[at.checked_sub(1)?].event.id.clone())
    }

    /// The parts of the words before the first event and after each one, with the holes there.
    fn slots(&self) -> impl Iterator<Item = (Option<&str>, &[String], Vec<&Hole>)> {
        let mut holes: HashMap<_, Vec<_>> = HashMap::new();
        for hole in &self.holes {
            holes.entry(hole.after.as_deref()).or_default().push(hole);
        }
        let ids = self.pieces.iter().map(|piece| Some(&*piece.event.id));
        let mut parts = &self.gaps[..];
        std::iter::once(None).chain(ids).map(move |id| {
            let holes = holes.remove(&id).unwrap_or_default();
            let gone = holes.iter().filter(|hole| hole.split).count();
            let (own, rest) = parts.split_at(gone + 1);
            parts = rest;
            (id, own, holes)
        })
    }

    /// Event `at` goes away. Its hole comes before the holes after it.
    fn leave(&mut self, at: usize, split: bool) -> u64 {
        let before = self.before(at);
        let id = Some(&self.pieces[at].event.id);
        let after = self.holes.extract_if(.., |hole| hole.after.as_ref() == id);
        let after: Vec<_> = after.collect();
        let hole = self.stand(at, split);
        let after = after.into_iter().map(|hole| Hole {
            after: before.clone(),
            ..hole
        });
        self.holes.extend(after);
        hole
    }

    fn stand(&mut self, at: usize, split: bool) -> u64 {
        self.last_hole += 1;
        let (id, after) = (self.last_hole, self.before(at));
        self.holes.push(Hole { id, after, split });
        id
    }

    /// The place where event `id` goes into a hole.
    fn fill(&mut self, hole: u64, id: &str) -> Option<(usize, bool)> {
        let n = self.holes.iter().position(|of| of.id == hole)?;
        let Hole { after, split, .. } = self.holes.remove(n);
        for hole in &mut self.holes[n..] {
            if hole.after == after {
                hole.after = Some(id.to_owned());
            }
        }
        Some((self.slot(after.as_deref())?, split))
    }

    /// A mark at the place where event `at` was put. It follows the Undos of its neighbours.
    pub fn mark(&mut self, at: usize) -> u64 {
        self.stand(at, false)
    }

    /// The event before a mark now. `None` when the mark is gone.
    pub fn marked(&self, mark: u64) -> Option<Option<&str>> {
        let hole = self.holes.iter().find(|hole| hole.id == mark)?;
        Some(hole.after.as_deref())
    }

    pub fn end_mark(&mut self, mark: u64) {
        self.holes.retain(|hole| hole.id != mark);
    }

    /// Take the holes of `old`, which this story replaces. The words that another program wrote stay
    /// as they are. An event whose place is not sure in them comes back after the event before it.
    pub fn carry(&mut self, old: &Self) {
        self.last_hole = self.last_hole.max(old.last_hole);
        let own: HashSet<u64> = self.holes.iter().map(|hole| hole.id).collect();
        if old.holes.iter().all(|hole| own.contains(&hole.id)) {
            return;
        }
        let ids = self.pieces.iter().map(|piece| piece.event.id.clone());
        let ids: HashSet<String> = ids.collect();
        let mut after = None;
        for (id, parts, holes) in old.slots() {
            let here = id.is_none_or(|id| ids.contains(id));
            if here {
                after = id.map(str::to_owned);
            }
            let holes = holes.into_iter().filter(|hole| !own.contains(&hole.id));
            let mut holes: Vec<Hole> = holes.cloned().collect();
            if holes.is_empty() {
                continue;
            }
            let gone = holes.iter().filter(|hole| hole.split).count();
            let slot = self.slot(after.as_deref()).unwrap_or(0);
            let now = self.slots().nth(slot);
            let now = now.filter(|(_, own, _)| here && own.len() == 1 && parts.len() == gone + 1);
            let last = (
                id == old.pieces.last().map(|piece| &*piece.event.id),
                slot == self.pieces.len(),
            );
            let parts = now.and_then(|(_, own, _)| parts_of(&own[0], (parts, last.0), last.1));
            match parts {
                Some(parts) => {
                    let at = self.part(slot, slot);
                    self.set_parts(at..at + 1, parts);
                }
                None => holes.iter_mut().for_each(|hole| hole.split = false),
            }
            for hole in &mut holes {
                hole.after.clone_from(&after);
            }
            self.holes.extend(holes);
        }
    }

    pub fn duplicate_id(&self, id: &str) -> Option<&'static str> {
        self.duplicates
            .contains(id)
            .then_some("Two events in Timeline.md have this id. Nothing changed.")
    }

    /// Move event `at` after another one, or `into` the hole that an Undo goes back to. Answers the
    /// new place, and the hole at the old one.
    pub fn place(
        &mut self,
        at: usize,
        after: Option<&str>,
        into: Option<u64>,
    ) -> Result<(usize, u64), &'static str> {
        let id = self.pieces[at].event.id.clone();
        let holes = (self.holes.clone(), self.last_hole);
        let hole = self.leave(at, false);
        let into = into.and_then(|into| self.fill(into, &id));
        let to = into.map(|(slot, _)| slot).or_else(|| self.slot(after));
        let to = to.map(|slot| slot - usize::from(at < slot));
        // Copies stay in their gaps. Check every row that moves, so the
        // reverse move is safe over the same span.
        let why = match to {
            None => Some("That event is no longer in the timeline. Nothing changed."),
            Some(_) if self.duplicates.is_empty() => None,
            Some(to) => self.pieces[at.min(to)..=at.max(to)]
                .iter()
                .find_map(|piece| self.duplicate_id(&piece.event.id)),
        };
        let to = match (to, why) {
            (Some(to), None) => to,
            (_, why) => {
                (self.holes, self.last_hole) = holes;
                return Err(why.unwrap_or_default());
            }
        };
        let piece = self.pieces.remove(at);
        self.pieces.insert(to, piece);
        self.placed.insert(id);
        Ok((to, hole))
    }

    /// Take out event `at`, and answer it with its hole. `added`: this undoes an `insert`, so the
    /// blank line that came with it goes too.
    pub fn remove(&mut self, at: usize, added: bool) -> (Piece, u64) {
        if added {
            let own = self.added.remove(&self.pieces[at].event.id);
            if let Some(part) = own.filter(|part| self.gaps[*part] == "\n") {
                self.set_parts(part..part + 1, Vec::new());
            } else {
                // The file was read again since.
                let part = self.part(at, at);
                let (words, _) = joined(&self.gaps[part..part + 2], at + 1 == self.pieces.len());
                self.set_parts(part..part + 2, vec![words]);
            }
        }
        let hole = self.leave(at, !added);
        (self.pieces.remove(at), hole)
    }

    /// Put a removed event back into its hole, and answer the place.
    pub fn put_back(&mut self, piece: Piece, hole: u64) -> usize {
        match self.fill(hole, &piece.event.id) {
            Some((at, true)) => {
                self.pieces.insert(at, piece);
                at
            }
            place => {
                let at = place.map_or(self.pieces.len(), |(at, _)| at);
                self.insert(at, piece);
                at
            }
        }
    }

    pub fn parts(&self) -> Parts {
        let pieces = self.pieces.iter();
        Parts {
            pieces: pieces.map(|p| (p.words.clone(), p.base.clone())).collect(),
            between: self.between().map(Cow::into_owned).collect(),
        }
    }

    /// The story of a draft: the parts that it kept, with their events. They are not read from the
    /// text again, so no words can go to another event.
    pub fn of_parts(self, events: &[Event], parts: Parts) -> Self {
        let pieces = events.iter().cloned().zip(parts.pieces);
        let pieces = pieces.map(|(event, (words, base))| Piece { event, words, base });
        Self {
            pieces: pieces.collect(),
            gaps: parts.between,
            ..self
        }
    }

    fn between(&self) -> impl Iterator<Item = Cow<'_, str>> {
        self.slots()
            .zip(0..)
            .map(|((_, parts, _), at)| match parts {
                [words] => Cow::Borrowed(&**words),
                _ => joined(parts, at == self.pieces.len()).0.into(),
            })
    }

    pub fn text(&self, days: &[u64]) -> String {
        let mut slots = self.between();
        let mut text = slots.next().unwrap_or_default().into_owned();
        for ((piece, gap), day) in self.pieces.iter().zip(slots).zip(days) {
            let mut rest = &*piece.words;
            if let Some((_, digits)) = written_day(rest.lines().next().unwrap_or_default()) {
                let width = digits.len();
                text.push_str(&rest[..digits.start]);
                text.push_str(&format!("{day:0width$}"));
                rest = &rest[digits.end..];
            }
            text.push_str(rest);
            text.push_str(&gap);
        }
        text
    }

    pub fn words(&self, id: &str) -> Option<&Arc<str>> {
        let piece = self.pieces.iter().find(|piece| piece.event.id == id);
        piece.map(|piece| &piece.words)
    }

    pub fn unsaved(&self, at: usize) -> bool {
        let piece = &self.pieces[at];
        let saved = self.saved.get(&piece.event.id);
        saved.is_none_or(|(_, words)| *words != piece.words)
    }

    pub fn moved(&self, at: usize) -> bool {
        self.moved.contains(&self.pieces[at].event.id)
    }

    /// An event that the DM put at another place has moved, unless it stands between the same events
    /// as in the file. The events that they did not touch have not moved.
    fn find_moved(&mut self) {
        self.moved.clear();
        if self.placed.is_empty() {
            return;
        }
        let place = |piece: &Piece| Some(self.saved.get(&piece.event.id)?.0);
        let stays = |piece: &Piece| !self.placed.contains(&piece.event.id);
        let mut next = usize::MAX;
        let mut ends = vec![next; self.pieces.len()];
        for (piece, end) in self.pieces.iter().zip(&mut ends).rev() {
            *end = next;
            if let Some(place) = place(piece).filter(|_| stays(piece)) {
                next = next.min(place);
            }
        }
        let (mut before, mut moved) = (None, HashSet::new());
        for (piece, end) in self.pieces.iter().zip(ends) {
            let Some(at) = place(piece) else { continue };
            if stays(piece) || (before < Some(at) && at < end) {
                before = before.max(Some(at));
            } else {
                moved.insert(piece.event.id.clone());
            }
        }
        self.moved = moved;
    }

    /// The pieces are the file's now.
    pub fn saved(&mut self) {
        let pieces = self.pieces.iter().enumerate();
        let saved = pieces.map(|(at, piece)| (piece.event.id.clone(), (at, piece.words.clone())));
        self.saved = saved.collect();
        self.placed.clear();
        self.moved.clear();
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

/// The words of the event `was`, with the fields of `event`.
fn edited(
    (was, text): &(Event, Arc<str>),
    event: &Event,
    sessions: &BTreeMap<Uuid, String>,
    new: NewField,
) -> String {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for row in rows(text).0.iter().take(1) {
        let as_known = reads_as(std::slice::from_ref(row), was);
        let (below, end) = match new {
            NewField::InOrder => (false, text.len()),
            NewField::BelowAll => (true, text.len()),
            NewField::BelowText => {
                // The first line of indented code is among these lines.
                let code = Fenced::of(text);
                let text_line =
                    |line: &Cell| !line.value.trim().is_empty() && !code.holds(line.range.end - 1);
                let last = content_lines(text).into_iter().rfind(text_line);
                (true, last.map_or(text.len(), |line| line.range.end))
            }
            NewField::BelowHead => (true, row.head.range.end),
        };
        if (was.kind, &was.title) != (event.kind, &event.title) {
            edits.push((row.head.range.clone(), head(event)));
        }
        let first = row.lines.iter().find(|(_, of)| *of != Field::Machine);
        let sibling = first.map_or("  ", |(line, _)| indent(line));
        for field in Field::ALL {
            let target = row.replaced(field);
            let by = match target {
                Some((line, _)) => indent(line),
                None if field == Field::Machine => "  ",
                None => sibling,
            };
            let render = |event| field.lines(event, &row.bad.1, sessions, by, sibling.len());
            let (before, mut lines) = (render(was), render(event));
            // A missing session and no session both render as empty. An explicit
            // removal must still clear the old link or a namesake can claim it.
            let clear_link =
                field == Field::Session && was.session.is_some() && event.session.is_none();
            if lines == before && !clear_link {
                continue;
            }
            // The text of an older draft can read as more words of the field. The lines after
            // those that hold its own words are then text of the DM.
            let own = field
                .words(&mut was.clone())
                .map(|words| words.split('\n').count());
            if as_known
                && own.is_some_and(|n| n > 1)
                && let Some(changes) = row.changed_lines(field, &before, &lines)
            {
                edits.extend(changes);
                continue;
            }
            let own = own.filter(|_| !as_known);
            let owned = row.owned(field).take(own.unwrap_or(usize::MAX));
            if let Some((line, repeated)) = target {
                if let Some(label) = repeated
                    && !lines.lines().any(|line| has_label(line, label))
                {
                    lines.insert_str(0, &format!("{by}- {label}:\n"));
                }
                let others = owned.filter(|other| other.range != line.range);
                edits.extend(others.map(|line| (line.range.clone(), String::new())));
                edits.push((line.range.clone(), lines));
            } else {
                let later = row.lines.iter().find(|(_, of)| *of > field && !below);
                let at = later.map_or(end, |(line, _)| line.range.start);
                edits.push((at..at, lines));
            }
        }
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    with_edits(text, &edits)
}

fn as_read(event: &Event) -> Event {
    let mut event = event.clone();
    event.title = clean(&event.title).trim().to_owned();
    event.result = clean(&event.result);
    event.checks_table = event.checks_table.filter(|key| !key.is_empty());
    for field in Field::ALL {
        if let Some(words) = field.words(&mut event) {
            *words = shown(words.trim_start_matches([' ', '\t']));
        }
    }
    event
}

fn reads_as(rows: &[Row], event: &Event) -> bool {
    // An isolated piece has no session index. Only the complete file resolves human links.
    let [row] = rows else { return false };
    let mut read = row.event.clone();
    read.session = event.session;
    same_words(&read, event)
}

fn same_words(read: &Event, event: &Event) -> bool {
    read == event || as_read(read) == as_read(event)
}

/// The DM's own lines and the active Session line. An isolated read cannot check the link by ID.
fn contents_as<'a>(words: &'a str, event: &Event) -> Option<(Vec<&'a str>, Option<&'a str>)> {
    let (rows, ..) = rows(words);
    reads_as(&rows, event).then(|| (rows[0].own_text(words), rows[0].session_line(words)))
}

pub fn not_read_back<'a>(events: &'a [Event], read: &[Event]) -> Option<&'a Event> {
    let read: HashMap<_, _> = read.iter().map(|event| (&event.id, event)).collect();
    events.iter().find(|event| {
        read.get(&event.id)
            .is_none_or(|read| !same_words(read, event))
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
        let comment = yaml::comments(value).first().map_or(0, |at| at.len());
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
            let [one, two] = [first, 1 - first].map(|n| removed[n].clone());
            story.put_back(one.0, one.1);
            let torch = at(&story, "t-torch").unwrap();
            story.remove(torch, true);
            story.put_back(two.0, two.1);
            assert_eq!(words(&story), text);
        }
        // An event that came into the hole is still there when the delete goes back.
        for id in ["t-rest", "t-gate"] {
            let mut story = read(text, None).story;
            let hole = at(&story, id).unwrap();
            let (piece, left) = story.remove(hole, false);
            let mut events: Vec<_> = story.pieces.iter().map(|p| p.event.clone()).collect();
            events.insert(hole, event(Kind::Event, "t-torch", "Torch"));
            story.follow(&events, &none());
            story.put_back(piece, left);
            let torch = at(&story, "t-torch").unwrap();
            story.remove(torch, true);
            assert_eq!(words(&story), text, "{id}");
        }
        let mut story = read(text, None).story;
        let (rest, hole) = story.remove(at(&story, "t-rest").unwrap(), false);
        let outside = words(&story).replace("A paragraph from the DM.", "New words.");
        let mut now = read(&outside, None).story;
        now.carry(&story);
        assert_eq!(words(&now), outside, "the words of the other program stay");
        now.put_back(rest, hole);
        let story = now;
        assert!(words(&story).contains("New words.\n- Long rest ^t-rest\n"));

        // Two events go, with a blank line each, and another program writes at their place.
        let text = "---\ntimeline_version: 3\n---\n\n- Event: **Gate** ^t-gate\n\n\n- Event: **Mill** ^t-mill\n- Event: **Ferry** ^t-ferry\n";
        for new in [
            "New words.\n",
            "\nNew words.\n\n",
            "\n\n\nNew words.\n",
            "\n",
            "\n\n\n",
        ] {
            let mut story = read(text, None).story;
            let ferry = story.remove(2, false);
            let mill = story.remove(1, false);
            let outside = words(&story) + new;
            let mut now = read(&outside, None).story;
            now.carry(&story);
            assert_eq!(words(&now), outside);
            now.put_back(mill.0, mill.1);
            now.put_back(ferry.0, ferry.1);
            let ids: Vec<_> = now.pieces.iter().map(|piece| &*piece.event.id).collect();
            assert_eq!(ids, ["t-gate", "t-mill", "t-ferry"], "{new:?}");
            let kept = words(&now).matches("New words.").count();
            assert_eq!(kept, new.matches("New words.").count(), "{new:?}");
        }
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
            let at = story.pieces.iter().position(road).unwrap();
            let (piece, hole) = story.remove(at, false);
            assert_eq!(story.text(&[1; 2]), left);
            let outside = left.replace("Prose.\n", "Prose.\nMore.\n") + "\nNew words.\n";
            let mut now = read(&outside, None).story;
            now.carry(&story);
            assert_eq!(
                now.text(&[1; 2]),
                outside,
                "an outside change stays as it is"
            );
            story.put_back(piece, hole);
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
        for link in ["[[Missing]]", ""] {
            let text = text.replace("[[Session 2]]", link);
            assert_eq!(found(&text), (Some(first), 1), "the DM took the link away");
        }
        let missing = text.replace("[[Session 2]]", "[[Missing]]");
        let fallback = read(&missing, Some(&sessions));
        assert!(fallback.flags[0].message.contains("saved session id"));
        let plain = missing.replace(&format!("  %% splat session={first} %%\n"), "");
        let unlinked = read(&plain, Some(&sessions));
        assert_eq!(unlinked.events[0].session, None);
        let why = &unlinked.flags[0].message;
        assert!(
            why.contains("[[Missing]]") && why.contains("No session is linked."),
            "{why}"
        );
        assert!(!why.contains("saved session"), "{why}");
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
        for indent in ["  ", "   ", "    ", "\t"] {
            for (first, last, field) in [
                ("Notes", "Mood", Field::Notes),
                ("Place", "Notes", Field::Place),
                ("Place", "Result", Field::Place),
                ("Place", "Notes", Field::Notes),
                ("Place", "Result", Field::Result),
                ("Mood", "Result", Field::Result),
            ] {
                let text = format!("- Travel ^a\n{indent}- {first}: A\n{indent}- {last}: B\n");
                let edit =
                    |events: &mut Vec<Event>| *field.words(&mut events[0]).unwrap() = "C".into();
                let old = if Field::of(first) == field { "A" } else { "B" };
                assert_eq!(edited(&text, &none(), edit), text.replace(old, "C"));
            }
        }
        let text = "- Travel ^a\n    - Place: Ford\n   - Notes: Camp\n    - Other words\n";
        let after = edited(text, &none(), |events| {
            events[0].duration = "2h".into();
            events[0].notes = "Rest\n- Other words".into();
        });
        assert_eq!(
            after,
            text.replace("   - Notes: Camp", "    - Duration: 2h\n   - Notes: Rest")
        );
        let text = "- Travel ^a\n   - Notes: Map\n    ~~~\n      Camp\n\n\t  Ford\n    ~~~\n    After\n   - Mood: calm\n";
        let after = edited(text, &none(), |events| events[0].notes.push('!'));
        assert_eq!(after, text.replace("After", "After!"));
        for by in ["    ", "      ", "\t"] {
            let text = format!("- Travel ^a\n{by}- Mood: calm\n{by}- Notes: A\n");
            let notes = "Map\n- Place: a literal label\n- Mood: no change";
            let after = edited(&text, &none(), |events| events[0].notes = notes.into());
            let (events, flags) = parse(&after);
            assert!(flags.is_empty());
            assert_eq!(events[0].notes, notes);
            assert!(events[0].place.is_empty());
            assert_eq!(events[0].extra["Mood"], "calm");
        }
    }

    /// The DM wrote a field two times. Each row: the lines, a change, and the lines after it.
    #[test]
    fn a_change_of_a_field_keeps_the_words_of_each_line_of_it() {
        let all_count = [
            "Notes: A|Place: P|Notes: B|  C > notes=A,B,C! > Notes: A|  B|  C!|Place: P",
            "Notes: A|Place: P|Notes: B > place=Q > Notes: A|Place: Q|Notes: B",
            "Result: A|Result: B > result=C > Result: C",
            "Notes: A|  B|  ```|    c|  ```|Place: P > notes=A,B,```,  c,```,D > Notes: A|  B|  ```|    c|  ```|  D|Place: P",
        ];
        let last_counts = [
            "Place: A|  a|Place: B > place=C > Place: A|  a|Place: C",
            "place: A|  a|Notes: N|Place: B > place= > place: A|  a|Notes: N|place:",
            "Duration: 1h|Duration: 2h > duration= > Duration: 1h|Duration:",
            "Restores: yes|Restores: yes > restores= > Restores: yes|Restores:",
            "Session: [[A]]|Session: [[B]] > session= > Session: [[A]]|Session:",
            "Session: [[A]]|Session: [[B]] > session=C > Session: [[A]]|Session: [[C]]",
            "Checks table: a|Checks table: b > table= > Checks table: a|Checks table:",
            "Check at 0h: \"x\"|Checks table: a|Checks table: b > table=c > Checks table: a|Checks table: c|Check at 0h: \"x\"",
            "Check at 0h: \"x\"|Checks table: a|Checks table: b > table= > Checks table: a|Checks table:|Check at 0h: \"x\"",
        ];
        let all_count = all_count.iter().map(|row| (row, "  ", true));
        let last_counts = last_counts.iter();
        let last_counts = last_counts.flat_map(|row| ["  ", "\t", " "].map(|by| (row, by, false)));
        let sessions = [(1, "A"), (2, "B"), (3, "C")];
        let sessions = sessions.map(|(id, name)| (Uuid::from_u128(id), name.to_owned()));
        let sessions = BTreeMap::from(sessions);
        for (row, indent, all) in all_count.chain(last_counts) {
            let [lines, change, expected] = row.split(" > ").collect::<Vec<_>>()[..] else {
                panic!("{row}")
            };
            let file = |lines: &str| {
                let lines = format!("|{lines}").replace("|  ", "\n    ");
                let lines = lines.replace('|', &format!("\n{indent}- "));
                format!("- Travel: **Road** ^t-road{lines}\n")
            };
            let (text, mut after) = (file(lines), file(expected));
            let (field, value) = change.split_once('=').unwrap();
            let mut wanted = None;
            let changed = edited(&text, &sessions, |events| {
                let event = &mut events[0];
                match field {
                    "restores" => event.restores = false,
                    "session" => {
                        let found = sessions.iter().find(|(_, name)| *name == value);
                        event.session = found.map(|(id, _)| *id);
                    }
                    "table" => event.checks_table = (!value.is_empty()).then(|| value.into()),
                    label => *Field::of(label).words(event).unwrap() = value.replace(',', "\n"),
                }
                wanted = event.session;
            });
            if let Some(id) = wanted {
                after += &format!("  %% splat session={id} %%\n");
            }
            assert_eq!(changed, after);
            // A delete names each line that no field shows.
            let read = |text: &str| super::read(text, Some(&sessions));
            let piece = &read(&text).story.pieces[0];
            assert_eq!(piece.has_own_text(), !all, "{row}");
            let shown = [&piece.event.notes, &piece.event.result];
            assert_eq!(
                shown.iter().any(|words| words.starts_with("A\nB")),
                all,
                "{row}"
            );
            // The next change goes into the line that stayed.
            let again = edited(&after, &sessions, |events| events[0].place = "Z".into());
            let read = read(&again);
            let found = (
                &*read.events[0].place,
                read.events[0].session,
                read.flags.len(),
            );
            assert_eq!(found, ("Z", wanted, 0), "{again}");
        }
        let (_, flags) = parse("- Travel ^a\n  - Restores:\n");
        assert_eq!(flags.len(), 1, "one line with no value");
        let code = "- Travel ^a\n  - Notes: A\n    ~~~\n      b\n\n\t  c\n\n- Travel ^b\n";
        assert_eq!(parse(code).0[0].notes, "A\n~~~\n  b\n\n  c");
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
        road.title = "Road".into();
        road.notes = "Map\n~~~\n    camp\n\n  ford\n~~~".into();
        let words = std::slice::from_ref(&road);
        let mut other = read(&road);
        assert_eq!(not_read_back(words, &other), None);
        other[0].notes = road.notes.replace("    camp", "camp");
        assert_eq!(
            not_read_back(words, &other),
            Some(&road),
            "code lost its indent"
        );
        other[0].notes.clone_from(&road.notes);
        other[0].session = Some(Uuid::from_u128(1));
        assert_eq!(not_read_back(words, &other), Some(&road), "another session");
    }
}
