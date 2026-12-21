//! Places a document's rows. A row whose height is not known is laid out in the flow; the known
//! rows between are one empty box. Only the rows near the view are painted.
use super::jump::Target;
use super::parse::Mode;
use super::rows::{self, Row};
use super::source::Placement;
use super::{Draw, Marks};
use crate::gui::kit::{refresh_next_frame, v_flex};
use crate::gui::theme::{S, Type, TypeFace, colors};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Display, Element, ElementId, FlexDirection,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Style,
    Styled, Window, fill, point, px, relative, size,
};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// What every row's height depends on besides the row.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MeasureKey {
    /// The document's width in the last frame.
    pub width: Option<Pixels>,
    pub mode: Mode,
    pub table_width: Option<Pixels>,
    pub prose_measure: Option<Pixels>,
    pub art: Option<u64>,
    pub scale: f32,
    pub rem: Pixels,
}

/// The rows of folded sections, in order and apart.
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

/// The editor's open block, in place of the rows it covers.
pub(super) struct HoleRow {
    pub covered: Range<usize>,
    pub element: AnyElement,
}

/// Where a jump lands: this far below the top of a row.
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
}

struct Slot {
    /// For the open block, the first row it covers.
    row: usize,
    hole: bool,
    top: Pixels,
}

/// Where the shown rows are, from the top of the document.
pub(super) struct Layout {
    shown: Shown,
    slots: Vec<Slot>,
    /// The slots to measure in the next frame.
    flow: Vec<usize>,
    /// The slots with a control that Tab reaches.
    stops: Vec<usize>,
    total: Pixels,
}

impl Layout {
    fn end(&self, slot: usize) -> Pixels {
        self.slots.get(slot + 1).map_or(self.total, |next| next.top)
    }

    /// The slot that shows a row.
    fn of_row(&self, row: usize) -> Option<usize> {
        if self
            .shown
            .covered
            .as_ref()
            .is_some_and(|covered| covered.contains(&row))
        {
            return self.slots.iter().position(|slot| slot.hole);
        }
        let at = self
            .slots
            .partition_point(|slot| (slot.row, !slot.hole) < (row, true));
        self.slots
            .get(at)
            .filter(|slot| slot.row == row)
            .map(|_| at)
    }

    fn hole(&self) -> Option<usize> {
        let row = self.shown.covered.as_ref()?.start;
        let at = self.slots.partition_point(|slot| slot.row < row);
        self.slots.get(at).filter(|slot| slot.hole).map(|_| at)
    }

    fn within(&self, band: Range<Pixels>) -> Range<usize> {
        let first = self.slots.partition_point(|slot| slot.top <= band.start);
        let end = self.slots.partition_point(|slot| slot.top < band.end);
        first.saturating_sub(1)..end
    }

    /// The controls on each side of `slot`.
    fn stops_beside(&self, slot: usize) -> impl Iterator<Item = usize> {
        let before = self.stops.partition_point(|stop| *stop < slot);
        let after = self.stops.partition_point(|stop| *stop <= slot);
        let before = before.checked_sub(1).map(|at| self.stops[at]);
        before.into_iter().chain(self.stops.get(after).copied())
    }
}

/// The heights of a document's rows, kept between frames.
#[derive(Default)]
pub(super) struct Heights {
    key: Option<MeasureKey>,
    /// What each row's height depends on, and the height once it is measured.
    rows: Vec<(u64, Option<Pixels>)>,
    hole: Pixels,
    /// The rows of the last frame with an image that has no size yet.
    loading: HashSet<usize>,
    layout: Option<Rc<Layout>>,
}

impl Heights {
    /// Take new rows. Rows equal to old ones from the start and the end keep their heights.
    pub fn carry(&mut self, keys: Vec<u64>) {
        let old = std::mem::take(&mut self.rows);
        self.rows = keys.into_iter().map(|key| (key, None)).collect();
        let same =
            |(new, old): &(&mut (u64, Option<Pixels>), &(u64, Option<Pixels>))| new.0 == old.0;
        let keep = |(new, old): (&mut (u64, Option<Pixels>), &(u64, Option<Pixels>))| new.1 = old.1;
        self.rows
            .iter_mut()
            .zip(&old)
            .take_while(same)
            .for_each(keep);
        let ends = self.rows.iter_mut().rev().zip(old.iter().rev());
        ends.take_while(same).for_each(keep);
        self.loading.clear();
        self.layout = None;
    }

    pub fn loading(&mut self, row: usize) {
        self.loading.insert(row);
    }

    /// No row above `row` can still grow.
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

    fn layout(&mut self, shown: &Shown, draw: &Draw) -> Rc<Layout> {
        if let Some(layout) = self.layout.as_ref().filter(|layout| layout.shown == *shown) {
            return layout.clone();
        }
        let Shown {
            drawn,
            hidden,
            covered,
        } = shown;
        let (mut slots, mut flow, mut stops) = (Vec::new(), Vec::new(), Vec::new());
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
            if self.rows[row].1.is_none() {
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
    pub selection: Vec<Range<usize>>,
    pub marks: Option<Marks>,
    pub jump: Option<Jump>,
    /// The block whose control had the keyboard in the last frame.
    pub focused: Option<usize>,
    /// Keeps the true width for the next frame.
    pub on_width: OnWidth,
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct PlacedReport {
    pub bounds: Bounds<Pixels>,
    /// The part in view, in window coordinates.
    pub visible: Range<Pixels>,
    /// Each row built: its index, its source start, and its top in the window.
    pub rows: Vec<(usize, Option<usize>, Pixels)>,
    /// With `CHECK_EVERY_ROW`, the document's height with each row laid out alone.
    pub fresh: Option<Pixels>,
}

impl PlacedRows {
    #[cfg(test)]
    fn report(
        &self,
        bounds: Bounds<Pixels>,
        visible: &Range<Pixels>,
        (layout, built): (&Layout, &BTreeSet<usize>),
        window: &mut Window,
        cx: &mut App,
    ) {
        let top = bounds.top();
        let row = |slot: &Slot| self.draw.rows[slot.row].source.start;
        let slots = built.iter().map(|slot| &layout.slots[*slot]);
        let rows = slots
            .filter(|slot| !slot.hole)
            .map(|slot| (slot.row, Some(row(slot)), top + slot.top));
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
        super::LAST_PLACED.set(Some(PlacedReport {
            bounds,
            visible: top + visible.start..top + visible.end,
            rows: rows.collect(),
            fresh,
        }));
    }

    fn row(&self, row: &Row, window: &mut Window, cx: &mut App) -> AnyElement {
        let row = self.draw.row(row, window, cx);
        v_flex().w_full().children(row).into_any_element()
    }

    fn slot_at(&self, at: usize, layout: &Layout) -> Option<usize> {
        layout.of_row(rows::containing(&self.draw.rows, self.drawn.clone(), at)?)
    }

    /// The slots to build, in the order Tab steps through them.
    fn built(&self, layout: &Layout, visible: Range<Pixels>, view: Pixels) -> BTreeSet<usize> {
        let mut built = BTreeSet::new();
        if visible.start < visible.end {
            built.extend(layout.within(visible.start - view..visible.end + view));
        }
        built.extend(layout.stops.first());
        built.extend(layout.stops.last());
        let focused = self
            .focused
            .map(|block| rows::row_of(&self.draw.rows, block));
        let focused = focused.and_then(|row| layout.of_row(row));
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
        built.extend(marks.and_then(|marks| self.slot_at(marks.inner?, layout)));
        let excerpt = self
            .jump
            .as_ref()
            .filter(|jump| matches!(jump.want, Target::Excerpt(_)));
        built.extend(excerpt.and_then(|jump| layout.of_row(jump.row)));
        built
    }

    /// Scroll the current match a third of the way down the column, unless it is in view.
    fn reveal(&self, top: Pixels, layout: &Layout, window: &mut Window, cx: &App) {
        let (doc, marks) = (
            &self.draw.doc,
            self.marks.as_ref().filter(|marks| marks.reveal),
        );
        let Some((find, marks)) = doc.find.as_ref().zip(marks) else {
            return;
        };
        let Some(found) = marks.current.and_then(|at| marks.found.get(at)) else {
            return;
        };
        let at = found.anchor;
        let input = doc.find_input.as_ref().and_then(|input| input.top(at, cx));
        let presses = self.draw.presses.as_ref();
        let words = || presses.and_then(|presses| Some(presses.point_at_source(at)?.y));
        let row = || Some(top + layout.slots[self.slot_at(at, layout)?].top);
        let Some(top) = input.or_else(words).or_else(row) else {
            return;
        };
        let Some(column) = &doc.column else {
            return find.revealed();
        };
        let (line, view, offset) = (Type::Prose.line_px(), column.bounds(), column.offset());
        let to = offset.y - (top - view.top() - view.size.height / 3.0);
        let to = to.clamp(-column.max_offset().y, px(0.0));
        let in_view = top >= view.top() + line && top + line * 2.0 <= view.bottom();
        if in_view || (to - offset.y).abs() <= px(0.5) {
            return find.revealed();
        }
        column.set_offset(point(offset.x, to));
        refresh_next_frame(window);
    }

    /// Land the jump once every height above it is known.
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

impl Element for PlacedRows {
    /// The slots in the flow.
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
        let mut space = |height: Pixels, window: &mut Window, cx: &mut App| {
            let mut style = Style {
                flex_shrink: 0.0,
                ..Style::default()
            };
            style.size.height = height.into();
            children.push(window.request_layout(style, [], cx));
        };
        let mut laid = Vec::new();
        for slot in layout.flow.iter().copied() {
            let Slot { row, hole, top } = layout.slots[slot];
            let element = match self.hole.take_if(|_| hole) {
                Some(hole) => hole.element,
                None => self.row(&self.draw.rows[row], window, cx),
            };
            laid.push((slot, top - at, element));
            at = layout.end(slot);
        }
        for (slot, above, mut element) in laid {
            space(above, window, cx);
            let id = element.request_layout(window, cx);
            flow.push((slot, id, element));
        }
        space(layout.total - at, window, cx);
        // Each element of the flow stands after the space above it.
        let mut ids = flow.iter().map(|(_, id, _)| *id);
        let children: Vec<_> = children
            .into_iter()
            .flat_map(|space| [Some(space), ids.next()])
            .flatten()
            .collect();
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
        let complete = self
            .key
            .width
            .is_some_and(|kept| (kept - width).abs() <= px(0.5));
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
        let mask = window.content_mask().bounds;
        let visible = mask.top().max(top) - top..mask.bottom().min(bounds.bottom()) - top;
        let landing = self.draw.doc.landing.clone();
        let above = landing.as_ref().is_none_or(super::Landing::settled_so_far);
        if let Some(landing) = &landing {
            let settled = self.heights.borrow().settled_above(usize::MAX);
            landing.painted(self.draw.doc.note(), complete, settled, window, cx);
        }
        let mut elements = Vec::new();
        let mut placement = Placement {
            top,
            bottom: top + layout.total,
            built: Vec::new(),
            settled: complete,
        };
        let built = self.built(&layout, visible.clone(), mask.size.height);
        #[cfg(test)]
        self.report(bounds, &visible, (&layout, &built), window, cx);
        for slot in built {
            let place = &layout.slots[slot];
            placement
                .built
                .push(top + place.top..top + layout.end(slot));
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
                placement.settled = false;
            }
            drop(heights);
            element.prepaint_at(point(bounds.left(), top + place.top), window, cx);
            elements.push(element);
        }
        if complete {
            if !placement.settled {
                refresh_next_frame(window);
            }
            self.land(top, &layout, above, window, cx);
            self.reveal(top, &layout, window, cx);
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
        let (doc, c) = (&self.draw.doc, colors());
        let presses = self.draw.presses.as_ref();
        if let Some((presses, marks)) = presses.zip(self.marks.as_ref()) {
            let clip = window.content_mask().bounds;
            let mut mark = |at: usize, bounds: Bounds<Pixels>| {
                let current = marks.current == Some(at);
                #[cfg(test)]
                super::FOUND.with_borrow_mut(|found| found.push((bounds, current)));
                window.paint_quad(fill(
                    bounds,
                    if current { c.found_current } else { c.found },
                ));
            };
            presses.tint_found(&marks.found, clip, &mut mark);
            if let Some(input) = &doc.find_input {
                input.tint(&marks.found, clip, cx, mark);
            }
        }
        if let Some(presses) = presses {
            for range in &self.selection {
                for bounds in presses.tint(&doc.source, range, window) {
                    #[cfg(test)]
                    super::TINTED.with_borrow_mut(|tinted| tinted.push(bounds));
                    window.paint_quad(fill(bounds, c.selection));
                }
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
