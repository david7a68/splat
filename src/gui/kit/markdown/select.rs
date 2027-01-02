//! The mouse selection of a window's readers. An entry's title, facts and Markdown are one
//! reader. Copy also takes the rows that are not drawn.
use super::placed::Hidden;
use super::words::Line as Drawn;
use super::{Block, Row, draw, found, source};
use crate::gui::kit::{self, find, layer};
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, XS};
use crate::lookup::NoteFile;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClipboardItem, Element, ElementId, EntityId,
    FocusHandle, GlobalElementId, InspectorElementId, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    SharedString, Styled, StyledText, TextLayout, Window, div, point, px, size,
};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, PartialEq, Eq)]
struct Line {
    row: usize,
    text: SharedString,
    before: char,
    /// Drawn bytes that are not words, such as an icon.
    added: Vec<Range<usize>>,
}

impl Line {
    fn span(&self, part: usize, line: usize) -> Range<Place> {
        let at = |byte| Place { part, line, byte };
        at(0)..at(self.text.len())
    }

    fn append(&self, range: Range<usize>, to: &mut String) {
        let kept = |at: usize| !self.added.iter().any(|added| added.contains(&at));
        let chars = self.text[range.clone()].char_indices();
        to.extend(chars.filter_map(|(at, c)| kept(range.start + at).then_some(c)));
    }
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Document {
    starts: Vec<usize>,
    lines: Vec<Line>,
    source: SharedString,
}

impl Document {
    pub(super) fn new(blocks: &[Block], rows: &[Row], source: SharedString) -> Self {
        let mut document = Self {
            source,
            ..Self::default()
        };
        for (at, block) in blocks.iter().enumerate() {
            let lines = &mut document.lines;
            document.starts.push(lines.len());
            let row = super::rows::row_of(rows, at);
            let mut push = |column: usize, text: String, added| {
                let before = if column == 0 { '\n' } else { '\t' };
                lines.push(Line {
                    row,
                    text: text.into(),
                    before,
                    added,
                });
            };
            match block {
                Block::Paragraph(p) => {
                    let added = p.words.source.additions().collect();
                    push(0, p.words.text.clone(), added);
                }
                Block::Section { title, .. } => push(0, title.clone(), Vec::new()),
                Block::Fields(rows) => {
                    for (at, text) in rows.iter().flat_map(|row| draw::field_row(row)).enumerate() {
                        push(at % 2, text, Vec::new());
                    }
                }
                Block::Table(table) => {
                    for cell in 0..table.rows.len() * table.columns {
                        let (row, column) = (cell / table.columns, cell % table.columns);
                        push(column, table.text(row, column).to_owned(), Vec::new());
                    }
                }
                _ => {}
            }
        }
        document.starts.push(document.lines.len());
        document
    }
}

#[derive(Clone, PartialEq)]
struct Part {
    doc: Rc<Document>,
    lines: Range<usize>,
    hidden: Hidden,
}

type Owner = (ElementId, Option<NoteFile>, Option<SharedString>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    part: usize,
    line: usize,
    byte: usize,
}

struct Hit {
    start: Place,
    layout: TextLayout,
    words: SharedString,
    seen: Bounds<Pixels>,
}

impl Hit {
    fn at(&self, point: Point<Pixels>) -> Place {
        let byte = Drawn::closest(&self.layout, &self.words, point).0;
        Place { byte, ..self.start }
    }

    fn distance(&self, point: Point<Pixels>) -> (Pixels, Pixels) {
        let seen = self.seen;
        let x = (point.x - point.x.clamp(seen.left(), seen.right())).abs();
        let y = (point.y - point.y.clamp(seen.top(), seen.bottom())).abs();
        (y, x)
    }
}

struct Reader {
    owner: Owner,
    parts: Vec<Part>,
    hits: Vec<Hit>,
    bounds: Bounds<Pixels>,
}

impl Reader {
    fn near(&self, point: Point<Pixels>) -> Option<&Hit> {
        self.hits.iter().min_by_key(|hit| hit.distance(point))
    }
}

#[derive(Clone, Copy)]
enum Scope {
    Entry(usize),
    Markdown {
        reader: usize,
        part: usize,
        /// The block and line of the next plain label.
        next: Option<(usize, usize)>,
    },
    Editor,
}

#[derive(Default)]
pub struct State {
    readers: Vec<Reader>,
    stack: Vec<Scope>,
    gesture: Gesture,
    fields: Vec<(Bounds<Pixels>, usize)>,
}

struct Press {
    owner: Owner,
    parts: Vec<Part>,
    origin: Point<Pixels>,
    /// None when the press is not on words. Its drag still consumes the release.
    anchor: Option<Place>,
}

struct Selection {
    /// Copy includes separators even when there are no letters to mark.
    copy: Range<Place>,
    paint: Range<Place>,
}

#[derive(Default)]
enum Gesture {
    #[default]
    Idle,
    Pressed(Press),
    Dragging(Press, Option<Selection>),
    Selected(Press, Selection),
    Cancelled,
}

#[derive(Clone, Copy)]
enum Event {
    Down(Point<Pixels>),
    Move(Point<Pixels>),
    Up(Point<Pixels>),
    Cancel,
    Frame,
}

impl Press {
    fn reader<'a>(&self, readers: &'a [Reader]) -> Option<&'a Reader> {
        readers.iter().find(|reader| reader.owner == self.owner)
    }

    /// Whether the press still stands on the words this frame drew. A link index or an image
    /// can change the drawn words of the same source: a click stands, a selection does not.
    fn refresh(mut self, readers: &[Reader], clicked: bool) -> Option<Self> {
        let reader = self.reader(readers)?;
        if self.parts != reader.parts {
            let sources = |parts: &[Part]| -> Vec<_> {
                parts.iter().map(|part| part.doc.source.clone()).collect()
            };
            if !clicked || sources(&self.parts) != sources(&reader.parts) {
                return None;
            }
            (self.anchor, self.parts) = (None, reader.parts.clone());
        }
        Some(self)
    }

    fn select(&self, readers: &[Reader], at: Point<Pixels>) -> Option<Selection> {
        let anchor = self.anchor?;
        let head = self.reader(readers)?.near(at)?.at(at);
        if anchor == head {
            return None;
        }
        let copy = anchor.min(head)..anchor.max(head);
        let paint = self.edge(&copy, true)..self.edge(&copy, false);
        Some(Selection { copy, paint })
    }

    /// On a drag, look in from each end until a line contributes letters. A whole
    /// fold takes one jump. The first line in the window may be well inside the range.
    fn edge(&self, range: &Range<Place>, first: bool) -> Place {
        let next = |items: &mut Range<usize>| {
            if first {
                items.next()
            } else {
                items.next_back()
            }
        };
        let mut parts = range.start.part..range.end.part + 1;
        while let Some(part) = next(&mut parts) {
            let Part { doc, lines, hidden } = &self.parts[part];
            let mut lines = lines.clone();
            if part == range.start.part {
                lines.start = range.start.line;
            }
            if part == range.end.part {
                lines.end = range.end.line + 1;
            }
            while let Some(line) = next(&mut lines) {
                let words = &doc.lines[line];
                if let Some(fold) = hidden.holding(words.row) {
                    if first {
                        lines.start = doc.lines.partition_point(|l| l.row < fold.end);
                    } else {
                        lines.end = doc.lines.partition_point(|l| l.row < fold.start);
                    }
                    continue;
                }
                let Range { start, end } = words.span(part, line);
                let (from, to) = (range.start.max(start), range.end.min(end));
                if from < to {
                    return if first { from } else { to };
                }
            }
        }
        range.start
    }

    fn copy(&self, range: &Range<Place>) -> Option<String> {
        let mut copied = String::new();
        let parts = self.parts.iter().enumerate().take(range.end.part + 1);
        for (part, Part { doc, lines, hidden }) in parts.skip(range.start.part) {
            for line in lines.clone() {
                let words = &doc.lines[line];
                let Range { start, end } = words.span(part, line);
                if end < range.start || start > range.end || hidden.holds(words.row) {
                    continue;
                }
                if start > range.start {
                    copied.push(words.before);
                }
                let bytes = start.max(range.start).byte..end.min(range.end).byte;
                words.append(bytes, &mut copied);
            }
        }
        (!copied.is_empty()).then_some(copied)
    }
}

impl State {
    /// The last reader drawn there. A field covers the readers drawn before it.
    fn reader_at(&self, at: Point<Pixels>) -> Option<&Reader> {
        let mut fields = self.fields.iter().rev();
        let field = fields.find(|(bounds, _)| bounds.contains(&at));
        let readers = &self.readers[field.map_or(0, |(_, first)| *first)..];
        let mut last = readers.iter().rev();
        last.find(|reader| reader.bounds.contains(&at))
    }

    fn reader(&mut self, owner: Owner, bounds: Bounds<Pixels>) -> usize {
        match self.stack.last() {
            Some(Scope::Entry(reader)) => *reader,
            _ => self.begin(owner, bounds),
        }
    }

    fn begin(&mut self, owner: Owner, bounds: Bounds<Pixels>) -> usize {
        self.readers.push(Reader {
            owner,
            parts: Vec::new(),
            hits: Vec::new(),
            bounds,
        });
        self.readers.len() - 1
    }

    fn held(&self) -> bool {
        matches!(self.gesture, Gesture::Pressed(_) | Gesture::Dragging(..))
    }

    /// True when a release must not reach the controls.
    fn step(&mut self, event: Event) -> bool {
        use Gesture::*;
        let mut stop = false;
        let gesture = std::mem::take(&mut self.gesture);
        let readers = &self.readers;
        self.gesture = match (gesture, event) {
            (_, Event::Down(origin)) => self.reader_at(origin).map_or(Idle, |reader| {
                let hit = reader.near(origin).filter(|hit| hit.seen.contains(&origin));
                Pressed(Press {
                    owner: reader.owner.clone(),
                    parts: reader.parts.clone(),
                    origin,
                    anchor: hit.map(|hit| hit.at(origin)),
                })
            }),
            (Pressed(_) | Dragging(..) | Cancelled, Event::Cancel) => Cancelled,
            (_, Event::Cancel) => Idle,
            (Pressed(press), Event::Frame) => {
                press.refresh(readers, true).map_or(Cancelled, Pressed)
            }
            (Dragging(press, selection), Event::Frame) => press
                .refresh(readers, false)
                .map_or(Cancelled, |press| Dragging(press, selection)),
            (Selected(press, selection), Event::Frame) => press
                .refresh(readers, false)
                .map_or(Idle, |press| Selected(press, selection)),
            (Pressed(press), Event::Move(at)) if draw::still(press.origin, at) => Pressed(press),
            (Pressed(press), Event::Up(at)) if draw::still(press.origin, at) => Idle,
            (Pressed(press) | Dragging(press, _), Event::Move(at)) => {
                let selection = press.select(readers, at);
                Dragging(press, selection)
            }
            (Pressed(press) | Dragging(press, _), Event::Up(at)) => {
                stop = true;
                press
                    .select(readers, at)
                    .map_or(Idle, |selection| Selected(press, selection))
            }
            (Cancelled, Event::Up(_)) => {
                stop = true;
                Idle
            }
            (gesture, _) => gesture,
        };
        stop
    }
}

fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut State {
    &mut layer::of(window, cx).selection
}

/// The DM holds the button after a press on words that can be selected.
pub(in crate::gui::kit) fn held(window: &Window, cx: &mut App) -> bool {
    state(window, cx).held()
}

/// The page checks this after controls have had their press. A button's
/// label can itself be part of the selection.
pub fn pressed_words(window: &Window, cx: &mut App) -> bool {
    matches!(&state(window, cx).gesture, Gesture::Pressed(press) if press.anchor.is_some())
}

fn seen(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    bounds.intersect(&window.content_mask().bounds)
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    let state = state(window, cx);
    state.readers.clear();
    state.stack.clear();
    state.fields.clear();
}

pub fn field() -> impl IntoElement {
    kit::on_prepaint(|bounds, window, cx| {
        let state = state(window, cx);
        if !state.stack.is_empty() {
            let first = state.readers.len();
            state.fields.push((seen(bounds, window), first));
        }
    })
}

pub fn entry(id: impl Into<ElementId>, file: Option<NoteFile>) -> impl IntoElement {
    let owner = (id.into(), file, None);
    kit::on_prepaint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = state.begin(owner, seen(bounds, window));
        state.stack.push(Scope::Entry(reader));
    })
}

pub fn body(id: ElementId, file: Option<NoteFile>) -> impl IntoElement {
    kit::on_prepaint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = state.reader((id, file, None), seen(bounds, window));
        state.stack.push(Scope::Entry(reader));
    })
}

pub fn editor() -> impl IntoElement {
    kit::on_prepaint(|_, window, cx| state(window, cx).stack.push(Scope::Editor))
}

pub(super) fn document(
    id: EntityId,
    file: Option<NoteFile>,
    entry: Option<SharedString>,
    doc: Option<Rc<Document>>,
    blocks: Range<usize>,
    hidden: Hidden,
) -> impl IntoElement {
    kit::on_prepaint(move |bounds, window, cx| {
        let state = state(window, cx);
        let Some(doc) = doc else {
            return state.stack.push(Scope::Editor);
        };
        let owner = (ElementId::View(id), file, entry);
        let reader = state.reader(owner, seen(bounds, window));
        let parts = &mut state.readers[reader].parts;
        let lines = doc.starts[blocks.start]..doc.starts[blocks.end];
        parts.push(Part { doc, lines, hidden });
        let part = parts.len() - 1;
        state.stack.push(Scope::Markdown {
            reader,
            part,
            next: None,
        });
    })
}

pub fn end() -> impl IntoElement {
    kit::on_prepaint(|_, window, cx| {
        state(window, cx).stack.pop();
    })
}

pub(super) fn labels(block: usize) -> impl IntoElement {
    kit::on_prepaint(move |_, window, cx| {
        if let Some(Scope::Markdown { next, .. }) = state(window, cx).stack.last_mut() {
            *next = Some((block, 0));
        }
    })
}

/// Words the DM can select in a reader, with a target over each line of their links.
pub struct Label {
    words: SharedString,
    text: StyledText,
    /// Its block and line in the document.
    position: Option<(usize, usize)>,
    pub(super) source: Option<(source::Recorder, Range<usize>, Rc<source::Map>)>,
    pub(super) links: Vec<(Range<usize>, PlaceLink)>,
    found: Option<find::InLine>,
    /// The reader and its hit in this frame, from prepaint to paint.
    hit: Option<(usize, usize)>,
    /// The words with their own ground, such as code in a line.
    pub(super) fills: Fills,
    cut_hint: CutHint,
    pub(super) dots: Dots,
}

/// What a label does when its last words do not fit.
pub(in crate::gui::kit) enum CutHint {
    Hover,
    Choice(Rc<kit::tooltip::ChoiceHint>),
    /// The draft icon still identifies the link when its prefix leaves no room for the name.
    DraftName(SharedString),
    /// One part of a line that needs the other part to identify it.
    Together(SharedString),
    /// Keep the identifying parts of a path before the other detail.
    File(
        crate::library::FileClue,
        Option<Rc<kit::tooltip::ChoiceHint>>,
    ),
    /// The button supplies the full hint and accessible name.
    Pair(crate::gui::theme::Type, Rc<crate::design::acts::NamePair>),
    /// Byte positions where the next fact starts to need a separator.
    Facts(Vec<usize>),
    /// Keep a search hit and the label before its excerpt.
    Match(crate::gui::theme::Type, usize, Range<usize>),
    Silent,
}

/// The words with dots below them.
pub(super) type Dots = Vec<(Range<usize>, gpui::Hsla)>;

pub(super) type Fills = (Vec<(Range<usize>, gpui::Hsla)>, super::draw::Grounds);

pub(super) type PlaceLink = Box<dyn Fn(Vec<Bounds<Pixels>>) -> Vec<AnyElement>>;

pub fn label(words: impl Into<SharedString>) -> Label {
    let words = words.into();
    Label::new(words.clone(), StyledText::new(words), None)
}

pub fn parted(
    words: SharedString,
    parts: impl IntoIterator<Item = (Range<usize>, gpui::HighlightStyle)>,
) -> Label {
    let text = StyledText::new(words.clone()).with_highlights(parts);
    Label::new(words, text, None)
}

/// Gives the words that have their own ground to what `PlacedRows` paints first.
pub(super) fn ground(layout: &gpui::TextLayout, (fills, grounds): &Fills, window: &Window) {
    if fills.is_empty() {
        return;
    }
    let lines = Drawn::of(layout);
    for (range, color) in fills {
        for part in Drawn::parts(&lines, range) {
            grounds.add(word_ground(part, *color), window);
        }
    }
}

/// The ground of words that have their own.
pub(super) fn word_ground(words: Bounds<Pixels>, color: gpui::Hsla) -> gpui::PaintQuad {
    let side = XS / 2.0;
    let words = words.extend(gpui::Edges {
        left: side,
        right: side,
        ..Default::default()
    });
    gpui::fill(words, color).corner_radii(RADIUS_CONTROL)
}

impl Label {
    /// Dots below all its words: they roll.
    pub fn rolls(mut self) -> Self {
        let color = crate::gui::theme::colors().rule;
        self.dots = vec![(0..self.words.len(), color)];
        self
    }

    pub(super) fn new(
        words: SharedString,
        text: StyledText,
        position: Option<(usize, usize)>,
    ) -> Self {
        Self {
            words,
            text,
            position,
            source: None,
            links: Vec::new(),
            found: None,
            hit: None,
            fills: Default::default(),
            cut_hint: CutHint::Hover,
            dots: Vec::new(),
        }
    }

    pub(in crate::gui::kit) fn cut_hint(mut self, hint: CutHint) -> Self {
        self.cut_hint = hint;
        self
    }

    /// The boxes of the matches in these words, and if each is of the current one.
    fn matches(&self, marks: &find::Marks) -> Vec<(Bounds<Pixels>, find::Mark)> {
        let text = self.text.layout();
        let lines = Drawn::of(text);
        let mut all = Vec::new();
        for (at, found) in marks.found.iter().enumerate() {
            let found::Place::Words(range) = &found.place else {
                continue;
            };
            let from = all.len();
            let boxes = Drawn::parts(&lines, range);
            let mark = marks.mark(at, None);
            all.extend(boxes.map(|part| (part, mark)));
            // An ellipsis stands for these words.
            if all.len() == from {
                all.push((text.bounds(), mark));
            }
        }
        all
    }

    /// The whole words, when some of them were cut and `…` stands for these.
    fn cut(&self, window: &Window) -> Option<SharedString> {
        window.text_style().text_overflow.as_ref()?;
        let (drawn, words) = (self.text.layout(), &self.words);
        if drawn.len() == words.len() {
            // `…` has three bytes. In their place it draws one sign, so the count of signs changes.
            let lines = drawn.line_layouts();
            let runs = lines.iter().flat_map(|line| &line.unwrapped_layout.runs);
            let signs: usize = runs.map(|run| run.glyphs.len()).sum();
            let whole = signs == words.chars().count() && words.chars().all(|c| c.len_utf8() < 3);
            // Joined letters and signs of three bytes: only the words themselves can tell.
            if whole || drawn.text() == **words {
                return None;
            }
        }
        Some(kit::text::untracked(words.clone()))
    }

    fn reveal_match(&self, window: &mut Window, cx: &mut App) {
        let marks = self.found.as_ref().and_then(|found| found.marks());
        let marks = marks.filter(|marks| marks.reveal && marks.current.is_some());
        if let Some((found, marks)) = self.found.as_ref().zip(marks) {
            found.shows(find::current(&self.matches(&marks)), window, cx);
        }
    }

    fn record(&mut self, window: &Window, cx: &mut App) {
        let layout = self.text.layout();
        let state = state(window, cx);
        let (reader, part, line, words) = match state.stack.last_mut() {
            Some(Scope::Entry(reader)) => {
                // The drawn words can end with an ellipsis, and capitals have hair spaces.
                let words = SharedString::from(layout.text());
                let spaces = words.match_indices('\u{200a}');
                let added = spaces.map(|(at, space)| at..at + space.len()).collect();
                let line = Line {
                    row: 0,
                    text: words.clone(),
                    before: '\n',
                    added,
                };
                let source = words.clone();
                let doc = Rc::new(Document {
                    starts: vec![0, 1],
                    lines: vec![line],
                    source,
                });
                let parts = &mut state.readers[*reader].parts;
                parts.push(Part {
                    doc,
                    lines: 0..1,
                    hidden: Hidden::default(),
                });
                (*reader, parts.len() - 1, 0, words)
            }
            Some(Scope::Markdown { reader, part, next }) => {
                let doc = &state.readers[*reader].parts[*part].doc;
                let Some((block, index)) = self.position.or(*next) else {
                    return;
                };
                let (line, end) = (doc.starts[block] + index, doc.starts[block + 1]);
                if line >= end || doc.lines[line].text.len() != self.words.len() {
                    return;
                }
                if self.position.is_none() {
                    *next = Some((block, index + 1));
                }
                (*reader, *part, line, self.words.clone())
            }
            _ => return,
        };
        let seen = seen(layout.bounds(), window);
        if !seen.is_empty() {
            let byte = 0;
            self.hit = Some((reader, state.readers[reader].hits.len()));
            state.readers[reader].hits.push(Hit {
                start: Place { part, line, byte },
                layout: layout.clone(),
                words,
                seen,
            });
        }
    }
}

/// A box at least as wide as a target, but not over half the way to its neighbours on the line.
fn widened(boxes: &[(usize, Bounds<Pixels>)], at: usize) -> Bounds<Pixels> {
    let own = boxes[at].1;
    let beside = |at: Option<usize>| {
        let other = at.and_then(|at| boxes.get(at)).map(|(_, other)| other);
        other.filter(|other| other.top() == own.top())
    };
    let left = beside(at.checked_sub(1)).map_or(own.left(), |b| (own.left() - b.right()) / 2.0);
    let right = beside(Some(at + 1)).map_or(Pixels::MAX, |b| (b.left() - own.right()) / 2.0);
    let more = (MIN_TARGET - own.size.width).max(px(0.0));
    let before = (more - right.min(more / 2.0)).min(left);
    let after = (more - before).min(right);
    let origin = own.origin - point(before, px(0.0));
    Bounds::new(origin, own.size + size(before + after, px(0.0)))
}

impl Element for Label {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        self.found = find::label(&self.words, 0, window, cx);
        self.text.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let short = match &self.cut_hint {
            CutHint::DraftName(name) if self.cut(window).is_some() => Some(name.to_string()),
            CutHint::File(file, _) if self.cut(window).is_some() => {
                kit::text::file_with_facts(&self.words, file, bounds.size.width, window)
            }
            CutHint::Pair(ty, pair) if self.cut(window).is_some() => {
                Some(kit::measure::fit_pair(window, *ty, pair, bounds.size.width))
            }
            CutHint::Facts(ends) if self.cut(window).is_some() => {
                // GPUI already fitted the ellipsis. Back up to the last complete fact.
                let drawn = self.text.layout().text();
                let prefix = drawn.trim_end_matches('…').len();
                ends.iter()
                    .rev()
                    .find(|&&end| end <= prefix)
                    .map(|&end| format!("{}…", &self.words[..end]))
            }
            CutHint::Match(ty, prefix, hit) if self.cut(window).is_some() => {
                let (label, words) = self.words.split_at(*prefix);
                Some(kit::text::short_match(
                    *ty,
                    label,
                    words,
                    hit.clone(),
                    bounds.size.width,
                    window,
                ))
            }
            _ => None,
        };
        if let Some(short) = short {
            // The line keeps its measured place and its full words for Find and hover.
            self.text = StyledText::new(short);
            let (line, ()) = self.text.request_layout(id, inspector, window, cx);
            window.compute_layout(line, bounds.size.map(AvailableSpace::Definite), cx);
        }
        self.text
            .prepaint(id, inspector, bounds, layout, window, cx);
        self.record(window, cx);
        self.reveal_match(window, cx);
        let layout = self.text.layout();
        if let Some((recorder, range, map)) = self.source.take() {
            recorder.words(layout.clone(), self.words.clone(), map, range);
        }
        ground(layout, &self.fills, window);
        if matches!(self.cut_hint, CutHint::Pair(..)) {
            return None;
        }
        let silent = matches!(self.cut_hint, CutHint::Silent);
        #[cfg(feature = "test-support")]
        if (silent || !self.links.is_empty()) && self.cut(window).is_some() {
            kit::probe::layout::cut(&self.words, bounds, window);
        }
        if silent {
            return None;
        }
        if self.links.is_empty() {
            let cut = self.cut(window)?;
            let words = match &self.cut_hint {
                CutHint::Together(line) => line.clone(),
                _ => cut,
            };
            let choice = match &self.cut_hint {
                CutHint::Choice(hint) | CutHint::File(_, Some(hint)) => Some(hint.as_ref()),
                _ => None,
            };
            let mut hint = kit::tooltip::whole_words(words, bounds, choice);
            let room = bounds.size.map(AvailableSpace::Definite);
            hint.prepaint_as_root(bounds.origin, room, window, cx);
            return Some(hint);
        }
        let lines = Drawn::of(layout);
        let of_link = |(at, (range, _)): (usize, &(Range<usize>, PlaceLink))| {
            let boxes = Drawn::parts(&lines, range);
            let boxes = boxes.map(|part| (at, part - bounds.origin));
            boxes.collect::<Vec<_>>()
        };
        let boxes: Vec<_> = self.links.iter().enumerate().flat_map(of_link).collect();
        let targets = self.links.iter().enumerate().flat_map(|(at, (_, place))| {
            let own = (0..boxes.len()).filter(|n| boxes[*n].0 == at);
            place(own.map(|n| widened(&boxes, n)).collect())
        });
        let targets = div().size_full().children(targets.collect::<Vec<_>>());
        let mut targets = targets.into_any_element();
        let room = bounds.size.map(AvailableSpace::Definite);
        targets.prepaint_as_root(bounds.origin, room, window, cx);
        Some(targets)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        targets: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(marks) = self.found.as_ref().and_then(|found| found.marks()) {
            find::tint(&self.matches(&marks), window);
        }
        if let Some(hit) = self.hit {
            paint(state(window, cx), hit, window);
        }
        #[cfg(feature = "test-support")]
        if self.position.is_none() {
            kit::probe::layout::label(self.text.layout(), window);
        }
        self.text
            .paint(id, inspector, bounds, layout, &mut (), window, cx);
        draw::dotted(self.text.layout(), &self.dots, window);
        if let Some(targets) = targets {
            targets.paint(window, cx);
        }
    }
}

pub fn cancel(window: &Window, cx: &mut App) {
    state(window, cx).step(Event::Cancel);
}

/// The words that are selected in a reader, unless a field has the keyboard.
pub fn words(window: &mut Window, cx: &mut App) -> Option<String> {
    if kit::field::typing(window) {
        return None;
    }
    match &state(window, cx).gesture {
        Gesture::Selected(press, selection) => press.copy(&selection.copy),
        _ => None,
    }
}

pub fn copy(_: &gpui_base::input::Copy, window: &mut Window, cx: &mut App) {
    if !layer::open(window, cx)
        && let Some(text) = words(window, cx)
    {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    } else {
        cx.propagate();
    }
}

fn paint(state: &State, (reader, hit): (usize, usize), window: &mut Window) {
    let (Gesture::Dragging(press, Some(selection)) | Gesture::Selected(press, selection)) =
        &state.gesture
    else {
        return;
    };
    let reader = &state.readers[reader];
    if reader.owner != press.owner {
        return;
    }
    let range = &selection.paint;
    let hit = &reader.hits[hit];
    let end = Place {
        byte: hit.words.len(),
        ..hit.start
    };
    let (from, to) = (range.start.max(hit.start), range.end.min(end));
    if from >= to {
        return;
    }
    let lines = Drawn::of(&hit.layout);
    let bytes = from.byte..to.byte;
    let parts = || Drawn::parts(&lines, &bytes);
    #[cfg(feature = "test-support")]
    for part in parts() {
        let seen = part.intersect(&hit.seen);
        if !seen.is_empty() {
            kit::probe::note_selected(seen, window);
        }
    }
    let clip = gpui::ContentMask { bounds: hit.seen };
    window.with_content_mask(Some(clip), |window| {
        let ends = kit::field::SelectionEnds::in_part(range, &(from..to));
        tint(parts(), ends, window);
    });
}

/// Mark the two ends of the range. A wrap adds no mark.
pub(super) fn tint(
    parts: impl Iterator<Item = Bounds<Pixels>>,
    mut ends: kit::field::SelectionEnds,
    window: &mut Window,
) {
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        window.paint_quad(gpui::fill(part, crate::gui::theme::colors().selection));
        if ends.start {
            kit::field::selection_edge(part, false, window);
            ends.start = false;
        }
        if ends.end && parts.peek().is_none() {
            kit::field::selection_edge(part, true, window);
        }
    }
}

/// Check the whole reader at the end of prepaint. Each label can then put the selection
/// under its letters. Register the handlers last so they run before a click, link or roll.
pub fn end_frame(focus: FocusHandle) -> impl IntoElement {
    let finish = |_: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        state(window, cx).step(Event::Frame);
    };
    kit::covering_canvas(gpui::canvas(finish, move |_, (), window, _| {
        window.on_mouse_event(|event: &MouseDownEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            let own = event.button == MouseButton::Left && !layer::open(window, cx);
            let event = match own {
                true => Event::Down(event.position),
                false => Event::Cancel,
            };
            state(window, cx).step(event);
        });
        window.on_mouse_event(|_: &MouseExitEvent, phase, window, cx| {
            if phase.capture() && state(window, cx).held() {
                cancel(window, cx);
            }
        });
        window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
            let left = event.pressed_button == Some(MouseButton::Left);
            if phase.capture() && left && cx.has_active_drag() {
                // The press moves an object, and selects no words on the way.
                if state(window, cx).held() {
                    cancel(window, cx);
                    window.refresh();
                }
            } else if phase.capture() && left {
                let current = state(window, cx);
                current.step(Event::Move(event.position));
                if matches!(current.gesture, Gesture::Dragging(..)) {
                    window.refresh();
                }
            }
        });
        // The controls keep the press until the next frame: stop every release after this one.
        let mut consumed = false;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            let drags = cx.has_active_drag();
            let current = state(window, cx);
            if drags {
                if current.held() {
                    current.step(Event::Cancel);
                    window.refresh();
                }
                return;
            }
            if !consumed {
                consumed = if event.button == MouseButton::Left {
                    current.step(Event::Up(event.position))
                } else {
                    let held = current.held() || matches!(current.gesture, Gesture::Cancelled);
                    if held {
                        current.step(Event::Cancel);
                    }
                    held
                };
                if !consumed {
                    return;
                }
                if matches!(current.gesture, Gesture::Selected(..)) {
                    window.focus(&focus, cx);
                }
                window.refresh();
            }
            cx.stop_propagation();
        });
    }))
}
