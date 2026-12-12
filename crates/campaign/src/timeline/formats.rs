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
        let parsed = if let Some(day) = raw.strip_prefix("## Day ") {
            if day
                .split(':')
                .next()
                .is_some_and(|n| n.trim().parse::<u32>().is_ok())
            {
                let title = day
                    .split_once(':')
                    .map_or("", |(_, title)| title.trim())
                    .to_owned();
                Some((Kind::Day, title, None))
            } else {
                None
            }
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
        if let Some(line) = row.bad_sessions {
            flags.push(session_fault(line));
        }
    }
    let events: Vec<_> = rows.iter().map(|row| row.event.clone()).collect();
    for (row, expected) in rows.iter().zip(day_numbers(&events)) {
        if row.event.kind == Kind::Day {
            let typed = written_day(&row.head.text);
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
fn written_day(head: &str) -> Option<u32> {
    head.strip_prefix("## Day ")
        .and_then(|day| day.split(':').next())
        .and_then(|n| n.trim().parse::<u32>().ok())
}

/// Each day whose heading has a flag, with the day number its heading was written with, so the
/// row can say `Written as Day 5`. A day heading is flagged only when that number is out of order.
pub fn flagged_days(text: &str) -> Vec<(String, u32)> {
    let (rows, flags) = rows(text);
    let flagged: HashSet<_> = flags.iter().map(|flag| flag.line).collect();
    rows.into_iter()
        .filter(|row| row.event.kind == Kind::Day && flagged.contains(&row.head.number))
        .filter_map(|row| Some((row.event.id, written_day(&row.head.text)?)))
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
    let (mut old, _) = rows(text);
    // Compare a damaged fight with the session the DM saw. Healthy rows still
    // compare with the stored ID so that a changed link updates that ID.
    if old.iter().any(|row| row.bad_sessions.is_some()) {
        resolve_links(
            old.iter_mut().filter(|row| row.bad_sessions.is_some()),
            sessions,
            &mut Vec::new(),
        );
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let days = day_numbers(events);
    let by_id: HashMap<_, _> = events
        .iter()
        .zip(&days)
        .map(|(event, &day)| (event.id.as_str(), (day, event)))
        .collect();
    for row in &old {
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
            // A fight placed in a journey came in after the journey's last line as a line break
            // and its own lines (below): its removal takes that line break back too, so its
            // Undo gives back the file as it was, with or without blank lines between events.
            // At the file's end with no line break after it, the fight's own last line break
            // stands in place of the one the file did not have.
            let start = row.head.range.start;
            let end = row.lines.last().map_or(row.head.range.end, |l| l.range.end);
            let gap = text[..start].ends_with(&newline.repeat(2))
                || (end == text.len() && text[..start].ends_with(newline));
            if row.event.within.is_some() && gap {
                edits.push((start - newline.len()..start, String::new()));
            }
            continue;
        };
        if *event == row.event && !row.missing_id {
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
        if (run_only || only_result) && !row.missing_id {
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
        if row.event.kind != event.kind || row.event.title != event.title || row.missing_id {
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
        if row.event.session != event.session
            || row.event.run != event.run
            || row.event.continued_in != event.continued_in
            || row.event.played_order != event.played_order
            || row.event.marker != event.marker
            || row.event.within != event.within
            || row.event.extra != event.extra
            || row.missing_id
        {
            let replacement = machine_line(event).replace('\n', newline);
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
        .map(|row| {
            let end = row.lines.last().map_or(row.head.range.end, |l| l.range.end);
            (row.event.id.as_str(), end)
        })
        .collect();
    let mut at = text.len();
    for (event, &day) in events.iter().zip(&days) {
        if let Some(&end) = ends.get(event.id.as_str()) {
            at = end;
            continue;
        }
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
        let chunks: BTreeMap<_, _> = current
            .iter()
            .map(|r| {
                let end = r.lines.last().map_or(r.head.range.end, |l| l.range.end);
                (
                    r.event.id.clone(),
                    after[r.head.range.start..end].to_owned(),
                )
            })
            .collect();
        let edits = current
            .iter()
            .zip(events)
            .map(|(row, event)| {
                let end = row.lines.last().map_or(row.head.range.end, |l| l.range.end);
                (row.head.range.start..end, chunks[&event.id].clone())
            })
            .collect();
        after = edited(&after, edits)?;
    }
    // A day's heading holds its number, which follows the order: it is written again with the
    // app's number (a day written with another number is flagged so: "Splat renumbers it when
    // it saves"). No other heading changes here: an event the app did not change keeps the
    // file's words (a kind word of the DM's, say), so a move rewrites no words of the blocks it
    // moves, and its Undo gives the bytes back.
    let (current, _) = rows(&after);
    let mut headings = Vec::new();
    for (row, day) in current.iter().zip(days) {
        if row.event.kind != Kind::Day {
            continue;
        }
        let heading = head(Stored::of(&row.event), day).replace('\n', newline);
        if after[row.head.range.clone()] != heading {
            headings.push((row.head.range.clone(), heading));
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
        let new = "---\n# Keep this comment\ntags: [road]\ntimeline_version: 2\n---\n\n# Timeline\n\n## Day 1: Begins\n%% splat id=t-day %%\n\n- Encounter: **Bridge** ^t-fight\n  - Result: Round 1\n  - weather: rain\n\nA paragraph from the DM.\n";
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
        assert!(edited.contains("- Dance: Not read"));
        assert!(edited.contains("- Event: **Duplicate** ^t-road"));
        assert!(edited.contains("Keep this prose."));
        assert!(edited.contains("- Loot: 30 gp"));
        assert!(edited.contains(&format!("- Major event: **New** ^{}", events[1].id)));
    }
}
