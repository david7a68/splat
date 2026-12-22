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

/// One line that is not blank or a comment.
struct Line<'a> {
    /// The callout's `> `, then the words.
    prefix: &'a str,
    indent: usize,
    row: bool,
    span: Range<usize>,
}

struct Key<'a> {
    path: Vec<&'a str>,
    line: usize,
    col: usize,
    /// The value on the key's own line, without its comment.
    value: Range<usize>,
}

/// The bytes of `value` in the words after a key's colon.
fn inline(raw: &str) -> Range<usize> {
    let mut quote = None;
    let mut previous = ' ';
    let end = raw.char_indices().find(|(_, ch)| {
        let comment = quote.is_none() && *ch == '#' && previous.is_whitespace();
        match quote {
            None if matches!(ch, '\'' | '"') => quote = Some(*ch),
            Some(open) if open == *ch => quote = None,
            _ => {}
        }
        previous = *ch;
        comment
    });
    let value = &raw[..end.map_or(raw.len(), |(at, _)| at)];
    let start = value.len() - value.trim_start().len();
    start..value.trim_end().len().max(start)
}

/// The keys in `span`, whose lines are under `root`. A line that is part of a long text can
/// look like a key: [`patch`] reads the result back.
fn scan<'a>(
    text: &'a str,
    span: Range<usize>,
    root: Option<&'a str>,
) -> (Vec<Line<'a>>, Vec<Key<'a>>) {
    let (mut lines, mut keys) = (Vec::new(), Vec::new());
    // Each open key or row, with twice its column. A row is inside the key of its own column.
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut start = span.start;
    for whole in text[span].split_inclusive('\n') {
        let bare = whole.trim_end_matches('\n');
        let words = bare.strip_prefix('>').unwrap_or(bare);
        let words = words
            .strip_prefix(' ')
            .filter(|_| words.len() < bare.len())
            .unwrap_or(words);
        let prefix = &bare[..bare.len() - words.len()];
        let line_start = start;
        start += whole.len();
        let mut rest = words.trim_start_matches(' ');
        if rest.trim().is_empty() || rest.starts_with('#') {
            continue;
        }
        let indent = words.len() - rest.len();
        let row = rest.starts_with('-');
        lines.push(Line {
            prefix,
            indent,
            row,
            span: line_start..start,
        });
        let mut col = indent;
        if let Some(inside) = rest.strip_prefix("- ") {
            let first = !open.iter().any(|(at, _)| *at == col * 2 + 1);
            open.retain(|(at, _)| *at <= col * 2);
            open.push((col * 2 + 1, if first { "0" } else { "" }));
            rest = inside.trim_start_matches(' ');
            col = words.len() - rest.len();
        }
        open.retain(|(at, _)| *at < col * 2);
        let colon = rest
            .find(':')
            .filter(|at| matches!(rest[at + 1..].chars().next(), None | Some(' ')));
        let Some(colon) = colon else { continue };
        open.push((col * 2, &rest[..colon]));
        let base = line_start + bare.len() - rest.len() + colon + 1;
        let value = inline(&rest[colon + 1..]);
        keys.push(Key {
            path: root
                .into_iter()
                .chain(open.iter().map(|(_, key)| *key))
                .collect(),
            line: lines.len() - 1,
            col,
            value: base + value.start..base + value.end,
        });
    }
    (lines, keys)
}

/// Where the data with the key `root` is, and `root` when the lines are its value: a fence of
/// its own, the properties, or the payload fence.
fn data<'a>(text: &str, root: &'a str) -> Option<(Range<usize>, Option<&'a str>)> {
    let fence = |name: &str| {
        let marker = format!("<!-- splat:yaml path={name} -->");
        let at = text.find(&marker)?;
        let open = at + text[at..].find("```yaml")?;
        let start = open + text[open..].find('\n')? + 1;
        let close = |end| text[start..].find(end);
        let stop = close("\n```").or_else(|| close("\n> ```"))?;
        Some(start..start + stop + 1)
    };
    if let Some(span) = fence(root) {
        return Some((span, Some(root)));
    }
    let properties = || {
        text.strip_prefix("---\n")?
            .find("\n---")
            .map(|end| 4..end + 5)
    };
    let holds = |span: &Range<usize>| {
        let (_, keys) = scan(text, span.clone(), None);
        keys.iter().any(|key| key.path == [root])
    };
    let span = properties()
        .filter(holds)
        .or_else(|| fence("splat_payload").filter(holds))?;
    Some((span, None))
}

/// One replacement in the note.
fn change(
    text: &str,
    path: &[&'static str],
    value: Option<&Value>,
) -> Option<(Range<usize>, String)> {
    let (span, root) = data(text, path.first()?)?;
    let (lines, keys) = scan(text, span.clone(), root);
    // The byte after the last line under a key.
    let end = |key: &Key| {
        let under = lines[key.line + 1..].iter();
        let under = under.take_while(|l| l.indent > key.col || (l.indent == key.col && l.row));
        lines[key.line + under.count()].span.end
    };
    let written = |names: &[&str], value: &Value, col: usize, prefix: &str| {
        let nested = names.iter().rev().fold(value.clone(), |value, name| {
            Value::Mapping(std::iter::once(((*name).into(), value)).collect())
        });
        let yaml = serde_yaml_ng::to_string(&nested).ok()?;
        let lines = yaml
            .lines()
            .map(|line| format!("{prefix}{:col$}{line}\n", ""));
        Some(lines.collect::<String>())
    };
    if let Some(key) = keys.iter().find(|key| key.path == path) {
        let line = &lines[key.line];
        let block = line.span.start..end(key);
        let own_line = line.indent == key.col;
        let Some(value) = value else {
            return own_line.then(|| (block, String::new()));
        };
        let scalar = serde_yaml_ng::to_string(value).ok()?;
        let scalar = scalar.trim_end();
        let old = &text[key.value.clone()];
        if !old.is_empty() && !scalar.contains('\n') && !old.starts_with(['|', '>']) {
            return Some((key.value.clone(), scalar.to_owned()));
        }
        let names = &path[path.len() - 1..];
        return Some((block, written(names, value, key.col, line.prefix)?)).filter(|_| own_line);
    }
    let Some(value) = value else {
        return Some((span.start..span.start, String::new()));
    };
    // A new value goes after the last one under the nearest key that the note has.
    let depth = (1..path.len()).rev();
    let above = depth
        .filter_map(|n| keys.iter().find(|key| key.path == path[..n]))
        .next();
    let depth = above.map_or(usize::from(root.is_some()), |key| key.path.len());
    let child = keys
        .iter()
        .find(|k| k.path.len() == depth + 1 && k.path[..depth] == path[..depth]);
    let col = child.map_or(above.map_or(0, |key| key.col + 2), |key| key.col);
    let (at, line) = match above {
        Some(key) if !key.value.is_empty() => return None,
        Some(key) => (end(key), key.line),
        None => (lines.last().map_or(span.end, |line| line.span.end), 0),
    };
    let prefix = lines.get(line).map_or("", |line| line.prefix);
    Some((at..at, written(&path[depth..], value, col, prefix)?))
}
