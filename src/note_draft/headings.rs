//! A note's headings, sections and blocks, as the Reader's parse finds them.
use crate::note_editor::comments::Commented;
use pulldown_cmark::{CodeBlockKind, Event, Tag};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

pub fn block_id_start(line: &str) -> Option<usize> {
    let text = line.trim_end();
    let at = text.rfind('^')?;
    let id = &text[at + 1..];
    ((at == 0 || text[..at].ends_with([' ', '\t']))
        && !id.is_empty()
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
    .then_some(at)
}

/// The item's indented lines stay with it, including blank lines between them.
pub fn item_end(lines: &[&str], at: usize) -> usize {
    let mut end = at + 1;
    for (number, line) in lines.iter().enumerate().skip(at + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        end = number + 1;
    }
    end
}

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
    pub lines: Range<usize>,
    pub text: Range<usize>,
    pub words: String,
    pub key: HeadingKey,
}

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

    pub fn of_link(part: &str) -> Self {
        match part.trim().strip_prefix('^') {
            Some(id) => Self::block(id),
            None => Self::heading(part),
        }
    }
}

pub fn link_heading_words(words: &str) -> String {
    spaced(&words.replace(['#', '|', '[', ']', '^'], " "))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block<'a> {
    pub lines: Range<usize>,
    pub number: usize,
    pub kind: Kind<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind<'a> {
    Words(&'a str),
    Heading,
    Code { closed: bool },
}

pub type SharedHeadings = Arc<Headings<'static>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headings<'a> {
    body: Cow<'a, str>,
    list: Vec<Heading>,
    code: Vec<Range<usize>>,
    closed: Vec<bool>,
}

pub fn headings(body: &str) -> Headings<'_> {
    read(Cow::Borrowed(body))
}

pub(crate) fn shared(body: &str) -> SharedHeadings {
    Arc::new(read(Cow::Owned(body.to_owned())))
}

fn read(body: Cow<'_, str>) -> Headings<'_> {
    let (mut list, mut code, mut closed) = (Vec::new(), Vec::new(), Vec::new());
    let hidden = Commented::of(&body);
    let mut depth = 0_usize;
    let mut open: Option<(u8, Range<usize>, String)> = None;
    for (event, range) in crate::note_editor::parse(&body) {
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::CodeBlock(kind) => {
                        let indented = kind == CodeBlockKind::Indented;
                        closed.push(indented || fence_closed(&body[range.clone()]));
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
                    list.push(heading_at(&body, level, range, &words));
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
    Headings {
        body,
        list,
        code,
        closed,
    }
}

fn fence_closed(block: &str) -> bool {
    let mut lines = block
        .lines()
        .map(|line| line.trim_start_matches([' ', '\t', '>']).trim_end());
    let first = lines.next().unwrap_or_default();
    let Some(mark) = first.chars().next().filter(|c| matches!(c, '`' | '~')) else {
        return true;
    };
    let long = first.chars().take_while(|c| *c == mark).count();
    lines
        .next_back()
        .is_some_and(|last| last.len() >= long && last.chars().all(|c| c == mark))
}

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
        &self.body
    }

    pub fn code(&self) -> &[Range<usize>] {
        &self.code
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Heading> {
        self.list.iter()
    }

    pub fn as_slice(&self) -> &[Heading] {
        &self.list
    }

    pub fn section_end(&self, at: usize) -> usize {
        let mut after = self.list[at + 1..].iter();
        after
            .find(|next| next.level <= self.list[at].level)
            .map_or(self.body.len(), |next| next.lines.start)
    }

    pub fn starting_at(&self, start: usize) -> Option<usize> {
        self.list
            .binary_search_by_key(&start, |heading| heading.lines.start)
            .ok()
    }

    pub fn holds(&self, at: usize) -> bool {
        self.heading_holding(at).is_some()
    }

    fn heading_holding(&self, at: usize) -> Option<&Heading> {
        let after = self.list.partition_point(|next| next.lines.start <= at);
        self.list[..after]
            .last()
            .filter(|heading| heading.lines.contains(&at))
    }

    pub fn section_text(&self, name: &str) -> Option<String> {
        let words = splat_content::normalise_line_endings(&self.body[self.section(name)?.words]);
        Some(words.trim().to_owned()).filter(|words| !words.is_empty())
    }

    pub fn section(&self, name: &str) -> Option<Section> {
        self.sections(name).next()
    }

    pub fn sections(&self, name: &str) -> impl Iterator<Item = Section> + '_ {
        let name = HeadingKey::of(name);
        let found = self.list.iter().enumerate();
        found
            .filter(move |(_, heading)| heading.key == name)
            .map(|(at, _)| self.section_of(at))
    }

    /// The section of the heading at this place in the list.
    pub fn section_of(&self, at: usize) -> Section {
        let heading = self.list[at].lines.clone();
        Section {
            words: heading.end..self.section_end(at).max(heading.end),
            heading,
        }
    }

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

    fn code_holding(&self, start: usize, next: usize) -> Option<(usize, bool)> {
        let after = self.code.partition_point(|code| code.start < next);
        let last = after.checked_sub(1)?;
        let code = &self.code[last];
        (code.end > start && !code.is_empty())
            .then(|| (line_end(&self.body, code.end), self.closed[last]))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: Range<usize>,
    pub words: Range<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fence_can_stay_open() {
        for (words, open) in [
            ("```\ncode", true),
            ("> ~~~~\n> code\n> ~~~", true),
            ("```\ncode\n```", false),
            ("    ~ rope\n    ` nail", false),
            ("    ~~~\n    rope", false),
        ] {
            let found = headings(words);
            let mut blocks = found.blocks(0..words.len());
            assert_eq!(
                blocks.any(|block| block.kind == Kind::Code { closed: false }),
                open,
                "{words}"
            );
        }
    }
}
