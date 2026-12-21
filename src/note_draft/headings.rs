//! A note's headings, sections and blocks, as the Reader's parse finds them.
use crate::note_editor::comments::Commented;
use pulldown_cmark::{CodeBlockKind, Event, Tag};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

/// The caret of the block ID that ends `line` (`Rook waits. ^rook`).
pub fn block_id_start(line: &str) -> Option<usize> {
    let text = line.trim_end();
    let at = text.rfind('^')?;
    let id = &text[at + 1..];
    ((at == 0 || text[..at].ends_with([' ', '\t']))
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(at)
}

/// The level and the text of a heading line: `### What happened ##` gives `What happened`.
pub fn heading_of(line: &str) -> Option<(usize, &str)> {
    let line = line.trim_end_matches(['\n', '\r']);
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let level = rest.len() - rest.trim_start_matches('#').len();
    let rest = &rest[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let text = rest.trim();
    let text = match text.trim_end_matches('#') {
        "" => "",
        before if before.ends_with([' ', '\t']) => before.trim_end(),
        _ => text,
    };
    Some((level, text))
}

/// A heading of the note itself: not one in a code block, a quote, a list or a hidden comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    /// Its lines, with the line ending of the last.
    pub lines: Range<usize>,
    /// Its text, without the marks around it.
    pub text: Range<usize>,
    /// Its words as the Reader shows them.
    pub words: String,
    pub key: HeadingKey,
}

/// The name a section is found by: shown words in lower case, with single spaces.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeadingKey(String);

impl HeadingKey {
    pub fn of(words: &str) -> Self {
        Self(spaced(words).to_lowercase())
    }
}

fn spaced(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a link's heading part lands, as Obsidian finds it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkHeading {
    Heading(String),
    Block(String),
}

impl LinkHeading {
    pub fn heading(words: &str) -> Self {
        Self::Heading(link_heading_words(words).to_lowercase())
    }

    pub fn block(id: &str) -> Self {
        Self::Block(id.trim().to_owned())
    }

    /// The part of a link after its `#`.
    pub fn of_link(part: &str) -> Self {
        match part.trim().strip_prefix('^') {
            Some(id) => Self::block(id),
            None => Self::heading(part),
        }
    }
}

/// A heading's words as a wiki link can name them: `Room #3` is `Room 3`.
pub fn link_heading_words(words: &str) -> String {
    spaced(&words.replace(['#', '|', '[', ']', '^'], " "))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    /// Its whole lines, with the line ending of the last.
    pub lines: Range<usize>,
    /// The number of its first line, from 0.
    pub number: usize,
    pub kind: Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    /// One line, without its line ending.
    Words(&'a str),
    Heading,
    /// A whole code block. An open fence is not `closed`.
    Code {
        closed: bool,
    },
}

pub type SharedHeadings = Arc<Headings<'static>>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source<'a> {
    Borrowed(&'a str),
    Shared(Arc<str>),
}

/// A note's words with their headings and code blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headings<'a> {
    source: Source<'a>,
    list: Vec<Heading>,
    /// Where the section of each heading ends.
    ends: Vec<usize>,
    code: Vec<Range<usize>>,
    /// Whether each code block is closed.
    closed: Vec<bool>,
}

pub fn headings(body: &str) -> Headings<'_> {
    read(Source::Borrowed(body))
}

pub(crate) fn shared(body: &Arc<str>) -> SharedHeadings {
    Arc::new(read(Source::Shared(body.clone())))
}

fn read(source: Source<'_>) -> Headings<'_> {
    let mut found = Headings {
        source,
        list: Vec::new(),
        ends: Vec::new(),
        code: Vec::new(),
        closed: Vec::new(),
    };
    let (mut list, mut code, mut closed) = (Vec::new(), Vec::new(), Vec::new());
    let body = found.body();
    let hidden = Commented::of(body);
    let mut depth = 0usize;
    let mut open: Option<(u8, Range<usize>, String)> = None;
    for (event, range) in crate::note_editor::parse(body) {
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::CodeBlock(kind) => {
                        closed.push(match kind {
                            CodeBlockKind::Indented => true,
                            CodeBlockKind::Fenced(_) => fence_closed(&body[range.clone()]),
                        });
                        code.push(range);
                    }
                    Tag::Heading { level, .. } if depth == 0 && !hidden.holds(range.start) => {
                        open = Some((level as u8, range, String::new()));
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0
                    && let Some((level, range, words)) = open.take()
                {
                    list.push(heading_at(body, level, range, &words));
                }
            }
            Event::Text(part) | Event::Code(part) => {
                if let Some((.., words)) = &mut open {
                    words.push_str(&part);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((.., words)) = &mut open {
                    words.push(' ');
                }
            }
            _ => {}
        }
    }
    // From the last heading back: the ones that can still end a section, the nearest on top.
    let mut ends = vec![body.len(); list.len()];
    let mut after: Vec<&Heading> = Vec::new();
    for (end, heading) in ends.iter_mut().zip(&list).rev() {
        while after.last().is_some_and(|next| next.level > heading.level) {
            after.pop();
        }
        if let Some(next) = after.last() {
            *end = next.lines.start;
        }
        after.push(heading);
    }
    (found.list, found.ends, found.code, found.closed) = (list, ends, code, closed);
    found
}

/// Whether the last line of a fenced code block closes its fence.
fn fence_closed(block: &str) -> bool {
    let mut lines = block
        .lines()
        .map(|line| line.trim_start_matches([' ', '\t', '>']).trim_end());
    let first = lines.next().unwrap_or_default();
    let mark = first.chars().next().unwrap_or('`');
    let long = first.chars().take_while(|c| *c == mark).count();
    lines
        .next_back()
        .is_some_and(|last| last.len() >= long && last.chars().all(|c| c == mark))
}

/// The end of the line that byte `at` ends in, or follows.
fn line_end(body: &str, at: usize) -> usize {
    let bytes = body.as_bytes();
    if at > 0 && bytes[at - 1] == b'\n' {
        return at;
    }
    let rest = bytes[at..].iter().position(|byte| *byte == b'\n');
    rest.map_or(body.len(), |to| at + to + 1)
}

fn heading_at(body: &str, level: u8, range: Range<usize>, words: &str) -> Heading {
    let start = body[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let end = line_end(body, range.end);
    let lines = &body[start..end];
    let first = lines.split_inclusive('\n').next().unwrap_or("");
    let text = match heading_of(first) {
        Some((_, text)) => text,
        // The words over a setext heading's rule.
        None => lines
            .trim_end()
            .rsplit_once('\n')
            .map_or("", |(over, _)| over.trim()),
    };
    let at = if text.is_empty() {
        start
    } else {
        text.as_ptr() as usize - body.as_ptr() as usize
    };
    Heading {
        level,
        lines: start..end,
        text: at..at + text.len(),
        words: spaced(words),
        key: HeadingKey::of(words),
    }
}

impl Headings<'_> {
    pub fn body(&self) -> &str {
        match &self.source {
            Source::Borrowed(words) => words,
            Source::Shared(words) => words,
        }
    }

    /// Each code block with its fences.
    pub fn code(&self) -> &[Range<usize>] {
        &self.code
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Heading> {
        self.list.iter()
    }

    pub fn as_slice(&self) -> &[Heading] {
        &self.list
    }

    /// The end of the section of heading `at`: the next heading of its level or higher.
    pub fn section_end(&self, at: usize) -> usize {
        self.ends[at]
    }

    /// The heading whose lines start at byte `start`.
    pub fn starting_at(&self, start: usize) -> Option<usize> {
        self.list
            .binary_search_by_key(&start, |heading| heading.lines.start)
            .ok()
    }

    /// Whether byte `at` is in a heading's lines.
    pub fn holds(&self, at: usize) -> bool {
        self.heading_holding(at).is_some()
    }

    fn heading_holding(&self, at: usize) -> Option<&Heading> {
        let after = self
            .list
            .partition_point(|heading| heading.lines.start <= at);
        self.list[..after]
            .last()
            .filter(|heading| heading.lines.contains(&at))
    }

    /// The words under `name`, trimmed.
    pub fn section_text(&self, name: &str) -> Option<String> {
        let words = &self.body()[self.section(name)?.words];
        let words: Cow<_> = splat_content::normalise_line_endings(words);
        Some(words.trim().to_owned()).filter(|words| !words.is_empty())
    }

    pub fn section(&self, name: &str) -> Option<Section> {
        self.sections(name).next()
    }

    pub fn sections(&self, name: &str) -> impl Iterator<Item = Section> + '_ {
        let name = HeadingKey::of(name);
        self.list
            .iter()
            .zip(&self.ends)
            .filter(move |(heading, _)| heading.key == name)
            .map(|(heading, end)| Section {
                heading: heading.lines.clone(),
                words: heading.lines.end..*end.max(&heading.lines.end),
            })
    }

    /// The blocks whose first line starts in `range`: each line of words, each heading, and each
    /// code block as one.
    pub fn blocks(&self, range: Range<usize>) -> impl Iterator<Item = Block<'_>> {
        let body = self.body();
        let end = range.end.min(body.len());
        let mut at = range.start.min(end);
        let mut number = body[..at].matches('\n').count();
        std::iter::from_fn(move || {
            if at >= end {
                return None;
            }
            let next = line_end(body, at + 1);
            let (kind, to) = if let Some(heading) = self.heading_holding(at) {
                (Kind::Heading, heading.lines.end)
            } else if let Some((code, closed)) = self.code_holding(at, next) {
                (Kind::Code { closed }, code)
            } else {
                let line = body[at..next].trim_end_matches(['\n', '\r']);
                (Kind::Words(line), next)
            };
            let lines = at..to.max(next);
            let block = Block {
                lines: lines.clone(),
                number,
                kind,
            };
            number += body[lines.clone()].matches('\n').count();
            at = lines.end;
            Some(block)
        })
    }

    /// The end of the code block that the line `start..next` is in, and whether it is closed.
    fn code_holding(&self, start: usize, next: usize) -> Option<(usize, bool)> {
        let at = self
            .code
            .partition_point(|code| code.start < next)
            .checked_sub(1)?;
        let code = &self.code[at];
        (code.end > start && !code.is_empty())
            .then(|| (line_end(self.body(), code.end), self.closed[at]))
    }
}

/// A heading's lines and the words under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: Range<usize>,
    pub words: Range<usize>,
}
