//! Shared note parsing, positions and history for file operations and editor views.
use pulldown_cmark::{Event, Tag, TagEnd};
pub use splat_content::content::{
    cells::{self, excess as excess_cells},
    comments, note_events as parse,
};
pub use splat_content::normalise_line_endings;
use std::ops::Range;

pub mod addresses;
pub mod callout;
pub mod folds;
pub mod history;
pub mod projection;
#[cfg(any(test, feature = "test-support"))]
pub mod samples;

pub fn normalised_at(text: &str, at: usize) -> usize {
    let (before, after) = text.split_at(floor_boundary(text, at));
    let split = before.ends_with('\r') && after.starts_with('\n');
    before.len() - before.matches("\r\n").count() - usize::from(split)
}

/// Read one complete wiki link, keeping its target and display text.
pub fn parsed_link(link: &str) -> Option<(String, String)> {
    let mut events = parse(link).map(|(event, _)| event);
    let Some(Event::Start(Tag::Paragraph)) = events.next() else {
        return None;
    };
    let Some(Event::Start(Tag::Link { dest_url, .. })) = events.next() else {
        return None;
    };
    let mut shown = String::new();
    loop {
        match events.next()? {
            Event::Text(text) => shown.push_str(&text),
            Event::End(TagEnd::Link) => break,
            _ => return None,
        }
    }
    let ends = matches!(events.next(), Some(Event::End(TagEnd::Paragraph)));
    let whole = ends && events.next().is_none() && link.starts_with("[[");
    whole.then(|| (dest_url.into_string(), shown))
}

pub fn web_link(destination: &str) -> bool {
    destination.starts_with("https://") || destination.starts_with("http://")
}

pub const fn is_block(tag: &Tag) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

pub fn floor_boundary(text: &str, at: usize) -> usize {
    text.floor_char_boundary(at)
}

pub fn slice(text: &str, range: Range<usize>) -> &str {
    let end = floor_boundary(text, range.end);
    &text[floor_boundary(text, range.start).min(end)..end]
}

pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |found| found + 1)
}

pub fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |found| at + found)
}

pub fn common(old: &str, new: &str) -> (usize, usize) {
    let alike = |(a, b): &(u8, u8)| a == b;
    let prefix = old.bytes().zip(new.bytes()).take_while(alike).count();
    let prefix = floor_boundary(old, prefix);
    let ends = old.bytes().rev().zip(new.bytes().rev());
    let suffix = ends.take_while(alike).count();
    let suffix = suffix.min(old.len().min(new.len()) - prefix);
    (
        prefix,
        old.len() - old.ceil_char_boundary(old.len() - suffix),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteByte(pub usize);

pub type SeatByte = NoteByte;

impl NoteByte {
    pub const fn get(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: NoteByte,
    pub head: NoteByte,
}

pub type ViewSelection = Selection;

impl Selection {
    pub fn of(range: Range<usize>, reversed: bool) -> Self {
        let ends = [range.start.min(range.end), range.start.max(range.end)].map(NoteByte);
        let [anchor, head] = if reversed { [ends[1], ends[0]] } else { ends };
        Self { anchor, head }
    }

    pub fn caret(at: usize) -> Self {
        Self::of(at..at, false)
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }

    pub fn reversed(self) -> bool {
        self.head < self.anchor
    }

    pub fn map(self, at: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: NoteByte(at(self.anchor.0)),
            head: NoteByte(at(self.head.0)),
        }
    }

    pub fn clipped(self, text: &str) -> Self {
        self.map(|at| floor_boundary(text, at))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Blank,
    Paragraph,
    Heading(u8),
    Item,
    Table,
    Code,
    Html,
    Rule,
    Managed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreshLine {
    pub at: usize,
    pub before: &'static str,
    pub then: &'static str,
}

/// The line to write on in front of `next`, below the words that end there.
pub fn fresh_line_at(body: &str, next: usize) -> FreshLine {
    let end = next - usize::from(next < body.len());
    let words = body[..end].trim_end().len();
    let kept = body[words..end].find('\n').map_or(end, |n| words + n);
    let before = if words == 0 { "" } else { "\n\n" };
    let blank = body[kept..end].bytes().take_while(|&b| b == b'\n').count();
    let used = before.len().min(blank);
    let tight = end < body.len() && blank == used;
    FreshLine {
        at: kept + used,
        before: &before[used..],
        then: if tight { "\n" } else { "" },
    }
}

pub type Managed = fn(&str) -> Option<String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: Range<usize>,
    pub kind: BlockKind,
    pub style_start: usize,
    /// A list item's marker with its spaces and task box. The seat starts after it.
    pub mark: Option<Range<usize>>,
}

impl Segment {
    pub fn words_start(&self) -> usize {
        self.mark.as_ref().map_or(self.text.start, |mark| mark.end)
    }
}

/// The mark of the item whose marker is at byte `marker`, from the item's first event.
fn item_mark(source: &str, marker: usize, first: &Event<'_>, at: usize) -> Option<Range<usize>> {
    let end = line_end(source, marker);
    let empty = matches!(first, Event::End(TagEnd::Item));
    let words = match first {
        _ if empty => end,
        Event::Start(Tag::Paragraph) => at,
        Event::Start(tag) if is_block(tag) => return None,
        Event::Start(Tag::Image { .. }) | Event::End(_) | Event::Rule | Event::Html(_) => {
            return None;
        }
        _ => at,
    };
    let lead = &source[line_start(source, marker)..marker];
    let alone = lead.trim_matches([' ', '\t', '>']).is_empty();
    let separated = empty || source[..words].ends_with([' ', '\t']);
    (alone && separated && marker < words && words <= end).then_some(marker..words)
}

#[derive(Clone, Default)]
pub struct Split {
    pub segments: Vec<Segment>,
    pub tasks: Vec<usize>,
    pub references: bool,
}

pub fn split(source: &str, managed: Option<Managed>) -> Split {
    #[derive(Clone, Default)]
    struct Line {
        block: Option<(BlockKind, Option<Range<usize>>)>,
        held: bool,
        quoted: bool,
        item: Option<usize>,
    }
    let newlines = source.match_indices('\n').map(|(at, _)| at + 1);
    let starts: Vec<usize> = std::iter::once(0).chain(newlines).collect();
    let line_of = |at: usize| starts.partition_point(|&start| start <= at) - 1;
    let lines_of = |range: &Range<usize>| {
        line_of(range.start)..line_of(range.end.saturating_sub(1).max(range.start)) + 1
    };
    let mut lines = vec![Line::default(); starts.len()];
    let mut tasks = Vec::new();
    let (mut skip_to, mut depth, mut items_to) = (0, 0_usize, 0);
    let mut item: Option<(usize, usize)> = None;
    let events = parse(source);
    let references = events.defines();
    for (event, range) in events {
        if range.start < skip_to {
            continue;
        }
        if !matches!(event, Event::TaskListMarker(_))
            && let Some((line, marker)) = item.take()
            && let Some((_, mark)) = &mut lines[line].block
        {
            *mark = item_mark(source, marker, &event, range.start);
        }
        let kind = match event {
            Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock)
                if depth == 0
                    && managed.is_some_and(|name| name(&source[range.clone()]).is_some()) =>
            {
                skip_to = range.end;
                BlockKind::Managed
            }
            Event::Start(Tag::BlockQuote(_)) => {
                depth += 1;
                lines[lines_of(&range)]
                    .iter_mut()
                    .for_each(|line| line.quoted = true);
                continue;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::TaskListMarker(_) => {
                tasks.push(range.start);
                continue;
            }
            Event::Start(Tag::Paragraph) => BlockKind::Paragraph,
            Event::Start(Tag::Heading { level, .. }) => BlockKind::Heading(level as u8),
            Event::Start(Tag::Item) => BlockKind::Item,
            Event::Start(Tag::Table(_)) => BlockKind::Table,
            Event::Start(Tag::CodeBlock(_)) => BlockKind::Code,
            Event::Start(Tag::HtmlBlock) => BlockKind::Html,
            Event::Rule => BlockKind::Rule,
            _ => continue,
        };
        let on = lines_of(&range);
        let first = on.start;
        if kind == BlockKind::Item {
            if range.start >= items_to {
                items_to = range.end;
                let start = Some(starts[first]);
                lines[on].iter_mut().for_each(|line| line.item = start);
            }
        } else if kind != BlockKind::Rule {
            lines[on].iter_mut().for_each(|line| line.held = true);
        }
        if lines[first].block.is_none() {
            lines[first].block = Some((kind, None));
            item = (kind == BlockKind::Item).then_some((first, range.start));
        }
    }
    let mut segments: Vec<Segment> = Vec::new();
    let mut in_run = false;
    for (line, start) in lines.into_iter().zip(starts) {
        let words = source[start..line_end(source, start)].trim_matches([' ', '\t']);
        let bare = words.trim_matches([' ', '\t', '>']).is_empty();
        let blank = !line.held && (words.is_empty() || (line.quoted && bare));
        let run = if blank {
            BlockKind::Blank
        } else {
            BlockKind::Paragraph
        };
        let begins = blank != in_run || segments.is_empty();
        if let Some((kind, mark)) = line.block.or(begins.then_some((run, None))) {
            if let Some(last) = segments.last_mut() {
                last.text.end = start - 1;
            }
            segments.push(Segment {
                text: start..source.len(),
                kind,
                mark,
                style_start: line.item.unwrap_or(start),
            });
        }
        in_run = blank;
    }
    Split {
        segments,
        tasks,
        references,
    }
}

pub fn segments(source: &str) -> Vec<Segment> {
    segments_with(source, None)
}

pub fn segments_with(source: &str, managed: Option<Managed>) -> Vec<Segment> {
    split(source, managed).segments
}

pub fn replaced_text(
    source: &str,
    span: Range<usize>,
    matches: &[Range<usize>],
    with: &str,
) -> String {
    let mut text = String::with_capacity(span.len() + matches.len() * with.len());
    let mut at = span.start;
    for range in matches {
        text.push_str(&source[at..range.start]);
        text.push_str(with);
        at = range.end;
    }
    text.push_str(&source[at..span.end]);
    text
}
