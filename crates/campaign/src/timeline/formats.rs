//! Timeline version 2. A run patches its Result line; DM edits patch owned lines.
use super::*;
use crate::content::{
    layout::{Flag, replace_value},
    list_formats::machine,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

#[derive(Clone)]
struct Line {
    range: Range<usize>,
    text: String,
    number: usize,
}
struct Row {
    event: Event,
    head: Line,
    lines: Vec<Line>,
    missing_id: bool,
    bad_sessions: Option<usize>,
}

impl Row {
    fn range(&self) -> Range<usize> {
        self.head.range.start..self.lines.last().unwrap_or(&self.head).range.end
    }

    /// The unowned lines left in place when this row's fields are removed.
    fn gaps(&self, text: &str) -> String {
        let mut end = self.head.range.end;
        let mut gaps = String::new();
        for line in &self.lines {
            gaps.push_str(&text[end..line.range.start]);
            end = line.range.end;
        }
        gaps
    }

    // A journey fight or an addition being undone owns its inserted line break.
    // Leave a single break between blocks when another event now follows.
    fn leading_break(&self, text: &str, newline: &str, undo_add: bool) -> usize {
        let range = self.range();
        let before = &text[..range.start];
        if (undo_add || self.event.within.is_some())
            && (before.ends_with(&newline.repeat(2))
                || (range.end == text.len() && before.ends_with(newline)))
        {
            newline.len()
        } else {
            0
        }
    }
}

/// Each gap starts after a visible event. Deleting adjacent events joins their gaps
/// without removing the blank lines and prose. Count only bytes that stay on disk
/// so every deleted row keeps its own position in that text.
struct Gap {
    after: Option<String>,
    range: Range<usize>,
    offset: usize,
    leading: bool,
}

fn gaps(text: &str, rows: &[Row], newline: &str) -> Vec<Gap> {
    let mut gaps = Vec::with_capacity(rows.len() + 1);
    let mut start = crate::note::split_note(text)
        .map_or(0, |(head, _)| head.len())
        .min(rows.first().map_or(text.len(), |row| row.head.range.start));
    let mut offset = 0;
    let mut after = None;
    for row in rows {
        let leading = row.leading_break(text, newline, false);
        let end = row.head.range.start.saturating_sub(leading).max(start);
        gaps.push(Gap {
            after,
            range: start..end,
            offset,
            leading: leading > 0,
        });
        offset += end - start + row.gaps(text).len();
        start = row.range().end;
        after = Some(row.event.id.clone());
    }
    gaps.push(Gap {
        after,
        range: start..text.len(),
        offset,
        leading: false,
    });
    gaps
}

/// A block as written, including the DM's spelling and field order. Only a parsed block
/// can become an Undo source. Surrounding blanks, comments and prose stay in the file.
#[derive(Clone, Debug)]
pub struct OriginalRow {
    words: String,
    // A removal leaves this gap after the preceding event, including any prose.
    gap: String,
    after: Option<String>,
    offset: usize,
    leading: bool,
}

// A change in the preceding gap is not an edit of this event.
impl PartialEq for OriginalRow {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words
    }
}

impl Eq for OriginalRow {}

impl OriginalRow {
    fn capture(text: &str, row: &Row, gap: Gap) -> Self {
        Self {
            words: text[row.range()].to_owned(),
            after: gap.after,
            offset: gap.offset + gap.range.len(),
            gap: text[gap.range].to_owned(),
            leading: gap.leading,
        }
    }

    fn insertion(&self, text: &str, gap: &Gap) -> usize {
        let start = gap.range.start;
        // A former neighbour disappeared or came back. The surviving part of
        // the original gap must still agree, and the cut must end a whole line.
        if self.after != gap.after
            && let Some(n) = self.offset.checked_sub(gap.offset)
            && let Some(prefix) = text[gap.range.clone()].get(..n)
            && (prefix.is_empty() || prefix.ends_with('\n'))
            && (prefix.ends_with(&self.gap) || self.gap.ends_with(prefix))
        {
            return start + n;
        }
        if text[start..].starts_with(&self.gap) {
            start + self.gap.len()
        } else if gap.after.is_none() {
            // The opening prose changed. Leave it in place.
            text.len()
        } else {
            start
        }
    }

    fn put_back(
        &self,
        id: &str,
        existing: Option<&Row>,
        text: &str,
        gap: &Gap,
        newline: &str,
    ) -> Result<(Range<usize>, String), String> {
        let source = rows(&self.words)
            .0
            .into_iter()
            .next()
            .ok_or("Cannot read the original event.")?;
        let mut words = self.words[source.head.range.clone()].to_owned();
        // A generated id depends on the old line number. Give the restored
        // heading that id explicitly without regenerating any of its fields.
        if source.missing_id {
            let end = source.head.text.len();
            if source.event.kind == Kind::Day {
                words.insert_str(end, &format!("{newline}%% splat id={id} %%"));
            } else {
                words.insert_str(end, &format!(" ^{id}"));
            }
        } else if source.event.id != id {
            return Err("The original event has a different ID.".into());
        }

        let (mut range, kept) = if let Some(row) = existing {
            if let Some(line) = row.bad_sessions {
                return Err(session_fault(line).message);
            }
            (row.range(), row.gaps(text))
        } else {
            let at = self.insertion(text, gap);
            if self.leading || (at != 0 && !text[..at].ends_with('\n')) {
                words.insert_str(0, newline);
            }
            (at..at, String::new())
        };
        // Removing the last fields can leave their gaps just outside the
        // shortened row. Reuse those lines once, including handwritten comments.
        let mut inside = kept.as_str();
        let mut previous = source.head.range.end;
        for line in &source.lines {
            let gap = &self.words[previous..line.range.start];
            if let Some(rest) = inside.strip_prefix(gap) {
                inside = rest;
                words.push_str(gap);
            } else if inside.is_empty() && text[range.end..].starts_with(gap) {
                range.end += gap.len();
                words.push_str(gap);
            }
            // A gap changed outside the row belongs to the current file.
            words.push_str(&self.words[line.range.clone()]);
            previous = line.range.end;
        }
        if !inside.is_empty() {
            return Err("The comments in this event changed during Undo.".into());
        }
        if range.end < text.len() && !words.ends_with('\n') {
            words.push_str(newline);
        }
        Ok((range, words))
    }
}

/// Only one inverse can be waiting for a given event in a write.
pub enum RestoreRow {
    Original(OriginalRow),
    UndoAdd,
}

fn captured(text: &str) -> impl Iterator<Item = (String, OriginalRow)> + '_ {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let source = rows(text).0;
    let gaps = gaps(text, &source, newline);
    source.into_iter().zip(gaps).map(move |(row, gap)| {
        let original = OriginalRow::capture(text, &row, gap);
        (row.event.id, original)
    })
}

pub fn original_row(text: &str, id: &str) -> Option<OriginalRow> {
    captured(text).find_map(|(key, row)| (key == id).then_some(row))
}

/// Capture several results of one save in a single pass.
pub fn original_rows(text: &str) -> HashMap<String, OriginalRow> {
    captured(text).collect()
}

fn lines(text: &str) -> Vec<Line> {
    crate::content::layout::content_lines(text)
        .into_iter()
        .map(|line| Line {
            range: line.range,
            text: line.value,
            number: line.line,
        })
        .collect()
}
fn stable_id(line: &Line) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "t-{:x}",
        Sha256::digest(format!("{}:{}", line.number, line.text).as_bytes())
    )[..12]
        .into()
}
fn event(kind: Kind, id: String, title: String) -> Event {
    Event {
        title,
        ..Event::new(id, kind, None)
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
fn session_fault(line: usize) -> Flag {
    Flag::new(line, "Fix continued_in in Timeline.md. Use session IDs separated by commas without spaces, or none.".into())
}

fn meta(event: &mut Event, line: &Line, bad_sessions: &mut Option<usize>) {
    let text = &line.text;
    for (key, target) in [("session", &mut event.session), ("run", &mut event.run)] {
        if let Some(id) = machine(text, key).and_then(|raw| Uuid::parse_str(&raw).ok()) {
            *target = Some(id);
        }
    }
    // A single UUID is already a list of one. Result is read last and replaces the
    // entire list, including when it clears a stale comment after a move.
    if let Some(raw) = machine(text, "continued_in") {
        event.continued_in.clear();
        if raw != "none" {
            for id in raw.split(',') {
                if let Ok(id) = Uuid::parse_str(id) {
                    event.continued_in.insert(id);
                } else {
                    *bad_sessions = Some(line.number);
                }
            }
        }
    }
    if let Some(order) = machine(text, "order").and_then(|raw| raw.parse().ok()) {
        event.played_order = order;
    }
    if let Some(order) = machine(text, "hp_order").and_then(|raw| raw.parse().ok()) {
        event.hp_order = order;
    }
    if let (Some(journey), Some(at)) = (
        machine(text, "journey"),
        machine(text, "at").and_then(|raw| raw.parse().ok()),
    ) {
        event.within = Some(Within { journey, at });
    }
    if let Some(encoded) = machine(text, "data") {
        use base64::Engine;
        if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded)
            && let Ok(extra) = serde_yaml_ng::from_slice::<serde_yaml_ng::Mapping>(&bytes)
        {
            for (key, value) in extra {
                event.extra.entry(key).or_insert(value);
            }
        }
    }
    if let Some(encoded) = machine(text, "marker") {
        use base64::Engine;
        if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded)
            && let Ok(marker) = String::from_utf8(bytes)
        {
            event.marker = marker;
        }
    }
}
/// A value under a label this reader does not know, as YAML. An older Splat reads every travel
/// check line this way, so a check's words are written in quotes: one string, also with `: `.
fn unknown_value(value: &str) -> serde_yaml_ng::Value {
    serde_yaml_ng::from_str(value).unwrap_or_else(|_| value.into())
}
/// A travel check's words or table key, quoted or plain, as the older reader keeps them.
fn scalar(value: &str) -> String {
    match unknown_value(value) {
        serde_yaml_ng::Value::String(words) => words,
        serde_yaml_ng::Value::Null => String::new(),
        _ => value.to_owned(),
    }
}
/// The label of a line that holds a journey's checks: its table, or one rolled check.
fn is_check_label(label: &str) -> bool {
    label.eq_ignore_ascii_case("Checks table") || Check::read(label, String::new()).is_some()
}

/// A labelled field, without any trailing machine values.
fn field(raw: &str) -> Option<(&str, &str, usize)> {
    let (label, value) = raw.trim_start().strip_prefix("- ")?.split_once(':')?;
    let start = raw.len() - value.trim_start().len();
    let value = value.trim();
    let words = value
        .split_once("%% splat ")
        .map_or(value, |(words, _)| words);
    Some((label, words.trim_end(), start))
}

fn rows(text: &str) -> (Vec<Row>, Vec<Flag>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut flags = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut active = false;
    let mut child: Option<String> = None;
    for line in lines(text) {
        let raw = &line.text;
        let parsed = if written_day(raw).is_some() {
            let title = raw.split_once(':').map_or("", |(_, title)| title.trim());
            Some((Kind::Day, title.to_owned(), None))
        } else if let Some(item) = raw.strip_prefix("- ") {
            let (item, id) = item
                .rsplit_once(" ^")
                .map_or((item, None), |(item, id)| (item, Some(id.to_owned())));
            let (label, title) = item.split_once(':').unwrap_or((item, ""));
            if let Some(kind) = kind(label) {
                Some((kind, title.trim().trim_matches('*').to_owned(), id))
            } else {
                flags.push(Flag::new(line.number, "Timeline item not read. Start it with Fight, Travel, Short rest, Long rest or Major event.".into()));
                None
            }
        } else {
            None
        };
        if let Some((kind, title, id)) = parsed {
            let missing_id = id.is_none();
            let id = id.unwrap_or_else(|| stable_id(&line));
            rows.push(Row {
                event: event(kind, id, title),
                head: line.clone(),
                lines: Vec::new(),
                missing_id,
                bad_sessions: None,
            });
            active = true;
            child = None;
            continue;
        }
        if raw.starts_with('#') || (!raw.is_empty() && !raw.starts_with([' ', '\t', '%'])) {
            active = false;
        }
        if !active {
            continue;
        }
        let Some(row) = rows.last_mut() else {
            continue;
        };
        if raw.trim_start().starts_with("%% splat ") {
            if row.event.kind == Kind::Day
                && let Some(id) = machine(raw, "id")
            {
                row.event.id = id;
                row.missing_id = false;
            }
            meta(&mut row.event, &line, &mut row.bad_sessions);
            row.lines.push(line);
            continue;
        }
        if let Some((label, value, _)) = field(raw) {
            let target = match label.to_lowercase().as_str() {
                "place" => Some(&mut row.event.place),
                "duration" => Some(&mut row.event.duration),
                "result" => Some(&mut row.event.result),
                "notes" => Some(&mut row.event.notes),
                _ => None,
            };
            if let Some(target) = target {
                *target = value.into();
                child = Some(label.to_lowercase());
            } else if label.eq_ignore_ascii_case("Restores") {
                match value.to_lowercase().as_str() {
                    "yes" => row.event.restores = true,
                    "no" => row.event.restores = false,
                    _ => flags.push(Flag::new(line.number, "Restores: use yes or no".into())),
                }
                child = None;
            } else if label.eq_ignore_ascii_case("Session")
                || label.eq_ignore_ascii_case("Continued in")
            {
                child = None;
            } else if label.eq_ignore_ascii_case("Checks table") {
                row.event.checks_table = Some(scalar(value));
                child = None;
            } else if let Some(check) = Check::read(label, scalar(value)) {
                row.event.checks.push(check);
                child = None;
            } else {
                row.event.extra.insert(label.into(), unknown_value(value));
                child = None;
            }
            meta(&mut row.event, &line, &mut row.bad_sessions);
            row.lines.push(line);
            continue;
        }
        if raw.starts_with("    ")
            && let Some(label) = &child
        {
            let target = match label.as_str() {
                "place" => &mut row.event.place,
                "duration" => &mut row.event.duration,
                "result" => &mut row.event.result,
                _ => &mut row.event.notes,
            };
            target.push('\n');
            target.push_str(raw.trim());
            row.lines.push(line);
        }
    }
    for row in &mut rows {
        if let Some(line) = row
            .lines
            .iter()
            .find(|l| l.text.trim_start().to_lowercase().starts_with("- result:"))
        {
            meta(&mut row.event, line, &mut row.bad_sessions);
        }
        // The run determines the kind, including in notes saved before the
        // editor locked it. Keep the DM’s original heading on disk.
        if row.event.run.is_some() && row.event.kind != Kind::Encounter {
            flags.push(Flag::new(
                row.head.number,
                "This event links to a fight. Record a rest separately.".into(),
            ));
            row.event.kind = Kind::Encounter;
        }
        if let Some(line) = row.bad_sessions {
            flags.push(session_fault(line));
        }
    }
    let events: Vec<_> = rows.iter().map(|row| row.event.clone()).collect();
    for (row, expected) in rows.iter().zip(day_numbers(&events)) {
        if row.event.kind == Kind::Day {
            let typed = written_day(&row.head.text).map(|(n, _)| n);
            if let Some(typed) = typed.filter(|typed| *typed != expected) {
                flags.push(Flag::new(row.head.number, format!("“Day {typed}” is day {expected} in order. Splat renumbers it when it saves.")));
            }
        }
    }
    rows.retain(|row| {
        if !seen.insert(row.event.id.clone()) {
            flags.push(Flag::new(row.head.number, "Duplicate timeline id".into()));
            false
        } else {
            true
        }
    });
    (rows, flags)
}
/// The day number a `## Day N: …` heading was written with.
fn written_day(head: &str) -> Option<(u32, Range<usize>)> {
    let number = head.strip_prefix("## Day ")?.split(':').next()?.trim();
    let start = head.find(number)?;
    Some((number.parse().ok()?, start..start + number.len()))
}

/// Each day whose heading has a flag, with the day number its heading was written with, so the
/// row can say `Written as Day 5`. A day heading is flagged only when that number is out of order.
pub fn flagged_days(text: &str) -> Vec<(String, u32)> {
    let (rows, flags) = rows(text);
    let flagged: HashSet<_> = flags.iter().map(|flag| flag.line).collect();
    rows.into_iter()
        .filter(|row| row.event.kind == Kind::Day && flagged.contains(&row.head.number))
        .filter_map(|row| Some((row.event.id, written_day(&row.head.text)?.0)))
        .collect()
}
pub fn parse(text: &str) -> (Vec<Event>, Vec<Flag>) {
    let (rows, flags) = rows(text);
    (rows.into_iter().map(|r| r.event).collect(), flags)
}
pub fn parse_with_sessions(
    text: &str,
    sessions: &BTreeMap<Uuid, String>,
) -> (Vec<Event>, Vec<Flag>) {
    let (mut rows, mut flags) = rows(text);
    resolve_links(rows.iter_mut(), sessions, &mut flags);
    (rows.into_iter().map(|r| r.event).collect(), flags)
}

fn resolve_links<'a>(
    rows: impl Iterator<Item = &'a mut Row>,
    sessions: &BTreeMap<Uuid, String>,
    flags: &mut Vec<Flag>,
) {
    // A repeated name resolves to no session.
    let mut names = HashMap::new();
    for (&id, name) in sessions {
        names
            .entry(name.to_ascii_lowercase())
            .and_modify(|only| *only = None)
            .or_insert(Some(id));
    }
    for row in rows {
        for line in &row.lines {
            let Some((label, value)) = line
                .text
                .trim_start()
                .strip_prefix("- ")
                .and_then(|s| s.split_once(':'))
            else {
                continue;
            };
            if !label.eq_ignore_ascii_case("Session") {
                continue;
            }
            let raw = value.trim().trim_start_matches("[[").trim_end_matches("]]");
            let target = raw.split('|').next().unwrap_or(raw).trim_end_matches(".md");
            // A saved id of a session with no note (deleted, or not synced yet) stays: a new
            // note that took the old name is another session, and gets none of its events.
            let saved_gone = row
                .event
                .session
                .is_some_and(|saved| !sessions.contains_key(&saved));
            if !saved_gone && let Some(&Some(id)) = names.get(&target.to_ascii_lowercase()) {
                row.event.session = Some(id);
            } else {
                flags.push(Flag::new(
                    line.number,
                    "Session link not found. The saved session id is used.".into(),
                ));
            }
        }
    }
}
fn clean(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}
fn continuations(event: &Event, terms: &mut Vec<String>) {
    if !event.continued_in.is_empty() {
        let ids = event
            .continued_in
            .iter()
            .map(Uuid::to_string)
            .collect::<Vec<_>>();
        terms.push(format!("continued_in={}", ids.join(",")));
    }
}
fn machine_line(event: &Event) -> String {
    use base64::Engine;
    let mut terms = Vec::new();
    if event.kind == Kind::Day {
        terms.push(format!("id={}", event.id));
    }
    for (key, id) in [("session", event.session), ("run", event.run)] {
        if let Some(id) = id {
            terms.push(format!("{key}={id}"));
        }
    }
    continuations(event, &mut terms);
    if event.played_order > 0 {
        terms.push(format!("order={}", event.played_order));
    }
    if event.hp_order > 0 {
        terms.push(format!("hp_order={}", event.hp_order));
    }
    if let Some(within) = &event.within {
        terms.push(format!("journey={} at={}", within.journey, within.at));
    }
    if !event.marker.is_empty() {
        terms.push(format!(
            "marker={}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(event.marker.as_bytes())
        ));
    }
    if terms.is_empty() {
        String::new()
    } else {
        format!(
            "{}%% splat {} %%\n",
            if event.kind == Kind::Day { "" } else { "  " },
            terms.join(" ")
        )
    }
}
/// An event's first line in the file. It takes the stored fields only, so it cannot write the
/// shown label.
fn head(event: Stored<'_>, day: u32) -> String {
    if event.kind == Kind::Day {
        format!("## {}\n", clean(&event.name(day)))
    } else {
        format!(
            "- {}{} ^{}\n",
            event.kind.word(),
            if event.title.is_empty() {
                String::new()
            } else {
                format!(": **{}**", clean(event.title))
            },
            event.id
        )
    }
}
fn result(event: &Event) -> String {
    let mut terms = Vec::new();
    if event.played_order > 0 {
        terms.push(format!("order={}", event.played_order));
    }
    continuations(event, &mut terms);
    if event.continued_in.is_empty() && event.run.is_some() {
        terms.push("continued_in=none".into());
    }
    if let Some(id) = event.run {
        terms.push(format!("run={id}"));
    }
    let suffix = if terms.is_empty() {
        String::new()
    } else {
        format!(" %% splat {} %%", terms.join(" "))
    };
    format!("  - Result: {}{suffix}\n", clean(&event.result))
}
/// Change only the words of rolled checks. In particular, Session links belong to the
/// session reader and a World file rename must leave them alone. Read back the result
/// before giving the caller any bytes to write.
pub fn map_check_words(
    text: &str,
    mut change: impl FnMut(&str) -> String,
) -> Result<Option<String>, String> {
    if !is_v2(text) {
        return Err("Splat cannot read the Timeline version.".into());
    }
    let (mut rows, flags) = rows(text);
    let mut after = String::new();
    let mut copied = 0;
    for row in &mut rows {
        let lines = row.lines.iter().filter_map(|line| {
            let (label, value, at) = field(&line.text)?;
            Check::read(label, String::new())?;
            let start = line.range.start + at;
            Some(start..start + value.len())
        });
        for (check, range) in row.event.checks.iter_mut().zip(lines) {
            let words = change(&check.words);
            if words == check.words {
                continue;
            }
            after.push_str(&text[copied..range.start]);
            // Keep a hand-written check's quoting and escapes when they still read.
            let written = change(&text[range.clone()]);
            if scalar(&written) == words {
                after.push_str(&written);
            } else {
                after.push_str(&serde_json::to_string(&words).map_err(|e| e.to_string())?);
            }
            copied = range.end;
            check.words = words;
        }
    }
    if copied == 0 {
        return Ok(None);
    }
    after.push_str(&text[copied..]);
    let expected = rows.into_iter().map(|row| row.event).collect();
    if parse(&after) != (expected, flags) {
        return Err("The changed check would change other Timeline words.".into());
    }
    Ok(Some(after))
}

/// A journey's table line and its check lines. Each check's words go in quotes.
fn checks_text(event: &Event) -> String {
    let mut out = String::new();
    if let Some(key) = &event.checks_table {
        // A key that YAML would read as something else (`null`, `~`, `1`) goes in quotes.
        let key = clean(key);
        let key = if key.is_empty() || scalar(&key) == key {
            key
        } else {
            serde_json::to_string(&key).unwrap_or_default()
        };
        let gap = if key.is_empty() { "" } else { " " };
        out.push_str(&format!("  - Checks table:{gap}{key}\n"));
    }
    for check in &event.checks {
        let words = serde_json::to_string(&clean(&check.words)).unwrap_or_default();
        out.push_str(&format!("  - {}: {words}\n", clean(&check.label)));
    }
    out
}
fn event_text(event: &Event, day: u32, sessions: &BTreeMap<Uuid, String>) -> String {
    let mut out = head(Stored::of(event), day);
    for (label, value) in [
        ("Place", &event.place),
        ("Duration", &event.duration),
        ("Notes", &event.notes),
    ] {
        if !value.is_empty() {
            out.push_str(&format!("  - {label}: {}\n", value.replace('\n', "\n    ")));
        }
    }
    if !event.result.is_empty() {
        out.push_str(&result(event));
    }
    if event.restores {
        out.push_str("  - Restores: yes\n");
    }
    if let Some(name) = event.session.and_then(|id| sessions.get(&id)) {
        out.push_str(&format!("  - Session: [[{}]]\n", clean(name)));
    }
    out.push_str(&checks_text(event));
    for (key, value) in &event.extra {
        if let Some(key) = key.as_str() {
            let yaml = serde_yaml_ng::to_string(value).unwrap_or_default();
            let value = if yaml.trim_end().contains('\n') {
                serde_json::to_string(value).unwrap_or_default()
            } else {
                yaml.trim_end().to_owned()
            };
            out.push_str(&format!("  - {key}: {value}\n"));
        }
    }
    out.push_str(&machine_line(event));
    out
}
pub fn render(events: &[Event], sessions: &BTreeMap<Uuid, String>) -> String {
    let mut out="---\ntimeline_version: 2\n---\n\n# Timeline\n\nEdit this list in Obsidian or in Splat.\n\n".to_owned();
    for (event, day) in events.iter().zip(day_numbers(events)) {
        out.push_str(&event_text(event, day, sessions));
        out.push('\n');
    }
    out
}
pub fn is_v2(text: &str) -> bool {
    crate::note::split_note(text)
        .and_then(|(front, _)| {
            serde_yaml_ng::from_str::<serde_yaml_ng::Mapping>(
                front
                    .trim_start_matches('\u{feff}')
                    .trim()
                    .trim_start_matches("---")
                    .trim_end_matches("---"),
            )
            .ok()
        })
        .and_then(|m| {
            m.get("timeline_version")
                .and_then(serde_yaml_ng::Value::as_u64)
        })
        .is_some_and(|n| n == 2)
}

/// Apply the non-overlapping edits in file order. Each byte that stays is copied
/// once, even when every block moves or every day needs a new number.
fn edited(text: &str, edits: Vec<(Range<usize>, String)>) -> Result<String, String> {
    let mut after = String::with_capacity(text.len());
    let mut copied = 0;
    for (range, words) in edits {
        after.push_str(
            text.get(copied..range.start)
                .ok_or("Two Timeline changes overlap.")?,
        );
        after.push_str(&words);
        copied = range.end;
    }
    after.push_str(&text[copied..]);
    Ok(after)
}

pub fn patch(
    text: &str,
    events: &[Event],
    sessions: &BTreeMap<Uuid, String>,
    run_only: bool,
) -> Result<String, String> {
    patch_with_rows(text, events, sessions, run_only, &HashMap::new())
}

/// Put back the checked source blocks before patching fields. A pending edit
/// before removal or a new edit after Undo must start from the DM's spelling.
fn restored_source(
    text: &str,
    events: &[Event],
    undo: &HashMap<String, RestoreRow>,
    newline: &str,
) -> Result<String, String> {
    let (old, _) = rows(text);
    let gaps = gaps(text, &old, newline);
    let current: HashMap<_, _> = old
        .iter()
        .enumerate()
        .map(|(at, row)| (&row.event.id, at))
        .collect();
    let mut edits = Vec::new();
    let mut gap = &gaps[0];
    for event in events {
        let existing = current.get(&event.id).map(|&at| {
            gap = &gaps[at + 1];
            &old[at]
        });
        if let Some(RestoreRow::Original(original)) = undo.get(&event.id) {
            edits.push(original.put_back(&event.id, existing, text, gap, newline)?);
        }
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    edited(text, edits)
}

pub fn patch_with_rows(
    text: &str,
    events: &[Event],
    sessions: &BTreeMap<Uuid, String>,
    run_only: bool,
    undo: &HashMap<String, RestoreRow>,
) -> Result<String, String> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let restored;
    let text = if undo.is_empty() {
        text
    } else {
        restored = restored_source(text, events, undo, newline)?;
        &restored
    };
    let (mut old, _) = rows(text);
    // A hand-edited link can name a different session than the stored id. Compare
    // both: choosing the stored session again must still change the visible link.
    let stored_sessions: Vec<_> = old.iter().map(|row| row.event.session).collect();
    resolve_links(old.iter_mut(), sessions, &mut Vec::new());
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let days = day_numbers(events);
    let by_id: HashMap<_, _> = events
        .iter()
        .zip(&days)
        .map(|(event, &day)| (event.id.as_str(), (day, event)))
        .collect();
    for (row, stored_session) in old.iter().zip(stored_sessions) {
        // Never replace a mistyped list with just the IDs we could read.
        let saved = by_id.get(row.event.id.as_str());
        if let Some(line) = row.bad_sessions {
            if saved.is_some_and(|(_, event)| **event == row.event) {
                continue;
            }
            return Err(session_fault(line).message);
        }
        let Some(&(day, event)) = saved else {
            edits.push((row.head.range.clone(), String::new()));
            for line in &row.lines {
                edits.push((line.range.clone(), String::new()));
            }
            // Undo Add takes back the line break inserted with the block. An
            // ordinary removal leaves the DM's blank lines in place.
            let start = row.head.range.start;
            let leading = row.leading_break(
                text,
                newline,
                matches!(undo.get(&row.event.id), Some(RestoreRow::UndoAdd)),
            );
            if leading > 0 {
                edits.push((start - leading..start, String::new()));
            }
            continue;
        };
        // Undo keeps even a stale stored id when the visible link still names
        // the wanted session. A later edit can change the session as usual.
        let restoring = matches!(undo.get(&event.id), Some(RestoreRow::Original(_)));
        let run_only = run_only && !restoring;
        let update_id =
            stored_session != event.session && (!restoring || row.event.session != event.session);
        if *event == row.event && !row.missing_id && (!update_id || run_only) {
            continue;
        }
        let only_result = {
            let mut e = row.event.clone();
            e.result = event.result.clone();
            e.played_order = event.played_order;
            e.continued_in.clone_from(&event.continued_in);
            e.run = event.run;
            e == *event
        };
        if (run_only || (only_result && !update_id)) && !row.missing_id {
            let value = result(event).replace('\n', newline);
            if let Some(line) = row
                .lines
                .iter()
                .find(|l| l.text.trim_start().to_lowercase().starts_with("- result:"))
            {
                edits.push((line.range.clone(), value));
            } else {
                edits.push((row.head.range.end..row.head.range.end, value));
            }
            continue;
        }
        let rewrite_head =
            row.event.kind != event.kind || row.event.title != event.title || row.missing_id;
        if rewrite_head {
            edits.push((
                row.head.range.clone(),
                head(Stored::of(event), day).replace('\n', newline),
            ));
        }
        let mut addition = String::new();
        for (label, value, previous) in [
            ("Place", &event.place, &row.event.place),
            ("Duration", &event.duration, &row.event.duration),
            ("Notes", &event.notes, &row.event.notes),
            ("Result", &event.result, &row.event.result),
        ] {
            if value == previous
                && !(label == "Result"
                    && (row.event.run != event.run
                        || row.event.continued_in != event.continued_in
                        || row.event.played_order != event.played_order))
            {
                continue;
            }
            let owned: Vec<_> = row
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    l.text
                        .trim_start()
                        .to_lowercase()
                        .starts_with(&format!("- {}:", label.to_lowercase()))
                })
                .collect();
            let replacement = format!(
                "  - {label}: {}{newline}",
                value.replace('\n', &format!("{newline}    "))
            );
            if let Some((at, line)) = owned.first() {
                let mut end = line.range.end;
                for continuation in row
                    .lines
                    .iter()
                    .skip(at + 1)
                    .take_while(|l| l.text.starts_with("    "))
                {
                    end = continuation.range.end;
                }
                edits.push((line.range.start..end, replacement));
            } else {
                addition.push_str(&replacement);
            }
        }
        if row.event.restores != event.restores {
            let replacement = format!(
                "  - Restores: {}{newline}",
                if event.restores { "yes" } else { "no" }
            );
            if let Some(line) = row.lines.iter().find(|l| {
                l.text
                    .trim_start()
                    .to_lowercase()
                    .starts_with("- restores:")
            }) {
                edits.push((line.range.clone(), replacement));
            } else {
                addition.push_str(&replacement);
            }
        }
        // The metadata writer decides which fields matter. In particular a Day owns
        // its id here, while a list item carries its id on the heading instead.
        let metadata = machine_line(event);
        if update_id || row.missing_id || machine_line(&row.event) != metadata {
            let replacement = metadata.replace('\n', newline);
            if let Some(line) = row
                .lines
                .iter()
                .find(|l| l.text.trim_start().starts_with("%% splat "))
            {
                edits.push((line.range.clone(), replacement));
            } else {
                addition.push_str(&replacement);
            }
        }
        if row.event.session != event.session {
            let replacement = event
                .session
                .and_then(|id| sessions.get(&id))
                .map(|name| format!("  - Session: [[{}]]{newline}", clean(name)))
                .unwrap_or_default();
            if let Some(line) = row
                .lines
                .iter()
                .find(|l| l.text.trim_start().to_lowercase().starts_with("- session:"))
            {
                edits.push((line.range.clone(), replacement));
            } else {
                addition.push_str(&replacement);
            }
        }
        if !addition.is_empty() {
            if !rewrite_head && !text[..row.head.range.end].ends_with('\n') {
                addition.insert_str(0, newline);
            }
            edits.push((row.head.range.end..row.head.range.end, addition));
        }
        if row.event.checks_table != event.checks_table || row.event.checks != event.checks {
            // The checks' lines are the event's, as its other fields are: they go in one place.
            let owned: Vec<&Line> = row
                .lines
                .iter()
                .filter(|l| {
                    l.text
                        .trim_start()
                        .strip_prefix("- ")
                        .and_then(|item| item.split_once(':'))
                        .is_some_and(|(label, _)| is_check_label(label))
                })
                .collect();
            let replacement = checks_text(event).replace('\n', newline);
            if let Some((first, rest)) = owned.split_first() {
                edits.push((first.range.clone(), replacement));
                for line in rest {
                    edits.push((line.range.clone(), String::new()));
                }
            } else {
                let at = row
                    .lines
                    .iter()
                    .find(|l| l.text.trim_start().starts_with("%% splat "))
                    .map(|l| l.range.start)
                    .or_else(|| row.lines.last().map(|l| l.range.end))
                    .unwrap_or(row.head.range.end);
                // The file's last line can end with no line break.
                let lead = if text[..at].ends_with('\n') {
                    ""
                } else {
                    newline
                };
                edits.push((at..at, format!("{lead}{replacement}")));
            }
        }
    }
    // An addition follows the nearest preceding block that was on disk.
    let ends: HashMap<_, _> = old
        .iter()
        .map(|row| (row.event.id.as_str(), row.range().end))
        .collect();
    let mut at = None;
    for (event, &day) in events.iter().zip(&days) {
        if let Some(&end) = ends.get(event.id.as_str()) {
            at = Some(end);
            continue;
        }
        let at = at.unwrap_or(text.len());
        edits.push((
            at..at,
            format!(
                "{newline}{}",
                event_text(event, day, sessions).replace('\n', newline)
            ),
        ));
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut after = edited(text, edits)?;
    let (current, _) = rows(&after);
    if current.len() == events.len()
        && current
            .iter()
            .all(|r| by_id.contains_key(r.event.id.as_str()))
        && current
            .iter()
            .map(|r| &r.event.id)
            .ne(events.iter().map(|e| &e.id))
    {
        // Line endings belong to the slots. Even a file without a final
        // newline must keep two adjacent items on separate lines after a move.
        let contents = |row: &Row| {
            let last = row.lines.last().unwrap_or(&row.head);
            row.head.range.start..last.range.start + last.text.len()
        };
        let chunks: HashMap<_, _> = current
            .iter()
            .map(|row| (&row.event.id, &after[contents(row)]))
            .collect();
        let edits = current
            .iter()
            .zip(events)
            .map(|(row, event)| (contents(row), chunks[&event.id].to_owned()))
            .collect();
        after = edited(&after, edits)?;
    }
    // Renumber only the digits. The DM's spacing and title survive the move and Undo.
    let (current, _) = rows(&after);
    let mut headings = Vec::new();
    for (row, day) in current.iter().zip(days) {
        if let Some((typed, digits)) = written_day(&row.head.text)
            && typed != day
        {
            let start = row.head.range.start;
            let width = if row.head.text[digits.clone()].starts_with('0') {
                digits.len()
            } else {
                0
            };
            headings.push((
                start + digits.start..start + digits.end,
                format!("{day:0width$}"),
            ));
        }
    }
    if !headings.is_empty() {
        after = edited(&after, headings)?;
    }
    let parse_model = |raw: &str| -> Result<serde_yaml_ng::Value, String> {
        let mut model = serde_yaml_ng::Mapping::new();
        model.insert(
            "timeline".into(),
            serde_yaml_ng::to_value(parse_with_sessions(raw, sessions).0)
                .map_err(|e| e.to_string())?,
        );
        Ok(model.into())
    };
    let after = replace_value(
        text,
        0..text.len(),
        &after,
        &["timeline"],
        serde_yaml_ng::to_value(events).map_err(|e| e.to_string())?,
        parse_model,
    )?;
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn restore_rows(text: &str) -> HashMap<String, RestoreRow> {
        captured(text)
            .map(|(id, row)| (id, RestoreRow::Original(row)))
            .collect()
    }

    #[test]
    fn i20_x24_app_and_file_kind_words_read_in_any_case_with_or_without_colons() {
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
                for suffix in [": **At the bridge** ^t-one", " ^t-one", ""] {
                    let text = format!("---\ntimeline_version: 2\n---\n\n- {label}{suffix}\n");
                    let (events, flags) = parse(&text);
                    assert!(flags.is_empty(), "{text}: {flags:?}");
                    assert_eq!(events.len(), 1, "{text}");
                    assert_eq!(events[0].kind, kind);
                    let after = patch(&text, &events, &BTreeMap::new(), false).unwrap();
                    // A heading with its id is the file's words, and stays; one without is
                    // written again with its id, in Splat's words.
                    let heading = if suffix.contains('^') {
                        format!("- {label}{suffix}")
                    } else {
                        format!("- {}", kind.word())
                    };
                    assert!(after.contains(&heading), "{after}");
                    assert_eq!(parse(&after).0, events);
                }
            }
        }
        for item in ["Dance: Around the fire", "Dance"] {
            let (_, flags) = parse(&format!("- {item}\n"));
            assert_eq!(flags.len(), 1);
            assert_eq!(
                flags[0].message,
                "Line 1: Timeline item not read. Start it with Fight, Travel, Short rest, Long rest or Major event."
            );
        }
        let text = render(
            &[
                event(Kind::Encounter, "t-fight".into(), "Bridge".into()),
                event(Kind::Event, "t-event".into(), "Dawn".into()),
                event(Kind::LongRest, "t-rest".into(), String::new()),
            ],
            &BTreeMap::new(),
        );
        assert!(text.contains("- Fight: **Bridge** ^t-fight"));
        assert!(text.contains("- Major event: **Dawn** ^t-event"));
        assert!(text.contains("- Long rest ^t-rest"));

        let mut fight = event(Kind::LongRest, "t-linked".into(), "Ford".into());
        fight.run = Some(Uuid::new_v4());
        fight.restores = true;
        let mixed = render(&[fight], &BTreeMap::new());
        let (linked, flags) = parse(&mixed);
        assert_eq!(
            (
                linked[0].kind,
                flags.len(),
                patch(&mixed, &linked, &BTreeMap::new(), false).unwrap()
            ),
            (Kind::Encounter, 1, mixed)
        );

        // The ID moves between the block and a Day's comment in both directions.
        // Undo must also give back the DM's choice of the word Encounter.
        let sessions = BTreeMap::new();
        let text = text.replace("- Fight:", "- Encounter:");
        let before = parse(&text).0;
        let mut changed = before.clone();
        changed[0].kind = Kind::Day;
        let day = patch(&text, &changed, &sessions, false).unwrap();
        assert_eq!(parse(&day).0, changed);
        assert!(day.contains("## Day 1: Bridge\n%% splat id=t-fight %%"));
        let item = patch(&day, &before, &sessions, false).unwrap();
        assert_eq!(parse(&item).0, before);
        assert!(!item.contains("id=t-fight"));
        let undo = restore_rows(&text);
        let mut wanted = before.clone();
        wanted[1].title = "Dusk".into();
        assert_eq!(
            patch_with_rows(&day, &wanted, &sessions, false, &undo).unwrap(),
            text.replace("Dawn", "Dusk"),
            "an unrelated title change stays while Undo restores the exact heading"
        );
        for gap in ["\n", "  %% My words %%\n"] {
            let text = format!("## Day 1: Road\n{gap}%% splat id=t-road %%\n\n");
            let before = parse(&text).0;
            let mut changed = before.clone();
            changed[0].kind = Kind::Travel;
            let item = patch(&text, &changed, &sessions, false).unwrap();
            let undo = restore_rows(&text);
            assert_eq!(
                patch_with_rows(&item, &before, &sessions, false, &undo).unwrap(),
                text
            );
            let synced = item.replace("My words", "New words");
            let restored = patch_with_rows(&synced, &before, &sessions, false, &undo).unwrap();
            assert_eq!(
                restored.replace("%% splat id=t-road %%\n", ""),
                synced.replace("- Travel: **Road** ^t-road", "## Day 1: Road")
            );
        }
    }

    #[test]
    fn i20_x23_every_write_renumbers_days_after_add_remove_move_and_outside_edits() {
        let sessions = BTreeMap::new();
        let days: Vec<_> = ["Start", "Bridge", "Storm"]
            .iter()
            .enumerate()
            .map(|(i, title)| event(Kind::Day, format!("t-{i}"), (*title).into()))
            .collect();
        let text = render(&days, &sessions);
        let spaced = text.replace("Day 3: Storm", "Day 3:   Storm");
        let mut moved = days.clone();
        moved.rotate_right(1);
        let after = patch(&spaced, &moved, &sessions, false).unwrap();
        assert_eq!(patch(&after, &days, &sessions, false).unwrap(), spaced);
        for end in ["", "\n", "\n\n", "\n\nWords after the last day.\n"] {
            let before = format!("{}{end}", render(&days[..2], &sessions).trim_end());
            let added = patch(&before, &days, &sessions, false).unwrap();
            let undo_adds = HashMap::from([(days[2].id.clone(), RestoreRow::UndoAdd)]);
            assert_eq!(
                patch_with_rows(&added, &days[..2], &sessions, false, &undo_adds).unwrap(),
                before,
                "Undo Add takes back only the inserted separator"
            );
        }
        for (events, headings) in [
            (
                vec![days[0].clone(), days[2].clone()],
                vec!["## Day 1: Start", "## Day 2: Storm"],
            ),
            (
                vec![days[2].clone(), days[0].clone(), days[1].clone()],
                vec!["## Day 1: Storm", "## Day 2: Start", "## Day 3: Bridge"],
            ),
            (
                vec![
                    event(Kind::Day, "t-new".into(), "New".into()),
                    days[0].clone(),
                    days[1].clone(),
                    days[2].clone(),
                ],
                vec![
                    "## Day 1: New",
                    "## Day 2: Start",
                    "## Day 3: Bridge",
                    "## Day 4: Storm",
                ],
            ),
        ] {
            let after = patch(&text, &events, &sessions, false).unwrap();
            assert_eq!(
                after
                    .lines()
                    .filter(|line| line.starts_with("## Day "))
                    .collect::<Vec<_>>(),
                headings
            );
            assert!(parse(&after).1.is_empty());
        }
        let outside = text.replace("## Day 1:", "## Day 5:");
        let (events, flags) = parse(&outside);
        assert_eq!(
            flags[0].cause(),
            Some("“Day 5” is day 1 in order. Splat renumbers it when it saves.")
        );
        let after = patch(&outside, &events, &sessions, true).unwrap();
        assert!(after.contains("## Day 1: Start"));
        assert!(parse(&after).1.is_empty());
        // Review of PR 322: a day the plan titled `Day` keeps that title through an unrelated
        // edit, a save and a reload. The screen says `Day 1`; the file keeps `## Day 1: Day`.
        let mut plan_day = days.clone();
        plan_day[0].title = "Day".into();
        let text = render(&plan_day, &sessions);
        assert!(text.contains("## Day 1: Day\n"), "{text}");
        let (mut events, flags) = parse(&text);
        assert!(flags.is_empty());
        assert_eq!(events[0].label(1), "Day 1");
        events[2].title = "Storm at dusk".into();
        let after = patch(&text, &events, &sessions, false).unwrap();
        assert!(after.contains("## Day 1: Day\n"), "{after}");
        let (reloaded, flags) = parse(&after);
        assert!(flags.is_empty());
        assert_eq!(reloaded[0].title, "Day");
        assert_eq!(reloaded[2].title, "Storm at dusk");
        // The link to that day keeps its stored words too.
        assert!(crate::timeline::reference(&reloaded[0], 1).ends_with("|Day 1: Day]]"));
    }

    #[test]
    fn fmt_f3_session_link_wins_and_invalid_link_uses_fallback() {
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let sessions = BTreeMap::from([(first, "Session 1".into()), (second, "Session 2".into())]);
        let text = format!(
            "---\ntimeline_version: 2\n---\n\n- Travel: **Road** ^t-road\n  - Session: [[Session 2]]\n  %% splat session={first} %%\n\nDM prose.\n"
        );
        let (events, flags) = parse_with_sessions(&text, &sessions);
        assert!(flags.is_empty());
        assert_eq!(events[0].session, Some(second));
        let edited = patch(&text, &events, &sessions, false).unwrap();
        assert!(edited.contains(&format!("session={second}")));
        assert!(edited.contains("DM prose."));
        let undo = restore_rows(&text);
        for session in [Some(first), None] {
            // Even choosing the saved id changes the visible session, because
            // the DM changed the link outside Splat.
            let mut changed = events.clone();
            changed[0].set_own_session(session);
            let after = patch(&text, &changed, &sessions, false).unwrap();
            assert_eq!(parse_with_sessions(&after, &sessions).0, changed);
            assert_eq!(
                patch_with_rows(&after, &events, &sessions, false, &undo).unwrap(),
                text
            );
        }
        let bare = "- Travel: **Road** ^t-road";
        let assigned = patch(bare, &events, &sessions, false).unwrap();
        assert_eq!(parse_with_sessions(&assigned, &sessions).0, events);
        assert_eq!(
            patch_with_rows(
                &assigned,
                &parse(bare).0,
                &sessions,
                false,
                &restore_rows(bare),
            )
            .unwrap(),
            bare
        );
        let (events, flags) =
            parse_with_sessions(&text.replace("Session 2]]", "Missing]]"), &sessions);
        assert_eq!(events[0].session, Some(first));
        assert_eq!(flags.len(), 1);
        // The saved session has no note now (deleted), and a new note took its name: the
        // event keeps the saved id, and the new session gets none of the old one's events.
        let gone = Uuid::new_v4();
        let (events, flags) = parse_with_sessions(
            &text.replace(&first.to_string(), &gone.to_string()),
            &sessions,
        );
        assert_eq!(
            events[0].session,
            Some(gone),
            "a link does not pass a deleted session's event to a new note with its name"
        );
        assert_eq!(flags.len(), 1);
    }
    #[test]
    fn i19_x14_custom_fields_are_visible_and_deleting_one_keeps_it_deleted() {
        let mut road = event(Kind::Travel, "t-road".into(), String::new());
        road.extra.insert("weather".into(), "rain".into());
        road.extra.insert(
            "loot".into(),
            serde_yaml_ng::from_str("{gold: 20}").unwrap(),
        );
        let text = render(std::slice::from_ref(&road), &BTreeMap::new());
        assert!(text.contains("  - weather: rain\n"));
        assert!(!text.contains("data="));
        assert_eq!(parse(&text).0, vec![road]);
        let edited = text
            .lines()
            .filter(|line| !line.starts_with("  - loot:"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!parse(&edited).0[0].extra.contains_key("loot"));
    }

    #[test]
    fn t11_9_a_check_line_is_one_quoted_string_and_an_older_reader_keeps_it() {
        let mut road = event(Kind::Travel, "t-road".into(), "Road".into());
        road.duration = "2 days".into();
        road.checks_table = Some("road".into());
        road.checks = vec![
            Check::new(0, "12 · Nothing stirs.".into()),
            Check::new(24, "17 · A toll gang: they want \"5 gp\" each.".into()),
        ];
        let text = render(std::slice::from_ref(&road), &BTreeMap::new());
        assert!(
            text.contains("  - Checks table: road\n  - Check at 0h: \"12 · Nothing stirs.\"\n"),
            "{text}"
        );
        assert_eq!(parse(&text).0, vec![road.clone()]);
        // The reader of the format before travel checks keeps each line it does not know as a
        // YAML value under its label, and writes it back. Each check is one string, also when
        // its words hold `: `; a table that is not chosen yet comes back as no key.
        let mut blank = road.clone();
        blank.checks_table = Some(String::new());
        // Keys that YAML reads as a null or a number keep their identity.
        let keys = ["null", "~", "12"].map(|key| {
            let mut event = road.clone();
            event.checks_table = Some(key.into());
            event
        });
        for event in [road, blank].into_iter().chain(keys) {
            let text = render(std::slice::from_ref(&event), &BTreeMap::new());
            let mut older = event.clone();
            older.checks_table = None;
            older.checks.clear();
            for line in text.lines().filter_map(|line| line.strip_prefix("  - ")) {
                let (label, value) = line.split_once(':').unwrap();
                if is_check_label(label) {
                    older
                        .extra
                        .insert(label.into(), unknown_value(value.trim()));
                }
            }
            for check in &event.checks {
                assert_eq!(
                    older.extra.get(check.label.as_str()),
                    Some(&serde_yaml_ng::Value::String(check.words.clone())),
                    "{text}"
                );
            }
            let written = render(std::slice::from_ref(&older), &BTreeMap::new());
            assert_eq!(parse(&written).0, vec![event], "{written}");
        }
    }

    #[test]
    fn t11_9_checks_patch_their_own_lines_and_keep_the_dms() {
        let text = "---\ntimeline_version: 2\n---\n\n- Travel: **Road** ^t-road\n  - Duration: 2 days\n  - weather: rain\n  %% splat order=3 %%\n\nDM prose.\n";
        let mut events = parse(text).0;
        events[0].checks_table = Some(String::new());
        let chosen = patch(text, &events, &BTreeMap::new(), false).unwrap();
        assert_eq!(
            chosen,
            text.replace("  %% splat", "  - Checks table:\n  %% splat")
        );
        events[0].checks_table = Some("road".into());
        events[0].checks = vec![
            Check::new(0, "3 · Rain.".into()),
            Check::new(24, "16 · [[Wolf Pack]] pick up the trail.".into()),
        ];
        let rolled = patch(&chosen, &events, &BTreeMap::new(), false).unwrap();
        assert_eq!(parse(&rolled).0, events);
        // An edit in Obsidian: plain words, which Splat shows as they are. Clear takes out only
        // the line with that label.
        let edited = rolled.replace(
            "\"16 · [[Wolf Pack]] pick up the trail.\"",
            "16 · Two wolves, driven off.",
        );
        let mut events = parse(&edited).0;
        assert_eq!(events[0].checks[1].words, "16 · Two wolves, driven off.");
        events[0]
            .checks
            .retain(|check| check.label != "Check at 24h");
        let cleared = patch(&edited, &events, &BTreeMap::new(), false).unwrap();
        assert_eq!(
            cleared,
            text.replace(
                "  %% splat",
                "  - Checks table: road\n  - Check at 0h: \"3 · Rain.\"\n  %% splat"
            )
        );
        // A last line with no line break still gets the checks on lines of their own.
        let bare = "- Travel: **Road** ^t-road\n  - Duration: 2 days";
        let mut events = parse(bare).0;
        events[0].checks_table = Some("road".into());
        let after = patch(bare, &events, &BTreeMap::new(), false).unwrap();
        assert_eq!(after, format!("{bare}\n  - Checks table: road\n"));
    }

    #[test]
    fn i19_x15_day_number_out_of_order_is_flagged_on_its_line() {
        let text = "---\ntimeline_version: 2\n---\n\n## Day 1: Start\n%% splat id=t-one %%\n\n## Day 5: Storm\n%% splat id=t-two %%\n";
        let (events, flags) = parse(text);
        assert_eq!(events.len(), 2);
        assert!(flags.iter().any(|flag| flag.line == 8
            && flag.message
                == "Line 8: “Day 5” is day 2 in order. Splat renumbers it when it saves."));
        // Round 13 FD6: the row names the number the heading was written with.
        assert_eq!(flagged_days(text), vec![("t-two".to_owned(), 5)]);
        assert!(flagged_days(&text.replace("Day 5", "Day 2")).is_empty());
    }

    #[test]
    fn a_result_edit_keeps_comments_properties_and_prose() {
        for compact in [
            "- Event: **A** ^a\n- Event: **B** ^b",
            "---\r\ntimeline_version: 2\r\n---\r\n\r\n- Event: **A** ^a\n- Event: **B** ^b",
        ] {
            let before = parse(compact).0;
            let mut moved = before.clone();
            moved.reverse();
            let after = patch(compact, &moved, &BTreeMap::new(), false).unwrap();
            assert_eq!(
                patch(&after, &before, &BTreeMap::new(), false).unwrap(),
                compact
            );
        }
        let new = "---\n# Keep this comment\ntags: [road]\ntimeline_version: 2\n---\n\n# Timeline\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Result: Round 1\n  - weather: rain\n\nA paragraph from the DM.\n";
        for separator in ["", "\n", "\nOn the old road.\n\n"] {
            let text = new
                .replace("\n\n- Encounter:", &format!("\n{separator}- Encounter:"))
                .replace("Day 1: Begins", "Day 1:   Begins")
                .replace("  - weather:", "\n  - weather:");
            let sessions = BTreeMap::new();
            let mut events = parse(&text).0;
            for at in 0..events.len() {
                let removed = events.remove(at);
                let undo = HashMap::from([(
                    removed.id.clone(),
                    RestoreRow::Original(original_row(&text, &removed.id).unwrap()),
                )]);
                let after = patch(&text, &events, &sessions, false).unwrap();
                assert!(!after.contains(&removed.id));
                events.insert(at, removed);
                assert_eq!(
                    patch_with_rows(&after, &events, &sessions, false, &undo).unwrap(),
                    text,
                    "Undo remove restores only the lines removed"
                );
                let mut pending = events.clone();
                pending[at].notes = "The bridge is out.".into();
                let restored = patch_with_rows(&after, &pending, &sessions, false, &undo).unwrap();
                assert!(restored.contains("- Encounter: **Bridge**"));
                assert_eq!(restored, patch(&text, &pending, &sessions, false).unwrap());
            }
        }
        // Several missing blocks use different parts of the same gap. Leave
        // comments inside those blocks and later edits to other prose in place.
        let text = "- Travel ^a\n\nBefore the rest.\n\n- Long rest ^b\n  %% Keep this. %%\n  - Notes: Watch.\n\nAt the ford.\n\n- Travel ^c\n\n- Event: **Gate** ^d\n\nAfter the gate.\n";
        let all = parse(text).0;
        let kept = [all[0].clone(), all[3].clone()];
        let sessions = BTreeMap::new();
        let deleted = patch(text, &kept, &sessions, false).unwrap();
        let mut undo = restore_rows(text);
        undo.retain(|id, _| id == "b" || id == "c");
        let outside = deleted.replace("After the gate.", "After the gate, go north.");
        assert_eq!(
            patch_with_rows(&outside, &all, &sessions, false, &undo).unwrap(),
            text.replace("After the gate.", "After the gate, go north."),
            "Undo shares a gap without moving the DM's prose"
        );

        let mut events = parse(new).0;
        events[1].result = "Party won".into();
        let edited = patch(new, &events, &BTreeMap::new(), true).unwrap();
        // The heading keeps the DM's kind word: the edit is of the result alone.
        assert_eq!(edited, new.replace("Round 1", "Party won"));

        // A run updates only Result. Its list replaces even an older comment below it.
        let second = Uuid::from_u128(2);
        let third = Uuid::from_u128(3);
        let stale = Uuid::from_u128(4);
        let old = new.replace("Round 1", &format!(
            "Round 1 %% splat order=1 continued_in={second} %%\n  %% splat continued_in={stale} %%"
        ));
        let mut events = parse(&old).0;
        assert!(events[1].is_in(Some(second)));
        assert!(!events[1].is_in(Some(stale)));
        events[1].record_play(Some(third), 2);
        let after = patch(&old, &events, &BTreeMap::new(), true).unwrap();
        assert_eq!(
            after,
            old.replace(&second.to_string(), &format!("{second},{third}"))
        );
        assert_eq!(parse(&after).0, events);
        let cleared = after.replace(&format!("{second},{third}"), "none");
        let fight = &parse(&cleared).0[1];
        assert!(
            ![second, third, stale]
                .into_iter()
                .any(|id| fight.is_in(Some(id)))
        );

        // A typo does not hide the other sessions or bring back a stale one.
        let broken = after.replace(
            &format!("{second},{third}"),
            &format!("{second},oops,{third}"),
        );
        // A hand-edited session link wins over the saved ID, even on the damaged row.
        let first = Uuid::from_u128(1);
        let sessions = BTreeMap::from([(stale, "Old".into()), (first, "New".into())]);
        let broken = broken.replace(
            "  - weather:",
            &format!("  - Session: [[New]]\n  %% splat session={stale} %%\n  - weather:"),
        );
        let (mut events, flags) = parse_with_sessions(&broken, &sessions);
        assert_eq!(flags.len(), 1);
        assert_eq!(events[1].own_session(), Some(first));
        assert!(events[1].is_in(Some(second)) && events[1].is_in(Some(third)));
        assert!(!events[1].is_in(Some(stale)));
        events[0].title = "Dawn".into();
        assert_eq!(
            patch(&broken, &events, &sessions, false).unwrap(),
            broken.replace("Begins", "Dawn")
        );
        events[1].result = "Round 2".into();
        assert_eq!(
            patch(&broken, &events, &sessions, true).unwrap_err(),
            flags[0].message
        );
    }
    #[test]
    fn fmt_f3_timeline_bad_items_duplicates_and_missing_ids_survive() {
        let text = "---\ntimeline_version: 2\n---\n\n# Timeline\n\n- Travel: **Road** ^t-road\n  - Loot: 30 gp\n- Dance: Not read\n- Event: **Duplicate** ^t-road\n- Event: **New**\n\nKeep this prose.\n";
        let (events, flags) = parse(text);
        assert_eq!(events.len(), 2);
        assert_eq!(flags.len(), 2);
        let edited = patch(text, &events, &BTreeMap::new(), false).unwrap();
        assert_eq!(
            edited,
            text.replace(
                "- Event: **New**",
                &format!("- Major event: **New** ^{}", events[1].id)
            )
        );
        let text = "- Encounter: **Bridge**\n  - Restores: maybe\n";
        let sessions = BTreeMap::new();
        let events = parse(text).0;
        let removed = patch(text, &[], &sessions, false).unwrap();
        let restored =
            patch_with_rows(&removed, &events, &sessions, false, &restore_rows(text)).unwrap();
        assert_eq!(
            restored,
            text.replace("Bridge**", &format!("Bridge** ^{}", events[0].id))
        );
    }
}
