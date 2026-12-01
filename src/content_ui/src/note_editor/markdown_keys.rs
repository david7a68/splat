//! The keys that rewrite Markdown around the selection: Enter goes on with a list, a task list or
//! a quote, and Ctrl+B and Ctrl+I put strong and emphasis marks around words or take them away.
//! Each is one pure function of the words and the selection ([`markdown_key`]), which gives the
//! key's one edit or nothing (the key then does what it does without these rules). The note editor
//! (`NoteModel::markdown_key`) and the plain Markdown source field call the same function, so the
//! two editors cannot disagree.
//!
//! The parse decides, never a text pattern (`Reading`): which list item or quote holds the
//! caret, its parent item, and whether the caret is in code, HTML, a table or a comment. The one
//! claim: **a key changes the Reader's outline by the delta it declares and by nothing else, or it
//! does not act.** The outline is every block, link, image, code span, inline HTML, hard break,
//! task box and link definition, with the words and their emphasis (`Reading`); each rule states
//! its delta as a value (`Delta`), and `unchanged_but` compares the outlines before and after.
use super::history::{Edit, Joining};
use super::{READER_OPTIONS, Selection, floor_boundary};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::ops::Range;

/// The outline's parse: the Reader's options, and `[[links]]` read as links where they stand.
/// The Reader rewrites them into links with the campaign's index before its own parse; this
/// option reads them in the same places and changes no block (a test holds it).
pub const OUTLINE_OPTIONS: Options = READER_OPTIONS.union(Options::ENABLE_WIKILINKS);

/// A key that rewrites the Markdown around the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownKey {
    /// Enter (not Shift+Enter): a list, a task list or a quote goes on, or ends on an empty line.
    Enter,
    /// Ctrl+B: `**` around the words, or taken away.
    Strong,
    /// Ctrl+I: `*` around the words, or taken away.
    Emphasis,
}

/// The edit `key` makes on `words` with the bytes `selection` selected (`reversed`: the caret at
/// its start), as one step of its own (`Joining::Alone`); `None` when the key's rule does not
/// apply, and the key does what it does without it.
pub fn markdown_key(
    key: MarkdownKey,
    words: &str,
    selection: Range<usize>,
    reversed: bool,
) -> Option<Edit> {
    let end = floor_boundary(words, selection.end.max(selection.start));
    let selection = floor_boundary(words, selection.start.min(selection.end)).min(end)..end;
    let reading = Reading::of(words);
    let (range, text, after) = match key {
        MarkdownKey::Enter => enter(&reading, selection.clone())?,
        MarkdownKey::Strong => toggle(&reading, selection.clone(), 2)?,
        MarkdownKey::Emphasis => toggle(&reading, selection.clone(), 1)?,
    };
    Some(Edit::Replace {
        range,
        text,
        before: Selection::of(selection, reversed),
        after: Selection::of(after.clone(), reversed && !after.is_empty()),
        joining: Joining::Alone,
    })
}

/// Bytes `range` of `words`, grown so that the drawn rows show what a key acts on: a range read
/// on drawn words never ends inside hidden markup, but it can end at a pair's inner edge, and
/// then it would hold one mark of the pair and not the other. Read from the parse
/// (`Reading`), never from a text pattern; it only grows, and a second time changes nothing.
///
/// - An inline pair (a link, a wikilink, an image, an emphasis, a strong, a strikethrough, a
///   code span): a range that holds a byte of one of its marks holds the whole pair.
/// - An HTML block or comment, and each of `wholes` (the blocks the caller draws as one, a
///   figure's or a managed block's source): an end inside one moves to its edge, so the range
///   holds it whole.
/// - A table: an end inside a row moves to that row's start or end (the Reader shows a table's
///   rows selected whole).
///
/// List marks and heading marks start lines; they are no pairs, and no rule moves an end there.
/// An empty range (a caret) stays as it is.
pub fn select_drawn(words: &str, range: Range<usize>, wholes: &[Range<usize>]) -> Range<usize> {
    let end = floor_boundary(words, range.end.max(range.start));
    let mut range = floor_boundary(words, range.start.min(range.end)).min(end)..end;
    if range.is_empty() {
        return range;
    }
    let reading = Reading::of(words);
    let blocks: Vec<Range<usize>> = reading
        .nodes
        .iter()
        .filter(|node| node.kind == Kind::Tag(TagEnd::HtmlBlock))
        .map(|node| node.start..node.end)
        .chain(wholes.iter().cloned())
        .collect();
    let tables: Vec<Range<usize>> = reading
        .nodes
        .iter()
        .filter(|node| node.kind == Kind::Tag(TagEnd::Table))
        .map(|node| node.start..node.end)
        .collect();
    let inside = |at: usize, block: &Range<usize>| block.start < at && at < block.end;
    // Each rule only grows the range, so this ends; a range that one rule grew may meet
    // another (a link's edge inside a table row).
    loop {
        let before = range.clone();
        let meets = |marks: Range<usize>, range: &Range<usize>| {
            marks.start < range.end && range.start < marks.end
        };
        for (outer, inner) in &reading.pairs {
            if meets(outer.start..inner.start, &range) || meets(inner.end..outer.end, &range) {
                range = range.start.min(outer.start)..range.end.max(outer.end);
            }
        }
        for block in &blocks {
            if inside(range.start, block) {
                range.start = block.start;
            }
            if inside(range.end, block) {
                range.end = block.end;
            }
        }
        for table in &tables {
            // The row of the table that holds byte `at`: its source line, inside the table.
            let row = |at: usize| {
                line_start(words, at).max(table.start)..line_end(words, at).min(table.end)
            };
            if inside(range.start, table) {
                let row = row(range.start);
                if inside(range.start, &row) {
                    range.start = row.start;
                }
            }
            if inside(range.end, table) {
                let row = row(range.end);
                if inside(range.end, &row) {
                    range.end = row.end;
                }
            }
        }
        if range == before {
            return range;
        }
    }
}

/// A rule's result: the bytes `range` become the text, and the selection after it.
type Rewrite = (Range<usize>, String, Range<usize>);

/// What an element of the outline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Kind {
    /// A block (with a heading's level and a list's numbering), a table's part, a link or an
    /// image.
    Tag(TagEnd),
    Rule,
    /// A code span.
    Code,
    /// Inline HTML or a comment.
    Html,
    /// A hard line break.
    Break,
    /// A task box, done or not.
    Task(bool),
    /// A link reference definition.
    Definition,
}

const ITEM: Kind = Kind::Tag(TagEnd::Item);
const PARAGRAPH: Kind = Kind::Tag(TagEnd::Paragraph);

impl Kind {
    const fn quote(self) -> bool {
        matches!(self, Self::Tag(TagEnd::BlockQuote(_)))
    }

    /// A list item or a quote: a block with marks at the start of its lines.
    const fn container(self) -> bool {
        matches!(self, Self::Tag(TagEnd::Item | TagEnd::BlockQuote(_)))
    }

    /// Source no rule may change: code, an HTML block, a table.
    const fn verbatim(self) -> bool {
        matches!(
            self,
            Self::Tag(TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Table)
        )
    }
}

/// The tags the outline holds as elements; emphasis, strong and strikethrough are the words'
/// style (`Run`).
const fn element_tag(end: TagEnd) -> bool {
    matches!(
        end,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
            | TagEnd::Link
            | TagEnd::Image
    )
}

/// A word's style, one bit each: emphasis, strong, strikethrough (4), code, inline HTML.
const EMPHASIS: u8 = 1;
const STRONG: u8 = 2;
const CODE: u8 = 8;
const HTML: u8 = 16;

/// One element of the outline.
#[derive(Clone, Debug)]
struct Node {
    /// A list item's marker, a quote's `>`, or where the parse starts any other element. (The
    /// parse's range of an item or a quote can start at the blanks or quote marks before its
    /// marker, or at the line break before those.)
    start: usize,
    /// After its last byte that is not blank.
    end: usize,
    /// Where the parse ends it, with the blanks after its words; a block, at least the end of its
    /// last line.
    reach: usize,
    kind: Kind,
    /// The element it is in.
    parent: Option<usize>,
    /// A link's or an image's type and destination; a definition's label and destination.
    what: Option<String>,
}

/// A word of the outline (blanks are no words): its bytes, its style and the element it is in.
type Run = (usize, usize, u8, Option<usize>);

/// The Reader's parse of the words (`OUTLINE_OPTIONS`): what every rule here reads, and the
/// outline a key must change by its delta alone.
struct Reading<'a> {
    words: &'a str,
    /// Every element, each before the elements in it.
    nodes: Vec<Node>,
    /// Every word, in order.
    runs: Vec<Run>,
    /// Every emphasis, strong and strikethrough: its style, and its first word's start and last
    /// word's end (two of one style side by side are two, not one).
    emphases: Vec<(u8, usize, usize)>,
    /// Every inline pair (a link, an image, an emphasis, a strong, a strikethrough, a code
    /// span): its bytes, and the bytes between its two marks (`select_drawn`).
    pairs: Vec<(Range<usize>, Range<usize>)>,
}

impl<'a> Reading<'a> {
    fn of(words: &'a str) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        let mut runs: Vec<Run> = Vec::new();
        let mut emphases = Vec::new();
        // The open emphases: their style and their first word.
        let mut styles: Vec<(u8, usize)> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        // How deep in emphasis, strong and strikethrough the parse is.
        let mut depth = [0_usize; 3];
        let style = |depth: &[usize; 3]| {
            (0..3).fold(
                0,
                |style, n| if depth[n] > 0 { style | 1 << n } else { style },
            )
        };
        let words_of =
            |range: Range<usize>, style: u8, parent: Option<usize>, runs: &mut Vec<Run>| {
                let mut from = None;
                let last = (range.len(), ' ');
                for (at, c) in words[range.clone()].char_indices().chain([last]) {
                    let at = range.start + at;
                    match (c.is_whitespace(), from) {
                        (false, None) => from = Some(at),
                        (true, Some(start)) => {
                            runs.push((start, at, style, parent));
                            from = None;
                        }
                        _ => {}
                    }
                }
            };
        let mut pairs = Vec::new();
        // The inline pairs open at the event: each one's bytes, and the bytes of what is in it
        // so far.
        let mut inlines: Vec<(Range<usize>, Option<Range<usize>>)> = Vec::new();
        let paired = |end: TagEnd| {
            matches!(
                end,
                TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image
            )
        };
        let mut parse = Parser::new_ext(words, OUTLINE_OPTIONS).into_offset_iter();
        // A tight list's item holds its words with no paragraph, a loose one's in a paragraph:
        // the reading gives a tight item's words a paragraph of their own, so a list reads the
        // same tight or loose, as the Reader shows its words the same way. The paragraph open
        // here, and the furthest byte of its words.
        let mut tight: Option<(usize, usize)> = None;
        for (event, range) in parse.by_ref() {
            match &event {
                Event::End(end) if paired(*end) => {
                    if let Some((outer, inner)) = inlines.pop() {
                        let inner = inner.unwrap_or(outer.end..outer.end);
                        pairs.push((outer, inner));
                    }
                }
                _ => {
                    // What an open pair holds: from its first event to its last one's end.
                    for (_, inner) in &mut inlines {
                        *inner = Some(match inner.take() {
                            Some(held) => held.start.min(range.start)..held.end.max(range.end),
                            None => range.clone(),
                        });
                    }
                    match &event {
                        Event::Start(tag) if paired(tag.to_end()) => {
                            inlines.push((range.clone(), None));
                        }
                        // A code span's marks are the backtick runs at its two ends.
                        Event::Code(_) => {
                            let code = &words.as_bytes()[range.clone()];
                            let open = code.iter().take_while(|byte| **byte == b'`').count();
                            let close = code[open..]
                                .iter()
                                .rev()
                                .take_while(|byte| **byte == b'`')
                                .count();
                            let inner = range.start + open..range.end - close;
                            pairs.push((range.clone(), inner));
                        }
                        _ => {}
                    }
                }
            }
            let inline = match &event {
                Event::Start(tag) => matches!(
                    tag.to_end(),
                    TagEnd::Emphasis
                        | TagEnd::Strong
                        | TagEnd::Strikethrough
                        | TagEnd::Link
                        | TagEnd::Image
                ),
                Event::End(_) | Event::Rule | Event::Html(_) => false,
                _ => true,
            };
            if let Some((paragraph, reach)) = tight
                && open.last() == Some(&paragraph)
                && !inline
                && !matches!(&event, Event::End(end) if !element_tag(*end))
            {
                // A block starts, or the item ends: the item's words end here.
                let start = nodes[paragraph].start;
                nodes[paragraph].end = start.max(start + words[start..reach].trim_end().len());
                nodes[paragraph].reach = reach.max(line_end(words, nodes[paragraph].end));
                open.pop();
                tight = None;
            }
            if inline && tight.is_none() && open.last().is_some_and(|&i| nodes[i].kind == ITEM) {
                nodes.push(Node {
                    start: range.start,
                    end: range.start,
                    reach: range.start,
                    kind: PARAGRAPH,
                    parent: open.last().copied(),
                    what: None,
                });
                open.push(nodes.len() - 1);
                tight = Some((nodes.len() - 1, range.end));
            }
            if let Some((_, reach)) = &mut tight {
                *reach = (*reach).max(range.end);
            }
            let (kind, what) = match event {
                Event::Start(tag) => {
                    let end = tag.to_end();
                    let styled = [TagEnd::Emphasis, TagEnd::Strong, TagEnd::Strikethrough];
                    if let Some(n) = styled.iter().position(|styled| *styled == end) {
                        depth[n] += 1;
                        styles.push((1 << n, runs.len()));
                        continue;
                    }
                    if !element_tag(end) {
                        continue;
                    }
                    let what = match tag {
                        Tag::Link {
                            link_type,
                            dest_url,
                            ..
                        }
                        | Tag::Image {
                            link_type,
                            dest_url,
                            ..
                        } => Some(format!("{link_type:?} {dest_url}")),
                        _ => None,
                    };
                    (Kind::Tag(end), what)
                }
                Event::End(end) => {
                    let styled = [TagEnd::Emphasis, TagEnd::Strong, TagEnd::Strikethrough];
                    if let Some(n) = styled.iter().position(|styled| *styled == end) {
                        depth[n] = depth[n].saturating_sub(1);
                        if let Some((style, first)) = styles.pop()
                            && let (Some(first), Some(last)) = (runs.get(first), runs.last())
                        {
                            emphases.push((style, first.0, last.1));
                        }
                    } else if element_tag(end) {
                        open.pop();
                    }
                    continue;
                }
                Event::Text(_) => {
                    words_of(range, style(&depth), open.last().copied(), &mut runs);
                    continue;
                }
                Event::Code(_) => {
                    let parent = open.last().copied();
                    words_of(range.clone(), style(&depth) | CODE, parent, &mut runs);
                    (Kind::Code, None)
                }
                Event::Rule => (Kind::Rule, None),
                Event::InlineHtml(_) => {
                    // Its source is words too: an emphasis around it holds them.
                    let parent = open.last().copied();
                    words_of(range.clone(), style(&depth) | HTML, parent, &mut runs);
                    (Kind::Html, None)
                }
                Event::HardBreak => (Kind::Break, None),
                Event::TaskListMarker(done) => (Kind::Task(done), None),
                _ => continue,
            };
            let skip: &[u8] = if kind == ITEM {
                b" \t\n>"
            } else if kind.quote() {
                b" \t\n"
            } else {
                b""
            };
            let start = range.start
                + words.as_bytes()[range.clone()]
                    .iter()
                    .take_while(|byte| skip.contains(byte))
                    .count();
            // An element ends at its last byte that is not blank: the blank lines after it are
            // the parse's to give to it or to the next one.
            let end = start.max(range.start + words[range.clone()].trim_end().len());
            // A block reaches to the end of its last line (the blanks there are its).
            let inline = matches!(
                kind,
                Kind::Tag(TagEnd::Link | TagEnd::Image) | Kind::Code | Kind::Html | Kind::Break
            ) || matches!(kind, Kind::Task(_));
            let reach = if inline {
                range.end
            } else {
                range.end.max(line_end(words, end))
            };
            nodes.push(Node {
                start,
                end,
                reach,
                kind,
                parent: open.last().copied(),
                what,
            });
            if matches!(kind, Kind::Tag(_)) {
                open.push(nodes.len() - 1);
            }
        }
        for (label, definition) in parse.reference_definitions().iter() {
            nodes.push(Node {
                start: definition.span.start,
                end: definition.span.end,
                reach: definition.span.end,
                kind: Kind::Definition,
                parent: None,
                what: Some(format!("{label} {}", definition.dest)),
            });
        }
        Self {
            words,
            nodes,
            runs,
            emphases,
            pairs,
        }
    }

    /// Whether bytes `range` touch source no rule may change. A caret is in a code block, an
    /// HTML block or a table where a letter typed there would be: from its first byte to the end
    /// of its last line (a fence not closed yet runs to the end of the words, so its last line is
    /// the one the DM is typing); and inside inline HTML or a comment.
    fn verbatim(&self, range: &Range<usize>) -> bool {
        let words = self.words;
        let mut inline = self.nodes.iter().filter(|n| n.kind == Kind::Html);
        let mut blocks = self.nodes.iter().filter(|n| n.kind.verbatim());
        if !range.is_empty() {
            let overlaps = |n: &Node| n.start < range.end && range.start < n.end;
            return inline.any(overlaps) || blocks.any(overlaps);
        }
        let at = range.start;
        let line_start = at == 0 || words[..at].ends_with('\n');
        inline.any(|n| n.start < at && at < n.end)
            || blocks.any(|n| n.start <= at && (at < n.end || (at == n.end && !line_start)))
    }

    /// Whether element `b` holds a part of the line `line`: it starts on the line or before it,
    /// and goes on past the line's start.
    const fn holds(b: &Node, line: &Range<usize>) -> bool {
        b.start <= line.end && b.end > line.start
    }

    /// The list item or quote that block `i` is in.
    fn container_around(&self, i: usize) -> Option<usize> {
        let mut at = self.nodes[i].parent;
        while let Some(parent) = at {
            if self.nodes[parent].kind.container() {
                return Some(parent);
            }
            at = self.nodes[parent].parent;
        }
        None
    }

    /// The list item that list item `i` is nested in.
    fn parent_item(&self, i: usize) -> Option<usize> {
        let list = self.nodes[i].parent?;
        let parent = self.nodes[list].parent?;
        (self.nodes[parent].kind == ITEM).then_some(parent)
    }

    /// The marks of the line that starts at `line`: those of the innermost list item or quote
    /// (only a quote with `quotes_only`) whose marks are on it, with that block.
    fn line_marks(&self, line: usize, quotes_only: bool) -> Option<(usize, Marks)> {
        let span = line..line_end(self.words, line);
        let mut at = self
            .nodes
            .iter()
            .rposition(|b| b.kind.container() && Self::holds(b, &span));
        while let Some(i) = at {
            let kind = self.nodes[i].kind;
            if (kind.quote() || !quotes_only)
                && let Some(marks) = self.marks(i, &span)
            {
                return Some((i, marks));
            }
            at = self.container_around(i);
        }
        None
    }

    /// The marks of list item or quote `i` on the line `line`: an item's on its first line, a
    /// quote's `>` at its depth on any line that has it.
    fn marks(&self, i: usize, line: &Range<usize>) -> Option<Marks> {
        let (words, b) = (self.words, &self.nodes[i]);
        let bytes = words.as_bytes();
        let blanks = |mut at: usize| {
            while at < line.end && blank(bytes[at]) {
                at += 1;
            }
            at
        };
        let on_line = line.start <= b.start && b.start < line.end;
        if b.kind == ITEM {
            if !on_line {
                return None;
            }
            let marker = b.start;
            let digits = bytes[marker..line.end]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let after = match bytes[marker] {
                b'-' | b'*' | b'+' => marker + 1,
                _ if digits > 0 => marker + digits + 1,
                _ => return None,
            };
            let next = if digits == 0 {
                words[marker..after].to_owned()
            } else {
                let number: u64 = words[marker..marker + digits].parse().ok()?;
                format!("{}{}", number.saturating_add(1), &words[after - 1..after])
            };
            let gap = blanks(after);
            let task = self
                .nodes
                .iter()
                .find(|n| matches!(n.kind, Kind::Task(_)) && n.start == gap)
                .map(|task| task.start..blanks(task.end));
            return Some(Marks {
                end: task.as_ref().map_or(gap, |task| task.end),
                lead: format!(
                    "{}{next}{}",
                    as_blanks(&words[line.start..marker]),
                    or_space(&words[after..gap])
                ),
                task,
            });
        }
        let mark = if on_line {
            b.start
        } else {
            // A later line of the quote: its `>` is the one at its depth.
            let depth = 1 + std::iter::successors(self.container_around(i), |&at| {
                self.container_around(at)
            })
            .filter(|&at| self.nodes[at].kind.quote())
            .count();
            let mut at = line.start;
            let mut seen = 0;
            loop {
                at = blanks(at);
                if at >= line.end || bytes[at] != b'>' {
                    return None;
                }
                seen += 1;
                if seen == depth {
                    break at;
                }
                at += 1;
            }
        };
        let end = mark + 1 + usize::from(mark + 1 < line.end && blank(bytes[mark + 1]));
        Some(Marks {
            end,
            lead: as_blanks(&words[line.start..end]),
            task: None,
        })
    }

    /// The block here that is block `i` of `before`: the same start and kind (the words before
    /// it are the same in both).
    fn same(&self, before: &Reading, i: usize) -> Option<usize> {
        let b = &before.nodes[i];
        self.nodes
            .iter()
            .position(|new| new.start == b.start && new.kind == b.kind)
    }

    /// Where the words of the line that starts at `line` begin: after its list item's or quote's
    /// marks and a heading's `#` marks. No mark key puts marks before them.
    fn words_start(&self, line: usize) -> usize {
        let end = line_end(self.words, line);
        let at = self
            .line_marks(line, false)
            .map_or(line, |(_, marks)| marks.end);
        let heading = self.nodes.iter().any(|b| {
            matches!(b.kind, Kind::Tag(TagEnd::Heading(_))) && (line..=end).contains(&b.start)
        });
        let rest = &self.words.as_bytes()[at..end];
        let blanks = rest.iter().take_while(|b| blank(**b)).count();
        let hashes = rest[blanks..].iter().take_while(|b| **b == b'#').count();
        if heading
            && (1..=6).contains(&hashes)
            && rest.get(blanks + hashes).is_none_or(|b| blank(*b))
        {
            let after = rest[blanks + hashes..]
                .iter()
                .take_while(|b| blank(**b))
                .count();
            at + blanks + hashes + after
        } else {
            at
        }
    }
}

/// A line's marks.
struct Marks {
    /// Where the marks end (after a task box and the blanks after it).
    end: usize,
    /// What a line after it starts with, without a task box: the blanks and quote marks before
    /// the marker (another list item's marker on the line as blanks), the same bullet or the
    /// next number, and the same blanks after it; for a quote, its marks.
    lead: String,
    /// The task box and the blanks after it.
    task: Option<Range<usize>>,
}

impl Marks {
    /// The marks of a new line after this one: an empty task box where the line has one.
    fn next(&self, words: &str) -> String {
        match &self.task {
            Some(task) => format!(
                "{}[ ]{}",
                self.lead,
                or_space(&words[task.start + 3..task.end])
            ),
            None => self.lead.clone(),
        }
    }
}

/// The start of the line that holds byte `at`.
fn line_start(words: &str, at: usize) -> usize {
    words[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// The end of the line that holds byte `at` (before its `\n`).
fn line_end(words: &str, at: usize) -> usize {
    words[at..].find('\n').map_or(words.len(), |n| at + n)
}

const fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t')
}

/// A line's start before a marker, with every mark that is not a blank or a quote mark (an outer
/// list item's marker on the same line) as one blank each.
fn as_blanks(lead: &str) -> String {
    lead.chars()
        .map(|c| {
            if matches!(c, ' ' | '\t' | '>') {
                c
            } else {
                ' '
            }
        })
        .collect()
}

const fn or_space(blanks: &str) -> &str {
    if blanks.is_empty() { " " } else { blanks }
}

/// Enter. With the caret after the marks of the line's list item or quote (a selection on that
/// line is replaced first): on a line with words after the marks, the line splits at the caret
/// and the new line starts with the same marks (the next number, an empty task box); on a line
/// with no words after them, the marks are taken away, or a nested item moves out one level.
///
/// The outline changes by the rule's delta alone (`unchanged_but`), else `None` (the native line
/// break): going on, one new item on the new line in the caret's item's list, with the words
/// after the caret in it (a quote: no new element, and the quote holds the new line); on an empty
/// item, that item goes, or it is one level out, in its parent item's list (an empty quote line:
/// the quote no longer holds the line).
fn enter(reading: &Reading, selection: Range<usize>) -> Option<Rewrite> {
    let words = reading.words;
    let start = line_start(words, selection.start);
    let end = line_end(words, selection.start);
    if selection.end > end || reading.verbatim(&selection) {
        return None;
    }
    let (holder, marks) = reading.line_marks(start, false)?;
    if selection.start < marks.end {
        return None;
    }
    let item = reading.nodes[holder].kind == ITEM;
    let empty = words[marks.end..selection.start].trim().is_empty()
        && words[selection.end..end].trim().is_empty();
    let parent = (empty && item)
        .then(|| reading.parent_item(holder))
        .flatten();
    let rewrite: Rewrite = if empty {
        let text = match parent {
            Some(parent) => {
                let at = reading.nodes[parent].start;
                let lead = reading
                    .marks(parent, &(line_start(words, at)..line_end(words, at)))?
                    .lead;
                let task = marks.task.as_ref().map_or("", |task| &words[task.clone()]);
                format!("{lead}{task}")
            }
            None => String::new(),
        };
        let caret = start + text.len();
        (start..end, text, caret..caret)
    } else {
        let text = format!("\n{}", marks.next(words));
        let caret = selection.start + text.len();
        (selection.clone(), text, caret..caret)
    };
    let (range, text) = (&rewrite.0, &rewrite.1);
    let mut delta = Delta::edit(range.clone(), text.len());
    delta.words_gone = selection.clone();
    // The new item's elements: the item (`New(0)`), and its paragraph (`New(1)`) with its task
    // box and its words in it, when it has either.
    let new_item =
        |delta: &mut Delta, at: usize, list: usize, task: Option<bool>, words: Option<usize>| {
            delta.new.push((ITEM, at, Parent::Before(list)));
            let task_at = at + marks.lead.len() - (reading.nodes[holder].start - start);
            let paragraph = task.map(|_| task_at).or(words);
            if let Some(paragraph) = paragraph {
                delta.new.push((PARAGRAPH, paragraph, Parent::New(0)));
            }
            if let Some(done) = task {
                delta.new.push((Kind::Task(done), task_at, Parent::New(1)));
            }
        };
    match (empty, item, parent) {
        (false, true, _) => {
            // The selection's own elements go with it; the new item takes the caret's item's
            // place in its list and the words after the caret, into its paragraph. The words'
            // paragraph before goes when no word of it is left before the caret.
            let item_at = range.start + 1 + (reading.nodes[holder].start - start);
            delta.gone = (reading.nodes.iter().enumerate())
                .filter(|(_, n)| !range.is_empty() && range.start <= n.start && n.end <= range.end)
                .map(|(i, _)| i)
                .collect();
            let rest = &words[range.end..end];
            let first = (!rest.trim().is_empty())
                .then(|| range.start + text.len() + (rest.len() - rest.trim_start().len()));
            let list = reading.nodes[holder].parent?;
            new_item(
                &mut delta,
                item_at,
                list,
                marks.task.as_ref().map(|_| false),
                first,
            );
            let paragraph = reading.nodes.iter().position(|n| {
                n.kind == PARAGRAPH
                    && n.parent == Some(holder)
                    && n.start <= range.end
                    && range.start <= n.reach
            });
            if let Some(paragraph) = paragraph {
                if reading.nodes[paragraph].start >= range.start {
                    delta.gone.push(paragraph);
                }
                if first.is_some() {
                    delta.adopt = Some((range.end..end, paragraph, 1));
                }
            }
        }
        (true, true, Some(parent)) => {
            // The item one level out: a child of its parent item's list, its task box kept.
            let at = reading.nodes[parent].start;
            delta.gone = vec![holder];
            let item_at = start + (at - line_start(words, at));
            let done = marks.task.as_ref().map(|task| {
                reading
                    .nodes
                    .iter()
                    .any(|n| n.start == task.start && n.kind == Kind::Task(true))
            });
            let list = reading.nodes[parent].parent?;
            // The task box after the parent's marks: where the item's own marks would put it.
            let lead = text.len() - marks.task.as_ref().map_or(0, |task| task.len());
            delta.new.push((ITEM, item_at, Parent::Before(list)));
            if let Some(done) = done {
                delta.new.push((PARAGRAPH, start + lead, Parent::New(0)));
                delta
                    .new
                    .push((Kind::Task(done), start + lead, Parent::New(1)));
            }
        }
        (true, true, None) => delta.gone = vec![holder],
        (_, false, _) => {}
    }
    let mut new = words.to_owned();
    new.replace_range(range.clone(), text);
    let after = Reading::of(&new);
    // A quote holds the new line, or, emptied, no longer holds the caret's line.
    let quote = || after.same(reading, holder).map(|quote| &after.nodes[quote]);
    let quoted = match (item, empty) {
        (true, _) => true,
        (false, false) => {
            quote().is_some_and(|quote| Reading::holds(quote, &(range.start + 1..range.start + 1)))
        }
        (false, true) => quote().is_none_or(|quote| !Reading::holds(quote, &(start..start))),
    };
    (quoted && unchanged_but(reading, &after, &delta)).then_some(rewrite)
}

/// Ctrl+B (`mark` 2) or Ctrl+I (1) on the selection (`toggle_marks`). The key acts only where
/// the outline changes by its delta alone (`unchanged_but`: the words gain or lose the one
/// style, and no element changes), and where pressing it again gives back the words
/// (`toggle_marks` on its result), so twice is always the words before.
fn toggle(reading: &Reading, selection: Range<usize>, mark: usize) -> Option<Rewrite> {
    let words = reading.words;
    let ((range, text, after), delta) = toggle_marks(reading, selection.clone(), mark)?;
    let mut new = words.to_owned();
    new.replace_range(range.clone(), &text);
    let reading_after = Reading::of(&new);
    if !unchanged_but(reading, &reading_after, &delta) {
        return None;
    }
    let ((back_range, back_text, _), _) = toggle_marks(&reading_after, after.clone(), mark)?;
    let mut back = new.clone();
    back.replace_range(back_range, &back_text);
    if back != words {
        return None;
    }
    Some((range, text, after))
}

/// Whether the caret at `at` is on a line of stars alone (after its quote marks), touching them.
fn on_stars(reading: &Reading, at: usize) -> bool {
    let words = reading.words;
    star_line(reading, at) && (words[..at].ends_with('*') || words[at..].starts_with('*'))
}

/// The marks' edit for `toggle` (`*` runs, see `wrapped`).
fn toggle_marks(
    reading: &Reading,
    selection: Range<usize>,
    mark: usize,
) -> Option<(Rewrite, Delta)> {
    let words = reading.words;
    if reading.verbatim(&selection) {
        return None;
    }
    if selection.is_empty() {
        // A line of stars alone is a rule or an empty item to the parse, and the keys' own
        // pairs make such lines (`****` on an empty line): with the caret on those stars, the
        // key acts on them as anywhere.
        let stars = on_stars(reading, selection.start);
        return pair(reading, selection.start, mark, stars);
    }
    // The words the marks go around: no blanks at their ends, and no line's marks.
    let (mut from, mut to) = (selection.start, selection.end);
    while from < to {
        let marks = reading.words_start(line_start(words, from));
        let next = words[from..].chars().next().filter(|c| c.is_whitespace());
        if from < marks {
            from = marks;
        } else if let Some(c) = next {
            from += c.len_utf8();
        } else {
            break;
        }
    }
    while from < to {
        let start = line_start(words, to);
        let last = words[..to]
            .chars()
            .next_back()
            .filter(|c| c.is_whitespace());
        if let Some(c) = last {
            to -= c.len_utf8();
        } else if to <= reading.words_start(start) && start < to {
            to = start;
        } else {
            break;
        }
    }
    if from >= to {
        return None;
    }
    // The `*` runs at each end: from the words outward and inward.
    let star = |at: usize| words.as_bytes().get(at) == Some(&b'*');
    let (mut outer_start, mut inner_start) = (from, from);
    while outer_start > 0 && star(outer_start - 1) {
        outer_start -= 1;
    }
    while inner_start < to && star(inner_start) {
        inner_start += 1;
    }
    let (mut inner_end, mut outer_end) = (to, to);
    while inner_end > inner_start && star(inner_end - 1) {
        inner_end -= 1;
    }
    while star(outer_end) {
        outer_end += 1;
    }
    // Marks next to a blank are no emphasis to Markdown: words inside the runs that start or
    // end with one get no marks, and lose none.
    let inner = &words[inner_start..inner_end];
    if inner.is_empty()
        || inner.starts_with(char::is_whitespace)
        || inner.ends_with(char::is_whitespace)
    {
        return None;
    }
    let run = (inner_start - outer_start).min(outer_end - inner_end);
    let (a, b) = (inner_start, inner_end);
    let ends = |map: &dyn Fn(usize) -> usize| map(selection.start)..map(selection.end);
    if wrapped(run, mark) {
        // The marks nearest the words go.
        let map = |p: usize| {
            if p <= a - mark {
                p
            } else if p <= a {
                a - mark
            } else if p <= b {
                p - mark
            } else if p <= b + mark {
                b - mark
            } else {
                p - 2 * mark
            }
        };
        let mut delta = Delta::edit(a - mark..b + mark, inner.len());
        delta.kept = Some((a..b, a - mark));
        delta.style = Some((a..b, style_of(mark), false));
        Some(((a - mark..b + mark, inner.to_owned(), ends(&map)), delta))
    } else {
        // The marks go next to the words; a selection end at the words stays with them.
        let map = |p: usize| {
            if p < a {
                p
            } else if p <= b {
                p + mark
            } else {
                p + 2 * mark
            }
        };
        let marks = "*".repeat(mark);
        let mut delta = Delta::edit(a..b, inner.len() + 2 * mark);
        delta.kept = Some((a..b, a + mark));
        delta.style = Some((a..b, style_of(mark), true));
        Some(((a..b, format!("{marks}{inner}{marks}"), ends(&map)), delta))
    }
}

/// The style a mark key's marks give: emphasis for one star, strong for two.
const fn style_of(mark: usize) -> u8 {
    if mark == 1 { EMPHASIS } else { STRONG }
}

/// Whether a run of `run` stars on each side holds `mark` (one star for emphasis, two for
/// strong). Three stars are both; so the bit of `mark` in `run` says it, and adding or taking
/// `mark` stars flips only that bit: pressing the key twice gives back the words.
fn wrapped(run: usize, mark: usize) -> bool {
    run & mark != 0
}

/// Whether the line that holds byte `at` is stars and blanks alone after its quote marks, or
/// after all its marks (an item's words that are a rule).
fn star_line(reading: &Reading, at: usize) -> bool {
    let (words, start) = (reading.words, line_start(reading.words, at));
    let end = line_end(words, at);
    [true, false].into_iter().any(|quotes_only| {
        let marks = reading
            .line_marks(start, quotes_only)
            .map_or(start, |(_, marks)| marks.end);
        let rest = &words[marks.min(end)..end];
        rest.contains('*') && rest.bytes().all(|b| b == b'*' || blank(b))
    })
}

/// Ctrl+B or Ctrl+I with no selection: a pair of marks with the caret between them; with the
/// caret between an empty pair, the pair goes. Not inside a line's marks, except with the caret
/// on a line of stars alone (`stars`, see `toggle`).
fn pair(reading: &Reading, at: usize, mark: usize, stars: bool) -> Option<(Rewrite, Delta)> {
    let words = reading.words;
    if !stars && at < reading.words_start(line_start(words, at)) {
        return None;
    }
    let star = |at: usize| words.as_bytes().get(at) == Some(&b'*');
    let (mut before, mut after) = (at, at);
    while before > 0 && star(before - 1) {
        before -= 1;
    }
    while star(after) {
        after += 1;
    }
    // The pair is no element of the parse: its own bytes, and a rule or a paragraph of stars
    // alone that they make on their line, are the rule's own (`Own`).
    if wrapped((at - before).min(after - at), mark) {
        let caret = at - mark;
        let mut delta = Delta::edit(at - mark..at + mark, 0);
        delta.own = Some(Own::Before(at - mark..at + mark));
        delta.words_gone = at - mark..at + mark;
        Some(((at - mark..at + mark, String::new(), caret..caret), delta))
    } else {
        let caret = at + mark;
        let mut delta = Delta::edit(at..at, 2 * mark);
        delta.own = Some(Own::After(at..at + 2 * mark));
        Some(((at..at, "*".repeat(2 * mark), caret..caret), delta))
    }
}

/// Where an element a rule makes sits: in an element of the words before, or in one the rule
/// makes (its place in `Delta::new`).
#[derive(Clone, Copy, Debug)]
enum Parent {
    Before(usize),
    New(usize),
}

/// A pair's own bytes (`pair`), in the words after it is put in or before it is taken away: they
/// and a rule or a paragraph of stars alone that they make on their line are not compared.
#[derive(Clone, Debug)]
enum Own {
    After(Range<usize>),
    Before(Range<usize>),
}

/// The change a rule declares in the outline, as a value: nothing else may change.
#[derive(Clone, Debug, Default)]
struct Delta {
    /// The edit: these bytes of the words before become `len` bytes.
    range: Range<usize>,
    len: usize,
    /// Bytes of `range` that stay, and where they start after the edit (a mark key's words).
    kept: Option<(Range<usize>, usize)>,
    /// Elements the rule takes away, with the elements in them.
    gone: Vec<usize>,
    /// Elements the rule makes: their kind, start after the edit and parent.
    new: Vec<(Kind, usize, Parent)>,
    /// The elements before that start in these bytes and sit in element `.1` move into the new
    /// element `.2` (the words after the caret, into the new item).
    adopt: Option<(Range<usize>, usize, usize)>,
    /// The words in these bytes before gain (`true`) or lose this style.
    style: Option<(Range<usize>, u8, bool)>,
    own: Option<Own>,
    /// Words the rule may take away: the selection's (Enter), a pair's own stars.
    words_gone: Range<usize>,
}

impl Delta {
    fn edit(range: Range<usize>, len: usize) -> Self {
        Self {
            range,
            len,
            ..Self::default()
        }
    }

    /// Where byte `at` of the words before is after the edit, as an element's start or (`end`)
    /// its end; `None` inside the edited bytes that do not stay. A block that starts where the
    /// edit does stays there (marks go inside it); a word or an inline element moves with them.
    fn place(&self, at: usize, end: bool, block: bool) -> Option<usize> {
        let range = &self.range;
        if block && !end && at == range.start {
            return Some(at);
        }
        if let Some((kept, to)) = &self.kept {
            let inside = if end {
                kept.start < at && at <= kept.end
            } else {
                kept.start <= at && at < kept.end
            };
            if inside {
                return Some(at - kept.start + to);
            }
        }
        if at < range.start || (end && at == range.start) {
            Some(at)
        } else if at >= range.end {
            Some(at + self.len - range.len())
        } else {
            None
        }
    }
}

/// The element node `i` is in.
fn parent_of(reading: &Reading, i: usize) -> Option<usize> {
    reading.nodes[i].parent
}

/// Whether node `i` is a pair's own: a rule or a paragraph on the pair's line that holds stars
/// alone.
fn own(reading: &Reading, i: usize, pair: &Range<usize>) -> bool {
    let (words, node) = (reading.words, &reading.nodes[i]);
    let line = line_start(words, pair.start)..line_end(words, pair.start);
    let rest = words.get(node.start..line.end).unwrap_or_default().trim();
    (node.kind == Kind::Rule || node.kind == PARAGRAPH)
        && line.start <= node.start
        && !rest.is_empty()
        && rest.bytes().all(|b| b == b'*' || blank(b))
}

/// One element as `unchanged_but` compares it: start, end (`None` where the rule may move it),
/// kind, destination, and its parent's start and kind.
type Entry = (
    usize,
    Option<usize>,
    Kind,
    Option<String>,
    Option<(usize, Kind)>,
);

/// The entries of an outline: each element with its place (`None`: not compared; a list's place
/// is its first item's), and the elements the rule makes.
fn entries(
    reading: &Reading,
    place: &dyn Fn(usize) -> Option<(usize, Option<usize>)>,
    parent: &dyn Fn(usize) -> Option<Parent>,
    new: &[(Kind, usize, Parent)],
) -> (Vec<Entry>, Vec<Option<usize>>) {
    let nodes = &reading.nodes;
    let mut starts: Vec<Option<usize>> = (0..nodes.len())
        .map(|i| {
            let list = matches!(nodes[i].kind, Kind::Tag(TagEnd::List(_)));
            (!list).then(|| place(i).map(|(start, _)| start)).flatten()
        })
        .collect();
    // A list starts where its first item does, so it is the same list when its first item goes.
    for (i, node) in nodes.iter().enumerate() {
        if node.kind == ITEM
            && let (Some(start), Some(Parent::Before(list))) = (starts[i], parent(i))
        {
            starts[list] = Some(starts[list].map_or(start, |first: usize| first.min(start)));
        }
    }
    for (kind, start, at) in new {
        if *kind == ITEM
            && let Parent::Before(list) = at
        {
            starts[*list] = Some(starts[*list].map_or(*start, |first: usize| first.min(*start)));
        }
    }
    let key = |at: Parent| match at {
        Parent::Before(i) => starts[i].map(|start| (start, nodes[i].kind)),
        Parent::New(k) => Some((new[k].1, new[k].0)),
    };
    let mut entries: Vec<Entry> = (0..nodes.len())
        .filter_map(|i| {
            let start = starts[i]?;
            let end = place(i).map_or(Some(nodes[i].end), |(_, end)| end);
            let parent = parent(i).and_then(key);
            Some((start, end, nodes[i].kind, nodes[i].what.clone(), parent))
        })
        .collect();
    entries.extend(
        new.iter()
            .map(|(kind, start, at)| (*start, None, *kind, None, key(*at))),
    );
    (entries, starts)
}

/// An element's key in an outline (its start there, and its kind): what an entry or a word
/// names as its parent.
fn key_of(
    reading: &Reading,
    starts: &[Option<usize>],
    new: &[(Kind, usize, Parent)],
    at: Parent,
) -> Option<(usize, Kind)> {
    match at {
        Parent::Before(i) => starts[i].map(|start| (start, reading.nodes[i].kind)),
        Parent::New(k) => Some((new[k].1, new[k].0)),
    }
}

/// The one comparison: whether the outline `after` is the outline `before` changed by `delta`
/// and by nothing else. Every element keeps its kind, destination and parent and moves with the
/// edit; its end moves only when the edit is in it or at its end. Every word keeps its style,
/// but for the delta's.
fn unchanged_but(before: &Reading, after: &Reading, delta: &Delta) -> bool {
    let range = &delta.range;
    // An element the rule moves into a new one (`Delta::adopt`).
    let adopted = |i: usize| {
        delta.adopt.as_ref().is_some_and(|(bytes, from, _)| {
            bytes.contains(&before.nodes[i].start) && before.nodes[i].parent == Some(*from)
        })
    };
    let gone = |mut at: Option<usize>| {
        while let Some(i) = at {
            if delta.gone.contains(&i) {
                return true;
            }
            if adopted(i) {
                return false;
            }
            at = before.nodes[i].parent;
        }
        false
    };
    // A line of stars alone that the pair makes from a blank line, or leaves blank, is its own.
    let own_before =
        |i: usize| matches!(&delta.own, Some(Own::Before(pair)) if own(before, i, pair));
    let own_after = |i: usize| matches!(&delta.own, Some(Own::After(pair)) if own(after, i, pair));
    // Each element before that stays: where it is after the edit. One that starts in the edited
    // bytes and is not the delta's cannot be placed: the rule does not act.
    let place_before = |i: usize| {
        let node = &before.nodes[i];
        if gone(Some(i)) || own_before(i) {
            return None;
        }
        let list = matches!(node.kind, Kind::Tag(TagEnd::List(_)));
        let block = !matches!(
            node.kind,
            Kind::Tag(TagEnd::Link | TagEnd::Image) | Kind::Code | Kind::Html | Kind::Break
        );
        let start = if list {
            Some(node.start)
        } else {
            delta.place(node.start, false, block)
        };
        // A list is where its items are: its ends are theirs.
        let free = list || (node.start <= range.start && node.reach >= range.start);
        let end = if free {
            Some(None)
        } else {
            delta.place(node.end, true, block).map(Some)
        };
        start.zip(end)
    };
    if (0..before.nodes.len())
        .any(|i| !gone(Some(i)) && !own_before(i) && place_before(i).is_none())
    {
        return false;
    }
    let parent_before = |i: usize| {
        if let Some((bytes, from, to)) = &delta.adopt
            && bytes.contains(&before.nodes[i].start)
            && parent_of(before, i) == Some(*from)
        {
            return Some(Parent::New(*to));
        }
        parent_of(before, i).map(Parent::Before)
    };
    let (mut expected, starts_before) = entries(before, &place_before, &parent_before, &delta.new);
    let place_after = |i: usize| {
        let node = &after.nodes[i];
        let list = matches!(node.kind, Kind::Tag(TagEnd::List(_)));
        let end = (!list).then_some(node.end);
        (!own_after(i)).then_some((node.start, end))
    };
    let parent_after = |i: usize| parent_of(after, i).map(Parent::Before);
    let (mut actual, starts_after) = entries(after, &place_after, &parent_after, &[]);
    // An end the rule may move is not compared.
    let mut free: HashMap<Entry, usize> = HashMap::new();
    for entry in expected.iter().filter(|entry| entry.1.is_none()) {
        *free.entry(entry.clone()).or_default() += 1;
    }
    for entry in &mut actual {
        let mut key = entry.clone();
        key.1 = None;
        if let Some(count) = free.get_mut(&key).filter(|count| **count > 0) {
            *count -= 1;
            entry.1 = None;
        }
    }
    expected.sort_unstable();
    actual.sort_unstable();
    // A word's parent, as the comparison names it: the words after the caret go into the new
    // item with the elements there (`Delta::adopt`).
    let word_before = |start: usize, parent: Option<usize>| {
        let parent = parent?;
        let at = match &delta.adopt {
            Some((bytes, from, to)) if bytes.contains(&start) && parent == *from => {
                Parent::New(*to)
            }
            _ => Parent::Before(parent),
        };
        key_of(before, &starts_before, &delta.new, at)
    };
    let word_after = |_: usize, parent: Option<usize>| {
        key_of(after, &starts_after, &[], Parent::Before(parent?))
    };
    expected == actual && words_but(before, after, delta, &word_before, &word_after)
}

/// A word as the comparison reads it: its bytes, its style and its parent's key.
type Word = (usize, usize, u8, Option<(usize, Kind)>);

/// Where a word is: its parent's key in its outline, from the word's start and its parent.
type WordParent<'a> = dyn Fn(usize, Option<usize>) -> Option<(usize, Kind)> + 'a;

/// Whether every word after is a word before, moved with the edit, with its style but for the
/// delta's (the words of a mark key gain or lose its style), and no word comes or goes but those
/// the edit takes away.
fn words_but(
    before: &Reading,
    after: &Reading,
    delta: &Delta,
    parent_before: &WordParent,
    parent_after: &WordParent,
) -> bool {
    let range = &delta.range;
    let mut cuts = vec![range.start, range.end];
    if let Some((kept, _)) = &delta.kept {
        cuts.extend([kept.start, kept.end]);
    }
    let mut expected = Vec::new();
    // The words the style goes on or comes off: none is no change the Reader shows (marks on
    // words it does not show, as in a second definition of one label).
    let mut styled = 0;
    // Where the words of the style are after the edit: the first's start, the last's end.
    let mut styled_words: Option<(usize, usize)> = None;
    let gone = &delta.words_gone;
    for &(start, end, style, parent) in &before.runs {
        let mut points: Vec<usize> = cuts
            .iter()
            .copied()
            .filter(|cut| start < *cut && *cut < end)
            .collect();
        points.sort_unstable();
        points.dedup();
        let mut from = start;
        for to in points.into_iter().chain([end]) {
            let place = |at, end| delta.place(at, end, false);
            let (a, b) = (place(from, false), place(to, true));
            if from < to && (a.is_none() || b.is_none()) && !(gone.start <= from && to <= gone.end)
            {
                // A word the rule takes away that is not its own.
                return false;
            }
            if from < to
                && let (Some(a), Some(b)) = (a, b)
            {
                let style = match &delta.style {
                    Some((words, flag, on)) if words.start <= from && to <= words.end => {
                        // Each word gains the style, or loses it: a word that has it already
                        // (or still would) is no change the Reader shows.
                        if (style & flag != 0) == *on {
                            return false;
                        }
                        styled += 1;
                        styled_words = Some(styled_words.map_or((a, b), |(first, _)| (first, b)));
                        style ^ flag
                    }
                    _ => style,
                };
                expected.push((a, b, style, parent_before(from, parent)));
            }
            from = to;
        }
    }
    let mut actual = Vec::new();
    for &(start, end, style, parent) in &after.runs {
        let parent = parent_after(start, parent);
        match &delta.own {
            Some(Own::After(pair)) if start < pair.end && pair.start < end => {
                if start < pair.start {
                    actual.push((start, pair.start, style, parent));
                }
                if pair.end < end {
                    actual.push((pair.end, end, style, parent));
                }
            }
            _ => actual.push((start, end, style, parent)),
        }
    }
    (delta.style.is_none() || styled > 0)
        && merged(expected) == merged(actual)
        && emphases_but(before, after, delta, styled_words)
}

/// Whether every emphasis, strong and strikethrough after is one before, moved with the edit,
/// but for the delta's: one new around exactly the words (`styled_words`), or that one gone.
fn emphases_but(
    before: &Reading,
    after: &Reading,
    delta: &Delta,
    styled_words: Option<(usize, usize)>,
) -> bool {
    let gone = &delta.words_gone;
    let mut expected = Vec::new();
    for &(style, start, end) in &before.emphases {
        match (
            delta.place(start, false, false),
            delta.place(end, true, false),
        ) {
            (Some(a), Some(b)) => expected.push((style, a, b)),
            _ if gone.start <= start && end <= gone.end => {}
            _ => return false,
        }
    }
    if let Some((_, flag, on)) = &delta.style {
        let Some((first, last)) = styled_words else {
            return false;
        };
        if *on {
            expected.push((*flag, first, last));
        } else if let Some(at) = expected.iter().position(|e| *e == (*flag, first, last)) {
            expected.remove(at);
        } else {
            return false;
        }
    }
    let mut actual: Vec<_> = after
        .emphases
        .iter()
        .copied()
        .filter(|(_, start, end)| {
            !matches!(&delta.own, Some(Own::After(pair)) if pair.start <= *start && *end <= pair.end)
        })
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    expected == actual
}

/// Words in order, the parts of one word with one style as one (the parse can split a word).
fn merged(mut runs: Vec<Word>) -> Vec<Word> {
    runs.sort_unstable();
    let mut out: Vec<Word> = Vec::with_capacity(runs.len());
    for run in runs {
        match out.last_mut() {
            Some(last) if last.1 == run.0 && last.2 == run.2 && last.3 == run.3 => last.1 = run.1,
            _ => out.push(run),
        }
    }
    out
}

#[cfg(test)]
mod tests;
