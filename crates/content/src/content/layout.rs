use crate::markdown_events::offset_events;
use pulldown_cmark::{Event, Options, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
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
    let cause = cause.trim_start();
    let mut chars = cause.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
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

    pub fn help(&self) -> &str {
        &self.help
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
    same_bare(bare_label(a), bare_label(b))
}

fn same_bare(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

pub struct Document<'a> {
    text: &'a str,
}

pub struct Section<'a> {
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
        let mut heading = None;
        let mut words = String::new();
        let mut found = None;
        for (event, range) in offset_events(self.text, Options::ENABLE_TABLES) {
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    if let Some((depth, start)) = found
                        && level <= depth
                    {
                        return Some(Section {
                            text: self.text,
                            range: start..range.start,
                        });
                    }
                    heading = Some((level, range.end));
                    words.clear();
                }
                Event::Text(word) | Event::Code(word) if heading.is_some() => words.push_str(&word),
                Event::End(TagEnd::Heading(_)) => {
                    if same_label(&words, name)
                        && found.is_none()
                        && required
                            .is_none_or(|level| heading.is_some_and(|(actual, _)| actual == level))
                    {
                        found = heading;
                    }
                    heading = None;
                }
                _ => {}
            }
        }
        found.map(|(_, start)| Section {
            text: self.text,
            range: start..self.text.len(),
        })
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
                !bare.iter().any(|name| same_bare(cell, name))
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

pub fn replace_cell(
    text: &str,
    section: &str,
    headers: &[&str],
    name: &str,
    column: usize,
    value: &str,
) -> Result<String, String> {
    replace_cell_at_level(text, section, headers, name, column, value, None)
}

pub fn replace_cell_at_level(
    text: &str,
    section: &str,
    headers: &[&str],
    name: &str,
    column: usize,
    value: &str,
    level: Option<pulldown_cmark::HeadingLevel>,
) -> Result<String, String> {
    let table = Document::new(text)
        .section_at_level(section, level)
        .and_then(|s| s.table(headers))
        .ok_or("Table not found")?;
    let row = table
        .rows
        .iter()
        .position(|row| row.first().is_some_and(|c| same_label(&c.value, name)))
        .ok_or("Row not found")?;
    let cell = table.rows[row].get(column).ok_or("Cell not found")?;
    let model = |table: &Table| {
        table
            .rows
            .iter()
            .map(|row| row.iter().map(|c| c.value.clone()).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    let mut expected = model(&table);
    expected[row][column] = value.into();
    let mut after = text.to_owned();
    after.replace_range(cell.range.clone(), value);
    let checked = Document::new(&after)
        .section_at_level(section, level)
        .and_then(|s| s.table(headers))
        .ok_or("Edit changed the table layout")?;
    if model(&checked) != expected || value.contains(['\n', '\r']) {
        return Err("Edit changed another cell".into());
    }
    Ok(after)
}

pub fn replace_value(
    text: &str,
    range: Range<usize>,
    value: &str,
    path: &[&str],
    expected: Value,
    parse: impl Fn(&str) -> Result<Value, String>,
) -> Result<String, String> {
    let mut model = parse(text)?;
    let mut target = &mut model;
    for part in path {
        target = target.get_mut(*part).ok_or("Value not found")?;
    }
    *target = expected;
    let mut after = text.to_owned();
    after.replace_range(range, value);
    if parse(&after)? != model {
        return Err("Edit changed another value".into());
    }
    Ok(after)
}

pub fn content_lines(text: &str) -> Vec<Cell> {
    let code: Vec<_> = offset_events(text, Options::ENABLE_TABLES)
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_))).then_some(range)
        })
        .collect();
    let mut offset = 0;
    text.split_inclusive('\n')
        .enumerate()
        .filter_map(|(line, raw)| {
            let start = offset;
            offset += raw.len();
            (!code.iter().any(|range| range.contains(&start))).then(|| Cell {
                range: start..offset,
                line: line + 1,
                value: raw.trim_end_matches(['\n', '\r']).into(),
            })
        })
        .collect()
}
