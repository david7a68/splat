//! Changes to single values of a note's YAML. Every other byte of the note stays.
use super::{Entry, Mapping, Value};
use std::ops::Range;

/// A path of keys (`0` is the first row of a list), and its new value (`None` removes it).
pub type Change = (Vec<&'static str>, Option<Value>);

const CANNOT: &str =
    "Splat cannot change this note without changing other words in it. Edit it in the note.";

/// The note must read back as its old values with the changes, or nothing comes back.
pub fn patch(text: &str, original: &Entry, changes: &[Change]) -> Result<String, String> {
    let mut after = text.to_owned();
    let mut expected = Value::Mapping((*original.fields).clone());
    for (path, value) in changes {
        let (range, words) = change(&after, path, value.as_ref()).ok_or(CANNOT)?;
        after.replace_range(range, &words);
        set(&mut expected, path, value.as_ref()).ok_or(CANNOT)?;
    }
    let read = Entry::parse(&original.path, &after).map_err(|_| CANNOT)?;
    (Value::Mapping((*read.fields).clone()) == expected)
        .then_some(after)
        .ok_or_else(|| CANNOT.to_owned())
}

fn set(at: &mut Value, path: &[&str], value: Option<&Value>) -> Option<()> {
    let (key, rest) = path.split_first()?;
    if let Value::Sequence(rows) = at {
        return set(rows.first_mut()?, rest, value);
    }
    let map = at.as_mapping_mut()?;
    if !rest.is_empty() {
        let next = map.entry((*key).into());
        return set(next.or_insert_with(|| Mapping::new().into()), rest, value);
    }
    match value {
        Some(value) => drop(map.insert((*key).into(), value.clone())),
        None => drop(map.remove(*key)),
    }
    Some(())
}

/// One line that is not blank or a comment. Its key, if it has one, starts at `col`.
struct Line<'a> {
    span: Range<usize>,
    /// The callout's `> `.
    prefix: &'a str,
    indent: usize,
    /// It starts a row of a list, and its key is inside the row.
    row: bool,
    col: usize,
    key: &'a str,
    /// The value on the line, without its comment. [`patch`] reads a wrong guess back.
    value: Range<usize>,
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
        if words.trim().is_empty() || words.starts_with('#') {
            return None;
        }
        let inside = words
            .strip_prefix("- ")
            .map(|inside| inside.trim_start_matches(' '));
        let rest = inside.unwrap_or(words);
        let after = |at: &usize| matches!(rest[at + 1..].chars().next(), None | Some(' '));
        let colon = rest.find(':').filter(after);
        let raw = &rest[colon.map_or(rest.len(), |at| at + 1)..];
        let value = raw[..raw.find(" #").unwrap_or(raw.len())].trim();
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

/// The lines with the data of `root`, and whether they are its value: a fence of its own, the
/// properties, or the payload fence.
fn data<'a>(text: &'a str, root: &str) -> Option<(Range<usize>, Vec<Line<'a>>, bool)> {
    let fence = |name: &str| {
        let at = text.find(&format!("<!-- splat:yaml path={name} -->"))?;
        let open = at + text[at..].find("```yaml")?;
        let start = open + text[open..].find('\n')? + 1;
        let close = |end| text[start..].find(end);
        let stop = close("\n```").or_else(|| close("\n> ```"))?;
        Some(start..start + stop + 1)
    };
    if let Some(span) = fence(root) {
        return Some((span.clone(), lines(text, span), true));
    }
    let properties = text.strip_prefix("---\n").and_then(|t| t.find("\n---"));
    let spans = [properties.map(|end| 4..end + 5), fence("splat_payload")];
    let mut spans = spans.into_iter().flatten();
    spans.find_map(|span| {
        let lines = lines(text, span.clone());
        let holds = lines.iter().any(|line| line.col == 0 && line.key == root);
        holds.then_some((span, lines, false))
    })
}

/// One replacement in the note.
fn change(
    text: &str,
    path: &[&'static str],
    value: Option<&Value>,
) -> Option<(Range<usize>, String)> {
    let (span, lines, own) = data(text, path.first()?)?;
    let mut path = &path[usize::from(own)..];
    // Go down the path to the deepest key that the note has.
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
        let yaml = serde_yaml_ng::to_string(&nested).ok()?;
        let lines = yaml.lines();
        let lines = lines.map(|line| format!("{prefix}{:col$}{line}\n", ""));
        Some(lines.collect::<String>())
    };
    if !path.is_empty() {
        // A new value goes after the last one under the key above it.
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
    if let Some(value) = value.filter(|_| !old.is_empty() && !old.starts_with(['|', '>'])) {
        let scalar = serde_yaml_ng::to_string(value).ok()?;
        if !scalar.trim_end().contains('\n') {
            return Some((key.value.clone(), scalar.trim_end().to_owned()));
        }
    }
    let words = match value {
        Some(value) => write(&[key.key], value, key.col, key.prefix)?,
        None => String::new(),
    };
    (!key.row).then_some((key.span.start..end, words))
}
