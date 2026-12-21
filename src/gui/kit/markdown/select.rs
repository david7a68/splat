//! The mouse selection of a window's readers. An entry's title, facts and Markdown are one
//! reader. Copy also takes the rows that are not drawn.
use super::placed::Hidden;
use super::words::Line as Drawn;
use super::{Block, Row, draw, source};
use crate::gui::kit::{self, layer, spelling, undo_key};
use crate::lookup::NoteFile;
use gpui::{
    App, Bounds, ClipboardItem, Element, ElementId, EntityId, FocusHandle, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, StyledText, TextLayout, Window,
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
    fn append(&self, range: Range<usize>, to: &mut String) {
        let kept = |at: &usize| !self.added.iter().any(|added| added.contains(at));
        let chars = self.text[range.clone()].char_indices();
        to.extend(
            chars
                .filter(|(at, _)| kept(&(range.start + at)))
                .map(|(_, c)| c),
        );
    }
}

/// The words of a document in reading order, or one label.
#[derive(Default, PartialEq, Eq)]
pub(super) struct Document {
    /// The first line of each block, and the end of the last.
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
                    push(
                        0,
                        p.words.text.clone(),
                        p.words.source.additions().collect(),
                    );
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

/// Words drawn in this frame.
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

/// What the words drawn next belong to.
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
pub(crate) struct State {
    readers: Vec<Reader>,
    stack: Vec<Scope>,
    gesture: Gesture,
    /// Each field, and the number of readers drawn before it.
    fields: Vec<(Bounds<Pixels>, usize)>,
}

struct Press {
    owner: Owner,
    parts: Vec<Part>,
    origin: Point<Pixels>,
    /// None when the press is not on words. Its drag still consumes the release.
    anchor: Option<Place>,
}

#[derive(Default)]
enum Gesture {
    #[default]
    Idle,
    Pressed(Press),
    Dragging(Press, Option<Place>),
    Selected(Press, Place),
    /// Its release does nothing.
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
    fn refresh(&mut self, readers: &[Reader], clicked: bool) -> bool {
        let Some(reader) = self.reader(readers) else {
            return false;
        };
        if self.parts != reader.parts {
            let sources = |parts: &[Part]| -> Vec<_> {
                parts.iter().map(|part| part.doc.source.clone()).collect()
            };
            if !clicked || sources(&self.parts) != sources(&reader.parts) {
                return false;
            }
            self.anchor = None;
            self.parts.clone_from(&reader.parts);
        }
        true
    }

    fn range(&self, head: Place) -> Option<Range<Place>> {
        let anchor = self.anchor?;
        Some(anchor.min(head)..anchor.max(head))
    }

    fn copy(&self, head: Place) -> Option<String> {
        let range = self.range(head)?;
        let mut copied = String::new();
        for part in range.start.part..=range.end.part {
            let Part { doc, lines, hidden } = &self.parts[part];
            for line in lines.clone() {
                let words = &doc.lines[line];
                let start = Place {
                    part,
                    line,
                    byte: 0,
                };
                let end = Place {
                    byte: words.text.len(),
                    ..start
                };
                if end < range.start || start > range.end || hidden.holds(words.row) {
                    continue;
                }
                if start > range.start {
                    copied.push(words.before);
                }
                words.append(
                    start.max(range.start).byte..end.min(range.end).byte,
                    &mut copied,
                );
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
        readers
            .iter()
            .rev()
            .find(|reader| reader.bounds.contains(&at))
    }

    /// The reader of an entry that is open, or a new one.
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
        self.gesture = match (std::mem::take(&mut self.gesture), event) {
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
            (Pressed(mut press), Event::Frame) => match press.refresh(&self.readers, true) {
                true => Pressed(press),
                false => Cancelled,
            },
            (Dragging(mut press, head), Event::Frame) => {
                match press.refresh(&self.readers, false) {
                    true => Dragging(press, head),
                    false => Cancelled,
                }
            }
            (Selected(mut press, head), Event::Frame) => {
                match press.refresh(&self.readers, false) {
                    true => Selected(press, head),
                    false => Idle,
                }
            }
            (Pressed(press), Event::Move(at)) if draw::still(press.origin, at) => Pressed(press),
            (Pressed(press), Event::Up(at)) if draw::still(press.origin, at) => Idle,
            (Pressed(press) | Dragging(press, _), Event::Move(at)) => {
                let head = press
                    .reader(&self.readers)
                    .and_then(|reader| reader.near(at));
                let head = head.map(|hit| hit.at(at));
                Dragging(press, head)
            }
            (Pressed(press) | Dragging(press, _), Event::Up(at)) => {
                stop = true;
                let head = press
                    .reader(&self.readers)
                    .and_then(|reader| reader.near(at));
                match (press.anchor, head.map(|hit| hit.at(at))) {
                    (Some(anchor), Some(head)) if anchor != head => Selected(press, head),
                    _ => Idle,
                }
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

fn seen(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    bounds.intersect(&window.content_mask().bounds)
}

pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    let state = state(window, cx);
    state.readers.clear();
    state.stack.clear();
    state.fields.clear();
}

/// The place of a field, which owns its drag.
pub(crate) fn field() -> impl IntoElement {
    kit::on_paint(|bounds, window, cx| {
        let state = state(window, cx);
        if !state.stack.is_empty() {
            state
                .fields
                .push((seen(bounds, window), state.readers.len()));
        }
    })
}

/// Start an entry of its own.
pub(crate) fn entry(id: impl Into<ElementId>, file: Option<NoteFile>) -> impl IntoElement {
    let owner = (id.into(), file, None);
    kit::on_paint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = state.begin(owner, seen(bounds, window));
        state.stack.push(Scope::Entry(reader));
    })
}

/// Go on with the entry around it, or start one.
pub(crate) fn body(id: ElementId, file: Option<NoteFile>) -> impl IntoElement {
    kit::on_paint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = state.reader((id, file, None), seen(bounds, window));
        state.stack.push(Scope::Entry(reader));
    })
}

/// The words of an editor, which are not a reader's.
pub(crate) fn editor() -> impl IntoElement {
    kit::on_paint(|_, window, cx| state(window, cx).stack.push(Scope::Editor))
}

pub(super) fn document(
    id: EntityId,
    file: Option<NoteFile>,
    entry: Option<SharedString>,
    doc: Option<Rc<Document>>,
    blocks: Range<usize>,
    hidden: Hidden,
) -> impl IntoElement {
    kit::on_paint(move |bounds, window, cx| {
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

pub(crate) fn end() -> impl IntoElement {
    kit::on_paint(|_, window, cx| {
        state(window, cx).stack.pop();
    })
}

/// The plain labels drawn next are the lines of `block`.
pub(super) fn labels(block: usize) -> impl IntoElement {
    kit::on_paint(move |_, window, cx| {
        if let Some(Scope::Markdown { next, .. }) = state(window, cx).stack.last_mut() {
            *next = Some((block, 0));
        }
    })
}

/// A text element whose words the DM can select in a reader.
pub(crate) struct Label {
    pub(super) words: SharedString,
    pub(super) text: StyledText,
    /// Its block and line in the document.
    position: Option<(usize, usize)>,
    /// Check its spelling, except in these bytes.
    spelling: Option<Vec<Range<usize>>>,
}

pub(crate) fn label(words: impl Into<SharedString>) -> Label {
    let words = words.into();
    let text = StyledText::new(words.clone());
    Label {
        words,
        text,
        position: None,
        spelling: None,
    }
}

pub(super) fn cell(
    words: SharedString,
    text: StyledText,
    block: usize,
    index: usize,
    spelling: Option<Vec<Range<usize>>>,
) -> Label {
    Label {
        words,
        text,
        position: Some((block, index)),
        spelling,
    }
}

impl Label {
    fn record(&self, window: &Window, cx: &mut App) {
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
            let (start, layout) = (
                Place {
                    part,
                    line,
                    byte: 0,
                },
                layout.clone(),
            );
            state.readers[reader].hits.push(Hit {
                start,
                layout,
                words,
                seen,
            });
        }
    }
}

impl Element for Label {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) {
        self.text
            .prepaint(id, inspector, bounds, layout, window, cx);
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut (),
        prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.record(window, cx);
        let text = self.text.layout();
        #[cfg(test)]
        if self.position.is_none() {
            kit::probe::layout::label(text, window);
        }
        if let Some(skip) = &self.spelling {
            let skip = |word: &Range<usize>| spelling::skipped(skip, word);
            source::misspelled(
                text,
                &self.words,
                bounds,
                skip,
                window,
                cx,
                |_, bounds, window| {
                    spelling::underline(bounds, window);
                },
            );
        }
        self.text
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}

pub(crate) fn cancel(window: &Window, cx: &mut App) {
    state(window, cx).step(Event::Cancel);
}

pub(crate) fn copy(_: &gpui_base::input::Copy, window: &mut Window, cx: &mut App) {
    if !undo_key::layer_open(window, cx)
        && !kit::field::typing(window)
        && let Gesture::Selected(press, head) = &state(window, cx).gesture
        && let Some(text) = press.copy(*head)
    {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    } else {
        cx.propagate();
    }
}

fn paint(state: &State, window: &mut Window) {
    let (Gesture::Dragging(press, Some(head)) | Gesture::Selected(press, head)) = &state.gesture
    else {
        return;
    };
    let Some((reader, range)) = press.reader(&state.readers).zip(press.range(*head)) else {
        return;
    };
    for hit in &reader.hits {
        let end = Place {
            byte: hit.words.len(),
            ..hit.start
        };
        let (from, to) = (range.start.max(hit.start), range.end.min(end));
        if from >= to {
            continue;
        }
        for line in Drawn::of(&hit.layout) {
            let part = line
                .part(&(from.byte..to.byte))
                .map(|part| part.intersect(&hit.seen));
            if let Some(part) = part.filter(|part| !part.is_empty()) {
                window.paint_quad(gpui::fill(part, crate::gui::theme::colors().selection));
            }
        }
    }
}

/// Paint last: these handlers then run in capture, before a click, a link or a roll.
pub(crate) fn end_frame(focus: FocusHandle) -> impl IntoElement {
    kit::on_paint(move |_, window, cx| {
        let current = state(window, cx);
        current.step(Event::Frame);
        paint(current, window);
        window.on_mouse_event(|event: &MouseDownEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            let own = event.button == MouseButton::Left && !undo_key::layer_open(window, cx);
            let event = if own {
                Event::Down(event.position)
            } else {
                Event::Cancel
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
            if phase.capture() && left && !cx.has_active_drag() {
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
            if !phase.capture() || cx.has_active_drag() {
                return;
            }
            let current = state(window, cx);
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
    })
}
