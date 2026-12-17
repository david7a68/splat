//! One mouse selection in a window. A reader supplies its parts in reading order. Markdown
//! supplies all its words once at preparation, including rows outside the viewport. Only
//! the text layouts of this frame can answer a pointer position. No saved endpoint is a pixel.
use super::{parse::Block, source};
use crate::gui::kit;
use gpui::{
    App, Bounds, ClipboardItem, Element, ElementId, EntityId, FocusHandle, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, MouseButton, Pixels, Point, SharedString,
    StyledText, TextLayout, Window, px,
};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, PartialEq, Eq)]
struct Line {
    row: usize,
    text: SharedString,
    before: char,
    // Padding and icons have a place in the layout, but no words to copy.
    added: Vec<Range<usize>>,
}

impl Line {
    fn append(&self, range: Range<usize>, to: &mut String) {
        let mut left = range.start;
        for gap in &self.added {
            if gap.end <= left || gap.start >= range.end {
                continue;
            }
            if left < gap.start {
                to.push_str(&self.text[left..gap.start]);
            }
            left = gap.end.min(range.end);
        }
        to.push_str(&self.text[left..range.end]);
    }
}

/// The first line of each block and one past the last. A table is in row order even when
/// its first column is painted separately.
#[derive(Default, PartialEq, Eq)]
pub(super) struct Document {
    starts: Vec<usize>,
    lines: Vec<Line>,
    source: SharedString,
}

impl Document {
    pub(super) fn new(blocks: &[Block], rows: &[super::Row], source: SharedString) -> Self {
        let mut lines = Vec::new();
        let mut starts = Vec::with_capacity(blocks.len() + 1);
        let mut row = 0;
        for (at, block) in blocks.iter().enumerate() {
            while rows.get(row).is_some_and(|r| r.blocks.end <= at) {
                row += 1;
            }
            starts.push(lines.len());
            let mut cell = |column, text: String| {
                lines.push(Line {
                    row,
                    text: text.into(),
                    before: if column == 0 { '\n' } else { '\t' },
                    added: Vec::new(),
                })
            };
            match block {
                Block::Paragraph(p) => lines.push(Line {
                    row,
                    text: p.words.text.clone().into(),
                    before: '\n',
                    added: p
                        .words
                        .source
                        .iter()
                        .flat_map(|map| map.additions())
                        .collect(),
                }),
                Block::Section { title, .. } => cell(0, title.clone()),
                Block::Fields(rows) => {
                    for row in rows {
                        for (i, text) in super::field_row(row).into_iter().enumerate() {
                            cell(i, text);
                        }
                    }
                }
                Block::Table(table) => {
                    for row in 0..table.rows.len() {
                        for i in 0..table.columns.len() {
                            cell(i, table.cell(row, i).to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        starts.push(lines.len());
        Self {
            starts,
            lines,
            source,
        }
    }
}

#[derive(Clone, PartialEq)]
enum Part {
    Label(Line),
    Markdown(Rc<Document>, Range<usize>, super::placed::Hidden),
}

#[derive(Clone, PartialEq)]
enum Owner {
    Text(
        EntityId,
        Option<crate::lookup::NoteFile>,
        Option<SharedString>,
    ),
    Entry(ElementId, Option<crate::lookup::NoteFile>),
}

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
        let byte = source::closest(&self.layout, &self.words, point).0.0;
        Place { byte, ..self.start }
    }

    fn distance(&self, point: Point<Pixels>) -> (Pixels, Pixels) {
        let b = self.seen;
        let x = (point.x - point.x.clamp(b.left(), b.right())).abs();
        let y = (point.y - point.y.clamp(b.top(), b.bottom())).abs();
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
        self.hits.iter().min_by(|a, b| {
            a.distance(point)
                .partial_cmp(&b.distance(point))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }
}

#[derive(Clone, Copy)]
enum Scope {
    Entry(usize),
    Markdown {
        reader: usize,
        part: usize,
        next: Option<(usize, usize)>,
    },
    Editor,
}

#[derive(Default)]
pub(crate) struct State {
    readers: Vec<Reader>,
    stack: Vec<Scope>,
    gesture: Gesture,
    fields: Vec<(Bounds<Pixels>, usize)>,
}

/// A press on a reader also watches the spaces in a tile and the figure itself. Only
/// a press on words has a selection anchor. Either kind of drag consumes its release.
struct Press {
    owner: Owner,
    parts: Vec<Part>,
    origin: Point<Pixels>,
    anchor: Option<Place>,
}

#[derive(Default)]
enum Gesture {
    #[default]
    Idle,
    Pressed(Press),
    Dragging(Press, Option<Place>),
    Selected(Press, Place),
    // The owner went away, or the pointer left. Its eventual release cannot act.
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
        readers.iter().find(|r| r.owner == self.owner)
    }

    fn refresh(&mut self, readers: &[Reader], pressed: bool) -> bool {
        let Some(reader) = self.reader(readers) else {
            return false;
        };
        if self.parts != reader.parts {
            // New art or a link index may alter the displayed words. The control
            // still owns a still click in unchanged source, but the old byte no
            // longer identifies a selection.
            if !pressed
                || self.parts.len() != reader.parts.len()
                || !self
                    .parts
                    .iter()
                    .zip(&reader.parts)
                    .all(|(a, b)| match (a, b) {
                        (Part::Markdown(old, ..), Part::Markdown(new, ..)) => {
                            old.source == new.source
                        }
                        _ => a == b,
                    })
            {
                return false;
            }
            self.anchor = None;
        }
        // After a rewrap compare shared documents by address again.
        self.parts.clone_from(&reader.parts);
        true
    }

    fn range(&self, head: Place) -> Option<Range<Place>> {
        let anchor = self.anchor?;
        Some(anchor.min(head)..anchor.max(head))
    }

    fn copy(&self, head: Place) -> Option<String> {
        let range = self.range(head)?;
        let mut result = String::new();
        let parts = &self.parts[range.start.part..=range.end.part];
        for (part, item) in (range.start.part..).zip(parts) {
            let (lines, mut selected, hidden) = match item {
                Part::Label(label) => (std::slice::from_ref(label), 0..1, None),
                Part::Markdown(doc, lines, hidden) => {
                    (doc.lines.as_slice(), lines.clone(), Some(hidden))
                }
            };
            if part == range.start.part {
                selected.start = range.start.line;
            }
            if part == range.end.part {
                selected.end = range.end.line + 1;
            }
            for line in selected {
                let words = &lines[line];
                if hidden.is_some_and(|hidden| hidden.holds(words.row)) {
                    continue;
                }
                let start = Place {
                    part,
                    line,
                    byte: 0,
                };
                let end = Place {
                    byte: words.text.len(),
                    ..start
                };
                if start > range.start {
                    result.push(words.before);
                }
                words.append(
                    start.max(range.start).byte..end.min(range.end).byte,
                    &mut result,
                );
            }
        }
        (!result.is_empty()).then_some(result)
    }
}

impl State {
    /// A field covers the surrounding reader. A read-only note embedded in
    /// the field paints later and owns a selection that starts on its words.
    fn reader_at(&self, at: Point<Pixels>) -> Option<&Reader> {
        let first = self
            .fields
            .iter()
            .rev()
            .find(|(bounds, _)| bounds.contains(&at))
            .map_or(0, |(_, first)| *first);
        self.readers[first..]
            .iter()
            .rev()
            .find(|r| r.bounds.contains(&at))
    }

    fn begin(&mut self, owner: Owner, bounds: Bounds<Pixels>) -> usize {
        let index = self.readers.len();
        self.readers.push(Reader {
            owner,
            parts: Vec::new(),
            hits: Vec::new(),
            bounds,
        });
        index
    }

    /// True when this release must stop before the controls' bubbling handlers.
    fn step(&mut self, event: Event) -> bool {
        use Gesture::*;
        let old = std::mem::take(&mut self.gesture);
        let mut stop = false;
        self.gesture = match (old, event) {
            (_, Event::Down(origin)) => self.reader_at(origin).map_or(Idle, |r| {
                Pressed(Press {
                    owner: r.owner.clone(),
                    parts: r.parts.clone(),
                    origin,
                    anchor: r
                        .near(origin)
                        .filter(|hit| hit.seen.contains(&origin))
                        .map(|hit| hit.at(origin)),
                })
            }),
            (Pressed(_) | Dragging(..) | Cancelled, Event::Cancel) => Cancelled,
            (_, Event::Cancel) => Idle,
            (mut gesture, Event::Frame) => {
                let clicked = matches!(gesture, Pressed(_));
                let valid = match &mut gesture {
                    Pressed(p) | Dragging(p, _) | Selected(p, _) => {
                        p.refresh(&self.readers, clicked)
                    }
                    _ => true,
                };
                if valid {
                    gesture
                } else if matches!(gesture, Selected(..)) {
                    Idle
                } else {
                    Cancelled
                }
            }
            (Pressed(p), Event::Move(at) | Event::Up(at)) if super::within_click(p.origin, at) => {
                if matches!(event, Event::Up(_)) {
                    Idle
                } else {
                    Pressed(p)
                }
            }
            (Pressed(p) | Dragging(p, _), Event::Move(at) | Event::Up(at)) => {
                let head = p
                    .reader(&self.readers)
                    .and_then(|r| r.near(at))
                    .map(|hit| hit.at(at));
                if matches!(event, Event::Up(_)) {
                    stop = true;
                    match (p.anchor, head) {
                        (Some(a), Some(b)) if a != b => Selected(p, b),
                        _ => Idle,
                    }
                } else {
                    Dragging(p, head)
                }
            }
            (Cancelled, Event::Up(_)) => {
                stop = true;
                Idle
            }
            (old, _) => old,
        };
        stop
    }
}

fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut State {
    &mut kit::layer::of(window, cx).selection
}

pub(crate) fn begin_frame(window: &Window, cx: &mut App) {
    let state = state(window, cx);
    state.readers.clear();
    state.stack.clear();
    state.fields.clear();
}

/// A field or note editor inside an entry owns its drag, including the empty
/// space around the text.
pub(crate) fn field() -> impl IntoElement {
    kit::on_paint(|bounds, window, cx| {
        let state = state(window, cx);
        if !state.stack.is_empty() {
            state.fields.push((
                bounds.intersect(&window.content_mask().bounds),
                state.readers.len(),
            ));
        }
    })
}

/// The outer entry includes its title, facts and all its Markdown parts. A stand-alone
/// entry (the Run panel) starts its own reader here too.
pub(crate) fn entry(
    id: impl Into<ElementId>,
    file: Option<crate::lookup::NoteFile>,
) -> impl IntoElement {
    let owner = Owner::Entry(id.into(), file);
    kit::on_paint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = state.begin(owner, bounds.intersect(&window.content_mask().bounds));
        state.stack.push(Scope::Entry(reader));
    })
}

/// A view inside its host's title and facts continues that entry. A view shown
/// on its own starts an entry.
pub(crate) fn body(id: ElementId, file: Option<crate::lookup::NoteFile>) -> impl IntoElement {
    kit::on_paint(move |bounds, window, cx| {
        let state = state(window, cx);
        let reader = match state.stack.last() {
            Some(Scope::Entry(reader)) => *reader,
            _ => state.begin(
                Owner::Entry(id, file),
                bounds.intersect(&window.content_mask().bounds),
            ),
        };
        state.stack.push(Scope::Entry(reader));
    })
}

/// The editor owns its words, including the prompts that appear when it loses
/// focus. Those prompts must not cancel a press elsewhere in the entry.
pub(crate) fn editor() -> impl IntoElement {
    kit::on_paint(|_, window, cx| state(window, cx).stack.push(Scope::Editor))
}

pub(super) fn document(
    id: EntityId,
    file: Option<crate::lookup::NoteFile>,
    entry: Option<SharedString>,
    doc: Option<Rc<Document>>,
    blocks: Range<usize>,
    hidden: super::placed::Hidden,
) -> impl IntoElement {
    kit::on_paint(move |bounds, window, cx| {
        let state = state(window, cx);
        let Some(doc) = doc else {
            state.stack.push(Scope::Editor);
            return;
        };
        let reader = match state.stack.last() {
            Some(Scope::Entry(reader)) => *reader,
            _ => state.begin(
                Owner::Text(id, file, entry),
                bounds.intersect(&window.content_mask().bounds),
            ),
        };
        let parts = &mut state.readers[reader].parts;
        let part = parts.len();
        let lines = doc.starts[blocks.start]..doc.starts[blocks.end];
        parts.push(Part::Markdown(doc, lines, hidden.clone()));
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

/// A heading or field row uses the kit's plain labels, in order within the block.
pub(super) fn labels(block: usize) -> impl IntoElement {
    kit::on_paint(move |_, window, cx| {
        if let Some(Scope::Markdown { next, .. }) = state(window, cx).stack.last_mut() {
            *next = Some((block, 0));
        }
    })
}

pub(super) fn record(
    words: &SharedString,
    layout: &TextLayout,
    at: Option<(usize, usize)>,
    window: &Window,
    cx: &mut App,
) {
    let state = state(window, cx);
    // A label with an ellipsis may have different UTF-8 boundaries, even
    // when the ellipsis takes exactly the bytes of the last few letters.
    let (reader, part, line, words) = match state.stack.last_mut() {
        Some(Scope::Entry(reader)) => {
            let parts = &mut state.readers[*reader].parts;
            let words = SharedString::from(layout.text());
            // The type ramp tracks capitals with a hair space.
            let added = words
                .match_indices('\u{200a}')
                .map(|(i, space)| i..i + space.len())
                .collect();
            parts.push(Part::Label(Line {
                row: 0,
                text: words.clone(),
                before: '\n',
                added,
            }));
            (*reader, parts.len() - 1, 0, words)
        }
        Some(Scope::Markdown { reader, part, next }) => {
            let Part::Markdown(doc, ..) = &state.readers[*reader].parts[*part] else {
                return;
            };
            let Some((block, cell)) = at.or(*next) else {
                return;
            };
            let line = doc.starts[block] + cell;
            if line >= doc.starts[block + 1] || doc.lines[line].text.len() != words.len() {
                return;
            }
            if at.is_none() {
                *next = (line + 1 < doc.starts[block + 1]).then_some((block, cell + 1));
            }
            (*reader, *part, line, words.clone())
        }
        _ => return,
    };
    let seen = layout.bounds().intersect(&window.content_mask().bounds);
    if seen.size.width > px(0.) && seen.size.height > px(0.) {
        state.readers[reader].hits.push(Hit {
            start: Place {
                part,
                line,
                byte: 0,
            },
            layout: layout.clone(),
            words,
            seen,
        });
    }
}

/// Delegate the entire layout and paint to GPUI's normal text element. Keep its real
/// layout only inside a reader, so hit testing never has to shape a second copy.
pub(crate) struct Label {
    pub(super) words: SharedString,
    pub(super) text: StyledText,
    position: Option<(usize, usize)>,
    spelling: Option<Vec<Range<usize>>>,
}

pub(crate) fn label(words: impl Into<SharedString>) -> Label {
    let words = words.into();
    Label {
        text: StyledText::new(words.clone()),
        words,
        position: None,
        spelling: None,
    }
}

pub(super) fn cell(
    words: impl Into<SharedString>,
    text: StyledText,
    block: usize,
    index: usize,
    spelling: Option<Vec<Range<usize>>>,
) -> Label {
    Label {
        words: words.into(),
        text,
        position: Some((block, index)),
        spelling,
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
        state: &mut (),
        paint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.text.layout();
        record(&self.words, layout, self.position, window, cx);
        #[cfg(test)]
        if self.position.is_none() {
            kit::probe::layout::label(layout, window);
        }
        if let Some(skip) = &self.spelling {
            source::spell_layout(
                layout,
                &self.words,
                bounds,
                |word| kit::spelling::skipped(skip, word),
                window,
                cx,
                |_, bounds, window| {
                    kit::spelling::underline(bounds, window);
                },
            );
        }
        self.text
            .paint(id, inspector, bounds, state, paint, window, cx);
    }
}

pub(crate) fn cancel(window: &Window, cx: &mut App) {
    state(window, cx).step(Event::Cancel);
}

pub(crate) fn copy(_: &gpui_base::input::Copy, window: &mut Window, cx: &mut App) {
    if !kit::undo_key::layer_open(window, cx)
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
    let (press, head) = match &state.gesture {
        Gesture::Dragging(press, Some(head)) | Gesture::Selected(press, head) => (press, *head),
        _ => return,
    };
    let Some(reader) = press.reader(&state.readers) else {
        return;
    };
    let Some(range) = press.range(head) else {
        return;
    };
    for hit in &reader.hits {
        let from = range.start.max(hit.start);
        let to = range.end.min(Place {
            byte: hit.words.len(),
            ..hit.start
        });
        if from >= to {
            continue;
        }
        hit.highlight(from.byte..to.byte, window);
    }
}

impl Hit {
    /// The full rows between the ends already have their edges in GPUI's wrap
    /// boundaries. Only a partial row needs to look up a character. Never walk
    /// the characters of a long selected paragraph on each frame.
    fn highlight(&self, bytes: Range<usize>, window: &mut Window) {
        let mut origin = self.layout.bounds().origin;
        let height = self.layout.line_height();
        let mut base = 0;
        for line in self.layout.line_layouts() {
            let layout = &line.unwrapped_layout;
            let ends = line
                .wrap_boundaries()
                .iter()
                .map(|wrap| {
                    let glyph = &line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix];
                    (base + glyph.index, glyph.position.x)
                })
                .chain([(base + line.len(), layout.width)]);
            let (mut start, mut x) = (base, px(0.));
            for (end, right) in ends {
                if start >= bytes.end {
                    return;
                }
                if end > bytes.start
                    && origin.y + height > self.seen.top()
                    && origin.y < self.seen.bottom()
                {
                    let left = if start < bytes.start {
                        layout.x_for_index(bytes.start - base)
                    } else {
                        x
                    };
                    let edge = if end > bytes.end {
                        layout.x_for_index(bytes.end - base)
                    } else {
                        right
                    };
                    let rect = Bounds::new(
                        gpui::point(origin.x + left - x, origin.y),
                        gpui::size(edge - left, height),
                    )
                    .intersect(&self.seen);
                    if rect.size.width > px(0.) {
                        window.paint_quad(gpui::fill(rect, crate::gui::theme::colors().selection));
                    }
                }
                origin.y += height;
                (start, x) = (end, right);
            }
            base += line.len() + 1;
        }
    }
}

/// Paint last, so GPUI has cleared its pending mouse downs in capture, but no
/// bubbling click, link or roll has fired. All events can arrive in one frame.
pub(crate) fn end_frame(focus: FocusHandle) -> impl IntoElement {
    kit::on_paint(move |_, window, cx| {
        let current = state(window, cx);
        current.step(Event::Frame);
        paint(current, window);
        window.on_mouse_event(|event: &gpui::MouseDownEvent, phase, window, cx| {
            if !phase.capture() {
                return;
            }
            if event.button == MouseButton::Left && !kit::undo_key::layer_open(window, cx) {
                state(window, cx).step(Event::Down(event.position));
            } else {
                cancel(window, cx);
            }
        });
        window.on_mouse_event(|_: &gpui::MouseExitEvent, phase, window, cx| {
            if phase.capture()
                && matches!(
                    state(window, cx).gesture,
                    Gesture::Pressed(_) | Gesture::Dragging(..)
                )
            {
                cancel(window, cx);
            }
        });
        window.on_mouse_event(|event: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase.capture()
                && event.pressed_button == Some(MouseButton::Left)
                && !cx.has_active_drag()
            {
                let current = state(window, cx);
                current.step(Event::Move(event.position));
                if matches!(current.gesture, Gesture::Dragging(..)) {
                    window.refresh();
                }
            }
        });
        // GPUI retains the captured down in this frame's click handler until
        // bubble. After a consumed release, another up must not fire it.
        let mut consumed = false;
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
            if !phase.capture() || cx.has_active_drag() {
                return;
            }
            if consumed {
                cx.stop_propagation();
                return;
            }
            if event.button != MouseButton::Left {
                if matches!(
                    state(window, cx).gesture,
                    Gesture::Pressed(_) | Gesture::Dragging(..) | Gesture::Cancelled
                ) {
                    cancel(window, cx);
                    consumed = true;
                    window.refresh();
                    cx.stop_propagation();
                }
                return;
            }
            if state(window, cx).step(Event::Up(event.position)) {
                consumed = true;
                if matches!(state(window, cx).gesture, Gesture::Selected(..)) {
                    window.focus(&focus, cx);
                }
                cx.stop_propagation();
                window.refresh();
            }
        });
    })
}
