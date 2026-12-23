//! Replace one tracker in a rule note. Its lines include the blank lines up to the next key.
use super::*;
use splat_content::content::{DataFence, formats};
use std::ops::Range;

const UNSAFE: &str = "Splat could not keep the other words around this tracker. Change it in the note. The file is unchanged.";

fn data(line: &&str) -> bool {
    !line.trim().is_empty() && !line.trim_start().starts_with('#')
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

// Every # in the source must belong to a YAML key or value.
fn hashes(value: &Value) -> usize {
    match value {
        Value::String(s) => s.matches('#').count(),
        Value::Sequence(list) => list.iter().map(hashes).sum(),
        Value::Mapping(map) => map
            .iter()
            .map(|(key, value)| hashes(key) + hashes(value))
            .sum(),
        Value::Tagged(tag) => hashes(&tag.value),
        _ => 0,
    }
}

fn block(lines: &[&str], key: &str) -> Option<Range<usize>> {
    let width = indent(lines.iter().find(|line| data(line))?);
    let start = lines.iter().position(|line| {
        indent(line) == width
            && line.split_once(':').is_some_and(|(word, _)| {
                serde_yaml_ng::from_str::<String>(word.trim()).is_ok_and(|word| word == key)
            })
    })?;
    let end = (start + 1..lines.len()).find(|&at| data(&lines[at]) && indent(lines[at]) <= width);
    Some(start..end.unwrap_or(lines.len()))
}

#[derive(Clone)]
pub(super) struct Piece {
    pub value: Value,
    /// Source lines including the quote marks. A blank line can be either ">" or "> ".
    pub raw: String,
    next: Vec<String>,
}

impl Piece {
    pub fn new(key: &str, value: Value, prefix: &str) -> Result<Self, String> {
        let one = mapping([(key, value.clone())]);
        let yaml = serde_yaml_ng::to_string(&one).map_err(|e| e.to_string())?;
        let raw = yaml
            .lines()
            .map(|line| format!("{prefix}{line}\n"))
            .collect();
        Ok(Self {
            value,
            raw,
            next: Vec::new(),
        })
    }

    pub(super) fn edit(
        &self,
        key: &str,
        changes: &[(&str, Option<Value>)],
    ) -> Result<Self, String> {
        let mut value = self.value.clone();
        let fields = value.as_mapping_mut().ok_or(UNSAFE)?;
        for (field, new) in changes {
            match new {
                Some(new) => fields.insert((*field).into(), new.clone()),
                None => fields.remove(*field),
            };
        }
        let width = self
            .raw
            .find(|c: char| c != '>' && !c.is_whitespace())
            .ok_or(UNSAFE)?;
        Self::new(key, value, &self.raw[..width])
    }
}

pub(super) struct Members {
    pub(super) file: std::path::PathBuf,
    baseline: String,
    pub entry: Entry,
    fence: DataFence,
    comments: bool,
    first: usize,
    prefix: String,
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
        let first = text[..fence.lines.start].lines().count();
        let source: Vec<_> = text[fence.lines.clone()].lines().collect();
        let at = lines.iter().position(data).ok_or(UNSAFE)?;
        let prefix = source
            .get(at)
            .and_then(|line| line.strip_suffix(lines[at]))
            .ok_or(UNSAFE)?;
        if source.len() != lines.len()
            || !source.iter().zip(&lines).all(|(raw, code)| {
                raw.strip_prefix(prefix) == Some(*code)
                    || code.is_empty() && *raw == prefix.trim_end()
            })
        {
            return Err(UNSAFE.into());
        }
        let group = if separate {
            0..lines.len()
        } else {
            let at = block(&lines, "trackers").ok_or(UNSAFE)?;
            at.start + 1..at.end
        };
        let row =
            block(&lines[group.clone()], key).map(|r| group.start + r.start..group.start + r.end);
        let members = entry.fields.get("splat_members").ok_or(UNSAFE)?;
        let trackers = members.get("trackers").ok_or(UNSAFE)?;
        let block = if separate { trackers } else { members };
        let comments = fence.code.matches('#').count() != hashes(block);
        let trackers = trackers.as_mapping().ok_or(UNSAFE)?;
        let piece = match (&row, trackers.get(key)) {
            (Some(range), Some(value)) => {
                let keys = trackers.keys().filter_map(Value::as_str);
                let next = keys
                    .skip_while(|&k| k != key)
                    .skip(1)
                    .map(str::to_owned)
                    .collect();
                Some(Piece {
                    value: value.clone(),
                    raw: format!("{}\n", source[range.clone()].join("\n")),
                    next,
                })
            }
            (None, None) => None,
            _ => return Err(UNSAFE.into()),
        };
        let width = lines[group.clone()]
            .iter()
            .find(|l| data(l))
            .map_or(2, |l| indent(l));
        let prefix = format!("{prefix}{:width$}", "");
        Ok(Self {
            file,
            baseline,
            entry,
            fence,
            comments,
            first,
            prefix,
            group,
            row,
            piece,
        })
    }

    pub fn editable(&self) -> Result<(), String> {
        if self.comments {
            return Err(format!(
                "{} has comments in its tracker data. Change the tracker in the note so the comments stay in place.",
                self.entry.path
            ));
        }
        Ok(())
    }

    pub fn add(&self, key: &str, value: Value) -> Result<Piece, String> {
        Piece::new(key, value, &self.prefix)
    }

    // Check the inverse through the same reader and writer as Undo.
    fn checked(&self, key: &str, piece: Option<&Piece>) -> Result<String, String> {
        let text = self.replace(key, piece)?;
        let entry = Entry::parse(&self.entry.path, &text)?;
        let after = Self::read(self.file.clone(), text, entry, key)?;
        if after.piece.as_ref().map(|p| &p.raw) != piece.map(|p| &p.raw)
            || after.replace(key, self.piece.as_ref())? != self.baseline
        {
            return Err(UNSAFE.into());
        }
        Ok(after.baseline)
    }

    pub fn write(&self, key: &str, piece: Option<&Piece>) -> Result<(), String> {
        self.editable()?;
        let text = self
            .checked(key, piece)
            .map_err(|why| format!("{}: {why}", self.entry.path))?;
        self.commit(&text)
    }

    pub fn accepts(&self, key: &str) -> bool {
        let value = mapping([("name", "Tracker".into())]);
        self.prepare(key, &value).is_some()
    }

    // A shape that cannot take a new row allows another note. A refusal or a disk error ends the act.
    fn prepare(&self, key: &str, value: &Value) -> Option<Result<(Piece, String), String>> {
        if let Err(why) = self.editable() {
            return Some(Err(why));
        }
        if self.piece.is_some() {
            return None;
        }
        let after = self.add(key, value.clone()).ok()?;
        let text = self.checked(key, Some(&after)).ok()?;
        Some(Ok((after, text)))
    }

    pub fn insert(&self, key: &str, value: &Value) -> Option<Result<Piece, String>> {
        Some(
            self.prepare(key, value)?
                .and_then(|(after, text)| self.commit(&text).map(|()| after)),
        )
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
        let (range, replacement) = if let Some(piece) = piece {
            let empty = trackers.is_empty();
            trackers.insert(key.into(), piece.value.clone());
            let range = match self.row.clone() {
                Some(row) => row,
                None if empty => {
                    let at = self
                        .fence
                        .code
                        .lines()
                        .enumerate()
                        .find(|(i, line)| self.group.contains(i) && line.trim() == "{}")
                        .ok_or(UNSAFE)?
                        .0;
                    at..at + 1
                }
                None => {
                    let lines: Vec<_> = self.fence.code.lines().collect();
                    let at = piece
                        .next
                        .iter()
                        .find(|next| trackers.contains_key(next.as_str()))
                        .and_then(|next| block(&lines[self.group.clone()], next))
                        .map_or(self.group.end, |next| self.group.start + next.start);
                    at..at
                }
            };
            (range, piece.raw.clone())
        } else {
            trackers.remove(key);
            let row = self.row.clone().ok_or(UNSAFE)?;
            let replacement = if trackers.is_empty() {
                format!("{}{{}}\n", self.prefix)
            } else {
                String::new()
            };
            (row, replacement)
        };
        formats::patch_lines(
            &self.entry,
            &self.baseline,
            self.first + range.start..self.first + range.end,
            &replacement,
            ("splat_members", Some(expected)),
        )
    }
}

#[cfg(test)]
#[path = "note/tests.rs"]
mod tests;
