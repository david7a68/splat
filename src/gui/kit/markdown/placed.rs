//! The Reader places its own rows (issue 982). Every row's height is known exactly, for one
//! measure key (`MeasureKey`), and only the rows near the visible part are built, laid out and
//! painted: a frame where nothing changed costs nothing that grows with the note.
//!
//! - **Heights** (`Heights`). A row's height is known or not known; there is no estimate. When
//!   the rows are made again (a key, a load), the rows equal to old ones from the start and from
//!   the end keep their heights (`Heights::carry`); a change of the measure key forgets them all.
//! - **One measure pass** (`Heights::measure`) lays out each row not known alone, at the width,
//!   before anything is placed. Its cost is the count of rows not known. Only it makes a
//!   `Measured`: placement takes one, so a missing height does not compile.
//! - **Placement** (`Layout`, `Placed`). A row's top is the sum of the heights above it, so it is
//!   the same whether the rows above are built or not: scrolling moves no content. The rows built
//!   are those that cross the visible part and one view height above and below it, the hole's
//!   row, and one row on each side of the hole (Up and Down read the neighbour's drawn rows).
//! - **The element** (`PlacedRows`) is as tall as the sum of the heights. It measures in its
//!   layout request, at the width of the last frame, and reads the visible part from what clips
//!   it when it is prepainted, so a host passes nothing. A frame in which the width changed is
//!   drawn at the old width, and the next one at the new width.
use super::Draw;
use super::rows::{Row, RowAt};
use super::source::Presses;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Style, Styled, Window, div,
    point, px, relative, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Everything a row's height depends on besides its own blocks and the source lines they take
/// (which `rows::same` compares).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MeasureKey {
    /// The width the rows are laid out at: the document's width in the last layout.
    pub width: Pixels,
    /// The prose type and the space after a block.
    pub mode: super::parse::Mode,
    /// Written spacing: every source line keeps its line.
    pub written: bool,
    /// The width tables share.
    pub table_width: Option<Pixels>,
    /// The measure prose keeps while tables take the whole width.
    pub prose_measure: Option<Pixels>,
    /// The art's generation: a figure at the same path can have other pixels.
    pub art: Option<u64>,
}

#[cfg(test)]
thread_local! {
    /// How many rows the measure pass laid out on this thread (a test reads it: a quiet frame
    /// measures none, a typed key a few).
    pub(crate) static ROWS_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What the last placed document on this thread placed (a test reads it).
    pub(crate) static LAST_PLACED: RefCell<Option<PlacedReport>> = const { RefCell::new(None) };
    /// While set, each placed document also lays out every drawn row afresh, for a test of the
    /// measure pass (`PlacedReport::fresh`).
    pub(crate) static CHECK_EVERY_ROW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests: what a placed document placed in its last frame.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct PlacedReport {
    /// The element's bounds, in window coordinates: its height is the sum of the heights.
    pub bounds: Bounds<Pixels>,
    /// The visible part, in window y.
    pub visible: Range<Pixels>,
    /// Each placed row: its index, its source start and its top from the heights (window y).
    pub rows: Vec<(usize, Option<usize>, Pixels)>,
    /// The hole's top and height, when placed (window y).
    pub hole: Option<(Pixels, Pixels)>,
    /// With `CHECK_EVERY_ROW`: every drawn row laid out afresh, alone, at the width, and the
    /// hole, summed.
    pub fresh: Option<Pixels>,
}

/// Each row's height at one measure key, kept between frames.
#[derive(Default)]
pub(super) struct Heights {
    key: Option<MeasureKey>,
    /// Each row's height at `key`, or `None` while it is not known.
    rows: Vec<Option<Pixels>>,
    /// Rows measured while a figure of theirs was still loading: measured again at the next
    /// pass.
    loading: Vec<usize>,
    /// While every row is known: `sums[i]` is the top of row `i`, `sums[n]` the total.
    sums: Option<Rc<Vec<Pixels>>>,
}

/// Every row's height known at one measure key, as the tops of the rows: only the measure pass
/// (`Heights::measure`) makes one.
pub(super) struct Measured {
    sums: Rc<Vec<Pixels>>,
}

impl Heights {
    /// The rows were made again, `len` of them: the old rows equal to new ones from the start
    /// and from the end keep their heights (`same(old, new)`), and the rows between are not
    /// known.
    pub fn carry(&mut self, len: usize, same: impl Fn(usize, usize) -> bool) {
        let mut old = std::mem::take(&mut self.rows);
        for at in self.loading.drain(..) {
            if let Some(height) = old.get_mut(at) {
                *height = None;
            }
        }
        let common = old.len().min(len);
        let head = (0..common).take_while(|&at| same(at, at)).count();
        let tail = (0..common - head)
            .take_while(|&back| same(old.len() - 1 - back, len - 1 - back))
            .count();
        let mut rows = vec![None; len];
        rows[..head].copy_from_slice(&old[..head]);
        rows[len - tail..].copy_from_slice(&old[old.len() - tail..]);
        self.rows = rows;
        self.sums = None;
    }

    /// The measure pass: every row not known at `key` is measured (`measure` gives its height,
    /// and whether a figure of it was still loading), so every row is known after it.
    pub fn measure(
        &mut self,
        key: MeasureKey,
        mut measure: impl FnMut(usize) -> (Pixels, bool),
    ) -> Measured {
        if self.key != Some(key) {
            self.key = Some(key);
            self.rows.fill(None);
            self.loading.clear();
            self.sums = None;
        }
        for at in std::mem::take(&mut self.loading) {
            self.rows[at] = None;
            self.sums = None;
        }
        if let Some(sums) = &self.sums {
            return Measured { sums: sums.clone() };
        }
        let mut sums = Vec::with_capacity(self.rows.len() + 1);
        let mut top = px(0.0);
        for at in 0..self.rows.len() {
            sums.push(top);
            let height = match self.rows[at] {
                Some(height) => height,
                None => {
                    #[cfg(test)]
                    ROWS_MEASURED.with(|count| count.set(count.get() + 1));
                    let (height, loading) = measure(at);
                    if loading {
                        self.loading.push(at);
                    }
                    self.rows[at] = Some(height);
                    height
                }
            };
            top += height;
        }
        sums.push(top);
        let sums = Rc::new(sums);
        self.sums = Some(sums.clone());
        Measured { sums }
    }
}

/// A drawn place in the document: a row, or the hole in the place of the rows it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    Row(usize),
    Hole,
}

/// Where the drawn rows lie in the document, from the sums: the rows from `first` on, and the
/// hole's row in the place of the rows it covers.
pub(super) struct Layout {
    sums: Rc<Vec<Pixels>>,
    first: usize,
    /// The rows the hole covers (from `first` on), and its height.
    hole: Option<(Range<usize>, Pixels)>,
}

impl Layout {
    pub fn new(measured: &Measured, first: usize, hole: Option<(Range<usize>, Pixels)>) -> Self {
        Self {
            sums: measured.sums.clone(),
            first,
            hole,
        }
    }

    fn len(&self) -> usize {
        self.sums.len() - 1
    }

    /// How far the rows after the hole move: the hole's height less the rows it covers.
    fn shift(&self) -> Pixels {
        self.hole.as_ref().map_or(px(0.0), |(covered, height)| {
            *height - (self.sums[covered.end] - self.sums[covered.start])
        })
    }

    /// The top of a drawn slot, from the document's top.
    pub fn top(&self, slot: Slot) -> Pixels {
        let base = self.sums[self.first];
        match (slot, &self.hole) {
            (Slot::Hole, Some((covered, _))) => self.sums[covered.start] - base,
            (Slot::Row(at), Some((covered, _))) if at >= covered.end => {
                self.sums[at] - base + self.shift()
            }
            (Slot::Row(at), _) => self.sums[at] - base,
            (Slot::Hole, None) => px(0.0),
        }
    }

    pub fn height(&self, slot: Slot) -> Pixels {
        match (slot, &self.hole) {
            (Slot::Hole, Some((_, height))) => *height,
            (Slot::Row(at), _) => self.sums[at + 1] - self.sums[at],
            (Slot::Hole, None) => px(0.0),
        }
    }

    /// The document's height: the drawn rows' and the hole's.
    pub fn total(&self) -> Pixels {
        self.sums[self.len()] - self.sums[self.first] + self.shift()
    }

    /// The order of drawn slots, top to bottom.
    fn order(&self, slot: Slot) -> usize {
        match (slot, &self.hole) {
            (Slot::Row(at), _) => 2 * at + 1,
            (Slot::Hole, Some((covered, _))) => 2 * covered.start,
            (Slot::Hole, None) => 0,
        }
    }

    /// The slot after `slot`, top to bottom.
    fn next(&self, slot: Slot) -> Option<Slot> {
        let after = match (slot, &self.hole) {
            (Slot::Hole, Some((covered, _))) => covered.end,
            (Slot::Row(at), Some((covered, _))) if at + 1 == covered.start => {
                return Some(Slot::Hole);
            }
            (Slot::Row(at), _) => at + 1,
            (Slot::Hole, None) => return None,
        };
        (after < self.len()).then_some(Slot::Row(after))
    }

    /// The drawn slot at `y` from the document's top, clamped into the document.
    pub fn at(&self, y: Pixels) -> Option<Slot> {
        let y = y.max(px(0.0));
        let base = self.sums[self.first];
        // The row of `rows` whose span holds `at` (a sum), else the last of them.
        let find = |rows: Range<usize>, at: Pixels| {
            (!rows.is_empty()).then(|| {
                let after = self.sums[rows.start + 1..=rows.end].partition_point(|top| *top <= at);
                Slot::Row((rows.start + after).min(rows.end - 1))
            })
        };
        match &self.hole {
            None => find(self.first..self.len(), base + y),
            Some((covered, height)) => {
                let hole = self.sums[covered.start] - base;
                if y < hole {
                    find(self.first..covered.start, base + y)
                } else if y < hole + *height || covered.end == self.len() {
                    Some(Slot::Hole)
                } else {
                    find(covered.end..self.len(), base + y - self.shift())
                }
            }
        }
    }
}

/// The slots one frame builds, top to bottom: the rows that cross the band (the visible part
/// and one view height above and below it), the hole, and one row on each side of the hole.
/// The one way to make it takes the layout, which holds the hole.
pub(super) struct Placed {
    slots: Vec<Slot>,
}

impl Placed {
    pub fn new(layout: &Layout, band: Range<Pixels>) -> Self {
        let mut slots = Vec::new();
        let band = band.start.max(px(0.0))..band.end.min(layout.total());
        if band.start < band.end
            && let (Some(mut slot), Some(last)) = (layout.at(band.start), layout.at(band.end))
        {
            loop {
                slots.push(slot);
                if slot == last || layout.top(slot) >= band.end {
                    break;
                }
                match layout.next(slot) {
                    Some(next) => slot = next,
                    None => break,
                }
            }
        }
        if let Some((covered, _)) = &layout.hole {
            slots.push(Slot::Hole);
            if covered.start > layout.first {
                slots.push(Slot::Row(covered.start - 1));
            }
            if covered.end < layout.len() {
                slots.push(Slot::Row(covered.end));
            }
        }
        slots.sort_by_key(|slot| layout.order(*slot));
        slots.dedup();
        Self { slots }
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }
}

/// What the geometry queries know of the placement (`source::Presses`): the slots built this
/// frame and where they lie, in window coordinates.
pub(super) struct Placement {
    pub layout: Layout,
    /// The document's top, in window coordinates.
    pub top: Pixels,
    pub placed: Placed,
}

impl Placement {
    /// The slot at window y `y`, when it was built: `None` for a row that is not placed.
    pub fn placed_at(&self, y: Pixels) -> Option<Slot> {
        let slot = self.layout.at(y - self.top)?;
        self.placed.slots.contains(&slot).then_some(slot)
    }

    /// The rows next to the hole that were built without a gap, below it with `down`, else above
    /// it: the rows a vertical move from the hole may land on.
    pub fn beside_hole(&self, down: bool) -> Range<RowAt> {
        let slots = &self.placed.slots;
        let Some(hole) = slots.iter().position(|slot| *slot == Slot::Hole) else {
            return RowAt(0)..RowAt(usize::MAX);
        };
        let Some((covered, _)) = &self.layout.hole else {
            return RowAt(0)..RowAt(0);
        };
        let rows = |slot: &Slot| match slot {
            Slot::Row(at) => Some(*at),
            Slot::Hole => None,
        };
        if down {
            let mut end = covered.end;
            for at in slots[hole + 1..].iter().filter_map(rows) {
                if at != end {
                    break;
                }
                end += 1;
            }
            RowAt(covered.end)..RowAt(end)
        } else {
            let mut start = covered.start;
            for at in slots[..hole].iter().rev().filter_map(rows) {
                if at + 1 != start {
                    break;
                }
                start -= 1;
            }
            RowAt(start)..RowAt(covered.start)
        }
    }
}

/// The hole, as given to the element: the rows it covers, and its element (built once, by the
/// caller).
pub(super) struct HoleRow {
    pub covered: Range<usize>,
    pub element: AnyElement,
}

/// A heading a typed jump asks for: the column to scroll, the heading's row and how far below
/// the row's top it lands.
pub(super) struct Jump {
    pub column: gpui::ScrollHandle,
    pub row: usize,
    pub below: Pixels,
}

/// The document's rows, placed by the element itself (see the module).
pub(super) struct PlacedRows {
    pub id: ElementId,
    pub draw: Rc<Draw>,
    pub rows: Rc<Vec<Row>>,
    pub heights: Rc<RefCell<Heights>>,
    /// The first row drawn (`Markdown::start`).
    pub first: usize,
    pub hole: Option<HoleRow>,
    /// The measure key, once the document has a width.
    pub key: Option<MeasureKey>,
    pub presses: Option<Rc<Presses>>,
    pub jump: Option<Jump>,
    /// The document's width in the last layout, kept for the next frame.
    pub width: Rc<dyn Fn(Pixels, &mut Window, &mut App)>,
}

/// A row's element at `width`: what the measure pass lays out and what placement draws.
fn row_element(draw: &Draw, row: &Row, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    div()
        .w(width)
        .flex()
        .flex_col()
        .children(draw.row(row, false, window, cx))
        .into_any_element()
}

fn available(width: Pixels) -> gpui::Size<AvailableSpace> {
    size(AvailableSpace::Definite(width), AvailableSpace::MinContent)
}

/// What a layout request leaves for the prepaint.
pub(super) struct Requested {
    layout: Option<Layout>,
    /// The rows the measure pass built, laid out at the width: placement draws them as they are.
    measured: HashMap<usize, AnyElement>,
    hole: Option<AnyElement>,
}

impl Element for PlacedRows {
    type RequestLayoutState = Requested;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        let Some(key) = self.key else {
            // The first frame has no width yet: it measures and draws nothing, and its prepaint
            // keeps the width for the next frame.
            style.size.height = px(0.0).into();
            let requested = Requested {
                layout: None,
                measured: HashMap::new(),
                hole: None,
            };
            return (window.request_layout(style, [], cx), requested);
        };
        let width = key.width;
        let mut measured = HashMap::new();
        let sums = self.heights.borrow_mut().measure(key, |at| {
            let row = &self.rows[at];
            let mut element = row_element(&self.draw, row, width, window, cx);
            let height = element.layout_as_root(available(width), window, cx).height;
            let loading = self.draw.figures_loading(row, window, cx);
            measured.insert(at, element);
            (height, loading)
        });
        // The hole's row: the hole in the quotes that hold the first row it covers, and those
        // rows drawn hidden (a linked paragraph keeps its links' boxes, a table its columns, at
        // no height). Laid out on each frame: its height is the text area's.
        let hole = self.hole.take().map(|hole| {
            let quotes = self.rows.get(hole.covered.start).map_or(0, |row| row.quotes);
            let hidden = self.rows[hole.covered.clone()]
                .iter()
                .filter_map(|row| self.draw.row(row, true, window, cx))
                .collect::<Vec<_>>();
            let mut element = div()
                .w(width)
                .flex()
                .flex_col()
                .child(super::quoted(hole.element, quotes))
                .children(hidden)
                .into_any_element();
            let height = element.layout_as_root(available(width), window, cx).height;
            (hole.covered, height, element)
        });
        let layout = Layout::new(
            &sums,
            self.first,
            hole.as_ref()
                .map(|(covered, height, _)| (covered.clone(), *height)),
        );
        style.size.height = layout.total().into();
        let requested = Requested {
            layout: Some(layout),
            measured,
            hole: hole.map(|(_, _, element)| element),
        };
        (window.request_layout(style, [], cx), requested)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        requested: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        (self.width)(bounds.size.width, window, cx);
        let (Some(layout), Some(key)) = (requested.layout.take(), self.key) else {
            return Vec::new();
        };
        // The visible part: what clips the document, inside it.
        let mask = window.content_mask().bounds;
        let view = mask.size.height;
        let visible = (mask.top().max(bounds.top()) - bounds.top())
            ..(mask.bottom().min(bounds.bottom()) - bounds.top());
        let band = if visible.start < visible.end {
            visible.start - view..visible.end + view
        } else {
            px(0.0)..px(0.0)
        };
        if let Some(jump) = &self.jump {
            let top = bounds.top() + layout.top(Slot::Row(jump.row)) + jump.below;
            super::scroll_to(&jump.column, top, window);
        }
        let placed = Placed::new(&layout, band);
        let mut elements = Vec::with_capacity(placed.slots().len());
        for slot in placed.slots() {
            let element = match slot {
                Slot::Row(at) => requested.measured.remove(at).or_else(|| {
                    let mut element = row_element(&self.draw, &self.rows[*at], key.width, window, cx);
                    element.layout_as_root(available(key.width), window, cx);
                    Some(element)
                }),
                Slot::Hole => requested.hole.take(),
            };
            if let Some(mut element) = element {
                let origin = point(bounds.left(), bounds.top() + layout.top(*slot));
                element.prepaint_at(origin, window, cx);
                elements.push(element);
            }
        }
        #[cfg(test)]
        {
            let fresh = CHECK_EVERY_ROW.with(std::cell::Cell::get).then(|| {
                let mut sum = layout.height(Slot::Hole);
                let covered = layout.hole.as_ref().map_or(0..0, |(covered, _)| covered.clone());
                for at in (self.first..self.rows.len()).filter(|at| !covered.contains(at)) {
                    let mut element =
                        row_element(&self.draw, &self.rows[at], key.width, window, cx);
                    sum += element.layout_as_root(available(key.width), window, cx).height;
                }
                sum
            });
            let report = PlacedReport {
                bounds,
                visible: bounds.top() + visible.start..bounds.top() + visible.end,
                rows: placed
                    .slots()
                    .iter()
                    .filter_map(|slot| match slot {
                        Slot::Row(at) => Some((
                            *at,
                            self.rows[*at].source.as_ref().map(|source| source.start),
                            bounds.top() + layout.top(*slot),
                        )),
                        Slot::Hole => None,
                    })
                    .collect(),
                hole: placed.slots().contains(&Slot::Hole).then(|| {
                    (
                        bounds.top() + layout.top(Slot::Hole),
                        layout.height(Slot::Hole),
                    )
                }),
                fresh,
            };
            LAST_PLACED.with(|last| *last.borrow_mut() = Some(report));
        }
        if let Some(presses) = &self.presses {
            presses.place(Placement {
                layout,
                top: bounds.top(),
                placed,
            });
        }
        elements
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        elements: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for element in elements {
            element.paint(window, cx);
        }
    }
}
