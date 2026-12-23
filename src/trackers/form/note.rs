//! Change one member in a house rule note. Keep other members, comments and prose in place.
use super::*;
use splat_content::content::{DataFence, formats, patch_fields};
use std::ops::Range;

const UNSAFE: &str = "Splat could not keep the comments and other words around this tracker. Change it in the note. The file is unchanged.";

fn data(line: &&str) -> bool {
    !line.trim().is_empty() && !line.trim_start().starts_with('#')
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// A line of the fence without its quote mark. A blank line can stop at the mark.
fn code_line<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix)
        .or_else(|| (line == prefix.trim_end()).then_some(""))
}

/// A key and its indented lines, without the blank lines after them.
fn block(lines: &[&str], key: &str) -> Option<Range<usize>> {
    let width = lines
        .iter()
        .find(|line| data(line))
        .map(|line| indent(line))?;
    let start = lines.iter().position(|line| {
        indent(line) == width
            && line.split_once(':').is_some_and(|(word, _)| {
                serde_yaml_ng::from_str::<String>(word.trim()).is_ok_and(|word| word == key)
            })
    })?;
    let mut end = start + 1;
    for (at, line) in lines
        .iter()
        .enumerate()
        .skip(end)
        .filter(|(_, line)| data(line))
    {
        let item = line.trim() == "-" || line.trim_start().starts_with("- ");
        if indent(line) <= width && !item {
            break;
        }
        end = at + 1;
    }
    Some(start..end)
}

fn encode(value: &Value) -> Result<String, String> {
    serde_yaml_ng::to_string(value).map_err(|e| e.to_string())
}

fn nested(yaml: &str, width: usize) -> String {
    yaml.lines()
        .map(|line| format!("{:width$}{line}\n", ""))
        .collect()
}

#[derive(Clone)]
pub(super) struct Piece {
    pub value: Value,
    pub raw: String,
    place: Place,
}

/// Where a member stands, so that Undo puts it back on its own line.
#[derive(Clone, Default)]
struct Place {
    /// The members after it, the nearest first.
    next: Vec<String>,
    /// The blank lines that go with it: below it, or above the last member.
    gap: usize,
    /// The lines that meet at the cut, and how many follow the member.
    between: Vec<String>,
    following: usize,
}

/// The lines starting at the first comment after the last field.
fn trailing_comments<'a>(lines: &'a [&'a str]) -> &'a [&'a str] {
    let start = lines.iter().rposition(data).map_or(0, |i| i + 1);
    let lines = &lines[start..];
    &lines[lines
        .iter()
        .take_while(|line| line.trim().is_empty())
        .count()..]
}

impl Piece {
    pub fn new(key: &str, value: Value, width: usize) -> Result<Self, String> {
        let one = mapping([(key, value.clone())]);
        Ok(Piece {
            value,
            raw: nested(&encode(&one)?, width),
            place: Place::default(),
        })
    }

    pub(super) fn edit(&self, changes: &[(&str, Option<Value>)]) -> Result<Self, String> {
        let mut value = self.value.clone();
        let fields = value.as_mapping_mut().ok_or(UNSAFE)?;
        for (key, new) in changes {
            match new {
                Some(new) => fields.insert((*key).into(), new.clone()),
                None => fields.remove(*key),
            };
        }
        let (head, rest) = self.raw.split_once('\n').ok_or(UNSAFE)?;
        let raw = if rest.is_empty() {
            let (key, _) = head.split_once(':').ok_or(UNSAFE)?;
            format!("{key}:\n{}", nested(&encode(&value)?, indent(head) + 2))
        } else {
            let width = rest.lines().filter(data).map(indent).min().ok_or(UNSAFE)?;
            let strip = " ".repeat(width);
            let body = rest
                .lines()
                .map(|line| line.strip_prefix(&strip).unwrap_or(line))
                .collect::<Vec<_>>();
            for (key, _) in changes {
                if let Some(range) = block(&body, key)
                    && !formats::comments(&body[range].join("\n")).is_empty()
                {
                    return Err(UNSAFE.into());
                }
            }
            let wrapped = format!("---\n{}\n---\n", body.join("\n"));
            let changed = patch_fields(&wrapped, changes)?;
            let changed = changed[4..].strip_suffix("---\n").ok_or(UNSAFE)?;
            format!("{head}\n{}", nested(changed, width))
        };
        if formats::comments(&raw) != formats::comments(&self.raw) {
            return Err(UNSAFE.into());
        }
        Ok(Self {
            value,
            raw,
            place: self.place.clone(),
        })
    }
}

/// Read and write the same block for edits and their Undo. A later edit to a sibling stays.
pub(super) struct Members {
    pub(super) file: std::path::PathBuf,
    baseline: String,
    pub entry: Entry,
    fence: DataFence,
    group: Range<usize>,
    row: Option<Range<usize>>,
    pub piece: Option<Piece>,
}

impl Members {
    pub fn read(
        file: std::path::PathBuf,
        baseline: String,
        entry: Entry,
        key: &str,
    ) -> Result<Self, String> {
        let text = splat_content::normalise_line_endings(&baseline);
        let split = DataFence::find(&text, "splat_members/trackers")?;
        let separate = split.is_some();
        let fence = split
            .or(DataFence::find(&text, "splat_members")?)
            .ok_or(UNSAFE)?;
        let lines: Vec<_> = fence.code.lines().collect();
        // Only the children, whether the fence holds the whole note or just its trackers.
        let group = if separate {
            0..lines.len()
        } else {
            let at = block(&lines, "trackers").ok_or(UNSAFE)?;
            at.start + 1..at.end
        };
        let row =
            block(&lines[group.clone()], key).map(|r| group.start + r.start..group.start + r.end);
        let trackers = entry
            .fields
            .get("splat_members")
            .and_then(|m| m.get("trackers"))
            .and_then(Value::as_mapping)
            .ok_or(UNSAFE)?;
        if !trackers.is_empty() && group.is_empty() {
            return Err(UNSAFE.into());
        }
        let member = trackers.get(key);
        let piece = match (&row, member) {
            (Some(range), Some(value)) => {
                let keys = trackers.keys().filter_map(Value::as_str);
                let after: Vec<_> = keys.skip_while(|&k| k != key).skip(1).collect();
                let next = after.first();
                let above = &lines[group.start..range.start];
                let below = next
                    .and_then(|next| block(&lines[range.end..group.end], next))
                    .map_or(&lines[range.end..group.end], |next| {
                        &lines[range.end..range.end + next.start]
                    });
                let blank = |line: &&&str| line.trim().is_empty();
                let gap = match next {
                    Some(_) => below.iter().take_while(blank).count(),
                    None if above.iter().any(data) => above.iter().rev().take_while(blank).count(),
                    None => 0,
                };
                let below = &below[next.map_or(0, |_| gap)..];
                let between = trailing_comments(above)
                    .iter()
                    .chain(below)
                    .map(|line| (*line).to_owned())
                    .collect();
                Some(Piece {
                    value: value.clone(),
                    raw: format!("{}\n", lines[range.clone()].join("\n")),
                    place: Place {
                        next: after.into_iter().map(str::to_owned).collect(),
                        gap,
                        between,
                        following: below.len(),
                    },
                })
            }
            (None, None) => None,
            _ => return Err(UNSAFE.into()),
        };
        // An indented line starting with # can be part of a block scalar. A
        // proposed cut is valid only if it reads as the complete member by itself.
        if let Some(piece) = &piece {
            let one = mapping([(key, piece.value.clone())]);
            if serde_yaml_ng::from_str::<Value>(&piece.raw).ok() != Some(one) {
                return Err(UNSAFE.into());
            }
        }
        Ok(Self {
            file,
            baseline,
            entry,
            fence,
            group,
            row,
            piece,
        })
    }

    pub fn add(&self, key: &str, value: Value) -> Result<Piece, String> {
        let width = self
            .fence
            .code
            .lines()
            .take(self.group.end)
            .skip(self.group.start)
            .find(data)
            .map_or(2, indent);
        Piece::new(key, value, width)
    }

    // Check the inverse with the very same reader and writer that Undo will use.
    fn checked(&self, key: &str, piece: Option<&Piece>) -> Result<String, String> {
        let text = self.replace(key, piece)?;
        let entry = Entry::parse(&self.entry.path, &text)?;
        let after = Self::read(self.file.clone(), text, entry, key)?;
        // A blank line can come back with a space after its quote mark.
        let back = after.replace(key, self.piece.as_ref())?;
        let same = |a: &str, b: &str| {
            let (a, b) = (a.lines(), b.lines());
            a.map(str::trim_end).eq(b.map(str::trim_end))
        };
        if after.piece.as_ref().map(|p| &p.raw) != piece.map(|p| &p.raw)
            || !same(&back, &self.baseline)
        {
            return Err(UNSAFE.into());
        }
        Ok(after.baseline)
    }

    pub fn write(&self, key: &str, piece: Option<&Piece>) -> Result<(), String> {
        let text = self
            .checked(key, piece)
            .map_err(|why| format!("{}: {why}", self.entry.path))?;
        self.commit(&text)
    }

    // Skip a note that cannot express this insertion. A failed disk write
    // ends the act, so a retry cannot create a second copy in another note.
    pub fn insert(&self, key: &str, value: &Value) -> Option<Result<Piece, String>> {
        if self.piece.is_some() {
            return None;
        }
        let after = self.add(key, value.clone()).ok()?;
        let text = self.checked(key, Some(&after)).ok()?;
        Some(self.commit(&text).map(|()| after))
    }

    fn commit(&self, text: &str) -> Result<(), String> {
        file_batch::write(&self.file, Some(self.baseline.as_bytes()), text.as_bytes())
            .map_err(|why| why.words(&self.file))
    }

    fn replace(&self, key: &str, piece: Option<&Piece>) -> Result<String, String> {
        let mut expected = self
            .entry
            .fields
            .get("splat_members")
            .cloned()
            .ok_or(UNSAFE)?;
        let trackers = expected
            .get_mut("trackers")
            .and_then(Value::as_mapping_mut)
            .ok_or(UNSAFE)?;
        let lines: Vec<_> = self.fence.code.lines().collect();
        let (range, replacement) = if let Some(piece) = piece {
            let empty = trackers.is_empty();
            trackers.insert(key.into(), piece.value.clone());
            let group = self.group.clone();
            match self.row.clone() {
                Some(row) => (row, piece.raw.clone()),
                None if empty && group.is_empty() => {
                    let at = group.start.checked_sub(1).ok_or(UNSAFE)?;
                    let header = lines[at].replacen("{}", "", 1);
                    (at..at + 1, format!("{}\n{}", header.trim_end(), piece.raw))
                }
                None if empty => {
                    let at = group
                        .into_iter()
                        .find(|&i| lines[i].trim() == "{}")
                        .ok_or(UNSAFE)?;
                    (at..at + 1, piece.raw.clone())
                }
                None => {
                    let Place {
                        next,
                        gap,
                        between,
                        following,
                    } = &piece.place;
                    let mut next = next.iter();
                    let next = next.find_map(|next| block(&lines[group.clone()], next));
                    let end = next
                        .as_ref()
                        .map_or(group.end, |next| group.start + next.start);
                    if (!piece.place.next.is_empty() || *following != 0)
                        && trailing_comments(&lines[group.start..end]) != between
                    {
                        return Err(UNSAFE.into());
                    }
                    let at = end.checked_sub(*following).ok_or(UNSAFE)?;
                    let (raw, gap) = (&piece.raw, "\n".repeat(*gap));
                    let words = match next {
                        Some(_) => format!("{raw}{gap}"),
                        None => format!("{gap}{raw}"),
                    };
                    (at..at, words)
                }
            }
        } else {
            trackers.remove(key);
            let mut row = self.row.clone().ok_or(UNSAFE)?;
            let replacement = if trackers.is_empty() {
                format!("{}{{}}", " ".repeat(indent(lines[row.start])))
            } else {
                String::new()
            };
            match self.piece.as_ref().map(|piece| &piece.place) {
                Some(place) if !place.next.is_empty() => row.end += place.gap,
                Some(place) => row.start -= place.gap,
                None => {}
            }
            (row, replacement)
        };
        let text = splat_content::normalise_line_endings(&self.baseline);
        let first = text[..self.fence.lines.start].lines().count();
        let source = &text[self.fence.lines.clone()];
        let (first_line, first_code) = source
            .lines()
            .zip(&lines)
            .find(|(_, code)| !code.is_empty())
            .ok_or(UNSAFE)?;
        let prefix = first_line.strip_suffix(*first_code).ok_or(UNSAFE)?;
        let own = |line| code_line(line, prefix);
        if !source.lines().map(own).eq(lines.iter().copied().map(Some)) {
            return Err(UNSAFE.into());
        }
        let short = source.lines().any(|line| line == prefix.trim_end());
        let insert = replacement.lines().map(|line| match line {
            "" if short => format!("{}\n", prefix.trim_end()),
            line => format!("{prefix}{line}\n"),
        });
        let insert: String = insert.collect();
        formats::patch_lines(
            &self.entry,
            &self.baseline,
            first + range.start..first + range.end,
            &insert,
            ("splat_members", Some(expected)),
        )
    }
}

#[cfg(test)]
#[path = "note/tests.rs"]
mod tests;
