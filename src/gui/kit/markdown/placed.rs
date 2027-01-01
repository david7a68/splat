//! Places a document's rows. A row whose height is not known is laid out in the flow; the known
//! rows between are one empty box. Only the rows near the view are painted.
use super::jump::Target;
use super::parse::Mode;
use super::rows::{self, Row};
use super::source::{Placement, Tint};
use super::{Draw, Marks, ProseSize};
use crate::gui::kit::{find, refresh_next_frame, reveal, v_flex};
use crate::gui::theme::{S, Type};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Display, Element, ElementId, FlexDirection,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Style,
    Styled, Window, point, px, relative, size,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// What every row's height depends on besides the row.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MeasureKey {
    pub width: Option<Pixels>,
    pub mode: Mode,
    pub size: ProseSize,
    pub table_width: Option<Pixels>,
    pub prose_measure: Option<Pixels>,
    pub art: Option<u64>,
    pub scale: f32,
    pub rem: Pixels,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Hidden(pub Rc<Vec<Range<usize>>>);

impl Hidden {
    pub fn holding(&self, row: usize) -> Option<&Range<usize>> {
        let after = self.0.partition_point(|range| range.start <= row);
        self.0[..after].last().filter(|range| row < range.end)
    }

    pub fn holds(&self, row: usize) -> bool {
        self.holding(row).is_some()
    }
}

pub(super) struct HoleRow {
    pub covered: Range<usize>,
    pub element: AnyElement,
}

pub(super) struct Jump {
    pub row: usize,
    pub below: Pixels,
    pub want: Target,
    /// A fold hides the row, and opens after this frame.
    pub opening: bool,
}

#[derive(Clone, PartialEq)]
struct Shown {
    drawn: Range<usize>,
    hidden: Hidden,
    covered: Option<Range<usize>>,
    in_row: bool,
}

struct Slot {
    row: usize,
    hole: bool,
    top: Pixels,
}

pub(super) struct Layout {
    shown: Shown,
    slots: Vec<Slot>,
    flow: Vec<usize>,
    /// The slots with a control that Tab reaches.
    stops: Vec<usize>,
    /// The height that the covered rows have as rows of their own.
    apart: Option<Pixels>,
    total: Pixels,
}

impl Layout {
    fn end(&self, slot: usize) -> Pixels {
        self.slots.get(slot + 1).map_or(self.total, |next| next.top)
    }

    fn of_row(&self, row: usize) -> Option<usize> {
        let covered = self.shown.covered.as_ref();
        if covered.is_some_and(|covered| covered.contains(&row)) {
            return self.hole();
        }
        let before = |slot: &Slot| (slot.row, !slot.hole) < (row, true);
        let at = self.slots.partition_point(before);
        (self.slots.get(at)?.row == row).then_some(at)
    }

    fn hole(&self) -> Option<usize> {
        let row = self.shown.covered.as_ref()?.start;
        let at = self.slots.partition_point(|slot| slot.row < row);
        self.slots.get(at)?.hole.then_some(at)
    }

    /// The heights that the open block's row takes.
    pub fn open_row(&self) -> Option<Range<Pixels>> {
        let slot = self.hole()?;
        Some(self.slots[slot].top..self.end(slot))
    }

    fn slot_at(&self, rows: &[Row], at: usize) -> Option<usize> {
        self.of_row(rows::containing(rows, self.shown.drawn.clone(), at)?)
    }

    pub fn top_of(&self, rows: &[Row], at: usize) -> Option<Pixels> {
        Some(self.slots[self.slot_at(rows, at)?].top)
    }

    fn within(&self, band: Range<Pixels>) -> Range<usize> {
        let first = self.slots.partition_point(|slot| slot.top <= band.start);
        let end = self.slots.partition_point(|slot| slot.top < band.end);
        first.saturating_sub(1)..end
    }

    fn stops_beside(&self, slot: usize) -> impl Iterator<Item = usize> {
        let before = self.stops.partition_point(|stop| *stop < slot);
        let after = self.stops.partition_point(|stop| *stop <= slot);
        let before = before.checked_sub(1).map(|at| self.stops[at]);
        before.into_iter().chain(self.stops.get(after).copied())
    }
}

/// What a row's height depends on, and the height once it is measured.
type Height = (u64, Option<Pixels>);

#[derive(Default)]
pub(super) struct Heights {
    key: Option<MeasureKey>,
    rows: Vec<Height>,
    hole: Pixels,
    loading: HashSet<usize>,
    layout: Option<Rc<Layout>>,
}

impl Heights {
    /// Take new rows. Rows equal to old ones from the start and the end keep their heights.
    pub fn carry(&mut self, keys: Vec<u64>) {
        let old = std::mem::take(&mut self.rows);
        self.rows = keys.into_iter().map(|key| (key, None)).collect();
        let same = |(new, old): &(&mut Height, &Height)| new.0 == old.0;
        let keep = |(new, old): (&mut Height, &Height)| new.1 = old.1;
        let starts = self.rows.iter_mut().zip(&old);
        starts.take_while(same).for_each(keep);
        let ends = self.rows.iter_mut().rev().zip(old.iter().rev());
        ends.take_while(same).for_each(keep);
        self.loading.clear();
        self.layout = None;
    }

    pub fn loading(&mut self, row: usize) {
        self.loading.insert(row);
    }

    fn settled_above(&self, row: usize) -> bool {
        self.loading.iter().all(|at| *at >= row)
    }

    fn measured(&mut self, slot: &Slot, height: Pixels) -> bool {
        let same = |old: Pixels| (old - height).abs() <= px(0.5);
        if slot.hole {
            let changed = !same(self.hole);
            self.hole = height;
            return changed;
        }
        let row = &mut self.rows[slot.row].1;
        let changed = !row.is_some_and(same);
        *row = Some(height);
        changed
    }

    fn sum(&self, rows: Range<usize>) -> Option<Pixels> {
        self.rows.get(rows)?.iter().map(|row| row.1).sum()
    }

    /// The height that rows have as rows of their own, for an open text that covers them.
    pub fn apart(&mut self, rows: Range<usize>) -> Option<Pixels> {
        if let Some(last) = &self.layout
            && let Some(covered) = &last.shown.covered
        {
            if *covered == rows {
                return last.apart;
            }
            // The words of a block that was open until now can be new since it was closed.
            if covered.len() == 1 && rows.contains(&covered.start) {
                self.rows[covered.start].1.get_or_insert(self.hole);
            }
        }
        self.sum(rows)
    }

    fn layout(&mut self, shown: &Shown, draw: &Draw) -> Rc<Layout> {
        if let Some(layout) = self.layout.as_ref().filter(|layout| layout.shown == *shown) {
            return layout.clone();
        }
        let Shown {
            drawn,
            hidden,
            covered,
            in_row,
        } = shown;
        let (mut slots, mut flow, mut stops) = (Vec::new(), Vec::new(), Vec::new());
        let apart = covered.clone().and_then(|covered| self.sum(covered));
        let mut top = px(0.0);
        let mut row = drawn.start;
        loop {
            if let Some(covered) = covered.as_ref().filter(|covered| covered.start == row)
                && !slots.last().is_some_and(|slot: &Slot| slot.hole)
            {
                flow.push(slots.len());
                slots.push(Slot {
                    row,
                    hole: true,
                    top,
                });
                top += self.hole;
                row = covered.end;
                continue;
            }
            if row >= drawn.end {
                break;
            }
            if let Some(fold) = hidden.holding(row) {
                let open = covered.as_ref().map(|covered| covered.start);
                let open = open.filter(|at| (row + 1..fold.end).contains(at));
                row = open.unwrap_or(fold.end);
                // One gap between a folded section and the next heading.
                if fold.start > drawn.start && row < drawn.end {
                    top += S;
                }
                continue;
            }
            // A list row can take its width from the preview. A box with just the saved
            // height would lose that width and wrap the words over the next row.
            if self.rows[row].1.is_none() || (*in_row && drawn.len() == 1) {
                flow.push(slots.len());
            }
            if draw.stops(&draw.rows[row]) {
                stops.push(slots.len());
            }
            slots.push(Slot {
                row,
                hole: false,
                top,
            });
            top += self.rows[row].1.unwrap_or_default();
            row += 1;
        }
        let layout = Rc::new(Layout {
            shown: shown.clone(),
            slots,
            flow,
            stops,
            apart,
            total: top,
        });
        self.layout = Some(layout.clone());
        layout
    }
}

pub(super) type OnWidth = Rc<dyn Fn(Pixels, &mut Window, &mut App)>;

pub(super) struct PlacedRows {
    pub id: ElementId,
    pub draw: Rc<Draw>,
    pub heights: Rc<RefCell<Heights>>,
    pub drawn: Range<usize>,
    pub hidden: Hidden,
    pub hole: Option<HoleRow>,
    pub key: MeasureKey,
    pub marks: Option<Marks>,
    /// The document is a part of a line of labels, which has the matches.
    pub line: Option<find::InLine>,
    pub jump: Option<Jump>,
    pub focused: Option<usize>,
    pub on_width: OnWidth,
}

#[cfg(feature = "test-support")]
#[derive(Clone)]
pub struct PlacedReport {
    pub bounds: Bounds<Pixels>,
    /// With `CHECK_EVERY_ROW`, the document's height with each row laid out alone.
    pub fresh: Option<Pixels>,
}

impl PlacedRows {
    #[cfg(feature = "test-support")]
    fn report(
        &self,
        bounds: Bounds<Pixels>,
        (layout, built): (&Layout, &BTreeSet<usize>),
        window: &mut Window,
        cx: &mut App,
    ) {
        let fresh = super::CHECK_EVERY_ROW.get().then(|| {
            let room = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            let mut height = layout.total;
            for slot in layout.slots.iter().filter(|slot| !slot.hole) {
                let mut row = self.row(&self.draw.rows[slot.row], window, cx);
                let kept = self.heights.borrow().rows[slot.row].1.unwrap_or_default();
                height += row.layout_as_root(room, window, cx).height - kept;
            }
            height
        });
        super::ROWS_BUILT.with_borrow_mut(|counts| {
            counts.insert(
                format!("{:?}", self.id),
                (built.len(), self.draw.rows.len()),
            )
        });
        super::LAST_PLACED.set(Some(PlacedReport { bounds, fresh }));
    }

    fn row(&self, row: &Row, window: &mut Window, cx: &mut App) -> AnyElement {
        let row = self.draw.row(row, window, cx);
        v_flex().w_full().children(row).into_any_element()
    }

    /// The slots to build, in the order Tab steps through them.
    fn built(&self, layout: &Layout, visible: Range<Pixels>, view: Pixels) -> BTreeSet<usize> {
        let (mut built, rows) = (BTreeSet::new(), &self.draw.rows);
        if visible.start < visible.end {
            built.extend(layout.within(visible.start - view..visible.end + view));
        }
        built.extend(layout.stops.first());
        built.extend(layout.stops.last());
        let focused = self.focused.and_then(|at| layout.slot_at(rows, at));
        let hole = layout.hole();
        for slot in focused.into_iter().chain(hole) {
            built.insert(slot);
            built.extend(layout.stops_beside(slot));
        }
        if let Some(hole) = hole {
            built.extend(hole.saturating_sub(1)..(hole + 2).min(layout.slots.len()));
        }
        // The embed's own reader reveals a match inside it.
        let marks = self.marks.as_ref().filter(|marks| marks.reveal);
        built.extend(marks.and_then(|marks| layout.slot_at(rows, marks.inner?)));
        if self.line.is_some() {
            built.extend(0..layout.slots.len());
        }
        if let Some(jump) = &self.jump
            && matches!(jump.want, Target::Excerpt(_))
        {
            built.extend(layout.of_row(jump.row));
        }
        built
    }

    /// The visible boxes and their marks.
    fn found(&self, clip: Bounds<Pixels>, cx: &App) -> Vec<(Bounds<Pixels>, find::Mark)> {
        let mut boxes = Vec::new();
        if let Some((presses, marks)) = self.draw.presses.as_ref().zip(self.marks.as_ref()) {
            let passage = self.draw.doc.passage.as_ref();
            let mut mark = |at, bounds| boxes.push((bounds, marks.mark(at, passage)));
            presses.tint_found(&marks.found, clip, &mut mark);
            if let Some(input) = &self.draw.doc.find_input {
                input.tint(&marks.found, clip, cx, mark);
            }
        }
        boxes
    }

    fn reveal(&self, bounds: Bounds<Pixels>, layout: &Layout, window: &mut Window, cx: &mut App) {
        let (left, top) = (bounds.left(), bounds.top());
        let doc = &self.draw.doc;
        let marks = self.marks.as_ref().filter(|marks| marks.reveal);
        let Some(found) = marks.and_then(|marks| marks.found.get(marks.current?)) else {
            return;
        };
        let whole = find::current(&self.found(bounds, cx));
        if let Some(line) = &self.line {
            return line.shows(whole, window, cx);
        }
        let Some(find) = doc.find.as_ref() else {
            return;
        };
        let at = found.anchor;
        let input = doc.find_input.as_ref().and_then(|input| input.top(at, cx));
        let presses = self.draw.presses.as_ref();
        let words = || presses.and_then(|presses| Some(presses.point_at_source(at)?.y));
        let row = || Some(top + layout.top_of(&self.draw.rows, at)?);
        let (placed, line) = (input.or_else(words), doc.size.line(Type::Prose));
        let Some(top) = placed.or_else(row) else {
            return;
        };
        let start = Bounds::new(point(left, top), size(line, line));
        let Some(column) = &doc.column else {
            reveal::ask(whole.unwrap_or(start), reveal::Align::Least, window, cx);
            // A row that is not drawn yet knows only where it starts.
            if whole.or(placed.map(|_| start)).is_some() {
                find.revealed();
            }
            return;
        };
        let (view, offset) = (column.bounds(), column.offset());
        let whole = whole.unwrap_or(start);
        // One line of room above the match and below it.
        let above = view.size.height - whole.size.height - line;
        let above = above.min(view.size.height / 3.0).max(line);
        let to = offset.y - (whole.top() - view.top() - above);
        let to = to.clamp(-column.max_offset().y, px(0.0));
        let in_view = whole.top() >= view.top() + line && whole.bottom() + line <= view.bottom();
        if in_view || (to - offset.y).abs() <= px(0.5) {
            return find.revealed();
        }
        column.set_offset(point(offset.x, to));
        refresh_next_frame(window);
    }

    fn land(&self, top: Pixels, layout: &Layout, above: bool, window: &mut Window, cx: &mut App) {
        let Some((jump, landing)) = self.jump.as_ref().zip(self.draw.doc.landing.as_ref()) else {
            return;
        };
        let slot = layout
            .of_row(jump.row)
            .map_or(px(0.0), |slot| layout.slots[slot].top);
        let excerpt = match (&jump.want, &self.draw.presses) {
            (Target::Excerpt(bytes), Some(presses)) => presses.excerpt_top(bytes.start),
            _ => None,
        };
        let top = excerpt.unwrap_or(top + slot + jump.below);
        let settled = above && !jump.opening && self.heights.borrow().settled_above(jump.row);
        landing.found(self.draw.doc.note(), &jump.want, top, settled, window, cx);
    }
}

fn space(height: Pixels, window: &mut Window, cx: &mut App) -> LayoutId {
    let mut style = Style {
        flex_shrink: 0.0,
        ..Style::default()
    };
    style.size.height = height.into();
    window.request_layout(style, [], cx)
}

impl Element for PlacedRows {
    type RequestLayoutState = (Rc<Layout>, Vec<(usize, LayoutId, AnyElement)>);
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
        let shown = Shown {
            drawn: self.drawn.clone(),
            hidden: self.hidden.clone(),
            covered: self.hole.as_ref().map(|hole| hole.covered.clone()),
            in_row: self.draw.doc.in_row,
        };
        let layout = {
            let mut heights = self.heights.borrow_mut();
            let heights = &mut *heights;
            if heights.key != Some(self.key) {
                heights.key = Some(self.key);
                heights.rows.iter_mut().for_each(|row| row.1 = None);
                heights.layout = None;
            }
            for row in heights.loading.drain() {
                heights.rows[row].1 = None;
                heights.layout = None;
            }
            heights.layout(&shown, &self.draw)
        };
        let (mut children, mut flow) = (Vec::new(), Vec::new());
        let mut at = px(0.0);
        for slot in layout.flow.iter().copied() {
            let Slot { row, hole, top } = layout.slots[slot];
            let mut element = match self.hole.take_if(|_| hole) {
                Some(hole) => hole.element,
                None => self.row(&self.draw.rows[row], window, cx),
            };
            children.push(space(top - at, window, cx));
            let id = find::apart(window, cx, |window, cx| element.request_layout(window, cx));
            children.push(id);
            flow.push((slot, id, element));
            at = layout.end(slot);
        }
        children.push(space(layout.total - at, window, cx));
        let mut style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            ..Style::default()
        };
        style.size.width = relative(1.0).into();
        (window.request_layout(style, children, cx), (layout, flow))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (layout, flow): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let (width, top) = (bounds.size.width, bounds.top());
        (self.on_width)(width, window, cx);
        // The heights are for the width of the last frame.
        let kept = self.key.width;
        let complete = kept.is_some_and(|kept| (kept - width).abs() <= px(0.5));
        let mut flowed = HashMap::new();
        let layout = {
            let mut heights = self.heights.borrow_mut();
            let mut changed = false;
            for (slot, id, element) in flow.drain(..) {
                let height = window.layout_bounds(id).size.height;
                changed |= heights.measured(&layout.slots[slot], height);
                flowed.insert(slot, element);
            }
            if changed {
                heights.layout = None;
            }
            heights.layout(&layout.shown, &self.draw)
        };
        // A final empty line is one line of the open text. With no later
        // block to hold in place, it needs no second layout of its paragraph.
        let apart = layout.shown.covered.clone().filter(|rows| {
            let empty_end = rows.end == self.draw.rows.len()
                && self
                    .draw
                    .rows
                    .last()
                    .is_some_and(|row| row.source.is_empty());
            rows.len() > 1 + usize::from(empty_end)
        });
        if let Some(rows) = apart.filter(|_| complete && layout.apart.is_none()) {
            #[cfg(feature = "test-support")]
            super::COVERED_ROWS.set(super::COVERED_ROWS.get() + rows.len());
            // The words under the open text are new, or the width is.
            let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
            for at in rows {
                let mut row = self.row(&self.draw.rows[at], window, cx);
                let height = row.layout_as_root(room, window, cx).height;
                self.heights.borrow_mut().rows[at].1 = Some(height);
            }
            self.heights.borrow_mut().layout = None;
            refresh_next_frame(window);
        }
        let mask = window.content_mask().bounds;
        let visible = mask.top().max(top) - top..mask.bottom().min(bounds.bottom()) - top;
        let landing = self.draw.doc.landing.clone();
        let above = landing.as_ref().is_none_or(super::Landing::settled_so_far);
        if let Some(landing) = &landing {
            let settled = self.heights.borrow().settled_above(usize::MAX);
            landing.painted(self.draw.doc.note(), complete, settled, window, cx);
        }
        self.draw.grounds.clear();
        let mut elements = Vec::new();
        // Only a rendered blank row is spare. An open input or a folded row is not.
        if let (Some(presses), Some(last)) = (&self.draw.presses, layout.slots.last())
            && !last.hole
        {
            let row = &self.draw.rows[last.row];
            if row.quotes.is_empty()
                && let [super::parse::Block::Blank(height)] = &self.draw.blocks[row.blocks.clone()]
            {
                presses
                    .blank_end
                    .set((*height).min(layout.total - last.top));
            }
        }
        let mut placement = Placement {
            top,
            bottom: top + layout.total,
            built: Vec::new(),
            layout: layout.clone(),
            rows: self.draw.rows.clone(),
            heights: self.heights.clone(),
        };
        let mut settled = complete;
        let built = self.built(&layout, visible, mask.size.height);
        #[cfg(feature = "test-support")]
        self.report(bounds, (&layout, &built), window, cx);
        for slot in built {
            let place = &layout.slots[slot];
            let bounds_y = top + place.top..top + layout.end(slot);
            placement.built.push(bounds_y);
            if let Some(mut element) = flowed.remove(&slot) {
                element.prepaint(window, cx);
                elements.push(element);
                continue;
            }
            let mut element = self.row(&self.draw.rows[place.row], window, cx);
            let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
            let height = element.layout_as_root(room, window, cx).height;
            let mut heights = self.heights.borrow_mut();
            if complete && heights.measured(place, height) {
                heights.layout = None;
                settled = false;
            }
            drop(heights);
            element.prepaint_at(point(bounds.left(), top + place.top), window, cx);
            elements.push(element);
        }
        if let Some(line) = &self.line {
            self.marks = line.marks();
        }
        if complete {
            if !settled {
                refresh_next_frame(window);
            }
            self.land(top, &layout, above, window, cx);
            self.reveal(bounds, &layout, window, cx);
        }
        if let Some(presses) = &self.draw.presses {
            presses.place(placement);
        }
        elements
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        elements: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let doc = &self.draw.doc;
        let presses = self.draw.presses.as_ref();
        self.draw.grounds.paint(window);
        if let Some(input) = &doc.find_input {
            input.ground(window, cx);
        }
        if let Some((presses, bytes)) = presses.zip(doc.passage.as_ref()) {
            let clip = window.content_mask().bounds;
            let input = doc.find_input.as_ref();
            // A passage in the open cell marks its words, and not the row around them.
            let in_cell = input.is_some_and(|input| input.has_in_cell(bytes));
            let mut marks = match in_cell {
                true => Vec::new(),
                false => presses.tint(&doc.source, bytes, Tint::Passage, window),
            };
            if let Some(input) = input {
                input.passage(bytes, clip, cx, |part| marks.push(part));
            }
            for bounds in marks {
                find::mark(bounds, find::Mark::Passage, window);
            }
        }
        let found = self.found(window.content_mask().bounds, cx);
        find::tint(&found, window);
        if let Some(presses) = presses {
            for (range, ends) in &doc.selection {
                let parts = presses.tint(&doc.source, range, Tint::Selection, window);
                super::select::tint(parts.into_iter(), *ends, window);
            }
        }
        for element in elements {
            element.paint(window, cx);
        }
        if let Some((presses, marks)) = presses.zip(doc.spelling.as_ref()) {
            presses.spelling(&self.draw, marks, window, cx);
        }
    }
}
