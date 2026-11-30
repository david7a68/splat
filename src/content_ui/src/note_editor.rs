//! The note editor's model: one note's bytes, its mode (at rest, or open with a selection and a
//! seat), and the note's own Undo history. No GPUI: the kit's `NoteEditor` draws it.
//!
//! The note's bytes are the model. At rest the whole note is drawn by the Reader. Once open,
//! every block is drawn except the seat: the segments that the selection touches, which the
//! editor shows as source. The mode holds the seat together with the selection, and only the
//! mode's one move function (`Mode::next`) writes it: the seat is the segments the selection
//! touches, except during one key action at the seat's edge, when it is wider (`widen`, then
//! `settle`). An edit changes only the bytes the view changed: nothing writes Markdown from a
//! tree. The words carry a revision; a value kept from one event to a later one is `Stamped`
//! and reads only while the words are the same, and a number from outside becomes a byte only
//! through `NoteModel::byte`.
//!
//! A segment is one leaf block's own lines (a paragraph, a heading, one list item's own lines,
//! a table, a code block with its fences, an HTML block or comment, a rule), or a run of blank
//! lines that lies in no table, code block or HTML block. Lines that start nothing join the
//! segment before them.
//!
//! Line endings are not words: every way words enter the model (`NoteModel::new`,
//! `NoteModel::write`, and what `NoteModel::take_view` takes from the text area, a paste with
//! them too) turns `\r\n` and a lone `\r` into `\n` ([`normalise_line_endings`]), so the
//! model's words never hold a `\r` and a line ending is one `\n`.
//!
//! Two offset types keep the two texts apart: a [`NoteByte`] is a byte of the whole note, a
//! [`SeatByte`] a byte of the seat's text (what the view holds). Only a [`Seat`] turns one into
//! the other.
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};
use std::ops::Range;

/// The parser options of the Reader's parse, shared so a segment is a block as the Reader
/// draws it.
pub const READER_OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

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

    fn view(self, selection: Selection) -> Option<ViewSelection> {
        Some(ViewSelection {
            anchor: self.seat(selection.anchor)?,
            head: self.seat(selection.head)?,
        })
    }

    /// The note's selection at the seat's selection `view`.
    pub fn selection(self, view: ViewSelection) -> Selection {
        Selection {
            anchor: self.note(view.anchor),
            head: self.note(view.head),
        }
    }
}

/// What a segment is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// A run of blank lines.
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
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a source was split into segments on this thread (a test reads it: a quiet
/// frame splits nothing).
#[cfg(any(test, feature = "test-support"))]
pub fn splits() -> usize {
    SPLITS.with(std::cell::Cell::get)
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
}

fn split(source: &str, managed: Option<Managed>) -> Split {
    #[cfg(any(test, feature = "test-support"))]
    SPLITS.with(|splits| splits.set(splits.get() + 1));
    // Each leaf block's first byte and kind, and the blocks whose blank lines are their own.
    let mut leaves: Vec<(usize, BlockKind)> = Vec::new();
    let mut whole: Vec<Range<usize>> = Vec::new();
    let mut tasks = Vec::new();
    // A managed block's end: the events inside it start no segment.
    let mut skip_to = 0;
    let mut quotes = 0_usize;
    for (event, range) in Parser::new_ext(source, READER_OPTIONS).into_offset_iter() {
        if range.start < skip_to {
            continue;
        }
        let top = quotes == 0;
        match event {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(pulldown_cmark::TagEnd::BlockQuote(_)) => quotes = quotes.saturating_sub(1),
            _ => {}
        }
        if top
            && matches!(event, Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock))
            && managed.is_some_and(|managed| managed(&source[range.clone()]).is_some())
        {
            whole.push(range.clone());
            leaves.push((range.start, BlockKind::Managed));
            skip_to = range.end;
            quotes = 0;
            continue;
        }
        let kind = match event {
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
        if matches!(kind, BlockKind::Table | BlockKind::Code | BlockKind::Html) {
            whole.push(range.clone());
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
    let mut in_whole = whole.iter().peekable();
    let mut in_run = false;
    for (n, &start) in lines.iter().enumerate() {
        let end = lines.get(n + 1).map_or(source.len(), |next| next - 1);
        while in_whole.peek().is_some_and(|block| block.end <= start) {
            in_whole.next();
        }
        let held = in_whole
            .peek()
            .is_some_and(|block| block.start < start && start < block.end);
        let blank = source[start..end].trim_matches([' ', '\t']).is_empty() && !held;
        if blank && !in_run {
            runs.push((start, BlockKind::Blank));
        } else if !blank && in_run {
            // A line after a blank run that starts no block: still not the run's.
            runs.push((start, BlockKind::Paragraph));
        }
        in_run = blank;
    }
    let mut starts = Starts::with_capacity(leaf_starts.len() + runs.len() + 1);
    let (mut leaves, mut runs) = (
        leaf_starts.into_iter().peekable(),
        runs.into_iter().peekable(),
    );
    loop {
        let next = match (leaves.peek(), runs.peek()) {
            (Some(leaf), Some(run)) if leaf.0 < run.0 => leaves.next(),
            (Some(leaf), Some(run)) if leaf.0 > run.0 => runs.next(),
            // A leaf on the line after a run: the leaf's kind.
            (Some(_), Some(_)) => {
                runs.next();
                leaves.next()
            }
            (Some(_), None) => leaves.next(),
            (None, Some(_)) => runs.next(),
            (None, None) => break,
        };
        if let Some((start, kind)) = next {
            starts.push(start, kind);
        }
    }
    if starts.0.is_empty() {
        starts.push(0, BlockKind::Paragraph);
    }
    let Starts(starts) = starts;
    let segments = starts
        .iter()
        .enumerate()
        .map(|(n, (start, kind))| Segment {
            // The next segment starts after a line ending, the separator, in no segment's text.
            text: *start..starts.get(n + 1).map_or(source.len(), |next| next.0 - 1),
            kind: *kind,
        })
        .collect();
    Split { segments, tasks }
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

/// The seat of a selection: the bytes of the segments it touches.
fn derived(segments: &[Segment], selection: Selection) -> Seat {
    let range = selection.range();
    Seat {
        start: NoteByte(segments[owner(segments, range.start)].text.start),
        end: NoteByte(segments[owner(segments, range.end)].text.end),
    }
}

/// The seat of `selection` in `source`: the bytes of the segments it touches.
pub fn seat(source: &str, selection: Selection) -> Seat {
    derived(&segments(source), selection.clipped(source))
}

/// The seat with the next segment toward `toward`, if one lies there.
fn widened(segments: &[Segment], seat: Seat, toward: Toward) -> Option<Seat> {
    match toward {
        Toward::Start => {
            let first = owner(segments, seat.start.0);
            (first > 0 && segments[first].text.start == seat.start.0).then(|| Seat {
                start: NoteByte(segments[first - 1].text.start),
                ..seat
            })
        }
        Toward::End => {
            let last = owner(segments, seat.end.0);
            (last + 1 < segments.len() && segments[last].text.end == seat.end.0).then(|| Seat {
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
}

/// A move of the mode (`Mode::next`).
#[derive(Clone, Copy, Debug)]
enum ModeMove {
    /// Open, or stay open, with this selection; the seat is derived from it.
    Open(Selection),
    /// When open, this selection, the seat derived from it; at rest, stay at rest.
    Place(Selection),
    /// An edit or a caret move inside the seat: this selection, the seat ending at `end`.
    Track(Selection, NoteByte),
    Widen(Toward),
    /// The seat becomes the derived one.
    Settle,
}

impl Mode {
    /// The one function for the mode's moves.
    fn next(self, to: ModeMove, segments: &[Segment]) -> Mode {
        let open = |selection: Selection| Mode::Open {
            selection,
            seat: derived(segments, selection),
        };
        match (self, to) {
            (_, ModeMove::Open(selection)) => open(selection),
            (Mode::AtRest, _) => Mode::AtRest,
            (Mode::Open { .. }, ModeMove::Place(selection)) => open(selection),
            (Mode::Open { seat, .. }, ModeMove::Track(selection, end)) => Mode::Open {
                selection,
                seat: Seat { end, ..seat },
            },
            (Mode::Open { selection, seat }, ModeMove::Widen(toward)) => Mode::Open {
                selection,
                seat: widened(segments, seat, toward).unwrap_or(seat),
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The view holds what the model holds (or nothing is open): nothing changed.
    Same,
    /// Only the selection changed.
    Moved,
    /// The words changed.
    Edited,
}

/// One step of the note's history: bytes `at..at + old.len()` were `old` and became `new`.
/// `before` and `after` are the selections around it; `None` where the step leaves the
/// selection where it is (a task box pressed, a write while at rest).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Step {
    at: usize,
    old: String,
    new: String,
    before: Option<Selection>,
    after: Option<Selection>,
    /// What the next edit may join.
    open: Open,
}

/// Which edit may still join a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Typing that goes on at its end.
    Typing,
    /// A delete next to it: the next character back (Backspace) or forward (Delete).
    Deleting,
    /// Nothing: a newline, a write by the program, or a caret move after it.
    Closed,
}

/// The note's history: Undo goes back through `done`, Redo forward through `undone`.
#[derive(Clone, Debug, Default)]
struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl History {
    /// Record an edit, joining the last step when the rule allows.
    fn record(&mut self, step: Step) {
        self.undone.clear();
        if let Some(last) = self.done.last_mut()
            && let Some(joined) = join(last, &step)
        {
            *last = joined;
            return;
        }
        self.done.push(step);
    }

    /// No edit joins the last step any more (a caret move, a write by the program).
    fn close(&mut self) {
        if let Some(last) = self.done.last_mut() {
            last.open = Open::Closed;
        }
    }
}

/// How an edit may be joined and joins: typing and deleting only, never a newline.
fn open_of(old: &str, new: &str) -> Open {
    if new.contains('\n') {
        Open::Closed
    } else if !new.is_empty() {
        Open::Typing
    } else if !old.contains('\n') {
        Open::Deleting
    } else {
        Open::Closed
    }
}

/// `last` and `next` as one step, when `next` goes on from `last`: typing at its end, or a
/// delete of the bytes right before or after it.
fn join(last: &Step, next: &Step) -> Option<Step> {
    if last.after != next.before {
        return None;
    }
    match (last.open, next.open) {
        (Open::Typing, Open::Typing)
            if next.old.is_empty() && next.at == last.at + last.new.len() =>
        {
            Some(Step {
                new: format!("{}{}", last.new, next.new),
                after: next.after,
                ..last.clone()
            })
        }
        (Open::Deleting, Open::Deleting) if next.at + next.old.len() == last.at => Some(Step {
            at: next.at,
            old: format!("{}{}", next.old, last.old),
            after: next.after,
            ..last.clone()
        }),
        (Open::Deleting, Open::Deleting) if next.at == last.at => Some(Step {
            old: format!("{}{}", last.old, next.old),
            after: next.after,
            ..last.clone()
        }),
        _ => None,
    }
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

/// One change of the words: bytes `at..at + old` became `new` bytes.
#[derive(Clone, Copy, Debug)]
struct Change {
    at: usize,
    old: usize,
    new: usize,
}

impl Change {
    /// Byte `byte` of the words before the change, in the words after it: kept before the
    /// change, moved with the words after it, and at the change's end when inside it.
    fn moved(self, byte: usize) -> usize {
        if byte <= self.at {
            byte
        } else if byte >= self.at + self.old {
            byte - self.old + self.new
        } else {
            self.at + self.new
        }
    }

    /// The DM's selection before the change, in the words after it: kept when it ends at or
    /// before the change, moved with the words when it starts at or after it, and a caret at the
    /// change's end when the change touches it. So it is never a range the DM did not make.
    fn kept(self, selection: Selection) -> Selection {
        let range = selection.range();
        let reversed = selection.reversed();
        let (old_end, new_end) = (self.at + self.old, self.at + self.new);
        if range.end <= self.at {
            selection
        } else if range.start >= old_end {
            let shift = |byte: usize| byte - old_end + new_end;
            Selection::of(shift(range.start)..shift(range.end), reversed)
        } else {
            let end = self.at + self.new;
            Selection::of(end..end, false)
        }
    }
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

/// One note in the editor. Each move is one method; after each, `view` says what the view
/// must show.
#[derive(Clone, Debug)]
pub struct NoteModel {
    source: String,
    segments: Vec<Segment>,
    tasks: Vec<usize>,
    mode: Mode,
    history: History,
    revision: Revision,
    /// The load of the words this history belongs to: the draft's generation (`write`).
    load: u64,
    /// The last change of the words, and the revision it made (`carry`).
    last_change: Option<(Revision, Change)>,
    /// The blocks the caller manages (`Managed`), each one segment.
    managed: Option<Managed>,
}

impl NoteModel {
    /// `source`, at rest, no history.
    pub fn new(source: impl Into<String>) -> Self {
        let source = source.into();
        let source = match normalise_line_endings(&source) {
            std::borrow::Cow::Borrowed(_) => source,
            std::borrow::Cow::Owned(normal) => normal,
        };
        let Split { segments, tasks } = split(&source, None);
        Self {
            source,
            segments,
            tasks,
            mode: Mode::AtRest,
            history: History::default(),
            revision: Revision::default(),
            load: 0,
            last_change: None,
            managed: None,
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
            Mode::Open { selection, .. } => Some(selection),
        }
    }

    /// The seat, once open.
    pub fn seat(&self) -> Option<Seat> {
        match self.mode {
            Mode::AtRest => None,
            Mode::Open { seat, .. } => Some(seat),
        }
    }

    #[cfg(test)]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The kind of block the seat is, when it is exactly one segment.
    pub fn seat_kind(&self) -> Option<BlockKind> {
        let seat = self.seat()?;
        let segment = &self.segments[owner(&self.segments, seat.start.0)];
        (segment.text == seat.range()).then_some(segment.kind)
    }

    /// What the view must show, once open.
    pub fn view(&self) -> Option<View<'_>> {
        let Mode::Open { selection, seat } = self.mode else {
            return None;
        };
        Some(View {
            text: &self.source[seat.range()],
            selection: seat.view(selection).unwrap_or_default(),
        })
    }

    /// How many steps Undo and Redo can take.
    #[cfg(test)]
    pub fn steps(&self) -> (usize, usize) {
        (self.history.done.len(), self.history.undone.len())
    }

    /// The words changed: the segments follow, and the revision moves, so nothing kept from
    /// before reads any more.
    fn resplit(&mut self) {
        debug_assert!(!self.source.contains('\r'), "the model's words hold no \\r");
        let Split { segments, tasks } = split(&self.source, self.managed);
        self.segments = segments;
        self.tasks = tasks;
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
        if let Mode::Open { selection, .. } = self.mode {
            self.mode = Mode::Open {
                selection,
                seat: derived(&self.segments, selection),
            };
        }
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
        Some(self.byte(change.moved(kept.value.0)))
    }

    /// A byte of the note from outside (the handle, the Reader, a press): clipped to the
    /// words and to a character boundary. The one way a plain number becomes a `NoteByte`.
    pub fn byte(&self, at: usize) -> NoteByte {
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

    /// The load of the words this model holds: the draft's generation (`write`).
    pub fn load(&self) -> u64 {
        self.load
    }

    fn go(&mut self, to: ModeMove) {
        self.mode = self.mode.next(to, &self.segments);
    }

    /// The view reports its text and selection. When they equal what the model holds, nothing
    /// happens; a change of the text is an edit of the seat (one history step, or joined to the
    /// last); a change of the selection alone is a caret move. At rest there is no view.
    pub fn take_view(&mut self, text: &str, selection: ViewSelection) -> Taken {
        let original = text;
        let Mode::Open {
            selection: before,
            seat,
        } = self.mode
        else {
            return Taken::Same;
        };
        // A paste with line endings: the words the model takes have `\n` only, the selection
        // moved with them (the text area is given those words back, `sync`).
        let text = normalise_line_endings(text);
        let clip = |at: SeatByte| SeatByte(normalised_at(original, at.0));
        let selection = ViewSelection {
            anchor: clip(selection.anchor),
            head: clip(selection.head),
        };
        let text = text.as_ref();
        let old = &self.source[seat.range()];
        if old == text {
            let now = self.clip(seat.selection(selection));
            if now == before {
                return Taken::Same;
            }
            self.history.close();
            self.go(ModeMove::Track(now, seat.end));
            return Taken::Moved;
        }
        // The change is found inside the seat; it starts no later than either selection.
        let start = seat
            .seat(before.anchor.min(before.head))
            .map_or(0, SeatByte::get)
            .min(selection.range().start);
        let (prefix, suffix) = common(old, text, start);
        let at = seat.start.0 + prefix;
        let old_part = old[prefix..old.len() - suffix].to_owned();
        let new_part = text[prefix..text.len() - suffix].to_owned();
        self.source
            .replace_range(at..at + old_part.len(), &new_part);
        self.resplit();
        self.last_change = Some((
            self.revision,
            Change {
                at,
                old: old_part.len(),
                new: new_part.len(),
            },
        ));
        let end = NoteByte(seat.start.0 + text.len());
        let after = self.clip(Seat { end, ..seat }.selection(selection));
        self.go(ModeMove::Track(after, end));
        let open = open_of(&old_part, &new_part);
        self.history.record(Step {
            at,
            old: old_part,
            new: new_part,
            before: Some(before),
            after: Some(after),
            open,
        });
        Taken::Edited
    }

    /// The program sets the selection (clipped to character boundaries), and opens the note at
    /// rest. The seat follows it.
    pub fn set_selection(&mut self, selection: Selection) {
        self.history.close();
        self.go(ModeMove::Open(self.clip(selection)));
    }

    /// Open at byte 0 when at rest (the note took the keyboard); else nothing changes.
    pub fn open(&mut self) {
        if self.mode == Mode::AtRest {
            self.go(ModeMove::Open(Selection::default()));
        }
    }

    /// The program's one write: `words`, from the load `load` of the note's draft (its
    /// generation). In the same load they are the note's own write: one history step that Undo
    /// takes back, `after` with it. A new load ends the history and every kept value, whether or
    /// not the words differ. `after` is the selection the write leaves (clipped), and it opens a
    /// note at rest; without one, the selection keeps its place against the words around the
    /// change (`Change::kept`), and a note at rest stays at rest. True when the load was new.
    pub fn write(&mut self, words: &str, load: u64, after: Option<(Range<usize>, bool)>) -> bool {
        let words = &*normalise_line_endings(words);
        let fresh = load != self.load;
        if fresh {
            self.load = load;
            self.history = History::default();
            self.last_change = None;
            self.revision.0 += 1;
        }
        if words == self.source {
            // No change of the words: only the selection it states, as a caret move.
            if let Some((range, reversed)) = after {
                self.set_selection(self.select(range, reversed));
            }
            return fresh;
        }
        let (prefix, suffix) = common(&self.source, words, usize::MAX);
        let at = prefix;
        let old_part = self.source[prefix..self.source.len() - suffix].to_owned();
        let new_part = words[prefix..words.len() - suffix].to_owned();
        let before = self.selection();
        let change = Change {
            at,
            old: old_part.len(),
            new: new_part.len(),
        };
        self.source = words.to_owned();
        self.resplit();
        self.last_change = None;
        let (after, to) = match after {
            Some((range, reversed)) => {
                let after = self.select(range, reversed);
                (Some(after), ModeMove::Open(after))
            }
            None => {
                let after = before.map(|before| self.clip(change.kept(before)));
                (after, ModeMove::Place(after.unwrap_or_default()))
            }
        };
        if fresh {
            self.history = History::default();
        } else {
            self.history.close();
            self.history.record(Step {
                at,
                old: old_part,
                new: new_part,
                before,
                after,
                open: Open::Closed,
            });
        }
        self.go(to);
        fresh
    }

    /// Check or clear the task box whose `[` is at byte `at`: one byte changes, in one history
    /// step, and the selection stays. False, and nothing changes, when no task box starts
    /// there.
    pub fn toggle_task(&mut self, at: NoteByte) -> bool {
        let at = at.0;
        if !self.tasks.contains(&at) {
            return false;
        }
        let (old, new) = match self.source.get(at..at + 3) {
            Some("[ ]") => (" ", "x"),
            Some("[x]") => ("x", " "),
            Some("[X]") => ("X", " "),
            _ => return false,
        };
        self.source.replace_range(at + 1..at + 2, new);
        self.resplit();
        self.history.close();
        self.history.record(Step {
            at: at + 1,
            old: old.to_owned(),
            new: new.to_owned(),
            before: None,
            after: None,
            open: Open::Closed,
        });
        true
    }

    /// The selection a step puts back: its own, or the one now, clipped into the words.
    fn put_back(&mut self, selection: Option<Selection>) {
        let selection = self.clip(selection.or(self.selection()).unwrap_or_default());
        self.go(ModeMove::Place(selection));
    }

    /// Undo the last step: its exact bytes and the selection before it. False with none.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.history.done.pop() else {
            return false;
        };
        self.source
            .replace_range(step.at..step.at + step.new.len(), &step.old);
        self.resplit();
        self.put_back(step.before);
        self.history.undone.push(Step {
            open: Open::Closed,
            ..step
        });
        true
    }

    /// Redo the step Undo took back last: its bytes and the selection after it.
    pub fn redo(&mut self) -> bool {
        let Some(step) = self.history.undone.pop() else {
            return false;
        };
        self.source
            .replace_range(step.at..step.at + step.old.len(), &step.new);
        self.resplit();
        self.put_back(step.after);
        self.history.done.push(step);
        true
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

    /// The segment just before the seat (`Start`) or just after it (`End`), if any.
    pub fn neighbour(&self, toward: Toward) -> Option<&Segment> {
        let seat = self.seat()?;
        match toward {
            Toward::Start => {
                let first = owner(&self.segments, seat.start.0);
                first.checked_sub(1).map(|at| &self.segments[at])
            }
            Toward::End => self.segments.get(owner(&self.segments, seat.end.0) + 1),
        }
    }

    /// The seat becomes the derived one: the segments the selection touches.
    pub fn settle(&mut self) {
        self.go(ModeMove::Settle);
    }
}

#[cfg(test)]
mod tests;
