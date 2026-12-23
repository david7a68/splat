//! Change one member in a house rule note. Keep other members, comments and prose in place.
use super::*;
use serde_yaml_ng::Mapping;
use splat_content::content::{DataFence, formats, patch_mapping};
use std::ops::Range;

const UNSAFE: &str = "Splat could not keep the other words in this note. The file is unchanged.";

fn data(line: &&str) -> bool {
    !line.trim().is_empty() && !line.trim_start().starts_with('#')
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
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
        if indent(line) <= width {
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
    next: Option<String>,
}

impl Piece {
    pub fn new(key: &str, value: Value, width: usize) -> Result<Self, String> {
        let one = mapping([(key, value.clone())]);
        Ok(Piece {
            value,
            raw: nested(&encode(&one)?, width),
            next: None,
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
            let changed = patch_mapping(&body.join("\n"), changes)?;
            format!("{head}\n{}", nested(&changed, width))
        };
        if formats::comments(&raw) != formats::comments(&self.raw) {
            return Err(UNSAFE.into());
        }
        Ok(Self {
            value,
            raw,
            next: self.next.clone(),
        })
    }
}

/// Read and write the same block for edits and their Undo. A later edit to a sibling stays.
pub(super) struct Members {
    file: std::path::PathBuf,
    baseline: String,
    pub entry: Entry,
    fence: DataFence,
    group: Option<Range<usize>>,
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
        let fence = DataFence::find(&text, "splat_members")?.ok_or(UNSAFE)?;
        let lines: Vec<_> = fence.code.lines().collect();
        let group = block(&lines, "trackers");
        let row = group.as_ref().and_then(|g| {
            let at = g.start + 1;
            let range = block(&lines[at..g.end], key)?;
            Some(at + range.start..at + range.end)
        });
        let group_fields = entry
            .fields
            .get("splat_members")
            .and_then(|m| m.get("trackers"))
            .and_then(Value::as_mapping);
        let member = group_fields.and_then(|t| t.get(key));
        let piece = match (&row, member) {
            (Some(range), Some(value)) => Some(Piece {
                value: value.clone(),
                next: group_fields
                    .and_then(|t| {
                        t.keys()
                            .filter_map(Value::as_str)
                            .skip_while(|&k| k != key)
                            .nth(1)
                    })
                    .map(str::to_owned),
                raw: format!("{}\n", lines[range.clone()].join("\n")),
            }),
            (None, None) => None,
            _ => return Err(UNSAFE.into()),
        };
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
            .group
            .as_ref()
            .and_then(|group| {
                self.fence
                    .code
                    .lines()
                    .take(group.end)
                    .skip(group.start + 1)
                    .find(data)
                    .map(indent)
            })
            .unwrap_or(2);
        Piece::new(key, value, width)
    }

    pub fn write(self, key: &str, piece: Option<&Piece>) -> Result<(), String> {
        let text = self
            .replace(key, piece)
            .map_err(|why| format!("{}: {why}", self.entry.path))?;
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
        let members = expected.as_mapping_mut().ok_or(UNSAFE)?;
        let trackers = members
            .entry("trackers".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        let trackers = trackers.as_mapping_mut().ok_or(UNSAFE)?;
        let lines: Vec<_> = self.fence.code.lines().collect();
        let (range, replacement) = if let Some(piece) = piece {
            let empty = trackers.is_empty();
            trackers.insert(key.into(), piece.value.clone());
            match (self.row.clone(), self.group.clone()) {
                (Some(row), _) => (row, piece.raw.clone()),
                (_, Some(group)) if empty => {
                    let header = lines[group.start].replacen("{}", "", 1);
                    if group.len() > 1 {
                        return Err(UNSAFE.into());
                    }
                    (group, format!("{}\n{}", header.trim_end(), piece.raw))
                }
                (_, Some(group)) => {
                    let start = group.start + 1;
                    let at = piece
                        .next
                        .as_ref()
                        .and_then(|next| block(&lines[start..group.end], next))
                        .map_or(group.end, |r| start + r.start);
                    (at..at, piece.raw.clone())
                }
                _ => (
                    lines.len()..lines.len(),
                    format!("trackers:\n{}", piece.raw),
                ),
            }
        } else {
            trackers.remove(key);
            if trackers.is_empty() {
                let group = self.group.clone().ok_or(UNSAFE)?;
                if group.start + 1 != self.row.as_ref().ok_or(UNSAFE)?.start {
                    return Err(UNSAFE.into());
                }
                let (head, comment) = lines[group.start].split_once(':').ok_or(UNSAFE)?;
                (group, format!("{head}: {{}}{comment}\n"))
            } else {
                (self.row.clone().ok_or(UNSAFE)?, String::new())
            }
        };
        let mut code = lines;
        code.splice(range, replacement.lines());
        let mut text = splat_content::normalise_line_endings(&self.baseline).into_owned();
        self.fence.replace(&mut text, &code.join("\n"));
        let after = Entry::parse(&self.entry.path, &text)?;
        let mut fields = (*self.entry.fields).clone();
        fields.insert("splat_members".into(), expected);
        if *after.fields != fields {
            return Err(UNSAFE.into());
        }
        Ok(text)
    }
}
