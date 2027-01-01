//! What the history keeps of a text, with no file, clock or window.
use serde_json::Value;
use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long the history keeps a version.
pub const DAYS: i64 = 30;
pub const DAY: i64 = 86_400_000;

/// What goes when `after` takes the place of `before`, or nothing when it has all of the words.
/// Bytes that are not text have no lines to name.
pub fn lost(before: &[u8], after: Option<&[u8]>, json: bool) -> Option<String> {
    let Some(old) = parts(before, json) else {
        return (Some(before) != after).then(String::new);
    };
    let Some(after) = after else {
        // A draft can hold one text in two fields.
        let mut seen = HashSet::new();
        let words = old.join("\n");
        let once = words
            .split_inclusive('\n')
            .filter(|line| seen.insert(*line));
        let words = if json { once.collect() } else { words };
        return (!words.trim().is_empty()).then_some(words);
    };
    let new = parts(after, json).unwrap_or_default();
    if let (false, [old]) = (json, &*old) {
        return removed(old, new.first().map_or("", |new| new));
    }
    // A card that comes to the front is at another place in its file, with the same words.
    let (had, has) = (count(&old), count(&new));
    removed(&rest(&old, has), &rest(&new, had))
}

/// The words of a file. A JSON file has them in its strings: a number that changes in a running
/// fight is no word. Nothing for bytes that are not text.
pub fn words(bytes: &[u8], json: bool) -> Option<String> {
    parts(bytes, json).map(|parts| parts.join("\n"))
}

fn parts(bytes: &[u8], json: bool) -> Option<Vec<Cow<'_, str>>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let value = json.then(|| serde_json::from_str(text).ok()).flatten();
    Some(match value {
        Some(value) => strings(&value).into_iter().map(Cow::Owned).collect(),
        None => vec![normal(text)],
    })
}

fn count<'a>(parts: &'a [Cow<'_, str>]) -> HashMap<&'a str, usize> {
    let mut count = HashMap::new();
    for part in parts {
        *count.entry(&**part).or_default() += 1;
    }
    count
}

/// The parts that are not in the other file.
fn rest(parts: &[Cow<'_, str>], mut other: HashMap<&str, usize>) -> String {
    let rest = parts.iter().filter(|part| {
        let left = other.get_mut(&***part).filter(|left| **left > 0);
        left.map(|left| *left -= 1).is_none()
    });
    rest.map(|part| &**part).collect::<Vec<_>>().join("\n")
}

/// The line that stands for lost words in a list: the first one after the properties and the title
/// of a note, without the signs that only Markdown reads.
pub fn line(lost: &str) -> &str {
    const LONGEST: usize = 400;
    let body = splat_content::split_note(lost).map_or(lost, |(_, body)| body);
    let lines = || body.lines().filter(|line| !line.trim().is_empty());
    let first = lines().find(|line| !line.starts_with("# "));
    let line = first.or_else(|| lines().next()).unwrap_or_default();
    let words = line.trim().trim_start_matches(['#', '-', '*', '>', ' ']);
    let line = if words.is_empty() { line } else { words };
    &line[..line.floor_char_boundary(LONGEST)]
}

fn normal(text: &str) -> Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match text.contains('\r') {
        true => text.replace("\r\n", "\n").into(),
        false => text.into(),
    }
}

/// Each string in a JSON value that is no identity.
fn strings(value: &Value) -> Vec<String> {
    fn add(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::String(text) if text.trim().is_empty() || Uuid::try_parse(text).is_ok() => {}
            Value::String(text) => found.push(normal(text).into_owned()),
            Value::Array(items) => items.iter().for_each(|item| add(item, found)),
            Value::Object(fields) => fields.values().for_each(|item| add(item, found)),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    let mut found = Vec::new();
    add(value, &mut found);
    found
}

/// The lines of `before` that `after` does not hold. Nothing when `after` holds all of its words:
/// the DM only typed more.
fn removed(before: &str, after: &str) -> Option<String> {
    let (before, after) = changed(before, after);
    let (old, new) = (lines(before), lines(after));
    let deadline = Some(Instant::now() + Duration::from_millis(100));
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline);
    let mut gone = String::new();
    for op in ops {
        let after = match op {
            DiffOp::Equal { .. } | DiffOp::Insert { .. } => continue,
            DiffOp::Delete { .. } => String::new(),
            DiffOp::Replace { .. } => new[op.new_range()].concat(),
        };
        let before = old[op.old_range()].concat();
        if !before.trim().is_empty() && !inside(before.trim_end(), after.trim_end()) {
            gone.push_str(before.trim_matches('\n'));
            gone.push('\n');
        }
    }
    (!gone.is_empty()).then_some(gone)
}

/// Both texts without the whole lines that they share at the start and at the end: a save changes a
/// few lines of a long Timeline.
fn changed<'a>(old: &'a str, new: &'a str) -> (&'a str, &'a str) {
    const STEP: usize = 4096;
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let steps = a.chunks(STEP).zip(b.chunks(STEP));
    let same = steps.take_while(|(a, b)| a == b).count() * STEP;
    let same = same.min(a.len()).min(b.len());
    let more = a[same..].iter().zip(&b[same..]);
    let same = same + more.take_while(|(a, b)| a == b).count();
    let start = a[..same].iter().rposition(|byte| *byte == b'\n');
    let start = start.map_or(0, |at| at + 1);
    let (old, new) = (&old[start..], &new[start..]);

    let (a, b) = (old.as_bytes(), new.as_bytes());
    let steps = a.rchunks(STEP).zip(b.rchunks(STEP));
    let same = steps.take_while(|(a, b)| a == b).count() * STEP;
    let same = same.min(a.len()).min(b.len());
    let more = a[..a.len() - same].iter().rev();
    let more = more.zip(b[..b.len() - same].iter().rev());
    let same = same + more.take_while(|(a, b)| a == b).count();
    let end = a[a.len() - same..].iter().position(|byte| *byte == b'\n');
    let same = end.map_or(0, |at| same - at - 1);
    (&old[..old.len() - same], &new[..new.len() - same])
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// `after` is `before` with more words at one place in it. Two letters can share some of their bytes,
/// so this counts whole characters.
fn inside(before: &str, after: &str) -> bool {
    fn same(old: impl Iterator<Item = char>, new: impl Iterator<Item = char>) -> usize {
        let same = old.zip(new).take_while(|(a, b)| a == b);
        same.map(|(letter, _)| letter.len_utf8()).sum()
    }
    let start = same(before.chars(), after.chars());
    let end = same(before.chars().rev(), after.chars().rev());
    after.len() >= before.len() && start + end >= before.len()
}

const LEAST: usize = 256;
const MOST: usize = 8192;

/// A random number for each byte (splitmix64).
const GEAR: [u64; 256] = {
    let mut gear = [0; 256];
    let mut byte = 0;
    while byte < gear.len() {
        let mut mixed = (byte as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        gear[byte] = mixed ^ (mixed >> 31);
        byte += 1;
    }
    gear
};

/// The bytes in pieces of about 1 KB. The last 64 bytes before a cut choose it, so an edit changes
/// only the pieces around it, and two versions of a note share the others.
pub fn pieces(bytes: &[u8]) -> Vec<&[u8]> {
    let (mut pieces, mut rest) = (Vec::new(), bytes);
    while !rest.is_empty() {
        let mut hash = 0_u64;
        let cut = rest.iter().take(MOST).enumerate().position(|(at, byte)| {
            hash = (hash << 1).wrapping_add(GEAR[usize::from(*byte)]);
            at + 1 >= LEAST && hash >> 54 == 0
        });
        let (piece, left) = rest.split_at(cut.map_or(MOST.min(rest.len()), |at| at + 1));
        pieces.push(piece);
        rest = left;
    }
    pieces
}
