//! The note editor's model, without GPUI: one note's words as a cache of its draft's, and what
//! is open. The editor shows the blocks that the selection touches (the seat) in a text area and
//! the Reader draws the rest. Each edit goes to the draft (`Taken::Edited`), and the model
//! follows the draft's writes (`NoteModel::follow`). Its words hold no `\r`.
use pulldown_cmark::{Event, Tag, TagEnd};
pub use splat_content::content::note_events as parse;
pub use splat_content::normalise_line_endings;
use std::{cell::OnceCell, ops::Range, sync::Arc};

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
use history::{Change, Edit, Joining, LinkEdit};
pub use table::excess as excess_cells;

/// Whether the Reader follows a link to this destination on the web.
pub fn web_link(destination: &str) -> bool {
    destination.starts_with("https://") || destination.starts_with("http://")
}

/// The largest character boundary of `text` at or before `at`.
pub fn floor_boundary(text: &str, at: usize) -> usize {
    text.floor_char_boundary(at)
}

/// The bytes `range` of `text`, each end moved to a character boundary in it.
pub fn slice(text: &str, range: Range<usize>) -> &str {
    let end = floor_boundary(text, range.end);
    &text[floor_boundary(text, range.start).min(end)..end]
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |found| found + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |found| at + found)
}

/// The longest common prefix and suffix that do not overlap.
fn common(old: &str, new: &str) -> (usize, usize) {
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

/// A byte of the whole note, or as [`SeatByte`] of the seat's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NoteByte(usize);

pub type SeatByte = NoteByte;

impl NoteByte {
    pub const fn new(at: usize) -> Self {
        Self(at)
    }

    pub const fn get(self) -> usize {
        self.0
    }
}

/// Where the selection was started and where its caret is, in the note or, as
/// [`ViewSelection`], in the seat's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: NoteByte,
    pub head: NoteByte,
}

pub type ViewSelection = Selection;

impl Selection {
    /// The bytes `range`, the caret at its start when `reversed`.
    pub fn of(range: Range<usize>, reversed: bool) -> Self {
        let ends = [range.start.min(range.end), range.start.max(range.end)].map(NoteByte);
        let [anchor, head] = if reversed { [ends[1], ends[0]] } else { ends };
        Self { anchor, head }
    }

    pub(crate) fn caret(at: usize) -> Self {
        Self::of(at..at, false)
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }

    pub fn reversed(self) -> bool {
        self.head < self.anchor
    }

    fn map(self, at: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: NoteByte(at(self.anchor.0)),
            head: NoteByte(at(self.head.0)),
        }
    }

    pub(crate) fn clipped(self, text: &str) -> Self {
        self.map(|at| floor_boundary(text, at))
    }
}

/// The bytes of the note that the text area holds.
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

    pub fn note(self, at: SeatByte) -> NoteByte {
        NoteByte(self.start.0 + at.0.min(self.end.0 - self.start.0))
    }

    pub fn seat(self, at: NoteByte) -> Option<SeatByte> {
        (self.start <= at && at <= self.end).then(|| NoteByte(at.0 - self.start.0))
    }

    /// The part of `selection` in the seat, as the text area holds it.
    fn clip(self, selection: Selection) -> ViewSelection {
        selection.map(|at| at.clamp(self.start.0, self.end.0) - self.start.0)
    }

    pub fn selection(self, view: ViewSelection) -> Selection {
        view.map(|at| self.note(NoteByte(at)).0)
    }
}

/// The bytes of the note that a view shows and its caret can reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Window {
    start: NoteByte,
    end: NoteByte,
}

impl Window {
    pub fn start(self) -> NoteByte {
        self.start
    }

    pub fn end(self) -> NoteByte {
        self.end
    }

    pub fn holds(self, at: usize) -> bool {
        (self.start.0..=self.end.0).contains(&at)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockKind {
    /// A run of blank lines in no block, or of bare quote marks in a quote.
    Blank,
    Paragraph,
    Heading(u8),
    /// One list item's own lines.
    Item,
    Table,
    Code,
    Html,
    Rule,
    /// A block that the caller manages (`Managed`), drawn as one line.
    Managed,
}

/// Where words from outside the text go. `before` and `then` go around them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertPlace {
    pub range: Range<usize>,
    pub before: &'static str,
    pub then: &'static str,
}

/// An empty line to show at byte `at`, written with the first words typed there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreshLine {
    pub at: usize,
    pub before: &'static str,
    pub then: &'static str,
}

/// What a link would be part of. In a table its `|` is written `\|`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkContext {
    Prose,
    Table,
}

/// Replace's edit with its match count, and the matches kept to protect a cell or a link.
#[derive(Default)]
pub struct MatchEdits {
    pub made: Option<(Edit, usize)>,
    pub kept_cells: usize,
    pub kept_links: usize,
}

/// Names the top-level quote or HTML block that the caller manages (`Splat data`).
pub type Managed = fn(&str) -> Option<String>;

/// One block's own lines, without the newline that parts it from the next segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: Range<usize>,
    pub kind: BlockKind,
    /// The start of the outer list item's line, or the segment's own.
    style_start: usize,
    /// A list item's marker with its spaces and task box. The Reader draws it in its own
    /// column, so the seat starts after it unless the selection reaches into it.
    pub mark: Option<Range<usize>>,
}

impl Segment {
    fn words_start(&self) -> usize {
        self.mark.as_ref().map_or(self.text.start, |mark| mark.end)
    }
}

/// The mark of the item whose marker is at byte `marker`, from the item's first event. Only
/// indentation and quote marks can lie before it, and its words start on its line.
fn item_mark(source: &str, marker: usize, first: &Event<'_>, at: usize) -> Option<Range<usize>> {
    let end = line_end(source, marker);
    let empty = matches!(first, Event::End(TagEnd::Item));
    let words = match first {
        _ if empty => end,
        Event::Start(Tag::Paragraph) => at,
        Event::Start(tag) if structure::block(tag) => return None,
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

struct Split {
    segments: Vec<Segment>,
    /// The byte of each task box's `[`.
    tasks: Vec<usize>,
    /// Whether the note defines a reference link.
    references: bool,
}

fn split(source: &str, managed: Option<Managed>) -> Split {
    struct Leaf {
        at: usize,
        kind: BlockKind,
        mark: Option<Range<usize>>,
    }
    let mut leaves: Vec<Leaf> = Vec::new();
    // The blocks whose blank lines are their own.
    let mut holders: Vec<Range<usize>> = Vec::new();
    let mut quotes: Vec<Range<usize>> = Vec::new();
    let mut outer_items: Vec<Range<usize>> = Vec::new();
    let mut tasks = Vec::new();
    let (mut skip_to, mut depth, mut item) = (0, 0_usize, None);
    let events = parse(source);
    let references = events.reference_definitions().iter().next().is_some();
    for (event, range) in events {
        if range.start < skip_to {
            continue;
        }
        if !matches!(event, Event::TaskListMarker(_))
            && let Some(leaf) = item.take().and_then(|item: usize| leaves.get_mut(item))
        {
            leaf.mark = item_mark(source, leaf.at, &event, range.start);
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
                quotes.push(range);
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
            Event::Start(Tag::Item) => {
                item = Some(leaves.len());
                if outer_items
                    .last()
                    .is_none_or(|last| range.start >= last.end)
                {
                    outer_items.push(line_start(source, range.start)..range.end);
                }
                BlockKind::Item
            }
            Event::Start(Tag::Table(_)) => BlockKind::Table,
            Event::Start(Tag::CodeBlock(_)) => BlockKind::Code,
            Event::Start(Tag::HtmlBlock) => BlockKind::Html,
            Event::Rule => BlockKind::Rule,
            _ => continue,
        };
        leaves.push(Leaf {
            at: range.start,
            kind,
            mark: None,
        });
        if !matches!(kind, BlockKind::Item | BlockKind::Rule) {
            holders.push(range);
        }
    }
    // One pass over the lines: a line starts a segment with the first block that starts on it,
    // as the first line of a blank run, or as the first line after one.
    let mut segments: Vec<Segment> = Vec::new();
    let mut leaves = leaves.into_iter().peekable();
    let mut holders = holders.into_iter().peekable();
    let mut quotes = quotes.into_iter().peekable();
    let mut outer_items = outer_items.into_iter().peekable();
    let (mut start, mut quoted_to, mut in_run) = (0, 0, false);
    for line in source.split('\n') {
        let end = start + line.len();
        while holders.next_if(|block| block.end <= start).is_some() {}
        while let Some(quote) = quotes.next_if(|quote| quote.start <= end) {
            quoted_to = quoted_to.max(quote.end);
        }
        let mut leaf = None;
        while let Some(next) = leaves.next_if(|leaf| leaf.at <= end) {
            leaf = leaf.or((next.at >= start).then_some(next));
        }
        let blank = holders.peek().is_none_or(|block| block.start > end)
            && match line.trim_matches([' ', '\t']) {
                "" => true,
                marks => quoted_to >= end && marks.trim_matches([' ', '\t', '>']).is_empty(),
            };
        let begins = match leaf {
            Some(leaf) => Some((leaf.kind, leaf.mark)),
            None if blank && !in_run => Some((BlockKind::Blank, None)),
            None if !blank && (in_run || segments.is_empty()) => Some((BlockKind::Paragraph, None)),
            None => None,
        };
        if let Some((kind, mark)) = begins {
            if let Some(last) = segments.last_mut() {
                last.text.end = start - 1;
            }
            while outer_items.next_if(|item| item.end <= start).is_some() {}
            segments.push(Segment {
                text: start..source.len(),
                kind,
                mark,
                style_start: outer_items
                    .peek()
                    .map_or(start, |item| item.start.min(start)),
            });
        }
        in_run = blank;
        start = end + 1;
    }
    Split {
        segments,
        tasks,
        references,
    }
}

/// The source's segments. A caret at a byte is in the last one that starts at or before it.
pub fn segments(source: &str) -> Vec<Segment> {
    segments_with(source, None)
}

pub fn segments_with(source: &str, managed: Option<Managed>) -> Vec<Segment> {
    split(source, managed).segments
}

fn owner(segments: &[Segment], at: usize) -> usize {
    segments
        .partition_point(|segment| segment.text.start <= at)
        .saturating_sub(1)
}

/// The blocks that a selection touches, from the first one's words when it is a list item.
fn derived(segments: &[Segment], selection: Selection) -> Seat {
    let range = selection.range();
    let first = &segments[owner(segments, range.start)];
    let words = first.words_start();
    Seat {
        cell: None,
        start: NoteByte(if range.start < words {
            first.text.start
        } else {
            words
        }),
        end: NoteByte(segments[owner(segments, range.end)].text.end),
    }
}

/// The seat of `selection` in `source`.
pub fn seat(source: &str, selection: Selection) -> Seat {
    derived(&segments(source), selection.clipped(source))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toward {
    Start,
    End,
}

/// What is open. Only `NoteModel::go_in` moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    AtRest,
    Open {
        selection: Selection,
        seat: Seat,
    },
    /// The left button is held over a drag. The seat stays as it was, so no block opens or
    /// closes under the pointer. Every other move ends the hold.
    Holding {
        selection: Selection,
        seat: Option<Seat>,
    },
}

#[derive(Clone, Copy, Debug)]
enum ModeMove {
    /// Open with this selection.
    Open(Selection),
    /// This selection when something is open.
    Place(Selection),
    /// A move or an edit in the text area.
    Track(Selection, Seat),
    /// Take the next block into the seat, until the next `Settle`.
    Widen(Toward),
    /// The seat becomes the blocks that the selection touches.
    Settle,
    Hold(Selection),
}

/// What the text area must show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub selection: ViewSelection,
}

/// What `take_display` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    Same,
    /// Only the selection changed.
    Moved,
    /// The DM's edit, for the draft to take.
    Edited(Edit),
}

/// How the model follows the draft's words.
#[derive(Clone, Copy, Debug)]
pub enum Follow<'a> {
    /// The changes from the words it holds, each with the selection it states.
    Changes(&'a [(Change, Option<history::Placement>)]),
    /// Other words: the caret keeps its byte.
    Whole,
}

/// Counts the changes of a model's words.
pub type Revision = u64;

/// A value kept for a later event. It can be read only while the words are the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamped<T> {
    value: T,
    revision: Revision,
}

impl<T> Stamped<T> {
    pub fn map<U>(self, map: impl FnOnce(T) -> U) -> Stamped<U> {
        Stamped {
            value: map(self.value),
            revision: self.revision,
        }
    }
}

/// How a view of a part of the note finds its part.
#[derive(Clone)]
pub enum PartRule {
    /// The Notes panel: from this byte to the note's end. It follows Undo above the part.
    ToTheEnd(fn(&str) -> usize),
    /// A section tile: these bytes. Only its own edit takes its caret out of the part.
    Bounded(Bounds),
}

pub type Bounds = std::rc::Rc<dyn Fn(&str) -> Range<usize>>;

/// The part as `find_part` last found it.
#[derive(Clone)]
struct Part {
    rule: PartRule,
    range: Range<usize>,
    /// A section whose heading is followed at once by the next: `range` is the place between.
    no_line: bool,
}

/// What came since the view's last edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Since {
    /// Nothing: the next edit can join the last.
    #[default]
    Edit,
    Move,
    /// The DM placed the caret where a row's words start.
    TypingPosition,
    /// The caret is on an empty row that is not written yet.
    FreshLine(FreshLine),
}

/// One note in the editor.
#[derive(Clone)]
pub struct NoteModel {
    source: String,
    /// Every block is shown as Markdown.
    source_view: bool,
    projection: OnceCell<Option<Arc<projection::Projection>>>,
    /// The stars that a formatting key at a caret puts around the next words typed.
    pending_stars: usize,
    segments: Vec<Segment>,
    tasks: Vec<usize>,
    references: bool,
    mode: Mode,
    part: Option<Part>,
    revision: Revision,
    /// The change that made `revision`, when it was one.
    last_change: Option<Change>,
    since: Since,
    managed: Option<Managed>,
}

impl NoteModel {
    pub fn new(source: impl Into<String>) -> Self {
        let mut model = Self {
            source: normalise_line_endings(&source.into()).into_owned(),
            source_view: false,
            projection: OnceCell::new(),
            pending_stars: 0,
            segments: Vec::new(),
            tasks: Vec::new(),
            references: false,
            mode: Mode::AtRest,
            part: None,
            revision: 0,
            last_change: None,
            since: Since::Edit,
            managed: None,
        };
        model.resplit();
        model
    }

    /// The model of a view that shows a part of the note.
    #[must_use]
    pub fn with_part(mut self, rule: PartRule) -> Self {
        self.part = Some(Part {
            rule,
            range: 0..0,
            no_line: false,
        });
        self.find_part();
        self
    }

    /// Find the part again in the words, as whole segments.
    fn find_part(&mut self) {
        let Some(part) = &mut self.part else {
            return;
        };
        let len = self.source.len();
        let range = match &part.rule {
            PartRule::ToTheEnd(start) => start(&self.source)..len,
            PartRule::Bounded(rule) => rule(&self.source),
        };
        let start = floor_boundary(&self.source, range.start);
        part.no_line = matches!(part.rule, PartRule::Bounded(_))
            && range.is_empty()
            && !(start == len && self.source.ends_with('\n'));
        part.range = if part.no_line {
            start..start
        } else {
            let last = if range.end >= len {
                len
            } else {
                range.end.saturating_sub(1).max(start)
            };
            let first = owner(&self.segments, start);
            let last = owner(&self.segments, last).max(first);
            self.segments[first].text.start..self.segments[last].text.end
        };
    }

    /// The empty line at the caret, or the place of a part with no line.
    fn gap(&self) -> Option<FreshLine> {
        self.fresh_line().or_else(|| {
            let at = self.part.as_ref().filter(|part| part.no_line)?.range.start;
            let own_line = at == 0 || self.source[..at].ends_with('\n');
            Some(FreshLine {
                at,
                before: if own_line { "" } else { "\n" },
                then: if at < self.source.len() { "\n" } else { "" },
            })
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn selection(&self) -> Option<Selection> {
        match self.mode {
            Mode::AtRest => None,
            Mode::Open { selection, .. } | Mode::Holding { selection, .. } => Some(selection),
        }
    }

    pub fn seat(&self) -> Option<Seat> {
        match self.mode {
            Mode::AtRest => None,
            Mode::Open { seat, .. } => Some(seat),
            Mode::Holding { seat, .. } => seat,
        }
    }

    pub fn holding(&self) -> bool {
        matches!(self.mode, Mode::Holding { .. })
    }

    fn owner(&self, at: usize) -> &Segment {
        &self.segments[owner(&self.segments, at)]
    }

    fn managed_at(&self, at: usize) -> bool {
        self.owner(at).kind == BlockKind::Managed
    }

    /// The bytes in which a press at `at` reads a word or a line.
    pub fn press_text(&self, at: NoteByte) -> Range<usize> {
        match self.seat().filter(|seat| seat.seat(at).is_some()) {
            Some(seat) => seat.range(),
            None => self.owner(at.0).text.clone(),
        }
    }

    /// The part of a held selection that the Reader shows, on each side of the seat.
    pub fn drawn_selection(&self) -> Vec<Range<usize>> {
        let Mode::Holding { selection, seat } = self.mode else {
            return Vec::new();
        };
        let selection = selection.range();
        let seat = seat.map_or(selection.end..selection.end, Seat::range);
        [
            selection.start..selection.end.min(seat.start),
            selection.start.max(seat.end)..selection.end,
        ]
        .into_iter()
        .filter(|range| range.start < range.end)
        .collect()
    }

    /// Up and Down cross a closed managed block in one step.
    pub fn past_managed(&self, from: NoteByte, head: NoteByte) -> NoteByte {
        let (start, target) = (owner(&self.segments, from.0), owner(&self.segments, head.0));
        if self.source_view || start == target || !self.managed_at(head.0) {
            return head;
        }
        let plain = |segment: &&Segment| segment.kind != BlockKind::Managed;
        let at = if head > from {
            let next = self.segments[target..].iter().find(plain);
            next.map(Segment::words_start)
        } else {
            let last = self.segments[..target].iter().rfind(plain);
            last.map(|segment| segment.text.end)
        };
        at.filter(|&at| self.window().holds(at))
            .map_or(from, |at| self.byte(at))
    }

    /// The kind of the seat's block, when the seat is exactly one.
    pub fn seat_kind(&self) -> Option<BlockKind> {
        let seat = self.seat()?;
        let segment = self.owner(seat.start.0);
        let starts = [segment.text.start, segment.words_start()].contains(&seat.start.0);
        (starts && segment.text.end == seat.end.0).then_some(segment.kind)
    }

    /// Where the words of the source line that starts at `line_start` begin.
    pub fn line_words_start(&self, line_start: usize) -> usize {
        let segment = self.owner(line_start);
        if segment.text.start == line_start {
            segment.words_start()
        } else {
            line_start
        }
    }

    /// The seat's Markdown and the selection in it.
    pub fn view(&self) -> Option<View<'_>> {
        let seat = self.seat()?;
        Some(View {
            text: &self.source[seat.range()],
            selection: seat.clip(self.selection()?),
        })
    }

    /// The source to style and the byte in it where the seat starts. A nested item's indentation
    /// needs its parent.
    pub fn style_source(&self) -> (&str, usize) {
        let Some(seat) = self.seat().filter(|_| self.fresh_line().is_none()) else {
            return ("", 0);
        };
        let range = seat.range();
        let start = match seat.cell {
            Some(_) => range.start,
            None => self.owner(range.start).style_start,
        };
        (&self.source[start..range.end], range.start - start)
    }

    /// The words changed.
    fn resplit(&mut self) {
        self.cancel_style();
        self.projection.take();
        let split = split(&self.source, self.managed);
        self.segments = split.segments;
        self.tasks = split.tasks;
        self.references = split.references;
        self.find_part();
        self.revision += 1;
        self.last_change = None;
    }

    pub fn set_managed(&mut self, managed: Option<Managed>) {
        let same = match (self.managed, managed) {
            (Some(was), Some(now)) => std::ptr::fn_addr_eq(was, now),
            (was, now) => was.is_none() && now.is_none(),
        };
        if !same {
            self.managed = managed;
            self.resplit();
            self.go(ModeMove::Settle);
        }
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn stamp<T>(&self, value: T) -> Stamped<T> {
        Stamped {
            value,
            revision: self.revision,
        }
    }

    pub fn read<'a, T>(&self, kept: &'a Stamped<T>) -> Option<&'a T> {
        (kept.revision == self.revision).then_some(&kept.value)
    }

    /// The one change since a value was kept, if there was exactly one.
    fn change_since<T>(&self, kept: &Stamped<T>) -> Option<Change> {
        self.last_change
            .filter(|_| kept.revision + 1 == self.revision)
    }

    /// Byte `at` of the blocks as they were drawn when `like` was stamped.
    pub fn drawn<U>(&self, like: &Stamped<U>, at: usize) -> Stamped<NoteByte> {
        Stamped {
            value: NoteByte(at),
            revision: like.revision,
        }
    }

    /// A kept byte in the words now, across one change at most.
    pub fn carry(&self, kept: &Stamped<NoteByte>) -> Option<NoteByte> {
        let at = kept.value.0;
        if self.read(kept).is_some() {
            return Some(self.byte(at));
        }
        Some(self.byte(self.change_since(kept)?.covering(at..at).start))
    }

    /// A kept range that the DM types at the end of (`[[` and the words after it), across one
    /// change at its end.
    pub fn typed_range(&self, kept: &Stamped<Range<NoteByte>>) -> Option<Range<NoteByte>> {
        let range = kept.value.clone();
        if self.read(kept).is_some() {
            return Some(range);
        }
        let change = self.change_since(kept)?;
        let at_end = [change.at, change.at + change.old].contains(&range.end.0);
        (at_end && change.at >= range.start.0)
            .then(|| range.start..self.byte(change.at + change.new))
    }

    /// What a link at byte `at` would be part of, or `None` where no link goes.
    pub fn link_context(&self, at: usize) -> Option<LinkContext> {
        let at = floor_boundary(&self.source, at);
        let in_front = self.source.strip_prefix("---\n").is_some_and(|front| {
            let end = front.find("\n---");
            end.is_none_or(|end| at <= 4 + end + 4)
        });
        // A comment that is not closed runs on to the end of the words, the end too.
        let in_comment = |comment: &Range<usize>| {
            let open = comment.len() < 4 || !self.source[comment.clone()].ends_with("%%");
            comment.start < at && (at < comment.end || (open && at == comment.end))
        };
        if in_front || comments::comments(&self.source).iter().any(in_comment) {
            return None;
        }
        let segment = self.owner(at);
        let context = match segment.kind {
            BlockKind::Code | BlockKind::Html | BlockKind::Managed => return None,
            BlockKind::Table => LinkContext::Table,
            _ => LinkContext::Prose,
        };
        let inside = at - segment.text.start;
        let in_code = parse(&self.source[segment.text.clone()]).any(|(event, range)| {
            matches!(event, Event::Code(_) | Event::InlineHtml(_))
                && range.start < inside
                && inside < range.end
        });
        (!in_code).then_some(context)
    }

    pub fn link_context_for(&self, range: &Range<usize>) -> Option<LinkContext> {
        self.can_pick(range)
            .then(|| self.link_context(range.start))?
    }

    /// Where a link or an image goes: over the selection, else at the end of what the view shows.
    pub fn insert_place(&self) -> InsertPlace {
        let end = self.window().end.0;
        self.insertion(self.selection().map_or(end..end, Selection::range))
    }

    /// Where a drop at `at` goes.
    pub fn drop_place(&self, at: NoteByte) -> InsertPlace {
        let at = self.byte(at.0).0;
        self.insertion(at..at)
    }

    fn insertion(&self, range: Range<usize>) -> InsertPlace {
        let line = self.gap().filter(|line| range == (line.at..line.at));
        let (before, then) = line.map_or(("", ""), |line| (line.before, line.then));
        InsertPlace {
            range,
            before,
            then,
        }
    }

    /// What parts two embeds of one drop: a space in a table or an item, else a line break with
    /// the line's quote marks.
    pub fn joiner(&self, at: usize) -> String {
        let at = floor_boundary(&self.source, at);
        if matches!(self.owner(at).kind, BlockKind::Table | BlockKind::Item) {
            return " ".to_owned();
        }
        let line = &self.source[line_start(&self.source, at)..];
        let marks = &line[..line.len() - line.trim_start_matches(['>', ' ', '\t']).len()];
        format!("\n{}", if marks.contains('>') { marks } else { "" })
    }

    /// Byte `at` brought into the window.
    pub fn byte(&self, at: usize) -> NoteByte {
        let window = self.window();
        NoteByte(self.in_words(at.clamp(window.start.0, window.end.0)))
    }

    fn in_words(&self, at: usize) -> usize {
        let at = floor_boundary(&self.source, at);
        at.min(self.owner(at).text.end)
    }

    pub fn caret(&self, at: usize) -> Selection {
        self.select(at..at, false)
    }

    pub fn select(&self, range: Range<usize>, reversed: bool) -> Selection {
        Selection::of(range, reversed).map(|at| self.byte(at).0)
    }

    /// Move the mode. An open cell stays open while the selection fits in its table's cells.
    fn go(&mut self, to: ModeMove) {
        let cell = self
            .active_cell()
            .filter(|_| !matches!(to, ModeMove::Track(..)));
        let table = cell.and_then(|cell| {
            self.table_at(cell.table)
                .filter(|table| table.range.start == cell.table)
        });
        self.go_in(to, table.as_ref());
    }

    fn go_in(&mut self, to: ModeMove, table: Option<&table::Table>) {
        if !matches!(to, ModeMove::Settle) {
            self.cancel_style();
        }
        let before = self.seat();
        let gap = self.gap().map(|line| NoteByte(line.at));
        // A caret on a line that is not written has a seat of no bytes, never the next block's.
        let seat_of = |selection: Selection| match gap {
            Some(at) if selection.anchor == at && selection.head == at => Seat {
                cell: None,
                start: at,
                end: at,
            },
            _ => derived(&self.segments, selection),
        };
        let held = self.selection().map(|selection| {
            let seat = before.unwrap_or_else(|| seat_of(selection));
            (selection, seat)
        });
        let open = match (to, held) {
            (ModeMove::Hold(selection), _) => {
                self.mode = Mode::Holding {
                    selection,
                    seat: before,
                };
                return;
            }
            (ModeMove::Open(selection), _) | (ModeMove::Place(selection), Some(_)) => {
                Some((selection, seat_of(selection)))
            }
            (_, None) => None,
            (ModeMove::Track(selection, seat), _) => Some((selection, seat)),
            (ModeMove::Widen(toward), Some((selection, seat))) => {
                Some((selection, self.widened(seat, toward).unwrap_or(seat)))
            }
            (ModeMove::Settle, Some((selection, _))) => Some((selection, seat_of(selection))),
        };
        self.mode = open.map_or(Mode::AtRest, |(selection, seat)| Mode::Open {
            selection,
            seat,
        });
        if let Some(table) = table.filter(|_| !self.source_view) {
            self.fit_cell(table);
        }
        if self.seat() != before {
            self.projection.take();
        }
    }

    /// The seat with its first item's mark, else with the next segment in the window.
    fn widened(&self, seat: Seat, toward: Toward) -> Option<Seat> {
        // A cell escapes its pipes, so its seat never takes a separator.
        if seat.cell.is_some() {
            return None;
        }
        let first = self.owner(seat.start.0).text.start;
        if toward == Toward::Start && first < seat.start.0 {
            return Some(Seat {
                start: NoteByte(first),
                ..seat
            });
        }
        if toward == Toward::End && self.owner(seat.end.0).text.end != seat.end.0 {
            return None;
        }
        let next = &self.beside(seat, toward)?.text;
        Some(match toward {
            Toward::Start => Seat {
                start: NoteByte(next.start),
                ..seat
            },
            Toward::End => Seat {
                end: NoteByte(next.end),
                ..seat
            },
        })
    }

    /// The segment next to the seat's blocks, in the window.
    fn beside(&self, seat: Seat, toward: Toward) -> Option<&Segment> {
        let window = self.window();
        let (at, edge) = match toward {
            Toward::Start => (seat.start.0, window.start.0),
            Toward::End => (seat.end.0, window.end.0),
        };
        let (at, edge) = (owner(&self.segments, at), owner(&self.segments, edge));
        match toward {
            Toward::Start => (at > edge).then(|| &self.segments[at - 1]),
            Toward::End => (at < edge).then(|| &self.segments[at + 1]),
        }
    }

    pub fn neighbour(&self, toward: Toward) -> Option<&Segment> {
        let seat = self.seat()?;
        let own = self.owner(seat.start.0);
        // A line that is not written lies after the block that owns its byte.
        if toward == Toward::Start && self.fresh_line().is_some() && own.text.start < seat.start.0 {
            return Some(own);
        }
        self.beside(seat, toward)
    }

    /// The whole note, or its part widened to the blocks that the selection and the seat touch:
    /// no change of the words moves a caret out of what the view shows.
    pub fn window(&self) -> Window {
        let mut shown = 0..self.source.len();
        if let Some(part) = &self.part {
            shown = part.range.clone();
            let bounded = matches!(part.rule, PartRule::Bounded(_));
            let gap = self.gap().filter(|_| bounded).map(|line| line.at..line.at);
            let held = [
                self.selection().map(Selection::range),
                self.seat().map(Seat::range),
            ];
            for range in held.into_iter().flatten() {
                let blocks = if gap.as_ref() == Some(&range) {
                    range
                } else {
                    self.owner(range.start).text.start..self.owner(range.end).text.end
                };
                shown = shown.start.min(blocks.start)..shown.end.max(blocks.end);
            }
        }
        Window {
            start: NoteByte(shown.start),
            end: NoteByte(shown.end),
        }
    }

    pub fn set_selection(&mut self, selection: Selection) {
        self.since = Since::Move;
        self.go(ModeMove::Open(selection.map(|at| self.byte(at).0)));
    }

    /// Open an empty line. The next move cancels it.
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

    pub fn fresh_line(&self) -> Option<FreshLine> {
        match self.since {
            Since::FreshLine(line) => Some(line),
            _ => None,
        }
    }

    /// A click or a plain vertical move to where a row's words start.
    pub fn set_typing_caret(&mut self, at: NoteByte) {
        // The window ends past a last table's final pipe: go into its last cell.
        if at == self.window().end && self.uses_cells() {
            self.move_to_edge(Toward::End);
        } else {
            self.set_selection(self.caret(at.0));
        }
        self.since = Since::TypingPosition;
    }

    /// Open at the window's start when at rest.
    pub fn open(&mut self) {
        if self.mode == Mode::AtRest {
            self.move_to_edge(Toward::Start);
        }
    }

    /// Take the draft's words. A note at rest opens only for a selection that a change states. A
    /// section tile does not take one outside its part.
    pub fn follow(&mut self, words: &str, follow: Follow<'_>) {
        let words = normalise_line_endings(words);
        let same = words == self.source;
        let mut own = self.selection();
        let mut after = own;
        let mut stated = None;
        let mut change = None;
        match follow {
            Follow::Changes(changes) => {
                for (next, states) in changes {
                    own = own.map(|own| next.kept(own));
                    stated = states.or(stated);
                    after = states.map_or(after.map(|after| next.kept(after)), |states| {
                        Some(states.selection)
                    });
                }
                if let [(only, _)] = changes {
                    change = Some(*only);
                }
            }
            Follow::Whole if !same => after = own.map(|own| Selection::caret(own.head.0)),
            Follow::Whole => {}
        }
        if same {
            self.revision += 1;
            self.last_change = None;
        } else {
            self.source = words.into_owned();
            self.resplit();
            self.last_change = change;
            if let Some(part) = &self.part
                && matches!(part.rule, PartRule::Bounded(_))
            {
                let part = part.range.clone();
                let outside = |selection: Selection| {
                    let range = selection.range();
                    range.start < part.start || part.end < range.end
                };
                if stated.is_some() && after.is_some_and(outside) {
                    stated = None;
                    after = own;
                }
                after = after.map(|after| after.map(|at| at.clamp(part.start, part.end)));
            }
        }
        if stated.is_none() || !matches!(self.since, Since::Edit | Since::Move) {
            self.since = Since::Move;
        }
        let after = after.unwrap_or_default().map(|at| self.in_words(at));
        match stated {
            Some(stated) => self.go_after_edit(ModeMove::Open(after), stated.cell),
            None => self.go_after_edit(ModeMove::Place(after), self.active_cell().is_some()),
        };
    }

    /// Whether an edit can open a cell: the view does not show a table as source.
    fn uses_cells(&self) -> bool {
        self.active_cell().is_some()
            || (!self.source_view && self.seat_kind() != Some(BlockKind::Table))
    }

    /// Go to the selection an edit leaves, in its cell when it is in a table. Says whether it is.
    fn go_after_edit(&mut self, to: ModeMove, cells: bool) -> bool {
        let table = match to {
            ModeMove::Open(after) | ModeMove::Place(after) if cells => self.table_at(after.head.0),
            _ => None,
        };
        self.go_in(to, table.as_ref());
        table.is_some()
    }

    /// Check or clear the task box at byte `at`.
    pub fn toggle_task(&mut self, at: NoteByte) -> Option<Edit> {
        let at = at.0;
        if !self.tasks.contains(&at) {
            return None;
        }
        let done = self.source.get(at..at + 3)? == "[ ]";
        self.source
            .replace_range(at + 1..at + 2, if done { "x" } else { " " });
        self.resplit();
        Some(Edit::task(at, done))
    }

    /// The edit of a formatting key, when `reader` agrees with what it declares.
    pub fn markdown_proposal(
        &self,
        key: markdown_keys::MarkdownKey,
        reader: impl FnOnce(&str, &markdown_keys::Proposal) -> bool,
    ) -> Option<markdown_keys::Proposal> {
        let selection = self.selection()?;
        if let Some(line) = self.fresh_line() {
            let mut proposal = markdown_keys::markdown_key(key, "", 0..0, false)
                .filter(|proposal| reader("", proposal))?;
            let edit = &mut proposal.edit;
            edit.range = selection.range();
            edit.before = selection;
            edit.after = Selection::caret(line.at + line.before.len() + edit.after.head.0);
            edit.text = format!("{}{}{}", line.before, edit.text, line.then);
            return Some(proposal);
        }
        let range = selection.range();
        if self.managed_at(range.start)
            || self.managed_at(range.end)
            || (key == markdown_keys::MarkdownKey::Enter && self.touches_hidden_comment(&range))
        {
            return None;
        }
        let cell = self.seat().filter(|seat| seat.cell.is_some());
        let proposal = markdown_keys::propose(key, &self.source, selection, cell.map(Seat::range))?;
        let edit = &proposal.edit.range;
        let cuts_managed = self.segments.iter().any(|segment| {
            segment.kind == BlockKind::Managed
                && segment.text.start < edit.end
                && edit.start < segment.text.end
        });
        (!cuts_managed && reader(&self.source, &proposal)).then_some(proposal)
    }

    /// Make a formatting key's edit. At a caret in formatted text the marks wait for the words.
    pub fn markdown_key(
        &mut self,
        key: markdown_keys::MarkdownKey,
        reader: impl FnOnce(&str, &markdown_keys::Proposal) -> bool,
    ) -> Option<Edit> {
        let proposal = self.markdown_proposal(key, reader)?;
        if !self.source_view
            && proposal.declared == markdown_keys::Declared::Pair
            && proposal.edit.range.is_empty()
        {
            self.toggle_stars(key);
            return None;
        }
        Some(self.write(proposal.edit))
    }

    pub fn in_list_item(&self) -> bool {
        self.fresh_line().is_none()
            && self.selection().is_some_and(|selection| {
                markdown_keys::in_list_item(&self.source, selection.range())
            })
    }

    /// A web address pasted over words makes them a link.
    pub fn paste_link(
        &mut self,
        pasted: &str,
        reader: impl FnOnce(&str, &markdown_keys::LinkProposal) -> bool,
    ) -> Option<Edit> {
        let selection = self.selection()?;
        let range = selection.range();
        if !self.can_pick(&range) {
            return None;
        }
        let proposal = markdown_keys::link_over(&self.source, range, selection.reversed(), pasted)?;
        reader(&self.source, &proposal).then(|| self.write(proposal.edit))
    }

    /// Replace each of `ranges` that is `still` a match, as one edit. It leaves a match in a
    /// managed block, and one whose replacement would change a link's destination or a cell.
    pub fn replace_matches(
        &mut self,
        ranges: &[Range<usize>],
        with: &str,
        still: impl Fn(&str, &Range<usize>) -> bool,
    ) -> MatchEdits {
        let with = normalise_line_endings(with);
        let window = self.window();
        let mut kept: Vec<Range<usize>> = Vec::new();
        for range in ranges {
            if range.start < range.end
                && window.holds(range.start)
                && window.holds(range.end)
                && self.source.get(range.clone()).is_some()
                && kept.last().is_none_or(|last| last.end <= range.start)
                && !self.managed_at(range.start)
                && !self.managed_at(range.end)
                && still(&self.source, range)
            {
                kept.push(range.clone());
            }
        }
        let literal = self.source_view.then_some(window.start.0..window.end.0);
        let kept_links = projection::adjust_matches(&self.source, &mut kept, &with, literal);
        let mut safe = Vec::with_capacity(kept.len());
        for group in kept.chunk_by(|a, b| self.owner(a.start) == self.owner(b.start)) {
            if self.owner(group[0].start).kind != BlockKind::Table {
                safe.extend_from_slice(group);
            } else if let Some(table) = self.table_at(group[0].start) {
                table.keep_matches(&self.source, group, &with, &mut safe);
            }
        }
        let made = safe.first().zip(safe.last()).map(|(first, last)| {
            let span = first.start..last.end;
            let text = replaced_text(&self.source, span.clone(), &safe, &with);
            let before = self
                .selection()
                .unwrap_or_else(|| Selection::caret(span.start));
            let after = Selection::caret(span.start + text.len());
            (Edit::exact(span, text, before, after), safe.len())
        });
        MatchEdits {
            made: made.map(|(edit, count)| (self.write(edit), count)),
            kept_cells: kept.len() - safe.len(),
            kept_links,
        }
    }

    /// Whether a link can be written over these bytes.
    pub fn can_pick(&self, range: &Range<usize>) -> bool {
        self.source.get(range.clone()).is_some()
            && !self.managed_at(range.start)
            && !self.managed_at(range.end)
            && !self.touches_hidden_comment(range)
    }

    /// Write a link, or take one out again.
    pub fn pick(&mut self, range: Range<usize>, text: &str, action: LinkEdit) -> Option<Edit> {
        if !self.can_pick(&range) {
            return None;
        }
        let before = self
            .selection()
            .unwrap_or_else(|| Selection::caret(range.start));
        let caret = Selection::caret(range.start + text.len());
        let (joining, after) = match action {
            LinkEdit::Cancel(selection) => (Joining::Cancel, selection),
            LinkEdit::Insert => (Joining::Alone, caret),
            LinkEdit::UndoFile => (Joining::UndoFile, caret),
        };
        Some(self.write(Edit {
            joining,
            ..Edit::exact(range, text.to_owned(), before, after)
        }))
    }

    fn replace_bytes(&mut self, range: Range<usize>, text: &str) {
        self.source.replace_range(range.clone(), text);
        self.resplit();
        self.last_change = Some(Change {
            at: range.start,
            old: range.len(),
            new: text.len(),
        });
    }

    /// Make an edit that does not come from the text area, and say whether it touches a cell.
    fn write(&mut self, mut edit: Edit) -> Edit {
        if self.fresh_line().is_some() {
            self.since = Since::Move;
        }
        let from_cell = self.active_cell().is_some();
        let cells = self.uses_cells();
        self.replace_bytes(edit.range.clone(), &edit.text);
        let after = edit.after.map(|at| self.in_words(at));
        edit.cell = self.go_after_edit(ModeMove::Place(after), cells) || from_cell;
        edit
    }

    /// Take the first item's mark into the seat, for a key that acts from the line's start.
    pub fn widen_by_mark(&mut self) -> bool {
        self.fresh_line().is_none()
            && self.seat().is_some_and(|seat| {
                let segment = self.owner(seat.start.0);
                segment.mark.is_some() && segment.words_start() == seat.start.0
            })
            && self.widen(Toward::Start)
    }

    /// Take the next segment into the seat. False when there is none.
    pub fn widen(&mut self, toward: Toward) -> bool {
        let before = self.seat();
        self.go(ModeMove::Widen(toward));
        self.seat() != before
    }

    /// Widen over blank lines to the next words.
    pub fn widen_to_words(&mut self, toward: Toward) -> bool {
        let mut widened = false;
        while self.widen(toward) {
            widened = true;
            let edge = self.seat().map(|seat| match toward {
                Toward::Start => seat.start.0,
                Toward::End => seat.end.0,
            });
            if edge.is_none_or(|at| self.owner(at).kind != BlockKind::Blank) {
                break;
            }
        }
        widened
    }

    /// The seat becomes the blocks that the selection touches. A hold ends.
    pub fn settle(&mut self) {
        if self.holding() {
            self.end_hold(None);
        } else {
            self.go(ModeMove::Settle);
        }
    }

    /// Hold the selection from `anchor` to `head` while the left button is down.
    pub fn hold(&mut self, anchor: NoteByte, head: NoteByte) {
        self.go(ModeMove::Hold(Selection {
            anchor: self.byte(anchor.0),
            head: self.byte(head.0),
        }));
    }

    /// The held range becomes the selection.
    pub fn end_hold(&mut self, head: Option<NoteByte>) {
        if let Mode::Holding { selection, seat } = self.mode {
            let head = head.unwrap_or(selection.head).0;
            let selection = self.drawn_range(selection.anchor.0, head, seat.map(Seat::range));
            self.since = Since::Move;
            self.go(ModeMove::Open(selection));
        }
    }

    /// The selection that a drag from `anchor` to `head` ends with, when it held `seat`. A drag
    /// over drawn words takes a link and a managed block whole; in the open block it can take
    /// part of a link's label.
    pub fn drawn_range(&self, anchor: usize, head: usize, seat: Option<Range<usize>>) -> Selection {
        let (anchor, head) = (self.byte(anchor).0, self.byte(head).0);
        let reversed = head < anchor;
        let mut range = anchor.min(head)..anchor.max(head);
        let seat = seat.filter(|seat| {
            let stops = seat.start..=seat.end;
            stops.contains(&anchor) || stops.contains(&head)
        });
        if self.source_view
            || seat
                .as_ref()
                .is_some_and(|seat| seat.start <= range.start && range.end <= seat.end)
        {
            return self.select(range, reversed);
        }
        // From the open block's first stop the drag takes its hidden prefix too.
        if let Some(seat) = seat.as_ref().filter(|seat| seat.contains(&range.start))
            && let Some(map) = self.projection()
            && map.shown(range.start - seat.start) == 0
        {
            range.start = seat.start;
        }
        let managed: Vec<_> = self
            .segments
            .iter()
            .filter(|segment| segment.kind == BlockKind::Managed)
            .map(|segment| segment.text.clone())
            .collect();
        let grow = if seat.is_some() {
            markdown_keys::select_editing
        } else {
            markdown_keys::select_drawn
        };
        self.select(grow(&self.source, range, &managed), reversed)
    }
}

/// The bytes `span` of `source` with each of `matches` replaced.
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

#[cfg(test)]
mod tests;
