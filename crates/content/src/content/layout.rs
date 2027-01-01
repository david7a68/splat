use super::{links::same_name, written::holds};
use crate::markdown_events::offset_events;
use pulldown_cmark::{Event, Options, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Flag {
    pub line: usize,
    pub message: String,
    #[serde(default, skip_serializing_if = "FlagKind::is_unsaved")]
    pub kind: FlagKind,
    #[serde(skip)]
    cause: String,
    #[serde(skip)]
    help: String,
    #[serde(skip)]
    short: Option<String>,
}

impl PartialEq for Flag {
    fn eq(&self, other: &Self) -> bool {
        self.line == other.line && self.message == other.message && self.kind == other.kind
    }
}

impl Eq for Flag {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub cause: String,
    pub help: String,
}

impl Fault {
    pub fn new(cause: String, help: String) -> Self {
        Self { cause, help }
    }
}

impl From<String> for Fault {
    fn from(cause: String) -> Self {
        Self::new(cause, String::new())
    }
}

impl From<&str> for Fault {
    fn from(cause: &str) -> Self {
        cause.to_owned().into()
    }
}

impl From<Fault> for String {
    fn from(fault: Fault) -> Self {
        words(&fault.cause, &fault.help)
    }
}

fn words(cause: &str, help: &str) -> String {
    let cause = cause_words(cause);
    if help.is_empty() {
        cause
    } else {
        format!("{cause} {help}")
    }
}

pub fn cause_words(cause: &str) -> String {
    super::stat_blocks::capital(cause.trim_start())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlagKind {
    #[default]
    Plain,
    RuleChoice,
    RuleChoiceId,
    // These kinds come from the note on each read. A run only saves their message and line.
    #[serde(skip)]
    Unread(Field),
    #[serde(skip)]
    CreatureNotFound,
    #[serde(skip)]
    PrintedValueUsed,
    #[serde(skip)]
    ConcentrationConflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Status,
    When,
    Until,
    PartOf,
    Tags,
    World(usize),
    HitPoints,
    Rarity,
    Requires,
    Other,
}

impl FlagKind {
    fn is_unsaved(&self) -> bool {
        !matches!(self, Self::RuleChoice | Self::RuleChoiceId)
    }
}

impl Flag {
    pub fn new(line: usize, cause: String) -> Self {
        Self::of(FlagKind::Plain, line, cause)
    }

    pub fn of(kind: FlagKind, line: usize, cause: String) -> Self {
        Self::fault(kind, line, cause.into())
    }

    pub fn fault(kind: FlagKind, line: usize, fault: Fault) -> Self {
        Self {
            line,
            message: format!("Line {line}: {}", words(&fault.cause, &fault.help)),
            kind,
            cause: fault.cause,
            help: fault.help,
            short: None,
        }
    }

    pub fn unread(field: Field, line: usize, label: &str, text: &str, help: &str) -> Self {
        let mut flag = Self::fault(
            FlagKind::Unread(field),
            line,
            Fault::new(
                format!("{label} {} was not read.", super::formats::quoted(text)),
                help.to_owned(),
            ),
        );
        flag.short = super::formats::quoted_short(text).map(|short| {
            format!(
                "Line {line}: {}",
                words(&format!("{label} {short} was not read."), help)
            )
        });
        flag
    }

    pub fn short_message(&self) -> &str {
        self.short.as_deref().unwrap_or(&self.message)
    }

    pub fn cause(&self) -> Option<&str> {
        (!self.cause.is_empty()).then_some(self.cause.as_str())
    }

    pub fn words(&self) -> Option<String> {
        self.cause().map(|cause| words(cause, &self.help))
    }
}

pub fn label(value: &str) -> String {
    bare_label(value).to_lowercase()
}

fn bare_label(value: &str) -> &str {
    value
        .trim()
        .trim_start_matches("- ")
        .trim()
        .trim_matches('*')
        .trim()
}

pub fn same_label(a: &str, b: &str) -> bool {
    same_name(bare_label(a), bare_label(b))
}

pub struct Document<'a> {
    text: &'a str,
}

pub struct Section<'a> {
    pub(super) heading: Range<usize>,
    text: &'a str,
    range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub range: Range<usize>,
    pub line: usize,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub header: Vec<Cell>,
    pub rows: Vec<Vec<Cell>>,
}

impl<'a> Document<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text }
    }

    pub fn table(&self, headers: &[&str]) -> Option<Table> {
        Section {
            heading: 0..0,
            text: self.text,
            range: 0..self.text.len(),
        }
        .table(headers)
    }

    pub fn section(&self, name: &str) -> Option<Section<'a>> {
        self.section_at_level(name, None)
    }

    pub fn section_at_level(
        &self,
        name: &str,
        required: Option<pulldown_cmark::HeadingLevel>,
    ) -> Option<Section<'a>> {
        let mut stream = offset_events(self.text, Options::ENABLE_TABLES);
        while let Some((event, heading)) = stream.next() {
            let Event::Start(Tag::Heading { level, .. }) = event else {
                continue;
            };
            if required.is_some_and(|depth| depth != level) {
                continue;
            }
            let mut words = String::new();
            for (part, _) in stream.by_ref() {
                match part {
                    Event::Text(word) | Event::Code(word) => words.push_str(&word),
                    Event::End(TagEnd::Heading(_)) => break,
                    _ => (),
                }
            }
            if !same_label(&words, name) {
                continue;
            }
            let end = stream
                .find_map(|(event, r)| {
                    matches!(event,Event::Start(Tag::Heading{level:depth,..})if depth<=level)
                        .then_some(r.start)
                })
                .unwrap_or(self.text.len());
            return Some(Section {
                text: self.text,
                range: heading.end..end,
                heading,
            });
        }
        None
    }
}

impl Section<'_> {
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn table(&self, headers: &[&str]) -> Option<Table> {
        for (event, range) in offset_events(&self.text[self.range.clone()], Options::ENABLE_TABLES)
        {
            if !matches!(event, Event::Start(Tag::Table(_))) {
                continue;
            }
            let start = self.range.start + range.start;
            let mut offset = start;
            let mut lines = self.text[start..self.range.start + range.end].split_inclusive('\n');
            let first = lines.next()?;
            let mut line = self.text[..offset].bytes().filter(|b| *b == b'\n').count() + 1;
            let header = cells(offset, line, first);
            if header.len() != headers.len()
                || !header
                    .iter()
                    .zip(headers)
                    .all(|(a, b)| same_label(&a.value, b))
            {
                continue;
            }
            offset += first.len();
            let separator = lines.next()?;
            offset += separator.len();
            line += 2;
            let rows = lines
                .map(|text| {
                    let row = cells(offset, line, text);
                    offset += text.len();
                    line += 1;
                    row
                })
                .collect();
            return Some(Table { header, rows });
        }
        None
    }
}

fn cells(offset: usize, number: usize, line: &str) -> Vec<Cell> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut boundaries = Vec::new();
    let mut escaped = false;
    let mut wiki = false;
    let mut code = false;
    for (at, ch) in line.char_indices() {
        if ch == '|' && !escaped && !wiki && !code {
            boundaries.push(at);
        }
        if !escaped {
            if line[at..].starts_with("[[") {
                wiki = true;
            }
            if line[at..].starts_with("]]") {
                wiki = false;
            }
            if ch == '`' {
                code = !code;
            }
        }
        escaped = ch == '\\' && !escaped;
    }
    let mut spans = Vec::new();
    let mut start = 0;
    for end in boundaries {
        if start != 0 || !line[..end].trim().is_empty() {
            spans.push(start..end);
        }
        start = end + 1;
    }
    if !line[start..].trim().is_empty() {
        spans.push(start..line.len());
    }
    spans
        .into_iter()
        .map(|span| {
            let raw = &line[span.clone()];
            let begin = span.start + raw.len() - raw.trim_start().len();
            let end = begin + raw.trim().len();
            Cell {
                range: offset + begin..offset + end,
                line: number,
                value: raw.trim().replace("\\|", "|"),
            }
        })
        .collect()
}

fn next_line(text: &str, from: usize) -> usize {
    text[from..]
        .find('\n')
        .map_or(text.len(), |at| from + at + 1)
}

impl Cell {
    pub(super) fn line_range(&self, text: &str) -> Range<usize> {
        let at = self.range.start;
        text[..at].rfind('\n').map_or(0, |end| end + 1)..next_line(text, at)
    }
}

impl Table {
    pub(super) fn header_range(&self, text: &str) -> Range<usize> {
        let line = self.header[0].line_range(text);
        line.start..next_line(text, line.end)
    }

    pub(super) fn end(&self, text: &str) -> usize {
        match self.rows.last() {
            None => self.header_range(text).end,
            Some(row) => row.first().unwrap_or(&self.header[0]).line_range(text).end,
        }
    }

    pub fn row(&self, name: &str) -> Option<&[Cell]> {
        self.row_any(&[name])
    }

    pub(super) fn row_any(&self, names: &[&str]) -> Option<&[Cell]> {
        self.rows
            .iter()
            .find(|row| {
                row.first()
                    .is_some_and(|cell| names.iter().any(|name| same_label(&cell.value, name)))
            })
            .map(Vec::as_slice)
    }

    pub fn read<T>(
        &self,
        name: &str,
        column: usize,
        flags: &mut Vec<Flag>,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Option<T> {
        self.read_any(&[name], column, flags, parse)
    }

    pub fn read_any<T>(
        &self,
        names: &[&str],
        column: usize,
        flags: &mut Vec<Flag>,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Option<T> {
        let name = names[0];
        let bare: Vec<_> = names.iter().map(|name| bare_label(name)).collect();
        let mut result = None;
        let mut seen = false;
        for row in &self.rows {
            if row.first().is_none_or(|cell| {
                let cell = bare_label(&cell.value);
                !bare.iter().any(|name| same_name(cell, name))
            }) {
                continue;
            }
            let first = &row[0];
            let error = if seen {
                Some(format!("Duplicate {name} row"))
            } else if row.len() != self.header.len() {
                Some(format!("{name}: missing or extra cells"))
            } else if let Some(cell) = row.get(column) {
                match parse(&cell.value) {
                    Ok(value) => {
                        result = Some(value);
                        None
                    }
                    Err(error) => Some(error),
                }
            } else {
                Some(format!("{name}: missing value cell"))
            };
            seen = true;
            if let Some(message) = error {
                flags.push(Flag::new(first.line, message));
            }
        }
        result
    }
}

/// Table edits replace cells or whole rows and insert complete lines. At EOF
/// finish the DM's last line once, even if both rows and hints follow it.
pub(super) fn apply_table_edits(text: &mut String, mut edits: Vec<(Range<usize>, String)>) {
    if !text.is_empty()
        && !text.ends_with('\n')
        && let Some((_, lines)) = edits
            .iter_mut()
            .find(|(at, value)| at.start == text.len() && value.ends_with('\n'))
    {
        lines.insert(0, '\n');
    }
    apply(text, edits);
}

pub(super) fn apply(text: &mut String, mut patches: Vec<(std::ops::Range<usize>, String)>) {
    patches.sort_by_key(|(range, _)| range.start);
    for (range, value) in patches.into_iter().rev() {
        text.replace_range(range, &value);
    }
}

pub(super) fn replacement(value: &str) -> Result<String, String> {
    if value.contains(['\n', '\r']) {
        return Err("Edit changed another cell".into());
    }
    let escaped = value.replace('|', "\\|");
    let row = cells(0, 0, &format!("|{escaped}|end|"));
    if row.len() != 2 || row[0].value != value || row[1].value != "end" {
        return Err("Edit changed another cell".into());
    }
    Ok(escaped)
}

pub fn content_lines(text: &str) -> Vec<Cell> {
    lines_and_code(text).0
}

/// The lines that are not code, and the code between them. The first line of indented code is among
/// the lines too.
pub fn lines_and_code(text: &str) -> (Vec<Cell>, Vec<Range<usize>>) {
    let code: Vec<_> = offset_events(text, Options::ENABLE_TABLES)
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_))).then_some(range)
        })
        .collect();
    let mut offset = 0;
    let lines = text
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(line, raw)| {
            let start = offset;
            offset += raw.len();
            (!holds(&code, start)).then(|| Cell {
                range: start..offset,
                line: line + 1,
                value: raw.trim_end_matches(['\n', '\r']).into(),
            })
        })
        .collect();
    (lines, code)
}
