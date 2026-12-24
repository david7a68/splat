//! Changes to single values of a note's YAML. Every other byte of the note stays.
use super::{Entry, Mapping, Value};
use splat::content::DataFence;
use std::ops::Range;

/// What the DM changed, its path of keys (`0` is the first row of a list), and its new value
/// (`None` removes it).
pub type Change = (&'static str, Vec<&'static str>, Option<Value>);

/// The note must read back as its old values with each change, or nothing comes back.
pub fn patch(text: &str, original: &Entry, changes: &[Change]) -> Result<String, String> {
    let mut after = text.to_owned();
    let mut expected = Value::Mapping((*original.fields).clone());
    for (what, path, value) in changes {
        let mut step = || {
            let (range, words) = change(&after, path, value.as_ref())?;
            after.replace_range(range, &words);
            set(&mut expected, path, value.as_ref())?;
            let read = Entry::parse(&original.path, &after).ok()?;
            (Value::Mapping((*read.fields).clone()) == expected).then_some(())
        };
        step().ok_or_else(|| {
            let what = super::in_a_sentence(what);
            format!(
                "Splat cannot change the {what} without changing other words in the note. Make this change in the note."
            )
        })?;
    }
    Ok(after)
}

fn set(at: &mut Value, path: &[&str], value: Option<&Value>) -> Option<()> {
    let (key, rest) = path.split_first()?;
    if let Value::Sequence(rows) = at {
        return set(rows.first_mut()?, rest, value);
    }
    let map = at.as_mapping_mut()?;
    if !rest.is_empty() {
        let next = map.entry((*key).into()).or_insert(Value::Null);
        // A key with nothing after it takes values as a key that is not there.
        if next.is_null() {
            *next = Mapping::new().into();
        }
        return set(next, rest, value);
    }
    match value {
        Some(value) => drop(map.insert((*key).into(), value.clone())),
        None => drop(map.remove(*key)),
    }
    Some(())
}

struct Line<'a> {
    span: Range<usize>,
    prefix: &'a str,
    indent: usize,
    row: bool,
    col: usize,
    key: &'a str,
    value: Range<usize>,
}

/// Where a `#` can start a comment: first on the line, or after a space or a tab.
fn comments(line: &str) -> impl Iterator<Item = usize> {
    let hashes = line.match_indices('#').map(|(at, _)| at);
    hashes.filter(|at| {
        line[..*at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace)
    })
}

fn whole(value: &str) -> bool {
    serde_yaml_ng::from_str::<Value>(value).is_ok()
}

/// Whether the line has a comment. A `#` in quotation marks is a part of its value.
fn noted(line: &str) -> bool {
    let line = line.strip_prefix('>').unwrap_or(line).trim();
    comments(line).any(|at| whole(&line[..at]) || !whole(line))
}

fn lines(text: &str, span: Range<usize>) -> Vec<Line<'_>> {
    let mut start = span.start;
    let read = |whole: &'_ str| {
        let line_start = start;
        start += whole.len();
        (line_start, whole.len())
    };
    let spans: Vec<_> = text[span].split_inclusive('\n').map(read).collect();
    let line = |(start, len): (usize, usize)| {
        let bare = text[start..start + len].trim_end_matches('\n');
        let prefix = ["> ", ">", ""].into_iter().find(|p| bare.starts_with(p))?;
        let words = bare[prefix.len()..].trim_start_matches(' ');
        if words.trim().is_empty() || words.trim_start().starts_with('#') {
            return None;
        }
        let inside = words
            .strip_prefix("- ")
            .map(|inside| inside.trim_start_matches(' '));
        let rest = inside.unwrap_or(words);
        let after = |at: &usize| matches!(rest[at + 1..].chars().next(), None | Some(' '));
        let colon = rest.find(':').filter(after);
        let raw = &rest[colon.map_or(rest.len(), |at| at + 1)..];
        // The comment starts at the first `#` that is not inside a quoted value.
        let mut cuts = comments(raw).map(|at| raw[..at].trim());
        let value = cuts.find(|value| whole(value)).unwrap_or(raw).trim();
        let at = start + bare.len() - raw.trim_start().len();
        Some(Line {
            span: start..start + len,
            prefix,
            indent: bare.len() - prefix.len() - words.len(),
            row: words.starts_with('-'),
            col: bare.len() - prefix.len() - rest.len(),
            key: &rest[..colon.unwrap_or(0)],
            value: at..at + value.len(),
        })
    };
    spans.into_iter().filter_map(line).collect()
}

fn data<'a>(text: &'a str, root: &str) -> Option<(Range<usize>, Vec<Line<'a>>, bool)> {
    let fence = |name| Some(DataFence::find(text, name).ok()??.lines);
    if let Some(span) = fence(root) {
        return Some((span.clone(), lines(text, span), true));
    }
    let properties = text.strip_prefix("---\n").and_then(|t| t.find("\n---\n"));
    let spans = [properties.map(|end| 4..end + 1), fence("splat_payload")];
    // A new root goes where the party mark is.
    [root, "splat_party"].into_iter().find_map(|root| {
        spans.iter().flatten().find_map(|span| {
            let lines = lines(text, span.clone());
            let holds = lines.iter().any(|line| line.col == 0 && line.key == root);
            holds.then_some((span.clone(), lines, false))
        })
    })
}

fn change(
    text: &str,
    path: &[&'static str],
    value: Option<&Value>,
) -> Option<(Range<usize>, String)> {
    let (span, lines, own) = data(text, path.first()?)?;
    let mut path = &path[usize::from(own)..];
    let mut inside = 0..lines.len();
    let mut above: Option<&Line> = None;
    while let (Some((key, rest)), Some(first)) = (path.split_first(), lines[inside.clone()].first())
    {
        let below = &lines[inside.start + 1..inside.end];
        if *key == "0" {
            let next = below
                .iter()
                .position(|line| line.row && line.indent == first.indent);
            inside.end = next.map_or(inside.end, |next| inside.start + 1 + next);
        } else {
            let mut here = inside.clone();
            let found = here.find(|at| lines[*at].col == first.col && lines[*at].key == *key);
            let Some(at) = found else { break };
            let col = lines[at].col;
            let under = lines[at + 1..inside.end].iter();
            let under = under.take_while(|l| l.indent > col || (l.indent == col && l.row));
            inside = at + 1..at + 1 + under.count();
            above = Some(&lines[at]);
        }
        path = rest;
    }
    let end = match (lines[inside.clone()].last(), above) {
        (Some(line), _) | (None, Some(line)) => line.span.end,
        (None, None) => span.end,
    };
    let write = |path: &[&str], value: &Value, col: usize, prefix: &str| {
        let nested = path.iter().rev().fold(value.clone(), |value, name| {
            Value::Mapping(std::iter::once(((*name).into(), value)).collect())
        });
        let yaml = splat::content::yaml::words(&nested).ok()?;
        let lines = yaml.lines();
        let lines = lines.map(|line| format!("{prefix}{:col$}{line}\n", ""));
        Some(lines.collect::<String>())
    };
    if !path.is_empty() {
        let Some(value) = value else {
            return Some((end..end, String::new()));
        };
        if above.is_some_and(|key| !key.value.is_empty()) {
            return None;
        }
        let col = lines[inside].first().map(|first| first.col);
        let col = col.unwrap_or_else(|| above.map_or(0, |key| key.col + 2));
        let prefix = above.or(lines.first()).map_or("", |line| line.prefix);
        return Some((end..end, write(path, value, col, prefix)?));
    }
    let key = above?;
    let old = &text[key.value.clone()];
    let rows = |value: &Value| value.as_sequence().is_some_and(|rows| !rows.is_empty());
    let on_line = !old.is_empty() && !old.starts_with(['|', '>']);
    if let Some(value) = value.filter(|value| on_line && !rows(value)) {
        let scalar = splat::content::yaml::words(value).ok()?;
        if !scalar.trim_end().contains('\n') {
            return Some((key.value.clone(), scalar.trim_end().to_owned()));
        }
    }
    // The lines that go have a comment of the DM.
    if text[key.span.start..end].lines().any(noted) {
        return None;
    }
    let words = match value {
        Some(value) => write(&[key.key], value, key.col, key.prefix)?,
        None => String::new(),
    };
    (!key.row).then_some((key.span.start..end, words))
}
