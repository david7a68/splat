//! The note editor's model, without GPUI: a cache of the draft's words, and the open blocks (the
//! seat) that a text area shows. Its words hold no `\r`.
use pulldown_cmark::{Event, Tag, TagEnd};
pub use splat_content::content::note_events as parse;
pub use splat_content::normalise_line_endings;
use std::{cell::OnceCell, ops::Range, sync::Arc};

pub mod callout;
pub mod comments;
mod display;
pub(crate) use display::normalised_at;
pub use display::{CopiedNote, HIDDEN_WORDS, KEEPS_WORDS, NO_STYLE, NotePaste};
pub mod folds;
pub mod history;
pub mod markdown_keys;
pub mod projection;
mod reader;
mod rest;
pub mod table;
use history::{Change, Edit, Joining, LinkEdit, Placement};
pub use table::excess as excess_cells;

pub fn web_link(destination: &str) -> bool {
    destination.starts_with("https://") || destination.starts_with("http://")
}

const fn is_block(tag: &Tag) -> bool {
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

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |found| found + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |found| at + found)
}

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

    pub(crate) fn caret(at: usize) -> Self {
        Self::of(at..at, false)
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }

    pub fn reversed(self) -> bool {
        self.head < self.anchor
    }

    pub(crate) fn map(self, at: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: NoteByte(at(self.anchor.0)),
            head: NoteByte(at(self.head.0)),
        }
    }

    pub(crate) fn clipped(self, text: &str) -> Self {
        self.map(|at| floor_boundary(text, at))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Seat {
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

    fn clip(self, selection: Selection) -> ViewSelection {
        selection.map(|at| at.clamp(self.start.0, self.end.0) - self.start.0)
    }

    pub fn selection(self, view: ViewSelection) -> Selection {
        view.map(|at| self.note(NoteByte(at)).0)
    }
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertPlace {
    pub range: Range<usize>,
    pub before: &'static str,
    pub then: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreshLine {
    pub at: usize,
    pub before: &'static str,
    pub then: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkContext {
    Prose,
    Table,
}

#[derive(Default)]
pub struct MatchEdits {
    pub made: Option<(Edit, usize)>,
    pub kept_cells: usize,
    pub kept_links: usize,
}

pub type Managed = fn(&str) -> Option<String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: Range<usize>,
    pub kind: BlockKind,
    pub(crate) style_start: usize,
    /// A list item's marker with its spaces and task box. The seat starts after it.
    pub mark: Option<Range<usize>>,
}

impl Segment {
    fn words_start(&self) -> usize {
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
struct Split {
    segments: Vec<Segment>,
    tasks: Vec<usize>,
    references: bool,
}

fn split(source: &str, managed: Option<Managed>) -> Split {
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
    let references = events.reference_definitions().iter().next().is_some();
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

fn owner(segments: &[Segment], at: usize) -> usize {
    segments
        .partition_point(|segment| segment.text.start <= at)
        .saturating_sub(1)
}

fn derived(segments: &[Segment], selection: Selection) -> Seat {
    let range = selection.range();
    let first = &segments[owner(segments, range.start)];
    let words = first.words_start();
    let on_mark = range.start < words;
    Seat {
        cell: None,
        start: NoteByte(if on_mark { first.text.start } else { words }),
        end: NoteByte(segments[owner(segments, range.end)].text.end),
    }
}

pub fn seat(source: &str, selection: Selection) -> Seat {
    derived(&segments(source), selection.clipped(source))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toward {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Open {
    selection: Selection,
    seat: Option<Seat>,
    hold: Hold,
}

/// Whether the selected blocks outside the seat stay as the page draws them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// The seat has all of them.
    No,
    /// A drag keeps its seat, so no block opens or closes under the pointer.
    Drag,
    /// A selection that waits for the next act (`rest`).
    Rest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub text: &'a str,
    pub selection: ViewSelection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    Same,
    Moved,
    Edited(Edit),
    /// The `[` that the DM typed first is gone again: a second one links the selected words.
    Linked(Edit),
    /// The mark goes nowhere, for this reason.
    Refused(&'static str),
}

pub type Revision = u64;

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

#[derive(Clone)]
pub enum PartRule {
    ToTheEnd(fn(&str) -> usize),
    Bounded(Bounds),
}

pub type Bounds = std::rc::Rc<dyn Fn(&str) -> Range<usize>>;

#[derive(Clone)]
struct Part {
    rule: PartRule,
    range: Range<usize>,
    /// A section whose heading is followed at once by the next: `range` is the place between.
    no_line: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Since {
    #[default]
    Edit,
    Move,
    TypingPosition,
    FreshLine(FreshLine),
    /// The DM broke the line: the words typed next go on in the same block.
    LineBreak,
    /// Tab on an empty item that Markdown cannot hold one level deeper before it has words. It is
    /// drawn there, and its first words write it there.
    Nested,
    /// The DM typed `[` over the words that this selection had. A second one links them.
    Bracket(Selection),
}

#[derive(Clone, Default)]
pub struct NoteModel {
    source: String,
    source_view: bool,
    projection: OnceCell<Option<Arc<projection::Projection>>>,
    /// The style of the words typed next, in stars. `None`: the style at the caret.
    style: Option<usize>,
    split: Split,
    open: Option<Open>,
    part: Option<Part>,
    /// The end of the title lines that the page shows in its own head. Only Source has them.
    header: usize,
    revision: Revision,
    last_change: Option<Change>,
    since: Since,
    typing: bool,
    managed: Option<Managed>,
}

impl NoteModel {
    pub fn new(source: impl Into<String>) -> Self {
        let mut model = Self {
            source: normalise_line_endings(&source.into()).into_owned(),
            ..Self::default()
        };
        model.resplit();
        model
    }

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

    pub fn header(&self) -> usize {
        self.header
    }

    /// The formatted note starts below the header, at a line of its own. With no line there, the
    /// header shows.
    fn header_end(&self) -> usize {
        let below = self.source[..self.header].ends_with('\n');
        let hidden = below && !self.source_view && self.part.is_none();
        if hidden { self.header } else { 0 }
    }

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
            let last = range.end.saturating_sub(usize::from(range.end < len));
            let first = owner(&self.split.segments, start);
            let last = owner(&self.split.segments, last).max(first);
            self.split.segments[first].text.start..self.split.segments[last].text.end
        };
    }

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
        Some(self.open?.selection)
    }

    pub fn seat(&self) -> Option<Seat> {
        self.open?.seat
    }

    /// The text area holds a part of the selected words, or is not there.
    pub fn holding(&self) -> bool {
        self.open.is_some_and(|open| open.hold != Hold::No)
    }

    pub fn dragging(&self) -> bool {
        self.open.is_some_and(|open| open.hold == Hold::Drag)
    }

    fn owner(&self, at: usize) -> &Segment {
        &self.split.segments[owner(&self.split.segments, at)]
    }

    fn managed_at(&self, at: usize) -> bool {
        self.owner(at).kind == BlockKind::Managed
    }

    fn managed_blocks(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let blocks = self.split.segments.iter();
        blocks
            .filter(|block| block.kind == BlockKind::Managed)
            .map(|block| block.text.clone())
    }

    pub fn press_text(&self, at: NoteByte) -> Range<usize> {
        match self.seat().filter(|seat| seat.seat(at).is_some()) {
            Some(seat) => seat.range(),
            None => self.owner(at.0).text.clone(),
        }
    }

    pub fn drawn_selection(&self) -> Vec<Range<usize>> {
        let Some(open) = self.open.filter(|open| open.hold != Hold::No) else {
            return Vec::new();
        };
        let selection = open.selection.range();
        let seat = open.seat.filter(|_| !self.covered());
        let seat = seat.map_or(selection.end..selection.end, Seat::range);
        [
            selection.start..selection.end.min(seat.start),
            selection.start.max(seat.end)..selection.end,
        ]
        .into_iter()
        .filter(|range| range.start < range.end)
        .collect()
    }

    pub fn past_managed(&self, from: NoteByte, head: NoteByte) -> NoteByte {
        let [start, target] = [from, head].map(|at| owner(&self.split.segments, at.0));
        if self.source_view || start == target || !self.managed_at(head.0) {
            return head;
        }
        let plain = |segment: &&Segment| segment.kind != BlockKind::Managed;
        let at = if head > from {
            let next = self.split.segments[target..].iter().find(plain);
            next.map(Segment::words_start)
        } else {
            let last = self.split.segments[..target].iter().rfind(plain);
            last.map(|segment| segment.text.end)
        };
        at.filter(|&at| self.window().holds(at))
            .map_or(from, |at| self.byte(at))
    }

    pub fn seat_kind(&self) -> Option<BlockKind> {
        let seat = self.seat()?;
        let segment = self.owner(seat.start.0);
        let starts = [segment.text.start, segment.words_start()].contains(&seat.start.0);
        (starts && segment.text.end == seat.end.0).then_some(segment.kind)
    }

    pub fn line_words_start(&self, line_start: usize) -> usize {
        let segment = self.owner(line_start);
        if segment.text.start == line_start {
            segment.words_start()
        } else {
            line_start
        }
    }

    /// The caret is at the first letter of an item whose mark is drawn.
    pub fn at_mark(&self) -> bool {
        let caret = self.selection().filter(|now| now.range().is_empty());
        !self.source_view
            && self.fresh_line().is_none()
            && caret.is_some_and(|caret| {
                let mark = self.owner(caret.head.0).mark.as_ref();
                mark.is_some_and(|mark| self.one_place(mark.end, caret.head.0))
            })
    }

    /// The caret is at the first letter of a heading, a quote or an item whose mark is hidden:
    /// Backspace takes the mark. The heading that makes the part keeps its mark.
    pub fn takes_mark(&self) -> bool {
        let Some(now) = self.selection() else {
            return false;
        };
        let at = now.head.0;
        let formatted = !self.source_view && self.active_cell().is_none();
        let line = &self.source[line_start(&self.source, at)..at];
        // A letter that shows before the caret is no mark, but the kind of a callout is one.
        let hidden = self.one_place(floor_boundary(&self.source, at.saturating_sub(1)), at);
        let first = hidden || line.contains("[!");
        self.at_mark()
            || (formatted
                && first
                && now.range().is_empty()
                && self.fresh_line().is_none()
                && !self.makes_part(at)
                && markdown_keys::mark_ends(&self.source, at)
                    .into_iter()
                    .any(|end| self.one_place(end, at)))
    }

    /// The heading at `at` makes the part of the note that this editor shows.
    fn makes_part(&self, at: usize) -> bool {
        let block = self.owner(at);
        let part = self.part.as_ref().filter(|part| {
            let start = part.range.start;
            matches!(part.rule, PartRule::ToTheEnd(_)) && start > 0 && start == block.text.start
        });
        part.is_some() && matches!(block.kind, BlockKind::Heading(_))
    }

    /// The level of the heading at the caret, and 0 for words without a mark. `None`: an item, a
    /// quote, or a place where no key sets it.
    pub fn level(&self) -> Option<u8> {
        use BlockKind::{Code, Html, Managed, Table};
        if self.fresh_line().is_some() {
            return Some(0);
        }
        let at = self.selection()?.range().start;
        let kind = self.owner(at).kind;
        let words = !matches!(kind, Code | Html | Managed | Table);
        words.then(|| markdown_keys::level(&self.source, at))?
    }

    /// Only hidden marks stand between the two bytes: the caret has one place on the page for both.
    fn one_place(&self, a: usize, b: usize) -> bool {
        let place = |seat: Seat, at| self.shown(seat.clip(Selection::caret(at)).head);
        let seat = self.seat();
        a == b || seat.is_some_and(|seat| place(seat, a) == place(seat, b))
    }

    /// The empty line that the last edit put the caret on: the next words go there.
    pub fn writing_line(&self) -> Option<NoteByte> {
        let at = self.selection()?.head;
        let (before, after) = self.source.split_at(at.0);
        let starts = before.is_empty() || before.ends_with('\n');
        let empty = starts && (after.is_empty() || after.starts_with('\n'));
        (empty && matches!(self.since, Since::Edit | Since::LineBreak)).then_some(at)
    }

    /// Left at the first letter of an item goes over its mark to the end of the block above.
    pub fn step_over_mark(&mut self) -> bool {
        let at_mark = self.at_mark();
        if let Some(above) = self.neighbour(Toward::Start).filter(|_| at_mark) {
            self.set_typing_caret(self.byte(above.text.end));
        }
        at_mark
    }

    pub fn view(&self) -> Option<View<'_>> {
        let seat = self.seat()?;
        Some(View {
            text: &self.source[seat.range()],
            selection: seat.clip(self.selection()?),
        })
    }

    /// The last act typed or deleted letters at the caret, and the DM can still be in that word.
    pub fn typing(&self) -> bool {
        self.typing
    }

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

    /// Ends what waits for the next key: a style, a broken line, an indent, a second `[` or the rest
    /// of a word. Each change of the words, the selection or the view comes here, and nothing else
    /// ends them. Typed words take what waits.
    pub fn stop_waiting(&mut self) {
        self.style = None;
        self.typing = false;
        self.since = match self.since {
            Since::LineBreak | Since::Nested | Since::Bracket(_) => Since::Move,
            since @ (Since::Edit | Since::Move | Since::TypingPosition | Since::FreshLine(_)) => {
                since
            }
        };
    }

    pub(in crate::note_editor) fn moved(&mut self) {
        self.stop_waiting();
        self.since = Since::Move;
    }

    fn resplit(&mut self) {
        self.stop_waiting();
        self.projection.take();
        self.split = split(&self.source, self.managed);
        self.header = floor_boundary(&self.source, self.header);
        let segments = &mut self.split.segments;
        let on = owner(segments, self.header);
        let blank = segments[on].kind == BlockKind::Blank && self.part.is_none();
        // The empty lines below the header are a block of their own.
        if blank && segments[on].text.start < self.header {
            let below = Segment {
                text: self.header..segments[on].text.end,
                style_start: self.header,
                ..segments[on].clone()
            };
            segments[on].text.end = self.header - 1;
            segments.insert(on + 1, below);
        }
        self.find_part();
        self.revision += 1;
        self.last_change = None;
    }

    pub fn set_managed(&mut self, managed: Option<Managed>) {
        let key = |managed: Option<Managed>| managed.map(|name| name as usize);
        if key(self.managed) != key(managed) {
            self.managed = managed;
            self.resplit();
            self.resettle();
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

    fn change_since<T>(&self, kept: &Stamped<T>) -> Option<Change> {
        self.last_change
            .filter(|_| kept.revision + 1 == self.revision)
    }

    pub fn drawn<U>(&self, like: &Stamped<U>, at: usize) -> Stamped<NoteByte> {
        Stamped {
            value: NoteByte(at),
            revision: like.revision,
        }
    }

    pub fn carry(&self, kept: &Stamped<NoteByte>) -> Option<NoteByte> {
        let at = kept.value.0;
        if self.read(kept).is_some() {
            return Some(self.byte(at));
        }
        Some(self.byte(self.change_since(kept)?.covering(at..at).start))
    }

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

    pub fn insert_place(&self) -> InsertPlace {
        let end = self.window().end.0;
        self.insertion(self.selection().map_or(end..end, Selection::range))
    }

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

    pub fn joiner(&self, at: usize) -> String {
        let at = floor_boundary(&self.source, at);
        if matches!(self.owner(at).kind, BlockKind::Table | BlockKind::Item) {
            return " ".to_owned();
        }
        let line = &self.source[line_start(&self.source, at)..];
        let marks = &line[..line.len() - line.trim_start_matches(['>', ' ', '\t']).len()];
        format!("\n{}", if marks.contains('>') { marks } else { "" })
    }

    pub fn byte(&self, at: usize) -> NoteByte {
        let window = self.window();
        NoteByte(self.in_words(at.clamp(window.start.0, window.end.0)))
    }

    fn in_words(&self, at: usize) -> usize {
        let at = floor_boundary(&self.source, at).max(self.header_end());
        at.min(self.owner(at).text.end)
    }

    pub fn caret(&self, at: usize) -> Selection {
        self.select(at..at, false)
    }

    pub fn select(&self, range: Range<usize>, reversed: bool) -> Selection {
        Selection::of(range, reversed).map(|at| self.byte(at).0)
    }

    fn go(&mut self, selection: Selection) {
        let cell = self.active_cell();
        let table = cell.and_then(|cell| {
            self.table_at(cell.table)
                .filter(|table| table.range.start == cell.table)
        });
        self.go_in(selection, table.as_ref());
    }

    /// A caret in the formatted view never stands in front of a mark that is drawn.
    fn go_in(&mut self, mut selection: Selection, table: Option<&table::Table>) {
        let seat = match self.gap() {
            // A line that is not written has a seat of no bytes, never the next block's.
            Some(line) if selection.range() == (line.at..line.at) => Seat {
                cell: None,
                start: NoteByte(line.at),
                end: NoteByte(line.at),
            },
            _ => {
                if !self.source_view && selection.range().is_empty() {
                    let words = self.owner(selection.head.0).words_start();
                    selection = Selection::caret(selection.head.0.max(words));
                }
                let seat = derived(&self.split.segments, selection);
                let table = table.filter(|_| !self.source_view);
                table
                    .and_then(|table| table.seat(seat, selection))
                    .unwrap_or(seat)
            }
        };
        self.set_open(selection, seat);
    }

    fn set_open(&mut self, selection: Selection, seat: Seat) {
        if self.selection() != Some(selection) {
            self.stop_waiting();
        }
        if self.seat() != Some(seat) {
            self.projection.take();
        }
        self.open = Some(Open {
            selection,
            seat: Some(seat),
            hold: Hold::No,
        });
    }

    fn resettle(&mut self) {
        if let Some(selection) = self.selection() {
            self.go(selection.map(|at| self.in_words(at)));
        }
    }

    fn widened(&self, seat: Seat, toward: Toward) -> Option<Seat> {
        // A cell escapes its pipes, so its seat never takes a separator.
        if seat.cell.is_some() {
            return None;
        }
        let mut wide = seat;
        let own = self.owner(seat.start.0).text.start;
        match toward {
            Toward::Start if own < seat.start.0 => wide.start = NoteByte(own),
            Toward::Start => wide.start = NoteByte(self.beside(seat, toward)?.text.start),
            Toward::End if self.owner(seat.end.0).text.end != seat.end.0 => return None,
            Toward::End => wide.end = NoteByte(self.beside(seat, toward)?.text.end),
        }
        Some(wide)
    }

    fn beside(&self, seat: Seat, toward: Toward) -> Option<&Segment> {
        let window = self.window();
        let owner = |at: NoteByte| owner(&self.split.segments, at.0);
        let (first, last) = (owner(window.start), owner(window.end));
        let at = match toward {
            Toward::Start => owner(seat.start).checked_sub(1)?,
            Toward::End => owner(seat.end) + 1,
        };
        (first..=last)
            .contains(&at)
            .then(|| &self.split.segments[at])
    }

    pub fn neighbour(&self, toward: Toward) -> Option<&Segment> {
        let seat = self.seat()?;
        let own = self.owner(seat.start.0);
        if toward == Toward::Start && self.fresh_line().is_some() && own.text.start < seat.start.0 {
            return Some(own);
        }
        self.beside(seat, toward)
    }

    pub fn window(&self) -> Window {
        let mut shown = self.header_end()..self.source.len();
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
        self.moved();
        self.go(selection.map(|at| self.byte(at).0));
    }

    pub fn open_line(&mut self, line: FreshLine) {
        let caret = self.caret(line.at);
        if caret.head.0 != line.at {
            self.set_selection(caret);
        } else if line.before.is_empty() && line.then.is_empty() {
            self.jump_to(line.at);
        } else {
            self.moved();
            self.since = Since::FreshLine(line);
            self.go(caret);
        }
    }

    pub fn fresh_line(&self) -> Option<FreshLine> {
        match self.since {
            Since::FreshLine(line) => Some(line),
            _ => None,
        }
    }

    pub fn set_typing_caret(&mut self, at: NoteByte) {
        // The window ends past a last table's final pipe: go into its last cell.
        if at == self.window().end && self.uses_cells() {
            self.move_to_edge(Toward::End);
        } else {
            self.set_selection(self.caret(at.0));
        }
        self.since = Since::TypingPosition;
    }

    pub fn open(&mut self) {
        if self.open.is_none() {
            self.move_to_edge(Toward::Start);
        }
    }

    /// Take the draft's words. A note at rest opens only for a selection that a change states.
    pub fn follow(&mut self, words: &str, header: usize, changes: &[(Change, Option<Placement>)]) {
        let words = normalise_line_endings(words);
        let same = words == self.source && header == self.header;
        let cells = self.uses_cells();
        let mut own = self.selection();
        let mut after = own;
        let mut stated = None;
        for (next, states) in changes {
            own = own.map(|own| next.kept(own));
            stated = states.or(stated);
            after = states.map_or(after.map(|after| next.kept(after)), |states| {
                Some(states.selection)
            });
        }
        if same {
            self.revision += 1;
            self.last_change = None;
        } else {
            self.source = words.into_owned();
            self.header = header;
            self.resplit();
            self.last_change = match changes {
                [(only, _)] => Some(*only),
                _ => None,
            };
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
            self.moved();
        }
        let mut after = after.unwrap_or_default().map(|at| self.in_words(at));
        let table = self.table_at(after.head.0).filter(|_| cells);
        if let Some(table) = table.filter(|_| stated.is_none() && after.range().is_empty()) {
            // A change can put the caret between two cells: it goes back into the first.
            let mut before = (table.range.start..=after.head.0).rev();
            after = (before.find(|at| table.at(*at).is_some())).map_or(after, Selection::caret);
        }
        let cells = stated.map_or(cells, |stated| stated.cell);
        self.go_after_edit(after, cells, stated.is_some());
    }

    fn uses_cells(&self) -> bool {
        self.active_cell().is_some()
            || (!self.source_view && self.seat_kind() != Some(BlockKind::Table))
    }

    fn go_after_edit(&mut self, after: Selection, cells: bool, opens: bool) -> bool {
        let table = cells.then(|| self.table_at(after.head.0)).flatten();
        if opens || self.open.is_some() {
            self.go_in(after, table.as_ref());
        }
        table.is_some()
    }

    pub fn toggle_task(&mut self, at: NoteByte) -> Option<Edit> {
        let at = at.0;
        if !self.split.tasks.contains(&at) {
            return None;
        }
        let done = self.source.get(at..at + 3)? == "[ ]";
        self.source
            .replace_range(at + 1..at + 2, if done { "x" } else { " " });
        self.resplit();
        Some(Edit::task(at, done))
    }

    pub fn markdown_proposal(
        &self,
        key: markdown_keys::MarkdownKey,
    ) -> Option<markdown_keys::Proposal> {
        let before = self.selection()?;
        let mut selection = before;
        if key == markdown_keys::MarkdownKey::Enter
            && before.range().is_empty()
            && let Some((seat, map)) = self.seat().zip(self.projection())
        {
            // At the end of a styled word the new line starts after its marks.
            let at = map.shown(before.head.0 - seat.start.0);
            selection = Selection::caret(seat.start.0 + map.caret(at));
        }
        if let Some(line) = self.fresh_line() {
            let mut proposal = markdown_keys::markdown_key(key, "", 0..0, false)
                .filter(|proposal| reader::accepts("", proposal))?;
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
        let mut proposal =
            markdown_keys::propose(key, &self.source, selection, cell.map(Seat::range))?;
        proposal.edit.before = before;
        if matches!(key, markdown_keys::MarkdownKey::Level(_)) {
            // The words stay: the key acts on the line of the first letter that has the mark.
            if self.makes_part(range.start) {
                return None;
            }
            let line = line_start(&self.source, proposal.edit.range.start);
            let first = markdown_keys::words_start(&self.source, line);
            proposal.edit.before = Selection::caret(first);
        }
        let edit = &proposal.edit.range;
        let cuts = |block: Range<usize>| block.start < edit.end && edit.start < block.end;
        let cuts_managed = self.managed_blocks().any(cuts);
        if cuts_managed || !reader::accepts(&self.source, &proposal) {
            return None;
        }
        if !matches!(
            key,
            markdown_keys::MarkdownKey::Strong | markdown_keys::MarkdownKey::Emphasis
        ) {
            proposal.edit = markdown_keys::numbered(&self.source, &proposal.edit)?;
        }
        proposal.edit.before = before;
        Some(proposal)
    }

    /// `Some(None)`: the key waits for the words typed next, or an item has no level to go to.
    /// `None`: it does nothing here.
    pub fn markdown_key(&mut self, key: markdown_keys::MarkdownKey) -> Option<Option<Edit>> {
        use markdown_keys::MarkdownKey::{Emphasis, Level, Nest, Strong, Unmark, Unnest};
        if let Level(level) = key
            && self.level() == Some(level)
        {
            return Some(None);
        }
        let mut proposal = self.markdown_proposal(key);
        if key == Unmark && proposal.is_none() && self.at_mark() {
            proposal = self.markdown_proposal(Level(0));
        } else if let (Level(_), Some(proposal)) = (key, &mut proposal) {
            // The caret and the selected words stay as they are.
            let edit = &proposal.edit;
            let new = reader::applied(&self.source, edit);
            let place = |at| markdown_keys::beside_marks(&self.source, &new, edit, at);
            proposal.edit.after = edit.before.map(place);
        }
        let caret = self.selection()?.range().is_empty();
        if matches!(key, Strong | Emphasis) && caret && !self.literal() {
            let mark = if key == Strong { 2 } else { 1 };
            return self.toggle_style(mark, proposal.is_some()).then_some(None);
        }
        if let Some(proposal) = proposal {
            return Some(Some(self.write(proposal.edit)));
        }
        if key == Nest && !self.source_view && self.nested("x", 1).is_some() {
            self.since = Since::Nested;
            return Some(None);
        }
        let range = self.selection()?.range();
        let stays = matches!(key, Nest | Unnest)
            && markdown_keys::markdown_key(key, &self.source, range, false).is_none();
        stays.then_some(None)
    }

    pub fn is_nested(&self) -> bool {
        self.since == Since::Nested
    }

    /// The item that Tab moved in goes back out.
    pub fn end_nested(&mut self) -> bool {
        let nested = self.is_nested();
        if nested {
            self.stop_waiting();
        }
        nested
    }

    /// The empty item at the caret one level deeper, with its first `words`. A letter shows where the
    /// item goes, because its first words can be marks too. The lines after the first stand as the
    /// item does.
    fn nested(&self, words: &str, caret: usize) -> Option<Edit> {
        let before = self.selection().filter(|_| self.at_mark())?;
        let at = before.head.0;
        if at < line_end(&self.source, at) {
            return None;
        }
        let lead = if self.source[..at].ends_with([' ', '\t']) {
            ""
        } else {
            " "
        };
        let mut new = self.source.clone();
        new.insert_str(at, &format!("{lead}x"));
        let caret_now = Selection::caret(at + lead.len() + 1);
        let made = markdown_keys::propose(markdown_keys::MarkdownKey::Nest, &new, caret_now, None)?;
        if !reader::accepts(&new, &made) {
            return None;
        }
        new.replace_range(made.edit.range, &made.edit.text);
        let (prefix, suffix) = common(&self.source, &new);
        let range = prefix..self.source.len() - suffix;
        let text = new[prefix..new.len() - suffix].to_owned();
        let edit = Edit::alone(range, text, before, made.edit.after);
        // The words come in after the numbers are right, so their own numbers stay.
        let mut edit = markdown_keys::numbered(&self.source, &edit)?;
        let (from, letter) = (edit.range.start, edit.after.head.0 - 1);
        let new = reader::applied(&self.source, &edit);
        let item = &new[line_start(&new, letter)..letter];
        let indent = item.len() - markdown_keys::after_indent(item).len();
        let line = format!("\n{}", &item[..indent]);
        let own = words.trim_start_matches([' ', '\t']);
        let caret = caret.saturating_sub(words.len() - own.len());
        let [words, to_caret] = [own, &own[..caret]].map(|words| words.replace('\n', &line));
        edit.text
            .replace_range(letter - from..=letter - from, &words);
        edit.after = Selection::caret(letter + to_caret.len());
        edit.joining = Joining::NewThought;
        Some(edit)
    }

    pub fn in_list_item(&self) -> bool {
        self.fresh_line().is_none()
            && self.selection().is_some_and(|selection| {
                markdown_keys::in_list_item(&self.source, selection.range())
            })
    }

    pub fn replace_matches(
        &mut self,
        ranges: &[Range<usize>],
        with: &str,
        still: impl Fn(&str, &Range<usize>) -> bool,
    ) -> MatchEdits {
        let with = normalise_line_endings(with);
        let window = self.window();
        let mut kept = ranges.to_vec();
        let mut end = 0;
        kept.retain(|range| {
            let free = |at: usize| window.holds(at) && !self.managed_at(at);
            let keep = range.start < range.end
                && end <= range.start
                && self.source.get(range.clone()).is_some()
                && free(range.start)
                && free(range.end)
                && still(&self.source, range);
            if keep {
                end = range.end;
            }
            keep
        });
        let literal = self.source_view;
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
            let before = self.selection().unwrap_or(Selection::caret(span.start));
            let after = Selection::caret(span.start + text.len());
            (Edit::exact(span, text, before, after), safe.len())
        });
        MatchEdits {
            made: made.map(|(edit, count)| (self.write(edit), count)),
            kept_cells: kept.len() - safe.len(),
            kept_links,
        }
    }

    pub fn can_pick(&self, range: &Range<usize>) -> bool {
        self.source.get(range.clone()).is_some()
            && !self.managed_at(range.start)
            && !self.managed_at(range.end)
            && !self.touches_hidden_comment(range)
    }

    /// A page inserted a block into a resting note. Keep the trailing line breaks
    /// in the edit and put the caret just after the new words.
    pub fn insert_block(&mut self, new: &str, end: usize) -> Option<Edit> {
        let (at, suffix) = common(&self.source, new);
        let through = new.len() - suffix;
        if at + suffix != self.source.len()
            || !self.can_pick(&(at..at))
            || !new.is_char_boundary(end)
        {
            return None;
        }
        let edit = self.write(Edit::exact(
            at..at,
            new[at..through].to_owned(),
            self.selection().unwrap_or(Selection::caret(at)),
            Selection::caret(end),
        ));
        self.jump_to(end);
        Some(edit)
    }

    pub fn pick(&mut self, range: Range<usize>, text: &str, action: LinkEdit) -> Option<Edit> {
        if !self.can_pick(&range) {
            return None;
        }
        let before = self.selection().unwrap_or(Selection::caret(range.start));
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

    fn write(&mut self, mut edit: Edit) -> Edit {
        self.moved();
        let from_cell = self.active_cell().is_some();
        let cells = self.uses_cells();
        self.replace_bytes(edit.range.clone(), &edit.text);
        let after = edit.after.map(|at| self.in_words(at));
        edit.cell = self.go_after_edit(after, cells, false) || from_cell;
        edit
    }

    pub fn widen_by_mark(&mut self) -> bool {
        self.fresh_line().is_none()
            && self.seat().is_some_and(|seat| {
                let segment = self.owner(seat.start.0);
                segment.mark.is_some() && segment.words_start() == seat.start.0
            })
            && self.widen(Toward::Start)
    }

    pub fn widen(&mut self, toward: Toward) -> bool {
        let Some((selection, seat)) = self.selection().zip(self.seat()) else {
            return false;
        };
        let wide = self.widened(seat, toward);
        self.set_open(selection, wide.unwrap_or(seat));
        wide.is_some()
    }

    pub fn widen_to_words(&mut self, toward: Toward) -> bool {
        let mut widened = false;
        while self.widen(toward) {
            widened = true;
            let seat = self.seat().unwrap_or_default();
            let edge = if toward == Toward::Start {
                seat.start
            } else {
                seat.end
            };
            if self.owner(edge.0).kind != BlockKind::Blank {
                break;
            }
        }
        widened
    }

    pub fn settle(&mut self) {
        if self.dragging() {
            self.end_hold(None);
        } else {
            self.resettle();
        }
    }

    pub fn hold(&mut self, anchor: NoteByte, head: NoteByte) {
        self.stop_waiting();
        self.open = Some(Open {
            selection: Selection {
                anchor: self.byte(anchor.0),
                head: self.byte(head.0),
            },
            seat: self.seat(),
            hold: Hold::Drag,
        });
    }

    pub fn end_hold(&mut self, head: Option<NoteByte>) {
        if let Some(open) = self.open.filter(|open| open.hold == Hold::Drag) {
            let anchor = open.selection.anchor.0;
            let head = head.unwrap_or(open.selection.head).0;
            let selection = self.drawn_range(anchor, head, open.seat.map(Seat::range));
            self.moved();
            self.go(selection);
        }
    }

    /// A selection over drawn words takes a link and a managed block whole; in the open block it
    /// can take part of a link's label.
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
        let managed: Vec<_> = self.managed_blocks().collect();
        self.select(
            markdown_keys::select_drawn(&self.source, range, &managed),
            reversed,
        )
    }
}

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
