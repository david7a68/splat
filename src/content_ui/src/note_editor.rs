//! The note editor's model: one note's bytes, as a cache of the draft's words, and its mode (at
//! rest, or open with a selection and a seat). No GPUI: the kit's `NoteEditor` draws it. The
//! words, their revision and the typing history are the draft's ([`history`]): the model hands
//! each of the DM's edits to the draft (`Taken::Edited`) and follows the draft's writes by their
//! changes (`NoteModel::follow`).
//!
//! The note's bytes are the model. At rest the whole note is drawn by the Reader. Once open,
//! the editor draws the segments the selection touches (the seat) in a text area. The model
//! keeps the Markdown (`view`) separate from the text the input shows (`display`). Both
//! views share a selection and history. The mode holds the seat and selection. Only the
//! mode's one move function (`Mode::next`) writes it: the seat is the segments the selection
//! touches, except during one key action at the seat's edge, when it is wider (`widen`, then
//! `settle`). An edit changes only the bytes the view changed: nothing writes Markdown from a
//! tree. The words carry a revision; a value kept from one event to a later one is `Stamped`
//! and reads only while the words are the same, and a number from outside becomes a byte only
//! through `NoteModel::byte`.
//!
//! A segment is one leaf block's own lines (a paragraph, a heading, one list item's own lines,
//! a table, a code block with its fences, an HTML block or comment, a rule), or a run of blank
//! lines that lies in no leaf block (a line of quote marks is blank only inside a block quote:
//! the parse decides, not the characters). Lines that start nothing join the
//! segment before them.
//!
//! A list item keeps its mark while it is open: the Reader draws the mark (a bullet, a number, a
//! task's box) in its own column, and the seat starts at the item's words (`Segment::mark`), so
//! the words stay where the Reader draws them. The seat shows the mark as source only while the
//! selection reaches into it: a key at the words' start widens the seat by the mark first
//! (`widened`), and so does a key that acts from the line's start (`NoteModel::widen_by_mark`),
//! so Left there, Backspace, Home and the rest act on the mark's bytes as in a plain text area,
//! and the mark shows while the caret is in it.
//!
//! Line endings are not words: every way words enter the model (`NoteModel::new`,
//! `NoteModel::follow`, and what `NoteModel::take_view` takes from the text area, a paste with
//! them too) turns `\r\n` and a lone `\r` into `\n` ([`normalise_line_endings`]), so the
//! model's words never hold a `\r` and a line ending is one `\n`.
//!
//! Two offset types keep the two texts apart: a [`NoteByte`] is a byte of the whole note, a
//! [`SeatByte`] a byte of the seat's text (what the view holds). Only a [`Seat`] turns one into
//! the other.
use pulldown_cmark::{Event, HeadingLevel, Tag};
pub use splat_content::content::note_events as parse;
use std::ops::Range;

pub mod callout;
pub mod comments;
mod display;
pub use display::{CopiedNote, NotePaste};
pub mod folds;
pub mod history;
pub mod markdown_keys;
pub mod projection;
pub mod structure;
pub mod table;
use history::{Change, Edit, Exact, Joining, LinkEdit, Replacement};

/// The cells of a table row past `head` (its table's column count), which the parse leaves out
/// (GFM drops them) and the Reader draws: `row` is the row's line, from byte `start`. The row is
/// cut as the parse cuts it: one `|` may lead it, a cell ends at a `|` with no `\` right before
/// it or at the line's end, and the space after the row's last `|` is no cell. Space is a space
/// or a tab, as the parse reads it. Each range is a cell's words without the space around them,
/// in the bytes `start` counts. The one rule for those cells: the Reader draws them
/// (`kit::markdown::parse`), and the comment finder reads their marks (`comments`).
pub fn excess_cells(row: &str, start: usize, head: usize) -> Vec<Range<usize>> {
    table::excess(row, start, head)
}

/// Whether a link's destination is a web address the Reader follows (`https://` or `http://`,
/// as written). The one rule, for the Reader's links and for a pasted link.
pub fn web_link(destination: &str) -> bool {
    destination.starts_with("https://") || destination.starts_with("http://")
}

/// `text` with `\r\n` and every lone `\r` turned into `\n`: line endings are not words. The
/// one function that does it, for the model and for a session draft.
pub fn normalise_line_endings(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\r') {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Byte `at` of `text` in [`normalise_line_endings`]'s result: less one for each `\r\n`
/// before it (a byte between the `\r` and the `\n` goes to the line ending).
fn normalised_at(text: &str, at: usize) -> usize {
    let at = floor_boundary(text, at);
    at - text.as_bytes()[..at]
        .windows(2)
        .filter(|pair| pair == b"\r\n")
        .count()
        - usize::from(
            at > 0 && text.as_bytes()[at - 1] == b'\r' && text.as_bytes().get(at) == Some(&b'\n'),
        )
}

/// A byte of the whole note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteByte(usize);

impl NoteByte {
    /// Only the model makes a byte of the note, clipped to its words (`NoteModel::byte`).
    #[cfg(test)]
    const fn new(at: usize) -> Self {
        Self(at)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

/// A byte of the seat's text: what the view holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SeatByte(usize);

impl SeatByte {
    pub const fn new(at: usize) -> Self {
        Self(at)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

/// The selection in the note: where it was started and where the caret is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: NoteByte,
    pub head: NoteByte,
}

impl Selection {
    /// A caret at `at`, nothing selected (unclipped: outside the model, `NoteModel::caret`).
    #[cfg(test)]
    const fn caret(at: usize) -> Self {
        Self {
            anchor: NoteByte(at),
            head: NoteByte(at),
        }
    }

    /// The bytes `range`, the caret at its start when `reversed` (unclipped: outside the
    /// model, `NoteModel::select`).
    fn of(range: Range<usize>, reversed: bool) -> Self {
        let (start, end) = (range.start.min(range.end), range.start.max(range.end));
        let (anchor, head) = if reversed { (end, start) } else { (start, end) };
        Self {
            anchor: NoteByte(anchor),
            head: NoteByte(head),
        }
    }

    /// The selected bytes, start first.
    pub fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }

    /// Whether the caret is at the start of a selection that is not empty.
    pub fn reversed(self) -> bool {
        self.head < self.anchor
    }

    /// Clipped into `text`, each end on a character boundary (moved back).
    fn clipped(self, text: &str) -> Self {
        let clip = |at: NoteByte| NoteByte(floor_boundary(text, at.0));
        Self {
            anchor: clip(self.anchor),
            head: clip(self.head),
        }
    }
}

/// The selection in the seat's text, as the view holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ViewSelection {
    pub anchor: SeatByte,
    pub head: SeatByte,
}

impl ViewSelection {
    /// The bytes `range` of the seat's text, the caret at its start when `reversed`.
    pub fn of(range: Range<usize>, reversed: bool) -> Self {
        let selection = Selection::of(range, reversed);
        Self {
            anchor: SeatByte(selection.anchor.0),
            head: SeatByte(selection.head.0),
        }
    }

    /// The selected bytes, start first.
    pub fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }

    pub fn reversed(self) -> bool {
        self.head < self.anchor
    }
}

/// The bytes of the note the editor shows as source. Only it turns a [`SeatByte`] into a
/// [`NoteByte`] and back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Seat {
    /// Only an open table cell narrows the seat to part of a row.
    cell: Option<table::Cell>,
    start: NoteByte,
    end: NoteByte,
}

impl Seat {
    pub fn start(self) -> NoteByte {
        self.start
    }

    pub fn end(self) -> NoteByte {
        self.end
    }

    pub fn range(self) -> Range<usize> {
        self.start.0..self.end.0
    }

    /// The note's byte at the seat's byte `at`.
    pub fn note(self, at: SeatByte) -> NoteByte {
        NoteByte(self.start.0 + at.0.min(self.end.0 - self.start.0))
    }

    /// The seat's byte at the note's byte `at`, when it is in the seat.
    pub fn seat(self, at: NoteByte) -> Option<SeatByte> {
        (self.start <= at && at <= self.end).then(|| SeatByte(at.0 - self.start.0))
    }

    /// `selection` clipped to the seat, as the view holds it: each end outside the seat at the
    /// seat's edge on its side. A selection inside the seat is itself; during a hold
    /// (`Mode::Holding`) it is the hold's part in the seat.
    fn clip(self, selection: Selection) -> ViewSelection {
        let clip = |at: NoteByte| SeatByte(at.0.clamp(self.start.0, self.end.0) - self.start.0);
        ViewSelection {
            anchor: clip(selection.anchor),
            head: clip(selection.head),
        }
    }

    /// The note's selection at the seat's selection `view`.
    pub fn selection(self, view: ViewSelection) -> Selection {
        Selection {
            anchor: self.note(view.anchor),
            head: self.note(view.head),
        }
    }
}

/// A view's window on the note: the bytes it shows, from the start of its first segment to the
/// end of its last (`end`, the last byte a caret takes in it). One value, made only by
/// `NoteModel::window` from the words and the selection, and never kept: the start and the end
/// cannot be read apart from each other, and the selection is always inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Window {
    start: NoteByte,
    end: NoteByte,
}

impl Window {
    /// Its first byte: the view shows the note from here on.
    pub fn start(self) -> NoteByte {
        self.start
    }

    /// Its last byte: the view shows the note up to here.
    pub fn end(self) -> NoteByte {
        self.end
    }

    /// Whether byte `at` of the note is in it.
    pub fn holds(self, at: usize) -> bool {
        (self.start.0..=self.end.0).contains(&at)
    }

    /// Byte `at` brought into it.
    fn clip(self, at: usize) -> usize {
        at.clamp(self.start.0, self.end.0)
    }
}

/// What a segment is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// A run of blank lines: lines in no leaf block that hold only spaces and tabs, or only
    /// quote marks (`>`) when a block quote contains them.
    Blank,
    Paragraph,
    /// A heading, its level 1 to 6.
    Heading(u8),
    /// One list item's own lines.
    Item,
    Table,
    /// A code block with its fences.
    Code,
    /// An HTML block or a comment.
    Html,
    Rule,
    /// A block the caller manages (`Managed`): one segment, drawn as one line.
    Managed,
}

/// Where words from outside the text go (`NoteModel::insert_place`): `range` is replaced, and
/// `before` and `then` go around the words (a line break before the next heading).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertPlace {
    pub range: Range<usize>,
    pub before: &'static str,
    pub then: &'static str,
}

/// A line to show now and make with the first words typed there. Its anchor
/// is a byte of the unchanged note, never a position in a temporary copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreshLine {
    pub at: usize,
    pub before: &'static str,
    pub then: &'static str,
}

/// What a link would be part of where it is written (`NoteModel::link_context`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkContext {
    Prose,
    /// A table cell: a `|` in the link is written `\|`, or it would cut the cell.
    Table,
}

/// The edit and its match count, if any, plus matches skipped to keep the
/// original table cells and link destinations.
#[derive(Default)]
pub struct MatchEdits {
    pub made: Option<(Edit, usize)>,
    pub kept_cells: usize,
    pub kept_links: usize,
}

/// Apply a sorted set of matches within a cell or within the whole edit.
fn replaced_text(source: &str, span: Range<usize>, matches: &[Range<usize>], with: &str) -> String {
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

/// Which top-level blocks the caller manages: given a block quote's or an HTML block's source,
/// the words that name it (`Splat data`), or `None` for an ordinary block. A managed block is one
/// segment, so the caret opens it whole, and the Reader draws it as one muted line.
pub type Managed = fn(&str) -> Option<String>;

/// One segment: `text` is its bytes; the newline after them (when another segment follows)
/// separates it from the next and is in no segment's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: Range<usize>,
    pub kind: BlockKind,
    /// Start of the outer item's line, or this segment's own start outside a list.
    style_start: usize,
    /// A list item's mark: from its marker (`-`, `1.`) to its words, the spaces after the marker
    /// and a task's box among them. The Reader draws it in its own column, so an open seat of
    /// the item starts at its words while the selection does not reach into it (`derived`).
    /// An empty item ends at its mark, with or without a space. A mark before a different
    /// block on the same line (`- # heading`, `- > quote`) stays in source.
    pub mark: Option<Range<usize>>,
}

impl Segment {
    /// Where an open seat of it starts when the selection starts at `at`: at its words when it
    /// has a mark and `at` is not in the mark, else at its first byte.
    fn seat_start(&self, at: usize) -> usize {
        match &self.mark {
            Some(mark) if at >= mark.end => mark.end,
            Some(_) | None => self.text.start,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a source was split into segments on this thread (a test reads it: a quiet
/// frame splits nothing).
#[cfg(any(test, feature = "test-support"))]
pub fn splits() -> usize {
    SPLITS.get()
}

/// Where segments start, in order: it only grows at its end, so no start is put in the middle
/// and the split stays linear in its source.
struct Starts(Vec<(usize, BlockKind)>);

impl Starts {
    fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
    }

    /// A start after the last one. The first is byte 0: a source whose first block starts later
    /// begins with a paragraph's start (the lines before it start nothing). A start at or before
    /// the last is part of the last one's segment.
    fn push(&mut self, start: usize, kind: BlockKind) {
        if self.0.is_empty() && start != 0 {
            self.0.push((0, BlockKind::Paragraph));
        }
        if self.0.last().is_none_or(|(last, _)| *last < start) {
            self.0.push((start, kind));
        }
    }
}

/// A source's segments, and where each task box (`[ ]`, `[x]`) is.
struct Split {
    segments: Vec<Segment>,
    tasks: Vec<usize>,
    references: bool,
}

/// The mark of the list item whose marker is at byte `marker` (`Segment::mark`), from the first
/// event in the item after its task box (`first`, at bytes `at`): its words start on the
/// marker's line, after a space or a tab unless the item is empty, and only indentation and
/// quote marks lie before the marker (a second item on the line has none).
fn item_mark(
    source: &str,
    marker: usize,
    first: &Event<'_>,
    at: &Range<usize>,
) -> Option<Range<usize>> {
    use pulldown_cmark::TagEnd;
    let line_end = source[marker..]
        .find('\n')
        .map_or(source.len(), |newline| marker + newline);
    let words = match first {
        // An empty item: its words would start at its line's end.
        Event::End(TagEnd::Item) => line_end,
        Event::Start(
            Tag::Paragraph | Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. },
        )
        | Event::Text(_)
        | Event::Code(_)
        | Event::InlineHtml(_)
        | Event::InlineMath(_)
        | Event::FootnoteReference(_) => at.start,
        _ => return None,
    };
    let line_start = source[..marker]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let alone = source[line_start..marker]
        .chars()
        .all(|c| matches!(c, ' ' | '\t' | '>'));
    let separated = source[..words].ends_with([' ', '\t']);
    (alone
        && marker < words
        && words <= line_end
        && (separated || matches!(first, Event::End(TagEnd::Item))))
    .then_some(marker..words)
}

fn split(source: &str, managed: Option<Managed>) -> Split {
    #[cfg(any(test, feature = "test-support"))]
    SPLITS.with(|splits| splits.set(splits.get() + 1));
    // Each leaf block's first byte and kind; the leaf blocks' ranges, which hold every line in
    // them (a table's, a code block's or an HTML block's blank lines, a paragraph's lazy line
    // are their own); and the block quotes' ranges, in source order.
    let mut leaves: Vec<(usize, BlockKind)> = Vec::new();
    let mut holders: Vec<Range<usize>> = Vec::new();
    let mut quotes: Vec<Range<usize>> = Vec::new();
    let mut tasks = Vec::new();
    // A managed block's end: the events inside it start no segment.
    let mut skip_to = 0;
    // How deep in block quotes the event is: only a top-level block can be managed.
    let mut depth = 0_usize;
    // The items' marks, in source order, and the item whose first event decides its mark: its
    // marker's byte.
    let mut marks: Vec<Range<usize>> = Vec::new();
    let mut outer_items: Vec<Range<usize>> = Vec::new();
    let mut item: Option<usize> = None;
    let events = parse(source);
    let references = events.reference_definitions().iter().next().is_some();
    for (event, range) in events {
        if range.start < skip_to {
            continue;
        }
        if let Some(marker) = item
            && !matches!(event, Event::TaskListMarker(_))
        {
            item = None;
            marks.extend(item_mark(source, marker, &event, &range));
        }
        if matches!(event, Event::Start(Tag::Item)) {
            item = Some(range.start);
            if outer_items
                .last()
                .is_none_or(|outer| range.start >= outer.end)
            {
                let line = source[..range.start].rfind('\n').map_or(0, |n| n + 1);
                outer_items.push(line..range.end);
            }
        }
        let top = depth == 0;
        match event {
            Event::Start(Tag::BlockQuote(_)) => depth += 1,
            Event::End(pulldown_cmark::TagEnd::BlockQuote(_)) => depth = depth.saturating_sub(1),
            _ => {}
        }
        if top
            && matches!(event, Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock))
            && managed.is_some_and(|managed| managed(&source[range.clone()]).is_some())
        {
            holders.push(range.clone());
            leaves.push((range.start, BlockKind::Managed));
            skip_to = range.end;
            depth = 0;
            continue;
        }
        let kind = match event {
            Event::Start(Tag::BlockQuote(_)) => {
                quotes.push(range);
                continue;
            }
            Event::Start(Tag::Paragraph) => BlockKind::Paragraph,
            Event::Start(Tag::Heading { level, .. }) => BlockKind::Heading(heading_level(level)),
            Event::Start(Tag::Item) => BlockKind::Item,
            Event::Start(Tag::Table(_)) => BlockKind::Table,
            Event::Start(Tag::CodeBlock(_)) => BlockKind::Code,
            Event::Start(Tag::HtmlBlock) => BlockKind::Html,
            Event::Rule => BlockKind::Rule,
            Event::TaskListMarker(_) => {
                tasks.push(range.start);
                continue;
            }
            _ => continue,
        };
        match kind {
            BlockKind::Table
            | BlockKind::Code
            | BlockKind::Html
            | BlockKind::Paragraph
            | BlockKind::Heading(_) => holders.push(range.clone()),
            // An item is no leaf (a tight item's lines are its own, and hold no blank line); a
            // rule is one line that is never blank; a blank run is not a parsed block.
            // A managed block was taken whole above.
            BlockKind::Item | BlockKind::Rule | BlockKind::Blank | BlockKind::Managed => {}
        }
        leaves.push((range.start, kind));
    }
    // Where each segment starts: 0, each leaf's line, each free blank run's first line, and
    // the line after such a run. Two ordered streams, merged in one pass.
    let mut lines = vec![0];
    lines.extend(source.match_indices('\n').map(|(at, _)| at + 1));
    // Each leaf's line start, in order (the parser gives the leaves in source order). A second
    // leaf on one line (a loose item's paragraph, a heading in an item) is part of the first
    // one's segment.
    let mut leaf_starts: Vec<(usize, BlockKind)> = Vec::with_capacity(leaves.len());
    let mut line = 0;
    for (at, kind) in leaves {
        if at < lines[line] {
            line = lines.partition_point(|start| *start <= at) - 1;
        }
        while line + 1 < lines.len() && lines[line + 1] <= at {
            line += 1;
        }
        if leaf_starts
            .last()
            .is_none_or(|(last, _)| *last != lines[line])
        {
            leaf_starts.push((lines[line], kind));
        }
    }
    let mut runs: Vec<(usize, BlockKind)> = Vec::new();
    let mut holder = holders.iter().peekable();
    // The quotes that start on the line or before it, and the furthest end among them: a quote
    // contains the line when that end reaches the line's end (quotes come in start order).
    let mut quote = quotes.iter().peekable();
    let mut quoted_to = 0;
    let mut in_run = false;
    for (n, &start) in lines.iter().enumerate() {
        let end = lines.get(n + 1).map_or(source.len(), |next| next - 1);
        while holder.peek().is_some_and(|block| block.end <= start) {
            holder.next();
        }
        while let Some(block) = quote.next_if(|block| block.start <= end) {
            quoted_to = quoted_to.max(block.end);
        }
        // A leaf block that starts on the line or goes on through it holds it.
        let held = holder
            .peek()
            .is_some_and(|block| block.start <= end && start < block.end);
        // The parse decides, not the characters alone: a line in no leaf block is blank when it
        // holds only spaces and tabs, or when it holds quote marks too and a block quote
        // contains it (`>` alone is the blank line between two of the quote's blocks). A `>`
        // that a quote does not contain is a word.
        let text = &source[start..end];
        let spaces = text.chars().all(|c| matches!(c, ' ' | '\t'));
        let marks = text.chars().all(|c| matches!(c, ' ' | '\t' | '>'));
        let blank = !held && (spaces || (marks && quoted_to >= end));
        if blank && !in_run {
            runs.push((start, BlockKind::Blank));
        } else if !blank && in_run {
            // A line after a blank run that starts no block: still not the run's.
            runs.push((start, BlockKind::Paragraph));
        }
        in_run = blank;
    }
    let mut starts = Starts::with_capacity(leaf_starts.len() + runs.len() + 1);
    let mut runs = runs.into_iter().peekable();
    for (start, kind) in leaf_starts {
        while let Some((at, run)) = runs.next_if(|run| run.0 < start) {
            starts.push(at, run);
        }
        // A leaf on the line after a run: the leaf's kind.
        runs.next_if(|run| run.0 == start);
        starts.push(start, kind);
    }
    for (start, kind) in runs {
        starts.push(start, kind);
    }
    if starts.0.is_empty() {
        starts.push(0, BlockKind::Paragraph);
    }
    let Starts(starts) = starts;
    // Each item segment takes the mark on its first line: marks come in source order.
    let mut marks = marks.into_iter().peekable();
    let mut outer_items = outer_items.into_iter().peekable();
    let segments = starts
        .iter()
        .enumerate()
        .map(|(n, (start, kind))| {
            // The next segment starts after a line ending, the separator, in no segment's text.
            let text = *start..starts.get(n + 1).map_or(source.len(), |next| next.0 - 1);
            while marks.next_if(|mark| mark.start < text.start).is_some() {}
            let first_line = source[text.clone()]
                .find('\n')
                .map_or(text.end, |newline| text.start + newline);
            let mark = match kind {
                BlockKind::Item => marks.next_if(|mark| mark.end <= first_line),
                _ => None,
            };
            while outer_items.next_if(|item| item.end <= *start).is_some() {}
            let style_start = outer_items
                .peek()
                .filter(|item| item.contains(start))
                .map_or(*start, |item| item.start);
            Segment {
                text,
                kind: *kind,
                mark,
                style_start,
            }
        })
        .collect();
    Split {
        segments,
        tasks,
        references,
    }
}

/// The source's segments, in order. Every caret position `0..=len` belongs to exactly one:
/// the last segment that starts at or before it. Each starts at a line start; the segments'
/// texts joined by `\n` give the source again. An empty source is one empty segment.
pub fn segments(source: &str) -> Vec<Segment> {
    split(source, None).segments
}

/// `segments`, with the blocks the caller manages each one segment (`Managed`).
pub fn segments_with(source: &str, managed: Option<Managed>) -> Vec<Segment> {
    split(source, managed).segments
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The index of the segment that holds caret position `at`.
fn owner(segments: &[Segment], at: usize) -> usize {
    segments
        .partition_point(|segment| segment.text.start <= at)
        .saturating_sub(1)
}

/// The seat of a selection: the bytes of the segments it touches, from the first one's words
/// when it is a list item and the selection does not reach into its mark (`Segment::mark`).
fn derived(segments: &[Segment], selection: Selection) -> Seat {
    let range = selection.range();
    Seat {
        cell: None,
        start: NoteByte(segments[owner(segments, range.start)].seat_start(range.start)),
        end: NoteByte(segments[owner(segments, range.end)].text.end),
    }
}

/// The seat of `selection` in `source`: the bytes of the segments it touches.
pub fn seat(source: &str, selection: Selection) -> Seat {
    derived(&segments(source), selection.clipped(source))
}

/// The seat with the next segment toward `toward`, if one lies there (not outside the window's
/// segments, `window`: the indices of its first and last). Toward the start, a seat that does
/// not show its first item's mark takes that mark first.
fn widened(
    segments: &[Segment],
    seat: Seat,
    toward: Toward,
    window: (usize, usize),
) -> Option<Seat> {
    // Cell input escapes pipes. Its seat must never include a table separator.
    if seat.cell.is_some() {
        return None;
    }
    match toward {
        Toward::Start => {
            let first = owner(segments, seat.start.0);
            if segments[first].text.start < seat.start.0 {
                return Some(Seat {
                    start: NoteByte(segments[first].text.start),
                    ..seat
                });
            }
            (first > window.0 && segments[first].text.start == seat.start.0).then(|| Seat {
                start: NoteByte(segments[first - 1].text.start),
                ..seat
            })
        }
        Toward::End => {
            let last = owner(segments, seat.end.0);
            (last < window.1 && segments[last].text.end == seat.end.0).then(|| Seat {
                end: NoteByte(segments[last + 1].text.end),
                ..seat
            })
        }
    }
}

/// Which way the seat widens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toward {
    /// By the segment before it.
    Start,
    /// By the segment after it.
    End,
}

/// The editor's mode. It starts at rest and, once open, never goes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Nothing is open: the whole note is drawn and no text area is shown.
    AtRest,
    /// The seat is shown as source, the selection in it.
    Open { selection: Selection, seat: Seat },
    /// The left button is held over a drag: the selection runs where the pointer took it, and
    /// the seat stays the one the note had when the hold started (`None`: the note was at rest),
    /// so no block opens or closes under the pointer. The view shows the selection's part in
    /// the seat (`Seat::clip`); the Reader shows the rest (`NoteModel::drawn_selection`). Only
    /// `ModeMove::Hold` keeps it: every other move ends it.
    Holding {
        selection: Selection,
        seat: Option<Seat>,
    },
}

/// A move of the mode (`Mode::next`).
#[derive(Clone, Copy, Debug)]
enum ModeMove {
    /// Open, or stay open, with this selection; the seat is derived from it.
    Open(Selection),
    /// When open, this selection, the seat derived from it; at rest, stay at rest.
    Place(Selection),
    /// An edit or caret move inside the seat: this selection and its seat as the input holds it.
    Track(Selection, Seat),
    Widen(Toward),
    /// The seat becomes the derived one.
    Settle,
    /// Hold this selection: the seat stays as it is (`Mode::Holding`).
    Hold(Selection),
}

impl Mode {
    /// The one function for the mode's moves. `window` is the indices of the window's first
    /// and last segments: the seat never widens past them. `gap` is the place of a part with no
    /// line (`PartAt::Empty`): a caret there has a seat of no bytes at that place, never the
    /// next block's.
    fn next(
        self,
        to: ModeMove,
        segments: &[Segment],
        window: (usize, usize),
        gap: Option<NoteByte>,
    ) -> Mode {
        let seat_of = |selection: Selection| match gap {
            Some(at) if selection.range() == (at.0..at.0) => Seat {
                start: at,
                end: at,
                cell: None,
            },
            _ => derived(segments, selection),
        };
        let open = |selection: Selection| Mode::Open {
            selection,
            seat: seat_of(selection),
        };
        match (self, to) {
            (Mode::AtRest | Mode::Holding { seat: None, .. }, ModeMove::Hold(selection)) => {
                Mode::Holding {
                    selection,
                    seat: None,
                }
            }
            (
                Mode::Open { seat, .. }
                | Mode::Holding {
                    seat: Some(seat), ..
                },
                ModeMove::Hold(selection),
            ) => Mode::Holding {
                selection,
                seat: Some(seat),
            },
            // Every other move ends a hold: it acts on the note open at the hold's selection, in
            // the seat it held (the derived one when it held none).
            (Mode::Holding { selection, seat }, to) => Mode::Open {
                selection,
                seat: seat.unwrap_or_else(|| seat_of(selection)),
            }
            .next(to, segments, window, gap),
            (_, ModeMove::Open(selection)) => open(selection),
            (Mode::AtRest, _) => Mode::AtRest,
            (Mode::Open { .. }, ModeMove::Place(selection)) => open(selection),
            (Mode::Open { .. }, ModeMove::Track(selection, seat)) => Mode::Open { selection, seat },
            (Mode::Open { selection, seat }, ModeMove::Widen(toward)) => Mode::Open {
                selection,
                seat: widened(segments, seat, toward, window).unwrap_or(seat),
            },
            (Mode::Open { selection, .. }, ModeMove::Settle) => open(selection),
        }
    }
}

/// What the view must show: the seat's text and the selection in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub selection: ViewSelection,
}

/// What `take_view` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The view holds what the model holds (or nothing is open): nothing changed.
    Same,
    /// Only the selection changed.
    Moved,
    /// The words changed: the DM's edit, in bytes of these words, for the draft to take
    /// (`history::Versions::edit`).
    Edited(Edit),
}

/// How the model follows the draft's words (`NoteModel::follow`).
#[derive(Clone, Copy, Debug)]
pub enum Follow<'a> {
    /// The changes from the words it holds to the new ones, each with the selection it states:
    /// the selection moves through each change (`Change::kept`) or takes the stated one.
    Changes(&'a [(Change, Option<history::Placement>)]),
    /// No way from the words it holds: the selection is clipped into the new words.
    Whole,
}

/// The longest common prefix and suffix of `old` and `new` that do not overlap, each on a
/// character boundary of both, the prefix no longer than `most`.
fn common(old: &str, new: &str, most: usize) -> (usize, usize) {
    let shortest = old.len().min(new.len());
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count()
        .min(most);
    while !(old.is_char_boundary(prefix) && new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(shortest - prefix);
    while !(old.is_char_boundary(old.len() - suffix) && new.is_char_boundary(new.len() - suffix)) {
        suffix -= 1;
    }
    (prefix, suffix)
}

/// The largest character boundary of `text` at or before `at` (clipped to its length).
pub fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The bytes `range` of `text`, each end floored to a character boundary and clipped to its
/// length: the one way the editor slices a text by numbers, so no slice panics.
pub fn slice(text: &str, range: Range<usize>) -> &str {
    let end = floor_boundary(text, range.end);
    &text[floor_boundary(text, range.start).min(end)..end]
}

/// How many times the note's words changed, and in which load of them: anything kept from one
/// event to a later one carries it (`Stamped`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Revision(u64);

/// A value kept across events (a press's byte, a column), good only for the words it was taken
/// from: `NoteModel::read` gives it while the revision is the same, and `None` after any change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamped<T> {
    value: T,
    revision: Revision,
}

impl<T> Stamped<T> {
    /// Another value kept for the same words.
    pub fn map<U>(self, map: impl FnOnce(T) -> U) -> Stamped<U> {
        Stamped {
            value: map(self.value),
            revision: self.revision,
        }
    }
}

/// How a view that shows a part of the note finds it in the words and follows them
/// (`NoteModel::with_part`). The caller's words, given once when the model is made: the model
/// knows no heading of its own. Each kind has its own window (`NoteModel::window`) and its own
/// rule for a selection that other words moved (`NoteModel::follow`); no rule is shared.
#[derive(Clone)]
pub enum PartRule {
    /// The Notes panel's: from the byte the function finds to the note's end. The window starts
    /// at the part, or at the caret's block when that is higher, and ends at the note's end; a
    /// selection a change states is always taken, so Undo above the part shows its block.
    ToTheEnd(fn(&str) -> usize),
    /// A section tile's: the bytes the function finds (the words under one heading, up to the
    /// next heading of its level or higher), bounded at both ends. A selection that other words
    /// moved (a reload, another view's step) is clipped into the part as the words now give it;
    /// only an edit made in this view takes the window past the part, to the caret's block, which
    /// it keeps until the caret leaves it.
    Bounded(Bounds),
}

/// A section tile's rule ([`PartRule::Bounded`]): the part's bytes in the words given.
pub type Bounds = std::rc::Rc<dyn Fn(&str) -> Range<usize>>;

impl PartRule {
    /// The part's bytes in `words`.
    fn find(&self, words: &str) -> Range<usize> {
        match self {
            Self::ToTheEnd(start) => start(words)..words.len(),
            Self::Bounded(rule) => rule(words),
        }
    }
}

/// A view that shows a part of the note: its rule, and where the rule puts the part in the words
/// now (`PartAt`). Found again from the words whenever they change (`resplit`), as the segments
/// are: never moved through a change, so it cannot go stale.
#[derive(Clone)]
struct Part {
    rule: PartRule,
    at: PartAt,
}

/// Where a part is in the words now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartAt {
    /// From the start of its first segment to the end of its last.
    Blocks { start: usize, end: usize },
    /// A bounded part with no line: its heading is followed at once by the next heading (or the
    /// note ends on its heading's line). `at` is the place between the two, the next block's
    /// start. It has no block, so its window is that one place: a caret there has a seat of no
    /// bytes (`Mode::next`), and the words typed in it are a new line of the part before the
    /// next heading (`take_view`). Only this view's own edit keeps a block outside the part.
    Empty { at: usize },
}

impl PartAt {
    /// Its first and last byte (one place for an empty part).
    fn bounds(self) -> (usize, usize) {
        match self {
            Self::Blocks { start, end } => (start, end),
            Self::Empty { at } => (at, at),
        }
    }
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// One note in the editor. Each move is one method; after each, `view` says what the view
/// must show.
#[derive(Clone, Debug)]
pub struct NoteModel {
    source: String,
    presentation: display::Presentation,
    /// A formatting key at a caret belongs to this view until its next input or move.
    pending_style: display::PendingStyle,
    segments: Vec<Segment>,
    tasks: Vec<usize>,
    /// A reference link can take its definition from outside the active block.
    references: bool,
    mode: Mode,
    /// The part of the note this view shows, if it shows one (`with_part`); else the view shows
    /// the whole note. Where the window starts and ends is not kept: `window` reads it from the
    /// words and the selection.
    part: Option<Part>,
    revision: Revision,
    /// The last change of the words, and the revision it made (`carry`).
    last_change: Option<(Revision, Change)>,
    /// What came since the last edit: the next edit is a step of its own after a move or other
    /// words (`Joining`).
    since: Since,
    /// The blocks the caller manages (`Managed`), each one segment.
    managed: Option<Managed>,
}

/// What came since a view's last edit (`NoteModel::since`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Since {
    /// Nothing: the next edit may join the last.
    #[default]
    Edit,
    /// The caret moved, or other words came.
    Move,
    /// The DM placed a caret at the typing position of a displayed row.
    TypingPosition,
    /// An empty row that needs line breaks with its first insertion.
    FreshLine(FreshLine),
}

impl NoteModel {
    /// `source`, at rest, no history.
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let source = match normalise_line_endings(&source) {
            std::borrow::Cow::Borrowed(_) => source,
            std::borrow::Cow::Owned(normal) => normal,
        };
        let Split {
            segments,
            tasks,
            references,
        } = split(&source, None);
        Self {
            source,
            presentation: display::Presentation::default(),
            pending_style: display::PendingStyle::default(),
            segments,
            tasks,
            references,
            mode: Mode::AtRest,
            part: None,
            revision: Revision::default(),
            last_change: None,
            since: Since::Edit,
            managed: None,
        }
    }

    /// The model of a view that shows the note's part (the Notes panel, a section tile): `rule`
    /// finds it in the words, each time they change. The window starts there, or higher while
    /// the selection is higher, and ends there, or lower while the selection is lower
    /// (`window`).
    #[must_use]
    pub fn with_part(mut self, rule: PartRule) -> Self {
        self.part = Some(Part {
            rule,
            at: PartAt::Blocks { start: 0, end: 0 },
        });
        self.find_part();
        self
    }

    /// The part in the words now, by the view's rule: from the start of the segment that holds
    /// the rule's first byte to the end of the segment that holds its last caret byte (the line
    /// ending before a heading that ends the part is in no segment). Never shorter than its
    /// first segment, except a bounded part with no line (`PartAt::Empty`): an empty range
    /// before the next block, or on the line of a heading that ends the note.
    fn find_part(&mut self) {
        let Some(part) = &mut self.part else {
            return;
        };
        let range = part.rule.find(&self.source);
        let len = self.source.len();
        let own_line = range.start >= len && self.source.ends_with('\n');
        if let PartRule::Bounded(_) = part.rule
            && range.is_empty()
            && !own_line
        {
            part.at = PartAt::Empty {
                at: floor_boundary(&self.source, range.start.min(len)),
            };
            return;
        }
        let start = floor_boundary(&self.source, range.start);
        let last = if range.end >= len {
            len
        } else {
            floor_boundary(&self.source, range.end.saturating_sub(1).max(start))
        };
        let first = owner(&self.segments, start);
        let last = owner(&self.segments, last).max(first);
        part.at = PartAt::Blocks {
            start: self.segments[first].text.start,
            end: self.segments[last].text.end,
        };
    }

    /// The place of an unwritten line, or a part with no line (`PartAt::Empty`).
    fn gap(&self) -> Option<FreshLine> {
        if let Some(line) = self.fresh_line() {
            return Some(line);
        }
        match self.part {
            Some(Part {
                at: PartAt::Empty { at },
                ..
            }) => Some(FreshLine {
                at,
                before: if at > 0 && !self.source[..at].ends_with('\n') {
                    "\n"
                } else {
                    ""
                },
                then: if at < self.source.len() { "\n" } else { "" },
            }),
            Some(Part {
                at: PartAt::Blocks { .. },
                ..
            })
            | None => None,
        }
    }

    /// The note's bytes.
    pub fn source(&self) -> &str {
        &self.source
    }

    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The selection, once open.
    pub fn selection(&self) -> Option<Selection> {
        match self.mode {
            Mode::AtRest => None,
            Mode::Open { selection, .. } | Mode::Holding { selection, .. } => Some(selection),
        }
    }

    /// The bytes a press at `at` reads a word or a line in, as a text area reads them in its own
    /// text: the open seat's when `at` is in it (the text the text area holds), else the segment
    /// a caret at `at` opens (a drawn block's own source, which the click opens). So a double
    /// press at a block's end never takes the blank line after it.
    pub fn press_text(&self, at: NoteByte) -> std::ops::Range<usize> {
        match self.seat() {
            Some(seat) if seat.start <= at && at <= seat.end => seat.range(),
            Some(_) | None => self.segments[owner(&self.segments, at.0)].text.clone(),
        }
    }

    /// The seat, once open; during a hold, the one it holds (`None`: the note was at rest).
    pub fn seat(&self) -> Option<Seat> {
        match self.mode {
            Mode::AtRest | Mode::Holding { seat: None, .. } => None,
            Mode::Open { seat, .. }
            | Mode::Holding {
                seat: Some(seat), ..
            } => Some(seat),
        }
    }

    /// Whether the left button holds a drag's selection (`Mode::Holding`).
    pub fn holding(&self) -> bool {
        match self.mode {
            Mode::AtRest | Mode::Open { .. } => false,
            Mode::Holding { .. } => true,
        }
    }

    /// The selected bytes the Reader shows on its drawn rows: during a hold, the selection
    /// less the seat (the text area shows that part); else none, as the selection is inside the
    /// seat. At most two ranges, one each side of the seat.
    pub fn drawn_selection(&self) -> Vec<Range<usize>> {
        let (selection, seat) = match self.mode {
            Mode::AtRest | Mode::Open { .. } => return Vec::new(),
            Mode::Holding { selection, seat } => (selection.range(), seat),
        };
        let Some(seat) = seat else {
            return vec![selection]
                .into_iter()
                .filter(|r| !r.is_empty())
                .collect();
        };
        let seat = seat.range();
        [
            selection.start..selection.end.min(seat.start),
            selection.start.max(seat.end)..selection.end,
        ]
        .into_iter()
        .filter(|range| range.start < range.end)
        .collect()
    }

    #[cfg(test)]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Up and Down cross closed managed data in one step. A click, a selection
    /// and source mode can still enter the block, as can a move inside it.
    pub fn past_managed(&self, from: NoteByte, head: NoteByte) -> NoteByte {
        if self.managed.is_none() || self.is_source() || from == head {
            return head;
        }
        let mut target = owner(&self.segments, head.0);
        if self.segments[target].kind != BlockKind::Managed
            || target == owner(&self.segments, from.0)
        {
            return head;
        }
        let down = head.0 > from.0;
        loop {
            let next = if down {
                target.checked_add(1)
            } else {
                target.checked_sub(1)
            };
            let Some((i, segment)) = next.and_then(|i| Some((i, self.segments.get(i)?))) else {
                return from;
            };
            target = i;
            if segment.kind != BlockKind::Managed {
                let at = if down {
                    segment.mark.as_ref().map_or(segment.text.start, |m| m.end)
                } else {
                    segment.text.end
                };
                return if self.window().holds(at) {
                    self.byte(at)
                } else {
                    from
                };
            }
        }
    }

    /// The kind of block the seat is, when it is exactly one segment (an item's from its
    /// words, or with its mark).
    pub fn seat_kind(&self) -> Option<BlockKind> {
        let seat = self.seat()?;
        let segment = &self.segments[owner(&self.segments, seat.start.0)];
        let starts = seat.start.0 == segment.text.start
            || segment
                .mark
                .as_ref()
                .is_some_and(|mark| mark.end == seat.start.0);
        (starts && segment.text.end == seat.end.0).then_some(segment.kind)
    }

    /// The first typing position on a source line. A list item's first line starts after
    /// its mark for ordinary navigation.
    pub fn line_words_start(&self, line_start: usize) -> usize {
        let segment = &self.segments[owner(&self.segments, line_start)];
        segment
            .mark
            .as_ref()
            .filter(|_| segment.text.start == line_start)
            .map_or(line_start, |mark| mark.end)
    }

    /// What the view must show, once open.
    /// During a hold, the seat it holds, the hold's part in it (`Seat::clip`). It reads the seat
    /// through [`NoteModel::seat`] and matches no mode of its own, so a view shows a block only
    /// while there is a seat.
    pub fn view(&self) -> Option<View<'_>> {
        let seat = self.seat()?;
        let selection = self.selection()?;
        Some(View {
            text: &self.source[seat.range()],
            selection: seat.clip(selection),
        })
    }

    /// The source to style and the byte where the visible words start. A nested item's
    /// indentation can mean code without its parent. A cell is edited on its own.
    pub fn style_source(&self) -> (&str, usize) {
        let Some(seat) = self.seat() else {
            return ("", 0);
        };
        if matches!(self.since, Since::FreshLine(_)) {
            return ("", 0);
        }
        let range = seat.range();
        let start = if seat.cell.is_some() {
            range.start
        } else {
            self.segments[owner(&self.segments, range.start)].style_start
        };
        (&self.source[start..range.end], range.start - start)
    }

    /// The words changed: the segments follow, and the revision moves, so nothing kept from
    /// before reads any more.
    fn resplit(&mut self) {
        self.cancel_style();
        self.presentation.invalidate();
        debug_assert!(!self.source.contains('\r'), "the model’s words hold no \\r");
        let Split {
            segments,
            tasks,
            references,
        } = split(&self.source, self.managed);
        self.segments = segments;
        self.tasks = tasks;
        self.references = references;
        self.find_part();
        self.revision.0 += 1;
    }

    /// The blocks the caller manages (`Managed`). A change splits the words again; the
    /// selection stays, and the seat becomes the segments it touches.
    pub fn set_managed(&mut self, managed: Option<Managed>) {
        let same = match (self.managed, managed) {
            (Some(was), Some(now)) => std::ptr::fn_addr_eq(was, now),
            (was, now) => was.is_none() && now.is_none(),
        };
        if same {
            return;
        }
        self.managed = managed;
        self.resplit();
        // Open, the seat becomes the segments the selection touches (a hold ends); at rest
        // nothing opens.
        self.go(ModeMove::Settle);
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// Keep `value` for a later event, stamped with the words it was taken from.
    pub fn stamp<T>(&self, value: T) -> Stamped<T> {
        Stamped {
            value,
            revision: self.revision,
        }
    }

    /// A kept value, while the words are the ones it was taken from.
    pub fn read<'a, T>(&self, kept: &'a Stamped<T>) -> Option<&'a T> {
        (kept.revision == self.revision).then_some(&kept.value)
    }

    /// What a link written at byte `at` would be part of: `None` where no link goes (a code block
    /// or a code span, an HTML block, a `%%` comment, the front matter, a block the caller
    /// manages); `Table` in a table, where a link's `|` must be written `\|`; else `Prose`.
    /// O(the words), for an act, never a frame.
    pub fn link_context(&self, at: usize) -> Option<LinkContext> {
        let at = floor_boundary(&self.source, at.min(self.source.len()));
        let in_front = self.source.starts_with("---\n")
            && self.source[4..]
                .find("\n---")
                .is_none_or(|end| at <= 4 + end + 4);
        // A comment with no closing `%%` runs on to the end of the words, the end too.
        let in_comment = |c: &Range<usize>| {
            let open = c.len() < 4 || !self.source[c.clone()].ends_with("%%");
            c.start < at && (at < c.end || (open && at == c.end))
        };
        if in_front || comments::comments(&self.source).iter().any(in_comment) {
            return None;
        }
        let segment = &self.segments[owner(&self.segments, at)];
        let context = match segment.kind {
            BlockKind::Code | BlockKind::Html | BlockKind::Managed => return None,
            BlockKind::Table => LinkContext::Table,
            _ => LinkContext::Prose,
        };
        let text = &self.source[segment.text.clone()];
        let inside = at - segment.text.start;
        let in_code = parse(text).any(|(event, range)| {
            matches!(event, Event::Code(_) | Event::InlineHtml(_))
                && range.start < inside
                && inside < range.end
        });
        (!in_code).then_some(context)
    }

    /// Check the whole replacement before the picker creates a file.
    pub fn link_context_for(&self, range: &Range<usize>) -> Option<LinkContext> {
        self.can_pick(range)
            .then(|| self.link_context(range.start))
            .flatten()
    }

    /// Where words the DM adds from outside the text (a link, an image) go: over the selection,
    /// else at the end of what this view shows (`window`: the whole note, or a section tile's
    /// part), never in another part of the note. A drop has its own position.
    pub fn insert_place(&self) -> InsertPlace {
        let range = self.selection().map_or_else(
            || {
                let at = self.window().end().0;
                at..at
            },
            Selection::range,
        );
        self.insertion(range)
    }

    /// A drop inserts at the pointer, even when other words are selected.
    pub fn drop_place(&self, at: NoteByte) -> InsertPlace {
        let at = self.byte(at.get()).get();
        self.insertion(at..at)
    }

    fn insertion(&self, range: Range<usize>) -> InsertPlace {
        let (before, then) = match self.gap() {
            Some(line) if range == (line.at..line.at) => (line.before, line.then),
            _ => ("", ""),
        };
        InsertPlace {
            range,
            before,
            then,
        }
    }

    /// What parts two things written one after the other at byte `at` (the embeds of one
    /// drop): a space in a table or a list item, whose line a break would end; else a line
    /// break that repeats the line's quote marks (`> `), so a quote or a callout keeps the next
    /// one. O(the line), for an act.
    pub fn joiner(&self, at: usize) -> String {
        let at = floor_boundary(&self.source, at.min(self.source.len()));
        let segment = &self.segments[owner(&self.segments, at)];
        if matches!(segment.kind, BlockKind::Table | BlockKind::Item) {
            return " ".to_owned();
        }
        let line = self.source[..at].rfind('\n').map_or(0, |found| found + 1);
        let marks: String = self.source[line..]
            .chars()
            .take_while(|c| matches!(c, '>' | ' ' | '\t'))
            .collect();
        if marks.contains('>') {
            format!("\n{marks}")
        } else {
            "\n".to_owned()
        }
    }

    /// Words the DM types at their end (the link picker's `[[` and the words after it), kept
    /// from older words: the same range while the words are the same; one change on, the range
    /// with its end moved when that change was made at the end (letters typed there, or a delete
    /// that ends there and starts inside the range); `None` for any other change (a caret moved
    /// and typed elsewhere, a sync, an own write) and for older words. The start never moves.
    pub fn typed_range(&self, kept: &Stamped<Range<NoteByte>>) -> Option<Range<NoteByte>> {
        let range = kept.value.clone();
        if kept.revision == self.revision {
            return Some(range);
        }
        let (made, change) = self.last_change?;
        if made != self.revision || kept.revision.0 + 1 != made.0 {
            return None;
        }
        let (start, end) = (range.start.0, range.end.0);
        let at_end = change.at == end || change.at + change.old == end;
        (at_end && change.at >= start).then(|| range.start..self.byte(change.at + change.new))
    }

    /// Byte `at` of the words the drawn blocks were laid out for (`like` was stamped then): a
    /// byte the Reader gives. It becomes a byte of the words now only through `carry`.
    pub fn drawn<U>(&self, like: &Stamped<U>, at: usize) -> Stamped<NoteByte> {
        Stamped {
            value: NoteByte(at),
            revision: like.revision,
        }
    }

    /// A kept byte carried into the words now: as it is while they are the same; across the one
    /// change made since (a composition that ended), moved with the words around it; else
    /// `None`.
    pub fn carry(&self, kept: &Stamped<NoteByte>) -> Option<NoteByte> {
        if kept.revision == self.revision {
            return Some(self.byte(kept.value.0));
        }
        let (made, change) = self.last_change?;
        if made != self.revision || kept.revision.0 + 1 != made.0 {
            return None;
        }
        let at = kept.value.0;
        Some(self.byte(change.covering(at..at).start))
    }

    /// A kept range carried into the words now, whole: as it is while the words are the same;
    /// across the one change made since, moved with the words before it when that change does
    /// not reach its inside (a change that ends at its start or starts at its end leaves it
    /// whole); else `None`. A caller that keeps a range across many changes carries it after
    /// each (the note editor's made notes).
    pub fn carry_range(&self, kept: &Stamped<Range<NoteByte>>) -> Option<Stamped<Range<NoteByte>>> {
        let (start, end) = (kept.value.start.0, kept.value.end.0);
        if kept.revision == self.revision {
            return Some(self.stamp(NoteByte(start)..NoteByte(end)));
        }
        let (made, change) = self.last_change?;
        if made != self.revision || kept.revision.0 + 1 != made.0 {
            return None;
        }
        let (old_end, new_end) = (change.at + change.old, change.at + change.new);
        if old_end <= start {
            let moved = start - old_end + new_end..end - old_end + new_end;
            Some(self.stamp(NoteByte(moved.start)..NoteByte(moved.end)))
        } else if change.at >= end {
            Some(self.stamp(NoteByte(start)..NoteByte(end)))
        } else {
            None
        }
    }

    /// A byte of the note from outside (the handle, the Reader, a press): clipped to the
    /// words, to the window (`window`) and to a character boundary. The one way a plain number
    /// becomes a `NoteByte`.
    pub fn byte(&self, at: usize) -> NoteByte {
        self.in_words(self.window().clip(at))
    }

    /// Byte `at` clipped to the words and to a character boundary only.
    fn in_words(&self, at: usize) -> NoteByte {
        let at = floor_boundary(&self.source, at);
        let segment = &self.segments[owner(&self.segments, at)];
        NoteByte(at.min(segment.text.end))
    }

    /// A caret at byte `at` (clipped, `byte`).
    pub fn caret(&self, at: usize) -> Selection {
        let at = self.byte(at);
        Selection {
            anchor: at,
            head: at,
        }
    }

    /// The bytes `range` (clipped, `byte`), the caret at its start when `reversed`.
    pub fn select(&self, range: Range<usize>, reversed: bool) -> Selection {
        self.clip(Selection::of(range, reversed))
    }

    /// A selection from before a change of the words, clipped into them.
    fn clip(&self, selection: Selection) -> Selection {
        Selection {
            anchor: self.byte(selection.anchor.0),
            head: self.byte(selection.head.0),
        }
    }

    /// A move bounded by the window as it is before the move.
    fn go(&mut self, to: ModeMove) {
        let table = self
            .active_cell()
            .filter(|_| !matches!(to, ModeMove::Track(..)))
            .and_then(|cell| {
                self.table_at(cell.table)
                    .filter(|t| t.range.start == cell.table)
            });
        self.go_in(to, table.as_ref());
    }

    /// Read this before the blocks change. Both Source and “Edit table as
    /// source” can show the whole table. Leave those views in source.
    fn uses_cells(&self) -> bool {
        self.active_cell().is_some()
            || (!self.is_source() && self.seat_kind() != Some(BlockKind::Table))
    }

    /// An edit can move a table or place the caret in a different one.
    /// Resolve the cell from the new selection so Find still sees the label.
    fn go_after_edit(&mut self, to: ModeMove, cells: bool) -> bool {
        let table = match to {
            ModeMove::Open(after) | ModeMove::Place(after) if cells => self.table_at(after.head.0),
            _ => None,
        };
        self.go_in(to, table.as_ref());
        // A search can place the caret before the first click. Even when
        // this view stays at rest, Redo must know to open a cell there.
        table.is_some()
    }

    fn go_in(&mut self, to: ModeMove, table: Option<&table::Table>) {
        if !matches!(to, ModeMove::Settle) {
            self.cancel_style();
        }
        let window = self.window();
        let window = (
            owner(&self.segments, window.start.0),
            owner(&self.segments, window.end.0),
        );
        let previous = self.seat();
        let gap = self.gap().map(|line| NoteByte(line.at));
        self.mode = self.mode.next(to, &self.segments, window, gap);
        if let Some(table) = table.filter(|_| !self.is_source()) {
            self.fit_cell(table);
        }
        if self.seat() != previous {
            self.presentation.invalidate();
        }
    }

    /// The view's window on the note (`Window`): the view shows the note from its start to its
    /// end, and no move of the DM's goes outside it (Up on its first row and Left at its first
    /// byte, Down on its last row and Right at its last byte, the note's start and end and
    /// Select all stop at its edges, as it is before the move). Read from the words and the
    /// selection, never kept: the whole note for a view of the whole note; for a view of a part
    /// (`with_part`), the part, widened to the seat's blocks and the selection's where they lie
    /// outside it. So the window never leaves the caret outside it, and nothing moves a caret
    /// because the window changed: when the Notes panel's heading stops matching, or the caret
    /// is in a block above the part, the window widens to the caret's block; when the DM types a
    /// heading that ends a section tile's part, the window keeps the caret's block until the
    /// caret leaves it.
    pub fn window(&self) -> Window {
        let held = match self.mode {
            Mode::AtRest => None,
            Mode::Open { selection, seat }
            | Mode::Holding {
                selection,
                seat: Some(seat),
            } => Some((selection, Some(seat))),
            Mode::Holding {
                selection,
                seat: None,
            } => Some((selection, None)),
        };
        self.window_holding(held)
    }

    /// The window while the view holds `held` (a selection, and the seat when one is open):
    /// the whole note, or the part widened to their blocks. The one reading of the window.
    fn window_holding(&self, held: Option<(Selection, Option<Seat>)>) -> Window {
        let Some(part) = &self.part else {
            return Window {
                start: NoteByte(0),
                end: NoteByte(self.source.len()),
            };
        };
        // The segment that holds byte `at`.
        let block = |at: usize| &self.segments[owner(&self.segments, at)].text;
        let (part_start, part_end) = part.at.bounds();
        // The bytes of the blocks `range` touches: none at the place of a part with no line.
        let gap = self.gap();
        let blocks = |range: Range<usize>| match gap {
            Some(line) if range == (line.at..line.at) => (line.at, line.at),
            _ => (block(range.start).start, block(range.end).end),
        };
        match part.rule {
            // From the part or the caret's block, whichever is higher, to the note's end.
            PartRule::ToTheEnd(_) => {
                let held = held.map_or(part_start, |(selection, seat)| {
                    let start = block(selection.range().start).start;
                    seat.map_or(start, |seat| start.min(block(seat.start.0).start))
                });
                Window {
                    start: NoteByte(part_start.min(held)),
                    end: NoteByte(self.source.len()),
                }
            }
            // The part, widened to the blocks the selection and the seat hold: only this view's
            // own edit leaves them outside the part (`follow` clips every other move into it).
            // A part with no line is one place, and so is a caret on it.
            PartRule::Bounded(_) => {
                let (start, end) = match held {
                    None => (part_start, part_end),
                    Some((selection, seat)) => {
                        let (start, end) = blocks(selection.range());
                        match seat {
                            Some(seat) => {
                                let (seat_start, seat_end) = blocks(seat.range());
                                (start.min(seat_start), end.max(seat_end))
                            }
                            None => (start, end),
                        }
                    }
                };
                Window {
                    start: NoteByte(part_start.min(start)),
                    end: NoteByte(part_end.max(end)),
                }
            }
        }
    }

    /// The view reports its text and selection, and `replaced`: the bytes of the seat's words
    /// (as the model holds them) that its input replaced, as the input reported them, never
    /// found by comparing words. A reported replacement is always the DM's edit of the seat, even
    /// when the words it puts in are the ones it replaced (a paste of the selected word): that
    /// range, with the words the view holds in its place, so the draft carries it to newer words
    /// with its meaning. It comes back for the draft to take (`Taken::Edited`). With no report,
    /// a view that holds the model's words is a caret move (or nothing), and other words are
    /// an edit of the whole seat. At rest there is no view. During a hold, the view that holds
    /// the hold's part in the seat (`view`) with no report is the same; anything else it holds
    /// is a move or an edit, which ends the hold.
    ///
    /// A range that does not account for the view's words (the bytes before it and after it
    /// are not the model's) is no report of these words: the edit is then the whole seat, so no
    /// word the view holds is lost.
    pub fn take_view(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
    ) -> Taken {
        let original = text;
        let (before, seat, held) = match self.mode {
            Mode::AtRest | Mode::Holding { seat: None, .. } => return Taken::Same,
            Mode::Open { selection, seat } => (selection, seat, false),
            Mode::Holding {
                selection,
                seat: Some(seat),
            } => (selection, seat, true),
        };
        // A paste with line endings: the words the model takes have `\n` only, the selection
        // moved with them (the text area is given those words back, `sync`).
        let text = normalise_line_endings(text);
        let clip = |at: SeatByte| SeatByte(normalised_at(original, at.0));
        let mut selection = ViewSelection {
            anchor: clip(selection.anchor),
            head: clip(selection.head),
        };
        let old = &self.source[seat.range()];
        let text = if seat.cell.is_some() && old != text {
            table::cell_text(old, text, &mut selection, replaced.as_ref())
        } else {
            text
        };
        let (prefix, suffix) = match replaced {
            // No report: the same words are a caret move, or nothing.
            None if old == text => {
                if held && selection == seat.clip(before) {
                    return Taken::Same;
                }
                let now = self.clip(seat.selection(selection));
                if now == before {
                    return Taken::Same;
                }
                self.since = Since::Move;
                self.go(ModeMove::Track(now, seat));
                return Taken::Moved;
            }
            None => (0, 0),
            // The reported range, while the bytes before it and after it are the model's.
            Some(range) => {
                let kept = range.start <= range.end
                    && range.end <= old.len()
                    && old.is_char_boundary(range.start)
                    && old.is_char_boundary(range.end)
                    && range.start + (old.len() - range.end) <= text.len()
                    && text.as_bytes()[..range.start] == old.as_bytes()[..range.start]
                    && text.as_bytes()[text.len() - (old.len() - range.end)..]
                        == old.as_bytes()[range.end..];
                if kept {
                    (range.start, old.len() - range.end)
                } else {
                    (0, 0)
                }
            }
        };
        let at = seat.start.0 + prefix;
        let old_len = old.len() - prefix - suffix;
        // A new line, including a section tile with no line yet. Leave the
        // preceding and following blocks on their own lines.
        let gap = self.gap().filter(|line| seat.range() == (line.at..line.at));
        let added = &text[prefix..text.len() - suffix];
        // A bare mark has no separator. Add it in the same edit as the first words,
        // outside the text area, so its own bytes and selection still line up.
        let needs_separator = self.since == Since::TypingPosition
            && seat.range().is_empty()
            && !added.is_empty()
            && !added.starts_with([' ', '\t', '\n'])
            && !self.source[..at].ends_with([' ', '\t'])
            && self.segments[owner(&self.segments, at)]
                .mark
                .as_ref()
                .is_some_and(|mark| mark.end == at);
        let (lead, trail) = if let Some(line) = gap {
            // A cancelled composition leaves its empty line unwritten.
            if added.is_empty() {
                return Taken::Same;
            }
            (line.before, line.then)
        } else if let Some(cell) = seat.cell {
            cell.padding(&self.source, seat.range(), &text)
        } else if needs_separator {
            (" ", "")
        } else {
            ("", "")
        };
        let styled = if old_len == 0 {
            self.pending_style.wrap(added, prefix, &mut selection)
        } else {
            None
        };
        let added = styled.as_deref().unwrap_or(added);
        let new_part = format!("{lead}{added}{trail}");
        let joining = match std::mem::take(&mut self.since) {
            Since::Edit if styled.is_some() => Joining::AfterMove,
            Since::Edit => Joining::Continues,
            Since::FreshLine(_) if !added.contains('\n') => Joining::NewThought,
            Since::Move | Since::TypingPosition | Since::FreshLine(_) => Joining::AfterMove,
        };
        let start = NoteByte(seat.start.0 + lead.len());
        let end = NoteByte(start.0 + prefix + added.len() + suffix);
        self.replace_bytes(at..at + old_len, &new_part);
        // The view's selection is in its own text, the seat as the edit left it.
        let edited = Seat { start, end, ..seat };
        let after = edited.selection(selection);
        let after = match self.part.as_ref().map(|part| &part.rule) {
            // A bounded part's window is read from that seat after the move (`window`): this
            // view's own edit, so it is clipped to the words only, never to the window from
            // before the edit (Enter after a heading the DM typed that ends the part: the caret
            // goes on to the new line).
            Some(PartRule::Bounded(_)) => Selection {
                anchor: self.in_words(after.anchor.0),
                head: self.in_words(after.head.0),
            },
            None | Some(PartRule::ToTheEnd(_)) => self.clip(after),
        };
        // The new line has a block now: the seat becomes it.
        self.go(if gap.is_some() {
            ModeMove::Open(after)
        } else {
            ModeMove::Track(after, edited)
        });
        Taken::Edited(Edit::Replace {
            range: at..at + old_len,
            text: new_part,
            cell: seat.cell.is_some(),
            before,
            after,
            joining,
        })
    }

    /// The program sets the selection (clipped to character boundaries), and opens the note at
    /// rest. The seat follows it.
    pub fn set_selection(&mut self, selection: Selection) {
        self.since = Since::Move;
        self.go(ModeMove::Open(self.clip(selection)));
    }

    /// Open an empty row. A move or a change of the draft cancels the pending breaks.
    pub fn open_line(&mut self, line: FreshLine) {
        let caret = self.caret(line.at);
        if caret.head.0 != line.at {
            self.set_selection(caret);
        } else if line.before.is_empty() && line.then.is_empty() {
            self.jump_to(line.at);
        } else {
            self.since = Since::FreshLine(line);
            self.go(ModeMove::Open(caret));
        }
    }

    /// A row that is visible but still shares its source position with a
    /// neighbouring line. A click on the row must keep that distinction.
    pub fn fresh_line(&self) -> Option<FreshLine> {
        match self.since {
            Since::FreshLine(line) => Some(line),
            _ => None,
        }
    }

    /// A click or plain vertical move to a row's typing position. Starting to type here can
    /// supply the separator of a bare list mark as part of the first edit.
    pub fn set_typing_caret(&mut self, at: NoteByte) {
        // Below the last row, the window ends past the final pipe. Follow Ctrl+End
        // into the last cell unless the table is already open as source.
        if at == self.window().end && self.uses_cells() {
            self.move_to_edge(Toward::End);
        } else {
            self.set_selection(self.caret(at.0));
        }
        self.since = Since::TypingPosition;
    }

    /// Open at the window's start when at rest (the note took the keyboard); else nothing
    /// changes.
    pub fn open(&mut self) {
        match self.mode {
            Mode::AtRest => self.move_to_edge(Toward::Start),
            // A hold ends at the DM's next move (`settle`), before this.
            Mode::Open { .. } | Mode::Holding { .. } => {}
        }
    }

    /// The draft's words, which this model now caches (`Follow` says how it gets there). The
    /// selection moves through each change, or takes the one a change states, or is clipped
    /// (`Follow::Whole`). A note at rest stays at rest, unless a change states a selection (the
    /// program placed it, Undo put it back): it opens there. Every kept value ends (`Stamped`):
    /// the revision moves even when the words are the same. The window is not moved: it is read
    /// from the new words and the selection (`window`). A selection moved through the changes,
    /// or stated by one, stays where it is. Words taken whole that are the words held change no
    /// selection. Other words taken whole were not the ones selected, so no selection is carried
    /// onto them: it becomes a caret at the old caret's byte, clipped into them, and nothing
    /// more. A caret above the part widens the window (`window`). A view of a part does not take
    /// a stated selection that lies outside the window its own selection makes (Ctrl+Z in a
    /// section tile of a step made in another section): it shows no change, and its selection
    /// moves with the changed bytes.
    pub fn follow(&mut self, words: &str, follow: Follow<'_>) {
        let words = &*normalise_line_endings(words);
        let same = words == self.source;
        let before = self.selection();
        // The selection the changes state, and this view's own moved with the changed bytes.
        let (after, placement, own) = match follow {
            Follow::Changes(changes) => changes.iter().fold(
                (before, None, before),
                |(selection, stated, own), (change, states)| {
                    let own = own.map(|own| change.kept(own));
                    match states {
                        Some(states) => (Some(states.selection), Some(*states), own),
                        None => (
                            selection.map(|selection| change.kept(selection)),
                            stated,
                            own,
                        ),
                    }
                },
            ),
            Follow::Whole => (before, None, before),
        };
        let stated = placement.is_some();
        self.last_change = None;
        if !same {
            words.clone_into(&mut self.source);
            self.resplit();
            if let Follow::Changes([(change, _)]) = follow {
                self.last_change = Some((self.revision, *change));
            }
        } else {
            self.revision.0 += 1;
        }
        // A bounded part (a section tile) and other words (a reload, another view's step; this
        // view's own edit is in the words it holds already): the selection is clipped into the
        // part as the words now give it. A stated selection inside the part is taken; one
        // outside it (Ctrl+Z here of a step made in another section) is not: the view shows no
        // change, and its own selection moves with the changed bytes, clipped into the part.
        let bounded = match self.part.as_ref() {
            Some(Part {
                rule: PartRule::Bounded(_),
                at,
            }) if !same => Some(at.bounds()),
            Some(_) | None => None,
        };
        // Clipped into a part with no line, a caret stands at its one place, with a seat of no
        // bytes (`Mode::next`): never on the next heading.
        let bounded = bounded.map(|(start, end)| start..end);
        let (after, stated) = match bounded {
            None => (after, stated),
            Some(part) => {
                let inside = |selection: Selection| {
                    let range = selection.range();
                    part.start <= range.start && range.end <= part.end
                };
                let (after, stated) = match (stated, after) {
                    (true, Some(states)) if inside(states) => (Some(states), true),
                    (true, _) => (own, false),
                    (false, after) => (after, false),
                };
                let clip = |at: NoteByte| {
                    NoteByte(floor_boundary(
                        &self.source,
                        at.0.clamp(part.start, part.end),
                    ))
                };
                let after = after.map(|after| Selection {
                    anchor: clip(after.anchor),
                    head: clip(after.head),
                });
                (after, stated)
            }
        };
        // A selection the draft's write states (this view's carried or changed edit, Undo, an
        // own write) is no move of the DM's: a typing group goes on when the history lets it.
        if !stated || matches!(self.since, Since::TypingPosition | Since::FreshLine(_)) {
            self.since = Since::Move;
        }
        let after = after.unwrap_or_default();
        let after = match follow {
            Follow::Whole if !same => {
                let at = floor_boundary(&self.source, after.head.0);
                Selection {
                    anchor: self.in_words(at),
                    head: self.in_words(at),
                }
            }
            _ => Selection {
                anchor: self.in_words(after.anchor.0),
                head: self.in_words(after.head.0),
            },
        };
        let to = if stated {
            ModeMove::Open(after)
        } else {
            ModeMove::Place(after)
        };
        let cells = if stated {
            placement.is_some_and(|p| p.cell)
        } else {
            self.active_cell().is_some()
        };
        self.go_after_edit(to, cells);
    }

    /// Check or clear the task box whose `[` is at byte `at`: one byte changes, and the
    /// selection stays. The edit comes back for the draft (`Joining::Task`); `None`, and
    /// nothing changes, when no task box starts there.
    pub fn toggle_task(&mut self, at: NoteByte) -> Option<Edit> {
        let at = at.0;
        if !self.tasks.contains(&at) {
            return None;
        }
        // The state the DM saw, flipped: the draft sets the box to it (`Exact::SetTask`).
        let (new, done) = match self.source.get(at..at + 3) {
            Some("[ ]") => ("x", true),
            Some("[x]" | "[X]") => (" ", false),
            _ => return None,
        };
        self.source.replace_range(at + 1..at + 2, new);
        self.resplit();
        self.last_change = None;
        Some(Edit::Exact(Exact::SetTask { at, done }))
    }

    /// The command the menu would run, including the Reader’s checks. Ask once
    /// when opening the menu and check again when the command runs.
    pub fn markdown_proposal(
        &self,
        key: markdown_keys::MarkdownKey,
        reader: impl FnOnce(&str, &markdown_keys::Proposal) -> bool,
    ) -> Option<markdown_keys::Proposal> {
        let selection = self.selection()?;
        if let Since::FreshLine(line) = self.since {
            // A pending line is empty. Enter and Tab must never continue or
            // indent the preceding list. Style keys act on the new line alone.
            let mut proposal = markdown_keys::markdown_key(key, "", 0..0, false)?;
            if !reader("", &proposal) {
                return None;
            }
            let edit = &mut proposal.edit;
            let after = line.at + line.before.len() + edit.after.head.get();
            edit.range = selection.range();
            edit.before = selection;
            edit.after = Selection::of(after..after, false);
            edit.text = format!("{}{}{}", line.before, edit.text, line.then);
            return Some(proposal);
        }
        if key == markdown_keys::MarkdownKey::Enter
            && self.touches_hidden_comment(&selection.range())
        {
            return None;
        }
        let managed =
            |at: usize| self.segments[owner(&self.segments, at)].kind == BlockKind::Managed;
        if managed(selection.range().start) || managed(selection.range().end) {
            return None;
        }
        let proposal = markdown_keys::propose(
            key,
            &self.source,
            selection,
            self.seat()
                .filter(|seat| seat.cell.is_some())
                .map(Seat::range),
        )?;
        // An edit of several lines (a list item nested with what is in it) leaves a managed
        // block's bytes as they are, or is not made.
        let edit = &proposal.edit.range;
        if self.segments.iter().any(|segment| {
            segment.kind == BlockKind::Managed
                && segment.text.start < edit.end
                && edit.start < segment.text.end
        }) {
            return None;
        }
        if !reader(&self.source, &proposal) {
            return None;
        }
        Some(proposal)
    }

    /// A key that rewrites the Markdown around the selection (`markdown_keys`): its one edit is
    /// made here and comes back for the draft. At a caret in formatted text, wait for the
    /// first insertion before writing any marks. Source shows the pair immediately.
    pub fn markdown_key(
        &mut self,
        key: markdown_keys::MarkdownKey,
        reader: impl FnOnce(&str, &markdown_keys::Proposal) -> bool,
    ) -> Option<Edit> {
        let proposal = self.markdown_proposal(key, reader)?;
        if !self.is_source()
            && matches!(proposal.declared, markdown_keys::Declared::Pair)
            && proposal.edit.range.is_empty()
        {
            self.pending_style.toggle(key);
            return None;
        }
        let cell = self.apply_replace(&proposal.edit);
        Some(proposal.edit.into_edit(cell))
    }

    /// Whether the selection starts in a list item (`markdown_keys::in_list_item`): there Tab
    /// is the list's key.
    pub fn in_list_item(&self) -> bool {
        !matches!(self.since, Since::FreshLine(_))
            && self.selection().is_some_and(|selection| {
                markdown_keys::in_list_item(&self.source, selection.range())
            })
    }

    /// A URL pasted over selected words (`markdown_keys::link_over`): the words become a link
    /// to it, as one edit that comes back for the draft (one Undo step). `None`, and nothing
    /// changes, where the rule does not apply (the paste then goes in as text), where the Reader
    /// does not draw the one link it proposes (`reader`), in a block the caller manages, or when
    /// nothing is open.
    pub fn paste_link(
        &mut self,
        pasted: &str,
        reader: impl FnOnce(&str, &markdown_keys::LinkProposal) -> bool,
    ) -> Option<Edit> {
        let selection = self.selection()?;
        if !self.can_pick(&selection.range()) {
            return None;
        }
        let proposal = markdown_keys::link_over(
            &self.source,
            selection.range(),
            selection.reversed(),
            pasted,
        )?;
        if !reader(&self.source, &proposal) {
            return None;
        }
        let cell = self.apply_replace(&proposal.edit);
        Some(proposal.edit.into_edit(cell))
    }

    /// The find's replace (Ctrl+H): each of `ranges` (bytes of the whole note, in order) that
    /// is still a match of the find's words there (`still`) becomes `with`, all as one edit that
    /// comes back for the draft as one exact edit (one Undo step; on newer words the draft
    /// makes no change), the caret after the last. A range that is out of order, not on
    /// character boundaries, in an implicit link, in a managed block or no longer a match is left
    /// as it is. Check complete cells together, before changing any bytes.
    pub fn replace_matches(
        &mut self,
        ranges: &[Range<usize>],
        with: &str,
        still: impl Fn(&str, &Range<usize>) -> bool,
    ) -> MatchEdits {
        let managed =
            |at: usize| self.segments[owner(&self.segments, at)].kind == BlockKind::Managed;
        let with = normalise_line_endings(with);
        let window = self.window();
        let mut kept: Vec<Range<usize>> = Vec::new();
        for range in ranges {
            let fits = range.start < range.end
                && window.holds(range.start)
                && window.holds(range.end)
                && self.source.get(range.clone()).is_some()
                && kept.last().is_none_or(|last| last.end <= range.start)
                && !managed(range.start)
                && !managed(range.end)
                && still(&self.source, range);
            if fits {
                kept.push(range.clone());
            }
        }
        let literal = self
            .is_source()
            .then_some(window.start().get()..window.end().get());
        let kept_links = projection::adjust_matches(&self.source, &mut kept, &with, literal);
        let mut safe = Vec::with_capacity(kept.len());
        let block = |r: &Range<usize>| owner(&self.segments, r.start);
        for group in kept.chunk_by(|a, b| block(a) == block(b)) {
            let segment = &self.segments[block(&group[0])];
            if segment.kind == BlockKind::Table {
                if let Some(table) = self.table_at(segment.text.start) {
                    table.keep_matches(&self.source, group, &with, &mut safe);
                }
            } else {
                safe.extend_from_slice(group);
            }
        }
        let kept_cells = kept.len() - safe.len();
        let (Some(first), Some(last)) = (safe.first(), safe.last()) else {
            return MatchEdits {
                made: None,
                kept_cells,
                kept_links,
            };
        };
        let span = first.start..last.end;
        let text = replaced_text(&self.source, span.clone(), &safe, &with);
        let caret = span.start + text.len();
        let before = self
            .selection()
            .unwrap_or_else(|| Selection::of(span.start..span.start, false));
        let count = safe.len();
        let replacement = Replacement {
            range: span,
            text,
            before,
            after: Selection::of(caret..caret, false),
        };
        let edit = Edit::Exact(if self.apply_replace(&replacement) {
            Exact::Table(replacement)
        } else {
            Exact::Replace {
                range: replacement.range,
                text: replacement.text,
                before,
            }
        });
        MatchEdits {
            made: Some((edit, count)),
            kept_cells,
            kept_links,
        }
    }

    /// Check before removing a file that its link can be taken out of these words.
    pub fn can_pick(&self, range: &Range<usize>) -> bool {
        let fits = |at: usize| at <= self.source.len() && self.source.is_char_boundary(at);
        if range.start > range.end || !fits(range.start) || !fits(range.end) {
            return false;
        }
        let managed =
            |at: usize| self.segments[owner(&self.segments, at)].kind == BlockKind::Managed;
        !managed(range.start) && !managed(range.end) && !self.touches_hidden_comment(range)
    }

    /// Write a link or its inverse. The draft accepts it only on these words. Undo add and
    /// cancellation use the same byte mapping as insertion, with their own history rules.
    pub fn pick(&mut self, range: Range<usize>, text: &str, action: LinkEdit) -> Option<Edit> {
        if !self.can_pick(&range) {
            return None;
        }
        let before = self
            .selection()
            .unwrap_or_else(|| Selection::of(range.start..range.start, false));
        let end = range.start + text.len();
        let replacement = Replacement {
            range,
            text: text.to_owned(),
            before,
            after: match action {
                LinkEdit::Cancel(selection) => selection,
                LinkEdit::Insert | LinkEdit::UndoFile => Selection::of(end..end, false),
            },
        };
        let cell = self.apply_replace(&replacement);
        Some(Edit::Exact(Exact::Pick {
            action,
            edit: replacement,
            cell,
        }))
    }

    /// Update the source, its parsed blocks and the byte map together.
    fn replace_bytes(&mut self, range: Range<usize>, text: &str) {
        self.source.replace_range(range.clone(), text);
        self.resplit();
        self.last_change = Some((
            self.revision,
            Change {
                at: range.start,
                old: range.len(),
                new: text.len(),
            },
        ));
    }

    /// Make one rule's replace (a Markdown key, a pasted link, a pick, a find's replace) and leave its
    /// selection. Tell history whether it entered or left a cell.
    fn apply_replace(&mut self, edit: &Replacement) -> bool {
        let Replacement {
            range, text, after, ..
        } = edit;
        if self.fresh_line().is_some() {
            self.since = Since::Move;
        }
        let from_cell = self.active_cell().is_some();
        let cells = self.uses_cells();
        self.replace_bytes(range.clone(), text);
        let after = Selection {
            anchor: self.in_words(after.anchor.0),
            head: self.in_words(after.head.0),
        };
        let to_cell = self.go_after_edit(ModeMove::Place(after), cells);
        from_cell || to_cell
    }

    /// The seat takes its first item's mark when it starts at the item's words, so a key that
    /// acts from the line's start (Home, a delete to the line's start) reaches the mark, as in
    /// a plain text area. False when the seat starts at its first segment's start (or nothing
    /// is open).
    pub fn widen_by_mark(&mut self) -> bool {
        if matches!(self.since, Since::FreshLine(_)) {
            return false;
        }
        let Some(seat) = self.seat() else {
            return false;
        };
        let segment = &self.segments[owner(&self.segments, seat.start.0)];
        segment
            .mark
            .as_ref()
            .is_some_and(|mark| mark.end == seat.start.0)
            && self.widen(Toward::Start)
    }

    /// Widen the seat by the next segment toward `toward`. False when none lies there (or
    /// nothing is open).
    pub fn widen(&mut self, toward: Toward) -> bool {
        let before = self.seat();
        self.go(ModeMove::Widen(toward));
        self.seat() != before
    }

    /// Widen the seat toward `toward` by the next segment that is not a blank run, with the
    /// blank runs before it: a word move or a word delete reaches the next words. False when
    /// nothing lies there.
    pub fn widen_to_words(&mut self, toward: Toward) -> bool {
        if !self.widen(toward) {
            return false;
        }
        while self.edge_kind(toward) == Some(BlockKind::Blank) && self.widen(toward) {}
        true
    }

    /// The kind of the seat's first segment (`Start`) or last (`End`).
    fn edge_kind(&self, toward: Toward) -> Option<BlockKind> {
        let seat = self.seat()?;
        let at = match toward {
            Toward::Start => seat.start.0,
            Toward::End => seat.end.0,
        };
        Some(self.segments[owner(&self.segments, at)].kind)
    }

    /// The segment just before the seat or just after it, in the window, if any.
    pub fn neighbour(&self, toward: Toward) -> Option<&Segment> {
        let seat = self.seat()?;
        match toward {
            Toward::Start => {
                let first = owner(&self.segments, seat.start.0);
                if matches!(self.since, Since::FreshLine(_))
                    && self.segments[first].text.start < seat.start.0
                {
                    return Some(&self.segments[first]);
                }
                (first > owner(&self.segments, self.window().start.0))
                    .then(|| &self.segments[first - 1])
            }
            Toward::End => {
                let last = owner(&self.segments, seat.end.0);
                (last < owner(&self.segments, self.window().end.0))
                    .then(|| &self.segments[last + 1])
            }
        }
    }

    /// The seat becomes the derived one: the segments the selection touches. A hold ends here,
    /// its range taken as the selection (`end_hold`).
    pub fn settle(&mut self) {
        match self.mode {
            Mode::AtRest | Mode::Open { .. } => self.go(ModeMove::Settle),
            Mode::Holding { .. } => self.end_hold(None),
        }
    }

    /// Hold the selection from `anchor` to `head` (clipped, `byte`): the seat stays as it is
    /// (`Mode::Holding`), so no block opens or closes while the left button is held.
    pub fn hold(&mut self, anchor: NoteByte, head: NoteByte) {
        let selection = Selection {
            anchor: self.byte(anchor.0),
            head: self.byte(head.0),
        };
        self.go(ModeMove::Hold(selection));
    }

    /// The hold ends, its head at `head` (`None`: where it is): its range becomes the selection
    /// in one move, and the seat derives from it. In Formatted a range that reaches past the
    /// held seat grows to take both marks of a pair or neither (`select_drawn`). Source keeps
    /// the selected bytes exactly. Nothing when no hold goes on.
    pub fn end_hold(&mut self, head: Option<NoteByte>) {
        let Mode::Holding { selection, seat } = self.mode else {
            return;
        };
        let head = head.map_or(selection.head, |head| self.byte(head.0));
        let selection = self.select_drawn(selection.anchor, head, seat.map(Seat::range));
        self.since = Since::Move;
        self.go(ModeMove::Open(selection));
    }

    /// The selection a hold from byte `anchor` to byte `head` ends with (`end_hold`), clipped
    /// (`byte`), when the seat it held was `seat` (`None`: the note was at rest).
    pub fn drawn_range(&self, anchor: usize, head: usize, seat: Option<Range<usize>>) -> Selection {
        self.select_drawn(self.byte(anchor), self.byte(head), seat)
    }

    /// The selection from `anchor` to `head` (`head` the caret); when its range reaches past
    /// `seat` in a formatted row, grown so that it holds both marks of a pair or neither
    /// (`markdown_keys::select_drawn`).
    fn select_drawn(
        &self,
        anchor: NoteByte,
        head: NoteByte,
        seat: Option<Range<usize>>,
    ) -> Selection {
        if self.is_source() {
            return Selection { anchor, head };
        }
        let (anchor, head) = (anchor.0, head.0);
        let mut range = anchor.min(head)..anchor.max(head);
        if let Some(seat) = seat {
            if seat.start <= range.start && range.end <= seat.end {
                return self.select(range, head < anchor);
            }
            // A drag from the first visible stop into the next block takes
            // the first block's hidden prefix too (for example a heading).
            if seat.contains(&range.start)
                && self
                    .projection()
                    .is_some_and(|map| map.shown(range.start - seat.start) == 0)
            {
                range.start = seat.start;
            }
        }
        // The managed blocks are drawn as one line each: an end inside one takes it whole.
        let wholes: Vec<Range<usize>> = self
            .segments
            .iter()
            .filter(|segment| segment.kind == BlockKind::Managed)
            .map(|segment| segment.text.clone())
            .collect();
        let grown = markdown_keys::select_drawn(&self.source, range, &wholes);
        self.select(grown, head < anchor)
    }
}

#[cfg(test)]
mod tests;
