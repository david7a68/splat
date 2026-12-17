//! The Reader places its own rows (issue 982). Every row's height is known exactly, for one
//! measure key (`MeasureKey`), and only the rows near the visible part are built, laid out and
//! painted: a frame where nothing changed costs nothing that grows with the note.
//!
//! - **Heights** (`Heights`). A row's height is known or not known; there is no estimate. When
//!   the rows are made again (a key, a load), the rows equal to old ones from the start and from
//!   the end keep their heights (`Heights::carry`); a change of the measure key forgets them all.
//! - **One rule: a row whose height is not known is in the element's flow** (`Heights::plan`).
//!   The layout lays it out at the true width in the same frame, and the prepaint reads its
//!   height from its bounds: that is the measure pass (`Heights::measure`), the only maker of a
//!   `Measured`, which placement takes, so a missing height does not compile. Each run of known
//!   rows is one leaf of their summed height, and the hole's row is always in the flow: the
//!   element's height is true in every frame whose key is right. A reader's first frame and a
//!   load know no height, so every row is in the flow, as stage 1 drew them.
//! - **Placement** (`Layout`, `Placed`), in the prepaint, with the true width and the true
//!   visible part. A row's top is the sum of the heights above it, so it is the same whether the
//!   rows above are built or not: scrolling moves no content. The rows built are those that cross
//!   the visible part and one view height above and below it, the hole's row and one row on each
//!   side of it, and the Tab-stop rows the keyboard can reach next (`TabRows`). A placed row from
//!   the flow is drawn where the flow put it; another is built now, laid out alone at the true
//!   width and put at its top. A flow row that is not placed is not drawn.
//! - **Hidden rows** (`Hidden`): the rows of a folded heading's section (`Markdown::heading_folds`)
//!   stay in the document, with their blocks, controls and matches. They take no height, are not
//!   built or measured, and hold no Tab stop the keyboard reaches; their kept heights stay, so an
//!   opened section needs no new measure.
//! - **A width change**: the key was made at the last frame's width, so its heights are not
//!   complete; the frame draws the placed rows at the true width at the old tops, keeps the new
//!   width and asks for a frame, whose new key knows no height.
use super::Draw;
use super::rows::{self, Row, RowAt};
use super::source::Presses;
use crate::gui::theme::{S, TypeFace};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Style, Styled, Window, div,
    point, prelude::FluentBuilder as _, px, relative, size,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Everything a row's height depends on besides its own blocks and the source lines they take
/// (which `rows::same` compares).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MeasureKey {
    /// The document's width in the last layout (none before its first): the heights are
    /// complete only in a frame laid out at this width.
    pub width: Option<Pixels>,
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
    /// The display's scale and the rem size: text and borders snap to device pixels.
    pub scale: f32,
    pub rem: Pixels,
}

#[cfg(test)]
thread_local! {
    /// While set, each placed document's rows built in its last frame and its rows, by its id
    /// (`markdown::rows_built`).
    pub(crate) static ROWS_BUILT: RefCell<Option<HashMap<String, (usize, usize)>>> = const { RefCell::new(None) };
    /// How many rows the measure pass laid out on this thread (a test reads it: a quiet frame
    /// measures none, a typed key a few).
    pub(crate) static ROWS_MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many rows the tops of the rows were summed over on this thread (`tops`): a redraw
    /// where no height changed sums none, also while an image loads.
    pub(crate) static ROWS_SUMMED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The rows that built a Tab stop, by document, since its last placement (a test reads
    /// it through `PlacedReport::silent`).
    pub(crate) static STOP_ROWS: RefCell<HashMap<String, std::collections::HashSet<usize>>> =
        RefCell::new(HashMap::new());
    /// The boxes each placed document painted to show a selection, in paint order (a test
    /// reads and clears it).
    pub(crate) static TINTED: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
    /// The boxes each placed document painted to mark the find's matches, in paint order, and
    /// whether each is the current match's (a test takes them).
    pub(crate) static FOUND: RefCell<Vec<(Bounds<Pixels>, bool)>> = const { RefCell::new(Vec::new()) };
    /// The find's matches the placed documents' paints looked at (a test of the paint's cost).
    pub(crate) static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    /// The placed rows counted as holding a Tab stop (`TabRows`) that built none.
    pub silent: Vec<usize>,
    /// The placed rows that built a Tab stop but are not counted as Tab rows (`TabRows`).
    pub unlisted: Vec<usize>,
}

/// The rows a document hides (a folded section's, `Markdown::heading_folds`): ranges of rows, in
/// order and apart. Every placement question walks them in order or searches them once.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Hidden {
    pub ranges: Rc<Vec<Range<usize>>>,
    /// The end of this view, before any empty final line. A fold that reaches
    /// it has no next heading to separate from this one.
    pub end: usize,
}

impl Hidden {
    /// The hidden range that holds row `at`.
    fn holding(&self, at: usize) -> Option<&Range<usize>> {
        let after = self.ranges.partition_point(|range| range.start <= at);
        self.ranges[..after].last().filter(|range| at < range.end)
    }

    pub fn holds(&self, at: usize) -> bool {
        self.holding(at).is_some()
    }

    /// The first shown row at or after `at`.
    fn shown_from(&self, at: usize) -> usize {
        self.holding(at).map_or(at, |range| range.end)
    }

    /// The last shown row before `at`, if any.
    fn shown_before(&self, at: usize) -> Option<usize> {
        let row = at.checked_sub(1)?;
        match self.holding(row) {
            Some(range) => range.start.checked_sub(1),
            None => Some(row),
        }
    }
}

/// Each row's height at one measure key, kept between frames.
#[derive(Default)]
pub(super) struct Heights {
    key: Option<MeasureKey>,
    /// The rows hidden (`hide`): they count no height.
    hidden: Hidden,
    /// Each row's height at `key`, or `None` while it is not known.
    rows: Vec<Option<Pixels>>,
    /// The rows not known, in order.
    unknown: Vec<usize>,
    /// The tops of the rows (`sums[i]` is row `i`'s, `sums[n]` the total; a row not known counts
    /// as no height), made again only after a height changed.
    sums: Option<Rc<Vec<Pixels>>>,
    /// The rows built in this frame that hold a figure whose image size is not known yet
    /// (`Draw::figures` asks the image cache, as the image does): their height is this frame's
    /// only, and they stay in the flow until the size is known.
    loading: std::collections::HashSet<usize>,
    /// What the last measure pass gave the rows whose figure loads: kept until a height changes
    /// (`changed`), so a redraw while an image loads sums no rows.
    provisional: Option<Provisional>,
}

/// The heights a measure pass gave the rows whose figure loads (in row order), and the tops of
/// the rows with them in place of the kept ones.
struct Provisional {
    heights: Vec<(usize, Pixels)>,
    sums: Rc<Vec<Pixels>>,
}

/// The tops of `rows` (a row not known counts as no height, a `hidden` one none), with the
/// `provisional` heights (in row order) in place of the kept ones: the one place that sums the
/// rows. It walks the hidden ranges once, in order.
fn tops(
    rows: &[Option<Pixels>],
    provisional: &[(usize, Pixels)],
    hidden: &Hidden,
) -> Rc<Vec<Pixels>> {
    #[cfg(test)]
    ROWS_SUMMED.with(|count| count.set(count.get() + rows.len()));
    let mut provisional = provisional.iter().peekable();
    let mut ranges = hidden.ranges.iter().peekable();
    let mut sums = Vec::with_capacity(rows.len() + 1);
    let mut top = px(0.0);
    sums.push(top);
    for (at, height) in rows.iter().enumerate() {
        while ranges.next_if(|range| range.end <= at).is_some() {}
        let height = match provisional.next_if(|(row, _)| *row == at) {
            Some((_, height)) => *height,
            None => height.unwrap_or_default(),
        };
        match ranges.peek() {
            // Give the fold one gap before the next heading, even when the
            // folded heading itself is the editor's open block.
            // No gap at the top when the heading itself is outside the view.
            Some(range) if range.start > 0 && at + 1 == range.end && range.end < hidden.end => {
                top += S
            }
            Some(range) if at >= range.start => {}
            _ => top += height,
        }
        sums.push(top);
    }
    Rc::new(sums)
}

/// Every drawn row's height known at one measure key, as the tops of the rows: only the measure
/// pass (`Heights::measure`) makes one.
pub(super) struct Measured {
    sums: Rc<Vec<Pixels>>,
    hidden: Hidden,
}

/// One part of the document's flow, top to bottom (`Heights::plan`).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    /// Drawn rows whose heights are known: one leaf of their summed height.
    Run(Range<usize>, Pixels),
    /// A drawn row whose height is not known: it is laid out in the flow, at the true width.
    Row(usize),
    /// The hole's row: always in the flow, its height the text area's.
    Hole,
}

/// The flow of one frame: what the measure pass reads its heights from.
pub(super) struct Flow {
    pub parts: Vec<Part>,
}

impl Heights {
    /// The rows were made again, `len` of them: the old rows equal to new ones from the start
    /// and from the end keep their heights (`same(old, new)`), and the rows between are not
    /// known.
    pub fn carry(&mut self, len: usize, same: impl Fn(usize, usize) -> bool) {
        let old = std::mem::take(&mut self.rows);
        let common = old.len().min(len);
        let head = (0..common).take_while(|&at| same(at, at)).count();
        let tail = (0..common - head)
            .take_while(|&back| same(old.len() - 1 - back, len - 1 - back))
            .count();
        let mut rows = vec![None; len];
        rows[..head].copy_from_slice(&old[..head]);
        rows[len - tail..].copy_from_slice(&old[old.len() - tail..]);
        self.unknown = (0..len).filter(|at| rows[*at].is_none()).collect();
        self.rows = rows;
        self.changed();
    }

    /// A kept height changed: the tops made from them are old, with and without the provisional
    /// heights.
    fn changed(&mut self) {
        self.sums = None;
        self.provisional = None;
    }

    fn sums(&mut self) -> Rc<Vec<Pixels>> {
        self.sums
            .get_or_insert_with(|| tops(&self.rows, &[], &self.hidden))
            .clone()
    }

    /// The rows a folded section hides now: a change sums the tops again, and keeps every
    /// height (an opened section's rows are known still).
    pub fn hide(&mut self, hidden: Hidden) {
        if self.hidden != hidden {
            self.hidden = hidden;
            self.changed();
        }
    }

    /// The flow of a frame at `key`: the drawn rows (`drawn`: from the first up to the row after
    /// the last), the hole in the place of the rows it `covers`; each row not known on its own,
    /// the known ones between in runs. A change of the key forgets every height. A frame where
    /// nothing changed is a run, the hole and a run.
    pub fn plan(
        &mut self,
        key: MeasureKey,
        drawn: Range<usize>,
        covers: Option<Range<usize>>,
    ) -> Flow {
        if self.key != Some(key) {
            self.key = Some(key);
            self.rows.fill(None);
            self.unknown = (0..self.rows.len()).collect();
            self.changed();
        }
        self.loading.clear();
        let sums = self.sums();
        let (first, len) = (drawn.start, drawn.end.min(self.rows.len()));
        let mut parts = Vec::new();
        let mut from = first;
        let run = |parts: &mut Vec<Part>, rows: Range<usize>| {
            if !rows.is_empty() {
                parts.push(Part::Run(rows.clone(), sums[rows.end] - sums[rows.start]));
            }
        };
        let skip = self.unknown.partition_point(|at| *at < first);
        let hidden = &self.hidden;
        let mut unknown = self.unknown[skip..]
            .iter()
            .copied()
            .take_while(|at| *at < len)
            .filter(|at| !hidden.holds(*at))
            .peekable();
        let mut hole = covers;
        loop {
            let next = unknown.peek().copied();
            match (hole.clone(), next) {
                (Some(covered), Some(at)) if at < covered.start => {
                    unknown.next();
                    run(&mut parts, from..at);
                    parts.push(Part::Row(at));
                    from = at + 1;
                }
                (Some(covered), _) => {
                    run(&mut parts, from..covered.start);
                    parts.push(Part::Hole);
                    from = covered.end;
                    while unknown.next_if(|at| *at < covered.end).is_some() {}
                    hole = None;
                }
                (None, Some(at)) => {
                    unknown.next();
                    run(&mut parts, from..at);
                    parts.push(Part::Row(at));
                    from = at + 1;
                }
                (None, None) => break,
            }
        }
        run(&mut parts, from..len.max(from));
        Flow { parts }
    }

    /// The measure pass: the rows the flow laid out take the heights it gave them
    /// (`readings`, one for each `Part::Row`, in order). Every drawn row is known after it.
    pub fn measure(&mut self, flow: &Flow, readings: &[Pixels]) -> Measured {
        let rows = flow.parts.iter().filter_map(|part| match part {
            Part::Row(at) => Some(*at),
            Part::Run(..) | Part::Hole => None,
        });
        let mut measured = 0;
        // A row whose figure is still loading keeps its height for this frame only.
        let mut this_frame = Vec::new();
        for (at, height) in rows.zip(readings) {
            #[cfg(test)]
            ROWS_MEASURED.with(|count| count.set(count.get() + 1));
            if self.loading.contains(&at) {
                this_frame.push((at, *height));
                continue;
            }
            self.rows[at] = Some(*height);
            measured += 1;
        }
        if measured > 0 {
            let rows = &self.rows;
            self.unknown.retain(|at| rows[*at].is_none());
            self.changed();
        }
        let hidden = self.hidden.clone();
        if this_frame.is_empty() {
            return Measured {
                sums: self.sums(),
                hidden,
            };
        }
        if let Some(kept) = &self.provisional
            && kept.heights == this_frame
        {
            return Measured {
                sums: kept.sums.clone(),
                hidden,
            };
        }
        let sums = tops(&self.rows, &this_frame, &self.hidden);
        self.provisional = Some(Provisional {
            heights: this_frame,
            sums: sums.clone(),
        });
        Measured { sums, hidden }
    }

    /// Row `at`, built in this frame, holds a figure whose image size is not known yet.
    pub fn loading(&mut self, at: usize) {
        self.loading.insert(at);
    }

    /// No row built in this frame above row `row` (every row, for `None`) holds a figure whose
    /// size is not known yet: nothing there can still grow. A row whose figure loads is never
    /// known, so it is built in each frame that draws its document (`plan`).
    pub fn settled_above(&self, row: Option<usize>) -> bool {
        !self
            .loading
            .iter()
            .any(|at| row.is_none_or(|row| *at < row))
    }

    /// A placed row laid out at the key's width came out at another height than the one kept
    /// (an image arrived): it keeps the new one. True when it changed.
    pub fn update(&mut self, at: usize, height: Pixels) -> bool {
        let changed = self.rows[at].is_none_or(|kept| (kept - height).abs() > px(0.5));
        if changed {
            self.rows[at] = Some(height);
            self.changed();
        }
        changed
    }
}

/// A drawn place in the document: a row, or the hole in the place of the rows it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    Row(usize),
    Hole,
}

/// Where the drawn rows lie in the document, from the sums: the rows from `first` up to `end`,
/// and the hole's row in the place of the rows it covers.
pub(super) struct Layout {
    sums: Rc<Vec<Pixels>>,
    first: usize,
    /// The row after the last drawn (`Markdown::end`).
    end: usize,
    /// The rows the hole covers (from `first` on), and its height.
    hole: Option<(Range<usize>, Pixels)>,
    /// The rows hidden: no height, never placed.
    pub hidden: Hidden,
}

impl Layout {
    pub fn new(
        measured: &Measured,
        drawn: Range<usize>,
        hole: Option<(Range<usize>, Pixels)>,
    ) -> Self {
        Self {
            end: drawn.end.min(measured.sums.len() - 1),
            sums: measured.sums.clone(),
            first: drawn.start,
            hole,
            hidden: measured.hidden.clone(),
        }
    }

    /// The row after the last drawn.
    fn len(&self) -> usize {
        self.end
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

    /// The editor replaces the rows of its open block with one slot.
    fn slot(&self, row: usize) -> Slot {
        match &self.hole {
            Some((covered, _)) if covered.contains(&row) => Slot::Hole,
            _ => Slot::Row(row),
        }
    }

    /// The next drawn slot, skipping a folded section in one step.
    fn next(&self, slot: Slot) -> Option<Slot> {
        let after = match slot {
            Slot::Hole => self.hidden.shown_from(self.hole.as_ref()?.0.end),
            Slot::Row(at) => {
                let next = self.hidden.shown_from(at + 1);
                // An empty hole can also come just after the last row.
                if self
                    .hole
                    .as_ref()
                    .is_some_and(|(covered, _)| covered.start == next)
                {
                    return Some(Slot::Hole);
                }
                next
            }
        };
        (after < self.len()).then_some(Slot::Row(after))
    }

    /// The drawn slot at `y` from the document's top, clamped into the document.
    pub fn at(&self, y: Pixels) -> Option<Slot> {
        let y = y.max(px(0.0));
        let base = self.sums[self.first];
        // The row of `rows` whose span holds `at` (a sum), else the last of them.
        // A point in a fold's gap or clamped at its end belongs to the heading,
        // which can itself be the editor's open block.
        let find = |rows: Range<usize>, at: Pixels| {
            (!rows.is_empty()).then(|| {
                let after = self.sums[rows.start + 1..=rows.end].partition_point(|top| *top <= at);
                let row = (rows.start + after).min(rows.end - 1);
                let shown = self.hidden.shown_before(row + 1).unwrap_or(row);
                self.slot(shown.max(self.first))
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
/// and one view height above and below it), the hole, one row on each side of the hole, and the
/// Tab-stop rows the keyboard can reach next. The one way to make it takes the layout, which
/// holds the hole.
pub(super) struct Placed {
    slots: Vec<Slot>,
}

impl Placed {
    /// The band's rows, the hole and its neighbours, and the `stops` rows (the Tab-stop rows
    /// Tab or Shift+Tab can reach next: `TabRows::reach`).
    pub fn new(layout: &Layout, band: Range<Pixels>, stops: &[usize]) -> Self {
        let mut slots = Vec::new();
        let covered = layout
            .hole
            .as_ref()
            .map_or(0..0, |(covered, _)| covered.clone());
        let shown = |at: usize| !layout.hidden.holds(at);
        slots.extend(
            stops
                .iter()
                .filter(|at| {
                    **at >= layout.first
                        && **at < layout.len()
                        && !covered.contains(*at)
                        && shown(**at)
                })
                .map(|at| Slot::Row(*at)),
        );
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
            if let Some(before) = layout
                .hidden
                .shown_before(covered.start)
                .filter(|at| *at >= layout.first)
            {
                slots.push(Slot::Row(before));
            }
            let after = layout.hidden.shown_from(covered.end);
            if after < layout.len() {
                slots.push(Slot::Row(after));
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
    /// The rows are where the next frame puts them: the heights were complete for this width,
    /// and no row built came out at another height (else the next frame places them again).
    pub settled: bool,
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
        // A hidden row is never built, and no gap: the rows on its other side are next.
        let hidden = &self.layout.hidden;
        if down {
            let mut end = hidden.shown_from(covered.end);
            for at in slots[hole + 1..].iter().filter_map(rows) {
                if at != end {
                    break;
                }
                end = hidden.shown_from(at + 1);
            }
            RowAt(covered.end)..RowAt(end)
        } else {
            let mut start = covered.start;
            for at in slots[..hole].iter().rev().filter_map(rows) {
                if Some(at) != hidden.shown_before(start) {
                    break;
                }
                start = at;
            }
            RowAt(start)..RowAt(covered.start)
        }
    }
}

/// The drawn rows that hold a Tab stop, in order: made once in the prepare, for the Tab stops the
/// document has (`rows::Stops`).
pub(super) struct TabRows(pub Rc<Vec<usize>>);

impl TabRows {
    /// The Tab-stop rows drawn (`drawn`) that Tab or Shift+Tab can reach next: the first and the
    /// last; the row whose stop has the keyboard (`focused`) and the ones before and after it;
    /// the ones before and after the hole. GPUI's Tab goes to a stop drawn in the frame, so these
    /// keep every Tab path whole.
    pub fn reach(
        &self,
        drawn: Range<usize>,
        focused: Option<usize>,
        (hole, hidden): (Option<&Range<usize>>, &Hidden),
    ) -> Vec<usize> {
        let rows = &self.0[self.0.partition_point(|at| *at < drawn.start)
            ..self.0.partition_point(|at| *at < drawn.end)];
        // The last shown stop row before `before`, and the first shown at or after `after`: a
        // hidden range is stepped over with one search.
        let before = |mut before: usize| loop {
            let row = *rows.get(rows.partition_point(|row| *row < before).checked_sub(1)?)?;
            match hidden.holding(row) {
                Some(range) => before = range.start,
                None => return Some(row),
            }
        };
        let after = |mut after: usize| loop {
            let row = *rows.get(rows.partition_point(|row| *row < after))?;
            match hidden.holding(row) {
                Some(range) => after = range.end,
                None => return Some(row),
            }
        };
        let mut reach = Vec::new();
        reach.extend(after(drawn.start));
        reach.extend(before(drawn.end));
        let mut around = |until: usize, from: usize| {
            reach.extend(before(until));
            reach.extend(after(from));
        };
        if let Some(focused) = focused {
            around(focused, focused + 1);
        }
        if let Some(hole) = hole {
            around(hole.start, hole.end);
        }
        reach.extend(focused);
        reach
    }
}

/// The hole, as given to the element: the rows it covers, and its element (built once, by the
/// caller).
pub(super) struct HoleRow {
    pub covered: Range<usize>,
    pub element: AnyElement,
}

/// A heading the pane's typed jump asks for: the heading's row, how far below the row's top it
/// lands, and its key, landed only from complete heights (`super::jump`).
pub(super) struct Jump {
    pub row: usize,
    pub below: Pixels,
    pub want: super::jump::Target,
    /// The note the document is (`Markdown::document`): a jump is landed only by its note.
    pub document: Option<uuid::Uuid>,
    pub landing: super::Landing,
    /// The row is hidden by a fold, which opens: not landed as settled this frame.
    pub opening: bool,
}

/// The find's matches in the document (`Markdown::find`): its marks, the source they are of, and
/// the find, told when its current match came into view.
pub(super) struct Found {
    pub marks: crate::gui::kit::find::Marks,
    pub find: crate::gui::kit::find::FindHandle,
    pub input: Option<super::found::Input>,
}

/// Keeps the document's true width for the next frame (`PlacedRows::width`).
pub(super) type OnWidth = Rc<dyn Fn(Pixels, &mut Window, &mut App)>;

/// The document's rows, placed by the element itself (see the module).
pub(super) struct PlacedRows {
    pub id: ElementId,
    pub draw: Rc<Draw>,
    pub rows: Rc<Vec<Row>>,
    pub heights: Rc<RefCell<Heights>>,
    /// The first row drawn (`Markdown::start`).
    pub first: usize,
    /// The row after the last drawn (`Markdown::end`).
    pub end: usize,
    pub hole: Option<HoleRow>,
    /// The measure key, with the width of the last layout (none before the first).
    pub key: MeasureKey,
    pub presses: Option<Rc<Presses>>,
    /// The source bytes to show selected, and the source (`Markdown::selections`).
    pub selection: Option<(Vec<Range<usize>>, gpui::SharedString)>,
    /// The find's matches to mark, and its current one to bring into view.
    pub found: Option<Found>,
    pub jump: Option<Jump>,
    /// The drawn rows that hold a Tab stop, and the row whose stop had the keyboard in the last
    /// frame.
    pub tab_rows: TabRows,
    pub focused: Option<usize>,
    /// The row of the figure the viewer shows: the keyboard goes back to it when the viewer
    /// closes.
    pub viewing: Option<usize>,
    /// The document's true width, kept for the next frame (it asks for one when it changed).
    pub width: OnWidth,
    /// The pane's side of its typed jump, and the note the document is: each frame it reports
    /// to the jump whether its heights were complete and its sizes known (`Landing::painted`).
    pub landing: Option<(super::Landing, Option<uuid::Uuid>)>,
}

/// A space's width in a font at a size, for a selected line break's cell (`source::tint`): a
/// row with no words takes the prose type's, as the open block's text area draws its source.
pub(super) fn space_width(
    window: &Window,
) -> impl Fn(Option<(gpui::FontId, Pixels)>) -> Pixels + use<> {
    use crate::gui::theme::Type;
    let text = window.text_system().clone();
    let prose = {
        let font = crate::gui::theme::font(
            Type::Prose.family_name(),
            Type::Prose.weight(),
            gpui::FontStyle::Normal,
        );
        (text.resolve_font(&font), Type::Prose.size_px())
    };
    move |font| {
        let (id, size) = font.unwrap_or(prose);
        text.layout_width(id, size, ' ')
    }
}

/// A row's element: in the flow (`None`: as wide as the document), or alone at `width`.
fn row_element(
    draw: &Draw,
    row: &Row,
    width: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    div()
        .map(|row| match width {
            Some(width) => row.w(width),
            None => row.w_full(),
        })
        .flex()
        .flex_col()
        .children(draw.row(row, false, window, cx))
        .into_any_element()
}

fn available(width: Pixels) -> gpui::Size<AvailableSpace> {
    size(AvailableSpace::Definite(width), AvailableSpace::MinContent)
}

/// One part of the flow as laid out: its layout node, and its element when it has one.
struct Laid {
    part: Part,
    id: LayoutId,
    element: Option<AnyElement>,
}

/// What a layout request leaves for the prepaint.
pub(super) struct Requested {
    flow: Flow,
    laid: Vec<Laid>,
    /// The rows the hole covers, when it is drawn.
    covers: Option<Range<usize>>,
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
        let covers = self.hole.as_ref().map(|hole| hole.covered.clone());
        let flow = self
            .heights
            .borrow_mut()
            .plan(self.key, self.first..self.end, covers.clone());
        let mut laid = Vec::with_capacity(flow.parts.len());
        for part in &flow.parts {
            let (id, element) = match part {
                Part::Run(_, height) => {
                    let mut style = Style {
                        flex_shrink: 0.0,
                        ..Style::default()
                    };
                    style.size.height = (*height).into();
                    (window.request_layout(style, [], cx), None)
                }
                Part::Row(at) => {
                    let mut element = row_element(&self.draw, &self.rows[*at], None, window, cx);
                    (element.request_layout(window, cx), Some(element))
                }
                Part::Hole => {
                    // The hole in the quotes that hold the first row it covers, and those rows
                    // drawn hidden (a linked paragraph keeps its links' boxes, a table its
                    // columns, at no height).
                    let Some(hole) = self.hole.take() else {
                        continue;
                    };
                    let quotes = self
                        .rows
                        .get(hole.covered.start)
                        .map_or(0, |row| row.quotes);
                    let hidden = self.rows[hole.covered.clone()]
                        .iter()
                        .filter_map(|row| self.draw.row(row, true, window, cx))
                        .collect::<Vec<_>>();
                    let mut element = crate::gui::kit::v_flex()
                        .w_full()
                        .child(super::quoted(hole.element, quotes))
                        .children(hidden)
                        .into_any_element();
                    (element.request_layout(window, cx), Some(element))
                }
            };
            laid.push(Laid {
                part: part.clone(),
                id,
                element,
            });
        }
        let mut style = Style {
            display: gpui::Display::Flex,
            flex_direction: gpui::FlexDirection::Column,
            ..Style::default()
        };
        style.size.width = relative(1.0).into();
        let children = laid.iter().map(|laid| laid.id).collect::<Vec<_>>();
        (
            window.request_layout(style, children, cx),
            Requested { flow, laid, covers },
        )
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
        let width = bounds.size.width;
        (self.width)(width, window, cx);
        // The heights are complete for this key only when it was made at the true width.
        let complete = self
            .key
            .width
            .is_some_and(|key| (key - width).abs() <= px(0.5));
        // The measure pass: the flow laid each row not known out at the true width.
        let mut readings = Vec::new();
        let mut hole = None;
        let mut flowed: HashMap<Slot, AnyElement> = HashMap::new();
        for laid in requested.laid.drain(..) {
            let height = window.layout_bounds(laid.id).size.height;
            match laid.part {
                Part::Row(at) => {
                    readings.push(height);
                    flowed.extend(laid.element.map(|element| (Slot::Row(at), element)));
                }
                Part::Hole => {
                    hole = Some(height);
                    flowed.extend(laid.element.map(|element| (Slot::Hole, element)));
                }
                Part::Run(..) => {}
            }
        }
        let measured = self
            .heights
            .borrow_mut()
            .measure(&requested.flow, &readings);
        let layout = Layout::new(
            &measured,
            self.first..self.end,
            requested.covers.clone().zip(hole),
        );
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
        // The readers drawn above this one in the pane knew every size they hold, or not.
        let settled_above = self
            .landing
            .as_ref()
            .is_none_or(|(landing, _)| landing.settled_so_far());
        if let Some((landing, document)) = &self.landing {
            #[cfg(test)]
            if !complete && landing.wanted(*document).is_some() {
                super::INCOMPLETE_PAINTS.with(|n| n.set(n.get() + 1));
            }
            let settled = self.heights.borrow().settled_above(None);
            landing.painted(*document, complete, settled, window, cx);
        }
        let mut stops = self.tab_rows.reach(
            self.first..self.end,
            self.focused,
            (
                layout.hole.as_ref().map(|(covered, _)| covered),
                &layout.hidden,
            ),
        );
        stops.extend(self.viewing);
        // Place the target even when it starts off screen. A paragraph
        // or a table can be taller than the entire pane.
        if let Some(jump) = &self.jump
            && matches!(jump.want, super::jump::Target::Excerpt(_))
        {
            stops.push(jump.row);
        }
        let placed = Placed::new(&layout, band, &stops);
        // In row order, wherever a row came from: GPUI's Tab order is the order the frame
        // registers the focus handles in.
        let mut elements = Vec::with_capacity(placed.slots().len());
        let mut changed = false;
        for slot in placed.slots() {
            if let Some(mut element) = flowed.remove(slot) {
                element.prepaint(window, cx);
                elements.push(element);
                continue;
            }
            let Slot::Row(at) = *slot else {
                continue;
            };
            let mut element = row_element(&self.draw, &self.rows[at], Some(width), window, cx);
            let height = element.layout_as_root(available(width), window, cx).height;
            if complete {
                changed |= self.heights.borrow_mut().update(at, height);
            }
            let origin = point(bounds.left(), bounds.top() + layout.top(*slot));
            element.prepaint_at(origin, window, cx);
            elements.push(element);
        }
        if changed {
            // A row came out at another height (an image arrived): the next frame places by it.
            crate::gui::kit::refresh_next_frame(window);
        }
        #[cfg(test)]
        self.report(bounds, &visible, &layout, &placed, width, window, cx);
        // Land only when all heights up to the requested heading are known.
        if complete && let Some(jump) = &self.jump {
            let row_top = bounds.top() + layout.top(layout.slot(jump.row));
            let top = match &jump.want {
                super::jump::Target::Heading(_) => row_top + jump.below,
                super::jump::Target::Excerpt(bytes) => self
                    .presses
                    .as_ref()
                    .and_then(|presses| presses.excerpt_top(bytes.start))
                    .unwrap_or(row_top),
            };
            let settled = settled_above
                && !jump.opening
                && self.heights.borrow().settled_above(Some(jump.row));
            jump.landing
                .found(jump.document, &jump.want, top, settled, window, cx);
        }
        // The find's current match comes into view once the heights are complete.
        if complete
            && let Some(found) = &self.found
            && found.marks.reveal
            && let Some(at) = found
                .marks
                .current
                .and_then(|current| found.marks.found.get(current))
        {
            self.reveal(at.anchor, bounds, &layout, found, window, cx);
        } else if complete
            && let Some(found) = &self.found
            && found.marks.reveal
            && let Some(at) = found.marks.inner
            && let Some(slot) = self.find_slot(at, &layout)
            // Tab can keep an offscreen embed drawn. Its reader already had
            // the chance to scroll this column using this frame's bounds.
            && !placed.slots().contains(&slot)
        {
            self.reveal_embed(slot, bounds, &layout, window);
        }
        if let Some(presses) = &self.presses {
            presses.place(Placement {
                layout,
                top: bounds.top(),
                placed,
                settled: complete && !changed,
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
        // The find's matches behind the words, from the hits this frame's prepaint recorded:
        // only those on the rows built, each row's found by a binary search in the sorted
        // matches (`Presses::tint_found`).
        if let (Some(presses), Some(found)) = (&self.presses, &self.found) {
            let c = crate::gui::theme::colors();
            let clip = window.content_mask().bounds;
            let mut mark = |at, bounds| {
                let current = found.marks.current == Some(at);
                let color = if current { c.found_current } else { c.found };
                #[cfg(test)]
                FOUND.with(|marks| marks.borrow_mut().push((bounds, current)));
                window.paint_quad(gpui::fill(bounds, color));
            };
            presses.tint_found(&found.marks.found, clip, &mut mark);
            if let Some(input) = &found.input {
                input.tint(&found.marks.found, clip, cx, mark);
            }
        }
        // The selection behind the words, from the hits this frame's prepaint recorded.
        if let (Some(presses), Some((ranges, source))) = (&self.presses, &self.selection) {
            let color = crate::gui::theme::colors().selection;
            let space = space_width(window);
            for bounds in ranges
                .iter()
                .flat_map(|range| presses.tint(source, range, &space))
            {
                #[cfg(test)]
                TINTED.with(|tinted| tinted.borrow_mut().push(bounds));
                window.paint_quad(gpui::fill(bounds, color));
            }
        }
        for element in elements {
            element.paint(window, cx);
        }
        if let (Some(presses), Some(marks)) = (&self.presses, &self.draw.spelling) {
            presses.spelling(&self.draw, marks, window, cx);
        }
    }
}

impl PlacedRows {
    /// The slot Find can scroll to at a source byte. A fold opens after this frame
    /// (`Markdown::hidden_rows`). Leave the request pending until the row has its own top.
    fn find_slot(&self, at: usize, layout: &Layout) -> Option<Slot> {
        let row = rows::containing(&self.rows, self.first..self.end, at)?;
        (!layout.hidden.holds(row)).then(|| layout.slot(row))
    }

    /// Bring an unplaced embed into the column. Once placed, its reader
    /// scrolls to the actual match and tells Find (`markdown::FindPart`).
    fn reveal_embed(
        &self,
        slot: Slot,
        bounds: Bounds<Pixels>,
        layout: &Layout,
        window: &mut Window,
    ) {
        let Some(column) = &self.draw.column else {
            return;
        };
        let top = bounds.top() + layout.top(slot);
        let bottom = top + layout.height(slot);
        let view = column.bounds();
        if bottom > view.top() && top < view.bottom() {
            return;
        }
        let offset = column.offset();
        let to = (offset.y - (top - view.top() - view.size.height / 3.0))
            .clamp(-column.max_offset().y, px(0.0));
        if (to - offset.y).abs() > px(0.5) {
            column.set_offset(point(offset.x, to));
            crate::gui::kit::refresh_next_frame(window);
        }
    }

    /// Bring the find's current match (at source byte `at`) into the column's view, with a line
    /// of room above and below, a third of the way down; the find is told once it is in view (or
    /// the column cannot scroll nearer). Its line's top comes from the words drawn, else from
    /// its row's place in the heights.
    fn reveal(
        &self,
        at: usize,
        bounds: Bounds<Pixels>,
        layout: &Layout,
        found: &Found,
        window: &mut Window,
        cx: &App,
    ) {
        let Some(column) = &self.draw.column else {
            found.find.revealed();
            return;
        };
        // An open block can replace a preview with no reader rows of its own.
        let top = if let Some(top) = found.input.as_ref().and_then(|input| input.top(at, cx)) {
            top
        } else {
            let Some(slot) = self.find_slot(at, layout) else {
                return;
            };
            self.presses
                .as_ref()
                .and_then(|presses| presses.point_at_source(super::source::SourceByte(at)))
                .map_or_else(|| bounds.top() + layout.top(slot), |point| point.y)
        };
        let line = crate::gui::theme::Type::Prose.line_px();
        let view = column.bounds();
        if top >= view.top() + line && top + line * 2.0 <= view.bottom() {
            found.find.revealed();
            return;
        }
        let offset = column.offset();
        let to = (offset.y - (top - view.top() - view.size.height / 3.0))
            .clamp(-column.max_offset().y, px(0.0));
        if (to - offset.y).abs() <= px(0.5) {
            found.find.revealed();
            return;
        }
        column.set_offset(point(offset.x, to));
        crate::gui::kit::refresh_next_frame(window);
    }
}

#[cfg(test)]
impl PlacedRows {
    /// Tests: what this frame placed (`LAST_PLACED`); with `CHECK_EVERY_ROW`, every drawn row
    /// laid out afresh at the true width, and the hole, summed.
    #[allow(clippy::too_many_arguments)]
    fn report(
        &self,
        bounds: Bounds<Pixels>,
        visible: &Range<Pixels>,
        layout: &Layout,
        placed: &Placed,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        ROWS_BUILT.with(|counts| {
            if let Some(counts) = counts.borrow_mut().as_mut() {
                counts.insert(
                    format!("{:?}", self.id),
                    (placed.slots().len(), self.rows.len()),
                );
            }
        });
        let fresh = CHECK_EVERY_ROW.get().then(|| {
            // Between checks an ordinary frame draws only nearby rows. GPUI
            // keeps shaped lines while a layout holds them, so the next check
            // need not shape the same offscreen words again. Each row still
            // gets a new element and its own layout at the current width.
            let mut text = self.draw.kept.read(cx).checked_text.take();
            text.clear();
            self.draw.checking_text.replace(Some(text));
            let mut sum = layout.height(Slot::Hole);
            let covered = layout
                .hole
                .as_ref()
                .map_or(0..0, |(covered, _)| covered.clone());
            for at in (self.first..self.end).filter(|at| !covered.contains(at)) {
                let mut element = row_element(&self.draw, &self.rows[at], Some(width), window, cx);
                sum += element.layout_as_root(available(width), window, cx).height;
            }
            let text = self
                .draw
                .checking_text
                .take()
                .expect("checking row heights");
            self.draw.kept.read(cx).checked_text.set(text);
            sum
        });
        let built = STOP_ROWS
            .with(|rows| rows.borrow_mut().remove(&format!("{:?}", self.draw.id)))
            .unwrap_or_default();
        let unlisted = placed
            .slots()
            .iter()
            .filter_map(|slot| match slot {
                Slot::Row(at)
                    if built.contains(at) && self.tab_rows.0.binary_search(at).is_err() =>
                {
                    Some(*at)
                }
                _ => None,
            })
            .collect();
        let silent = placed
            .slots()
            .iter()
            .filter_map(|slot| match slot {
                Slot::Row(at) => Some(*at),
                Slot::Hole => None,
            })
            .filter(|at| self.tab_rows.0.binary_search(at).is_ok() && !built.contains(at))
            .collect();
        let report = PlacedReport {
            bounds,
            silent,
            unlisted,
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
}
