//! Source positions for a Reader that reports presses.
use super::found::{Match, Place};
use super::placed::Placement;
use super::rows::RowAt;
use gpui::{
    Bounds, InteractiveElement, IntoElement, MouseDownEvent, Pixels, Point, SharedString, Styled,
    TextLayout, point, px, size,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct SourceByte(pub usize);

#[derive(Clone, Copy)]
pub(super) struct ShownByte(pub usize);

pub(super) type SourceRange = Range<SourceByte>;

#[derive(Clone, Debug)]
pub(super) struct Stretch {
    pub shown: Range<usize>,
    pub source: SourceRange,
    pub exact: bool,
}

/// Stretches in drawing order. Where syntax is hidden, the two sides of a caret can have
/// different source positions.
#[derive(Clone, Debug, Default)]
pub(super) struct Map {
    pub stretches: Vec<Stretch>,
    /// Inline code and words that are themselves link destinations.
    pub skip_spelling: Vec<Range<usize>>,
    len: usize,
}

impl Map {
    /// Marks added to the layout with no corresponding words in the note.
    pub(super) fn additions(&self) -> impl Iterator<Item = std::ops::Range<usize>> {
        self.stretches
            .iter()
            .filter(|s| !s.exact && s.source.start == s.source.end)
            .map(|s| s.shown.clone())
    }

    pub fn push(&mut self, len: usize, source: SourceRange, exact: bool) {
        if len == 0 {
            return;
        }
        let start = self.len;
        self.len += len;
        if let Some(last) = self.stretches.last_mut()
            && exact
            && last.exact
            && last.source.end == source.start
        {
            last.shown.end = self.len;
            last.source.end = source.end;
        } else {
            self.stretches.push(Stretch {
                shown: start..self.len,
                source,
                exact,
            });
        }
    }

    pub fn at(&self, ShownByte(at): ShownByte, left: bool) -> Option<SourceByte> {
        let next = self.stretches.partition_point(|stretch| {
            stretch.shown.end < at || (!left && stretch.shown.end == at)
        });
        let stretch = self.stretches.get(next).or_else(|| self.stretches.last())?;
        let offset = at.clamp(stretch.shown.start, stretch.shown.end) - stretch.shown.start;
        Some(if stretch.exact {
            SourceByte(stretch.source.start.0 + offset)
        } else if offset * 2 < stretch.shown.len() {
            stretch.source.start
        } else {
            stretch.source.end
        })
    }

    /// The shown byte at source byte `at`, inside an exact stretch; at a stretch that is not
    /// exact (a mark drawn as something else), its start.
    pub fn shown(&self, SourceByte(at): SourceByte) -> Option<ShownByte> {
        let stretch = self
            .stretches
            .iter()
            .find(|stretch| stretch.source.start.0 <= at && at <= stretch.source.end.0)?;
        Some(ShownByte(if stretch.exact {
            stretch.shown.start + (at - stretch.source.start.0).min(stretch.shown.len())
        } else {
            stretch.shown.start
        }))
    }

    /// The shown bytes whose source is in `range`: of an exact stretch, each byte whose source
    /// byte is in it; a stretch that is not exact (a mark drawn as something else, a link's
    /// icon at its anchor) whole, when the range holds all of its source. Hidden markup has no shown byte, so a
    /// range end inside it starts the span at the next shown character, or ends it after the
    /// last one. An empty span when no shown byte is in the range.
    pub fn shown_span(&self, range: &SourceRange) -> Range<usize> {
        let mut span: Option<Range<usize>> = None;
        for stretch in &self.stretches {
            let (from, to) = (stretch.source.start.0, stretch.source.end.0);
            let shown = if stretch.exact {
                let (low, high) = (from.max(range.start.0), to.min(range.end.0));
                let at = |byte: usize| stretch.shown.start + (byte - from).min(stretch.shown.len());
                (low < high).then(|| at(low)..at(high))
            } else {
                // A drawn thing with no source of its own (a link's icon) is at its anchor byte.
                let holds = range.start.0 <= from && to <= range.end.0;
                (holds && (from < to || from < range.end.0)).then(|| stretch.shown.clone())
            };
            if let Some(shown) = shown {
                span = Some(match span {
                    Some(span) => span.start.min(shown.start)..span.end.max(shown.end),
                    None => shown,
                });
            }
        }
        span.unwrap_or(0..0)
    }

    pub fn range(&self, range: Range<usize>) -> SourceRange {
        let start = self
            .at(ShownByte(range.start), false)
            .unwrap_or(SourceByte(0));
        let end = self.at(ShownByte(range.end), true).unwrap_or(start);
        start..end.max(start)
    }

    pub fn copy(&mut self, from: &Self, range: Range<usize>) {
        let first = from
            .skip_spelling
            .partition_point(|skip| skip.end <= range.start);
        for skip in from.skip_spelling[first..]
            .iter()
            .take_while(|skip| skip.start < range.end)
        {
            let start = range.start.max(skip.start);
            let end = range.end.min(skip.end);
            if start < end {
                self.skip_spelling
                    .push(self.len + (start - range.start)..self.len + (end - range.start));
            }
        }
        let first = from
            .stretches
            .partition_point(|stretch| stretch.shown.end <= range.start);
        for stretch in &from.stretches[first..] {
            if stretch.shown.start >= range.end {
                break;
            }
            let start = stretch.shown.start.max(range.start);
            let end = stretch.shown.end.min(range.end);
            let source = if stretch.exact {
                SourceByte(stretch.source.start.0 + start - stretch.shown.start)
                    ..SourceByte(stretch.source.start.0 + end - stretch.shown.start)
            } else {
                stretch.source.clone()
            };
            self.push(end - start, source, stretch.exact);
        }
    }

    /// Words drawn for the bytes `range` of `parsed`, mapped through `from`: words that are those
    /// bytes map byte for byte; other words (an escape read, an entity) map as a whole to them.
    /// The one rule for a drawn run of words, in prose and in a table's cell.
    pub fn append_words(&mut self, from: &Self, words: &str, parsed: &str, range: Range<usize>) {
        if parsed.get(range.clone()) == Some(words) {
            self.copy(from, range);
        } else {
            if crate::gui::kit::spelling::skipped(&from.skip_spelling, &range) {
                self.skip_spelling.push(self.len..self.len + words.len());
            }
            self.push(words.len(), from.range(range), false);
        }
    }

    pub fn slice(&self, range: Range<usize>) -> Self {
        let mut part = Self::default();
        part.copy(self, range);
        part
    }

    pub fn insert(&mut self, at: usize, len: usize) {
        let mut mapped = self.slice(0..at);
        if let Some(anchor) = self.at(ShownByte(at), true) {
            mapped.push(len, anchor..anchor, false);
        }
        mapped.copy(self, at..self.len);
        *self = mapped;
    }
}

/// The map of words to themselves, `len` bytes: the Reader parses a note's words as they are
/// (`parse::ReaderEvents`).
pub(super) fn identity(len: usize) -> Map {
    let mut map = Map::default();
    map.push(len, SourceByte(0)..SourceByte(len), true);
    map
}

/// Pulldown gives an owned code span when it replaces line breaks with spaces and
/// removes the next line's container prefixes. Match the copied parts of each line.
pub(super) fn code_span(
    map: &mut Map,
    shown: &str,
    parsed: &str,
    range: Range<usize>,
    source: &Map,
) {
    map.skip_spelling.push(map.len..map.len + shown.len());
    let raw = &parsed[range.clone()];
    let open = raw.len() - raw.trim_start_matches('`').len();
    let close = raw.len() - raw.trim_end_matches('`').len();
    let Some(body) = raw.get(open..raw.len() - close) else {
        map.push(shown.len(), source.range(range), false);
        return;
    };
    let trims = body.starts_with(' ') && body.ends_with(' ') && !shown.bytes().all(|c| c == b' ');
    let trim = usize::from(trims);
    let body = &body[trim..body.len() - trim];
    let mut at = range.start + open + trim;
    let mut rest = shown;
    let mut mapped = Map::default();
    for (line, part) in body.split_inclusive(['\r', '\n']).enumerate() {
        let words = part.trim_end_matches(['\r', '\n']);
        // Only a continuation can lose a list indent or a quote mark. Keep the longest
        // suffix that fits before the space which replaces its newline.
        let matched = (0..=words.len())
            .take_while(|&skip| {
                skip == 0 || matches!(words.as_bytes()[skip - 1], b' ' | b'\t' | b'>')
            })
            .find_map(|skip| {
                let copied = &words[skip..];
                let after = rest.strip_prefix(copied)?;
                if words.len() != part.len() {
                    after.strip_prefix(' ').map(|after| (skip, after))
                } else {
                    after.is_empty().then_some((skip, after))
                }
            })
            .filter(|(skip, _)| line > 0 || *skip == 0);
        let Some((skip, after)) = matched else {
            map.push(shown.len(), source.range(range), false);
            return;
        };
        mapped.copy(source, at + skip..at + words.len());
        if words.len() != part.len() {
            mapped.push(1, source.range(at + words.len()..at + part.len()), false);
        }
        rest = after;
        at += part.len();
    }
    if rest.is_empty() {
        map.copy(&mapped, 0..mapped.len);
    } else {
        map.push(shown.len(), source.range(range), false);
    }
}

/// Boundaries of the original source lines. Keep the last empty line after a newline.
pub(super) struct Lines {
    starts: Vec<usize>,
    end: usize,
}

impl Lines {
    pub fn new(source: &str) -> Self {
        let starts = std::iter::once(0)
            .chain(source.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        Self {
            starts,
            end: source.len(),
        }
    }

    pub fn line(&self, at: SourceByte) -> usize {
        self.starts.partition_point(|&start| start <= at.0) - 1
    }

    pub fn start_at(&self, at: SourceByte) -> SourceByte {
        SourceByte(self.starts[self.line(at)])
    }

    /// The first byte of the line that holds byte `at` of the text these lines were made from
    /// (the parsed words, for a document that keeps no source).
    pub fn line_start(&self, at: usize) -> usize {
        self.start_at(SourceByte(at)).0
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// The starts of the source lines from the one holding `range.start`, `count` of them.
    pub fn starts_of(&self, range: &SourceRange, count: usize) -> Vec<SourceByte> {
        let first = self.line(range.start);
        (first..first + count)
            .filter_map(|line| self.starts.get(line).copied().map(SourceByte))
            .collect()
    }

    pub fn bytes(&self, lines: Range<usize>) -> SourceRange {
        let at = |line| SourceByte(self.starts.get(line).copied().unwrap_or(self.end));
        at(lines.start)..at(lines.end)
    }

    pub fn whole(&self, range: SourceRange) -> (SourceRange, usize) {
        let first = self.line(range.start);
        let last = self.line(range.start.max(SourceByte(range.end.0.saturating_sub(1))));
        let end = self.starts.get(last + 1).copied().unwrap_or(self.end);
        (
            SourceByte(self.starts[first])..SourceByte(end),
            last + 1 - first,
        )
    }
}

/// A block's source, in whole lines, with the starts of its rows if it is a table.
#[derive(Clone, Debug)]
pub(super) struct BlockSource {
    pub range: SourceRange,
    pub line_count: usize,
    pub rows: Vec<SourceByte>,
    /// The start of each of its source lines.
    pub lines: Vec<SourceByte>,
}

/// What a left press on the document is on (`Presses::source_at`).
pub(super) enum Pressed {
    /// The drawn words, at this source byte.
    Words(SourceByte),
    /// A control of the document (a link, a task box, a Roll button, the hole).
    Control,
    /// A field that keeps its own pointer (a typed roll).
    Field,
}

/// The geometry from the drawn frame, used only by an opt-in reader, in the order it was drawn.
/// Each drawn block's is kept with its row (`Recorder`). Only the rows placed in the frame
/// (`placed::Placed`) have geometry: a question about a row that is not placed is answered
/// `None`, never with a row that is.
#[derive(Default)]
pub(super) struct Presses {
    hits: RefCell<Vec<Hit>>,
    /// A drawn link can map to a single source position. Keep its exact hit box
    /// so a context click on either half opens the same label.
    links: RefCell<Vec<(Bounds<Pixels>, SourceByte, gpui::FocusHandle)>>,
    /// The table cells drawn, by block, row and shown column: a find's match in a cell is marked
    /// on it (`tint_found`).
    cells: RefCell<Vec<CellHit>>,
    editable: RefCell<HashMap<SourceByte, Vec<Editable>>>,
    control: Cell<bool>,
    ignored: RefCell<Vec<Bounds<Pixels>>>,
    /// Which slots the frame placed, and where.
    placement: RefCell<Option<Placement>>,
}

/// Where one row's drawn blocks leave their geometry: the document's `Presses`, under that row.
#[derive(Clone)]
pub(super) struct Recorder {
    presses: Rc<Presses>,
    row: RowAt,
    /// The drawn block it records.
    block: usize,
}

pub(super) struct Editable {
    /// Only this part takes a press. The rest may be under the header or fixed column.
    pub visible: Bounds<Pixels>,
    pub start: SourceByte,
    pub bounds: Bounds<Pixels>,
    pub cell: splat_content_ui::note_editor::table::Cell,
    pub layout: TextLayout,
    pub words: SharedString,
    pub map: Map,
}

impl Presses {
    pub fn link(&self, bounds: Bounds<Pixels>, at: SourceByte, focus: gpui::FocusHandle) {
        self.links.borrow_mut().push((bounds, at, focus));
    }

    pub fn context_link(
        &self,
        point: Option<Point<Pixels>>,
        window: &gpui::Window,
    ) -> Option<(usize, Bounds<Pixels>)> {
        self.links.borrow().iter().find_map(|(bounds, at, focus)| {
            let hit = point.map_or_else(|| focus.is_focused(window), |p| bounds.contains(&p));
            hit.then_some((at.0, *bounds))
        })
    }

    pub fn on_cell_row(&self, position: Point<Pixels>) -> bool {
        self.source_at_point(position, false)
            .is_some_and(|line| self.editable.borrow().contains_key(&line))
    }

    pub fn cell_at(
        &self,
        position: Point<Pixels>,
    ) -> Option<(
        splat_content_ui::note_editor::table::Cell,
        usize,
        Point<Pixels>,
    )> {
        let editable = self.editable.borrow();
        let hit = editable
            .values()
            .flatten()
            .find(|hit| hit.visible.contains(&position))?;
        let (at, caret) = if hit.words.is_empty() {
            (hit.start, hit.layout.bounds().origin)
        } else {
            let (shown, left) = closest(&hit.layout, &hit.words, position);
            (
                hit.map.at(shown, left).unwrap_or(hit.start),
                hit.layout
                    .position_for_index(shown.0)
                    .unwrap_or(hit.layout.bounds().origin),
            )
        };
        Some((hit.cell, at.0, caret))
    }
}

impl Recorder {
    pub fn editable(&self, line: SourceByte, hit: Editable) {
        self.presses
            .editable
            .borrow_mut()
            .entry(line)
            .or_default()
            .push(hit)
    }
    pub fn control<E: InteractiveElement>(&self, element: E) -> E {
        control(element, Some(&self.presses))
    }

    pub fn new(presses: Rc<Presses>, row: RowAt, block: usize) -> Self {
        Self {
            presses,
            row,
            block,
        }
    }

    /// A table's cell at `row` in shown column `position`, drawn at `bounds`.
    pub fn cell(&self, bounds: Bounds<Pixels>, row: usize, position: usize) {
        self.presses.cells.borrow_mut().push(CellHit {
            block: self.block,
            row,
            position,
            bounds,
        });
    }

    fn push(&self, bounds: Bounds<Pixels>, range: SourceRange, kind: HitKind) {
        self.presses.hits.borrow_mut().push(Hit {
            row: self.row,
            block: self.block,
            bounds,
            range,
            kind,
        });
    }

    /// A drawn block of source lines with no words (a blank run, a hidden block, a rule, a
    /// figure), drawn as `look`: one row per line, each at its line's start (rule V: every drawn
    /// block gives its rows to the document's one sequence of rows). The last row runs to the
    /// block's end.
    pub fn lines(
        &self,
        bounds: Bounds<Pixels>,
        range: SourceRange,
        lines: &[SourceByte],
        look: Look,
    ) {
        let count = lines.len().max(1);
        let height = bounds.size.height / count as f32;
        for (n, start) in lines.iter().enumerate() {
            let top = bounds.top() + height * n as f32;
            let row = Bounds::new(point(bounds.left(), top), size(bounds.size.width, height));
            let end = lines.get(n + 1).copied().unwrap_or(range.end);
            self.row(row, range.clone(), *start..end, look);
        }
        if lines.is_empty() {
            self.block(bounds, range);
        }
    }

    pub fn block(&self, bounds: Bounds<Pixels>, range: SourceRange) {
        self.push(bounds, range, HitKind::Block);
    }

    /// A list item's mark, drawn at `bounds`. With `stop`, its line's start is a stop of the
    /// item's first row (rule V); without, the item's words' start is its first stop (the mark
    /// stays drawn while the item is open).
    pub fn mark(&self, bounds: Bounds<Pixels>, range: SourceRange, stop: bool) {
        self.push(bounds, range, HitKind::Mark { stop });
    }

    /// One drawn row of block `range`: its own source bytes `line` (a source line, a table
    /// row), drawn as `look`.
    pub fn row(&self, bounds: Bounds<Pixels>, range: SourceRange, line: SourceRange, look: Look) {
        self.push(bounds, range, HitKind::Row(line, look));
    }

    pub fn words(&self, layout: TextLayout, text: SharedString, map: Rc<Map>, range: SourceRange) {
        self.push(layout.bounds(), range, HitKind::Words(layout, text, map));
    }
}

/// A table cell as one frame drew it (`Recorder::cell`).
struct CellHit {
    block: usize,
    row: usize,
    position: usize,
    bounds: Bounds<Pixels>,
}

struct Hit {
    /// The row of the drawn block it is of.
    row: RowAt,
    /// The drawn block it is of.
    block: usize,
    bounds: Bounds<Pixels>,
    range: SourceRange,
    kind: HitKind,
}

enum HitKind {
    /// A block drawn as one with no rows of its own (field rows, words with no map).
    Block,
    /// One drawn row and its own source bytes (a source line, a table row, a figure).
    Row(SourceRange, Look),
    /// A list item's mark: with `stop`, its line's start is a stop of the item's first row for
    /// Up and Down (rule V); no press target. Selected when its line's start is.
    Mark {
        stop: bool,
    },
    Words(TextLayout, SharedString, Rc<Map>),
}

/// How a drawn row with no words shows a selection over its source bytes (`tint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    /// Table rows scroll under the header and first column. Only this
    /// part takes selection ink. Navigation keeps the whole row.
    Table(Bounds<Pixels>),
    /// It has ink (a figure, a managed block, a rule, a table row): its whole bounds, when the
    /// selection holds any of its bytes before its line break.
    Whole,
    /// It has no ink (a blank line, a hidden line or comment): a one-space cell at its start,
    /// when the selection holds its line break.
    Blank,
}

/// One row of the drawn document (rule V), as the last layout placed it: its top and bottom in
/// window coordinates, and its caret stops left to right (a source byte and the x the caret is
/// drawn at). A byte on a soft wrap is a stop of the row it starts: a row that goes on after a
/// wrap ends before it. A row with no words has one stop, its source start. Bytes the Reader
/// does not draw (a line's hidden blanks, a list item's mark) are no stop.
#[derive(Clone, Debug)]
pub(super) struct DrawnRow {
    pub top: Pixels,
    pub bottom: Pixels,
    pub stops: Vec<(SourceByte, Pixels)>,
}

impl Hit {
    /// Its rows: a source line's or a block drawn as one give one row; words give a row per
    /// laid-out row.
    fn rows(&self, editable: Option<&HashMap<SourceByte, Vec<Editable>>>) -> Vec<DrawnRow> {
        let one = |start: SourceByte| {
            vec![DrawnRow {
                top: self.bounds.top(),
                bottom: self.bounds.bottom(),
                stops: vec![(start, self.bounds.left())],
            }]
        };
        match &self.kind {
            HitKind::Block => one(self.range.start),
            HitKind::Row(line, _) => {
                let mut rows = one(line.start);
                // An editable table row has a stop at each visible letter. Keep
                // whole-row hits for dragging and selection painting.
                if let Some(cells) = editable.and_then(|map| map.get(&line.start)) {
                    let stops = &mut rows[0].stops;
                    stops.clear();
                    for cell in cells {
                        if cell.words.is_empty() {
                            stops.push((cell.start, cell.bounds.left() + crate::gui::theme::XS));
                        } else {
                            for row in word_rows(&cell.layout, &cell.words, &cell.map, line) {
                                stops.extend(row.stops);
                            }
                        }
                    }
                    if stops.is_empty() {
                        stops.push((line.start, self.bounds.left()));
                    }
                }
                rows
            }
            HitKind::Mark { stop: true } => one(self.range.start),
            HitKind::Mark { stop: false } => Vec::new(),
            HitKind::Words(layout, text, map) => word_rows(layout, text, map, &self.range),
        }
    }
}

/// The rows of drawn words: for each laid-out row, every shown position on it from its start to
/// its end, as the source bytes on the two sides of it (they differ where syntax is hidden).
fn word_rows(layout: &TextLayout, text: &str, map: &Map, range: &SourceRange) -> Vec<DrawnRow> {
    let origin = layout.bounds().origin;
    let height = layout.line_height();
    let source_of = |shown: usize, left: bool| {
        map.at(ShownByte(shown), left)
            .unwrap_or(range.start)
            .clamp(range.start, range.end)
    };
    let mut rows = Vec::new();
    let mut top = origin.y;
    let mut start = 0;
    for line in layout.line_layouts().iter() {
        let len = line.len().min(text.len().saturating_sub(start));
        let words = &text[start..start + len];
        let ends = line
            .wrap_boundaries()
            .iter()
            .map(|wrap| line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index)
            .chain([len]);
        let mut row_start = 0;
        for (n, row_end) in ends.enumerate() {
            let mut stops: Vec<(SourceByte, Pixels)> = Vec::new();
            // A row that goes on after a soft wrap ends before the wrap: a caret at the wrap
            // is the next row's (the open block draws it there).
            let last = if row_end < len {
                row_end.saturating_sub(1)
            } else {
                row_end
            };
            for shown in (row_start..=last.max(row_start)).filter(|at| words.is_char_boundary(*at))
            {
                // A row's start is at its left edge (GPUI places a wrap's index at the end of
                // the row before).
                let x = if shown == row_start {
                    px(0.0)
                } else {
                    line.position_for_index(shown, height)
                        .map_or(px(0.0), |spot| spot.x)
                };
                for left in [true, false] {
                    let at = source_of(start + shown, left);
                    if !stops.iter().any(|stop| stop.0 == at) {
                        stops.push((at, origin.x + x));
                    }
                }
            }
            let row_top = top + height * n as f32;
            rows.push(DrawnRow {
                top: row_top,
                bottom: row_top + height,
                stops,
            });
            row_start = row_end;
        }
        top += line.size(height).height;
        start += len + 1;
    }
    if rows.is_empty() {
        // Words with no letters still give their row.
        rows.push(DrawnRow {
            top: origin.y,
            bottom: origin.y + height,
            stops: vec![(range.start, origin.x)],
        });
    }
    rows
}

impl Presses {
    /// Read-only prose can wrap across several screens. A whole table
    /// has one layout slot, but a match in it belongs below its fixed header.
    pub fn excerpt_top(&self, start: usize) -> Option<Pixels> {
        let at = SourceByte(start);
        let hits = self.hits.borrow();
        if let Some(row) = hits.iter().find(
            |hit| matches!(&hit.kind, HitKind::Row(line, Look::Table(_)) if line.contains(&at)),
        ) {
            let header = hits.iter().find(|hit| {
                hit.block == row.block && matches!(hit.kind, HitKind::Row(_, Look::Table(_)))
            })?;
            return Some((row.bounds.top() - header.bounds.size.height).max(header.bounds.top()));
        }
        self.point_at_source(at).map(|point| point.y)
    }

    /// Where the caret at source byte `at` is drawn, as the last layout placed it (window
    /// coordinates, its line's top left): the inverse of `source_at_point` for drawn words.
    pub fn point_at_source(&self, at: SourceByte) -> Option<Point<Pixels>> {
        let hits = self.hits.borrow();
        let hits = || hits.iter();
        let point = |hit: &Hit| match &hit.kind {
            HitKind::Words(layout, text, map) => {
                let mut shown = map.shown(at)?.0.min(text.len());
                while !text.is_char_boundary(shown) {
                    shown -= 1;
                }
                layout.position_for_index(shown)
            }
            HitKind::Row(line, _) if line.start == at => Some(hit.bounds.origin),
            _ => None,
        };
        // The words that hold the byte; else the words that end at it.
        hits()
            .filter(|hit| hit.range.start <= at && at < hit.range.end)
            .find_map(point)
            .or_else(|| hits().filter(|hit| hit.range.end == at).find_map(point))
    }

    pub fn reset_control(&self) {
        self.control.set(false);
    }

    pub fn control(&self, event: &MouseDownEvent) {
        if event.button == gpui::MouseButton::Left {
            self.control.set(true);
        }
    }

    pub fn ignore(&self, bounds: Bounds<Pixels>) {
        self.ignored.borrow_mut().push(bounds);
    }

    /// The frame placed these slots: the questions below answer for them only.
    pub fn place(&self, placement: Placement) {
        *self.placement.borrow_mut() = Some(placement);
    }

    /// Every list item's drawn mark in the last layout, with its line's start, for tests.
    #[cfg(test)]
    pub fn marks(&self) -> Vec<(Bounds<Pixels>, SourceByte)> {
        self.hits
            .borrow()
            .iter()
            .filter(|hit| matches!(hit.kind, HitKind::Mark { .. }))
            .map(|hit| (hit.bounds, hit.range.start))
            .collect()
    }

    /// Every row of the drawn document in the last layout, top to bottom (rule V).
    pub fn rows(&self, stops: super::RowStops) -> Vec<DrawnRow> {
        let editable = match stops {
            super::RowStops::Selection => None,
            super::RowStops::Navigation => Some(self.editable.borrow()),
        };
        let mut rows: Vec<DrawnRow> = self
            .hits
            .borrow()
            .iter()
            .flat_map(|hit| hit.rows(editable.as_deref()))
            .collect();
        rows.sort_by(|a, b| f32::from(a.top).total_cmp(&f32::from(b.top)));
        rows
    }

    /// The drawn row next to `edge` (a y in window coordinates) toward the document's end with
    /// `down`, else toward its start, of the blocks outside `skip` (the open block's bytes):
    /// with `down` the first row whose top is at or below `edge`, else the last whose bottom is
    /// at or above it; of two as near, one with words or a source line before a block drawn as
    /// one. Blocks are laid out in rows nearest first, until none can hold a nearer row.
    pub fn row_beside(&self, edge: Pixels, down: bool, skip: SourceRange) -> Option<DrawnRow> {
        let hits = self.hits.borrow();
        // Only the rows placed next to the hole without a gap: a row further on was placed for
        // the view, and a row between was not placed.
        let beside = self
            .placement
            .borrow()
            .as_ref()
            .map(|placement| placement.beside_hole(down));
        let slack = 0.5;
        // How far past the edge a row or a block's nearest part is (below zero: not past it).
        let past =
            |top: Pixels, bottom: Pixels| f32::from(if down { top - edge } else { edge - bottom });
        let inside = |hit: &Hit| {
            !skip.is_empty() && skip.start <= hit.range.start && hit.range.end <= skip.end
        };
        let reaches = |hit: &Hit| {
            if down {
                hit.bounds.bottom() > edge + px(slack)
            } else {
                hit.bounds.top() < edge - px(slack)
            }
        };
        let mut nearest: Vec<(f32, &Hit)> = hits
            .iter()
            .filter(|hit| {
                beside
                    .as_ref()
                    .is_none_or(|beside| beside.contains(&hit.row))
            })
            .filter(|hit| !inside(hit) && reaches(hit))
            .map(|hit| (past(hit.bounds.top(), hit.bounds.bottom()).max(0.0), hit))
            .collect();
        nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Every row past the edge from the blocks that can hold the nearest, with how far it is.
        let mut found: Vec<(f32, bool, DrawnRow)> = Vec::new();
        let mut near = f32::MAX;
        for (bound, hit) in nearest {
            if bound > near + slack {
                break;
            }
            let block = matches!(hit.kind, HitKind::Block);
            for row in hit.rows(Some(&self.editable.borrow())) {
                let far = past(row.top, row.bottom);
                if far >= -slack {
                    near = near.min(far);
                    found.push((far, block, row));
                }
            }
        }
        // The nearest row: what is drawn at its height (an item's mark and its words) is one
        // row; a block drawn as one counts only when nothing else is there.
        found.retain(|(far, ..)| *far <= near + slack);
        if found.iter().any(|(_, block, _)| !block) {
            found.retain(|(_, block, _)| !block);
        }
        let mut rows = found.into_iter().map(|(.., row)| row);
        let mut row = rows.next()?;
        for other in rows {
            row.top = row.top.min(other.top);
            row.bottom = row.bottom.max(other.bottom);
            row.stops.extend(other.stops);
        }
        row.stops.sort_by(|a, b| {
            f32::from(a.1)
                .total_cmp(&f32::from(b.1))
                .then(a.0.cmp(&b.0))
        });
        row.stops.dedup_by_key(|stop| stop.0);
        Some(row)
    }

    /// What a press at `position` is on: a field that keeps its own pointer, a control of the
    /// document, or the drawn words at a source byte.
    pub fn source_at(&self, position: Point<Pixels>) -> Pressed {
        let control = self.control.replace(false);
        if self
            .ignored
            .borrow()
            .iter()
            .any(|bounds| bounds.contains(&position))
        {
            return Pressed::Field;
        }
        if control {
            return Pressed::Control;
        }
        self.source_at_point(position, false)
            .map_or(Pressed::Control, Pressed::Words)
    }

    /// Whether the frame placed the rows where the next one will (`placed::Placement::settled`).
    pub fn settled(&self) -> bool {
        self.placement
            .borrow()
            .as_ref()
            .is_none_or(|placement| placement.settled)
    }

    /// The document's top and bottom, in window coordinates, from the placement: the heights'
    /// total, the rows not built too (their hits are not recorded).
    pub fn document_extent(&self) -> Option<(Pixels, Pixels)> {
        let placement = self.placement.borrow();
        let placement = placement.as_ref()?;
        Some((placement.top, placement.top + placement.layout.total()))
    }

    /// The source byte the drawn words nearest `position` were made from, outside a mouse event
    /// (a control under the point does not stop it): what a vertical move asks. With `line`, a
    /// point left of a block's words (a list item's mark) gives that line's start.
    /// A point in a row that is not placed gives `None`: the caller asks about a point it sees.
    pub fn source_at_point(&self, position: Point<Pixels>, line: bool) -> Option<SourceByte> {
        if let Some(placement) = self.placement.borrow().as_ref() {
            placement.placed_at(position.y)?;
        }
        let hits = self.hits.borrow();
        let mut above = None;
        let mut first = None;
        for hit in hits.iter() {
            first = Some(first.map_or(hit.range.start, |at: SourceByte| at.min(hit.range.start)));
            if position.y < hit.bounds.top() {
                continue;
            }
            if position.y < hit.bounds.bottom() {
                match &hit.kind {
                    // Left of a block's words (a list item's mark): its line's start.
                    HitKind::Words(layout, ..) if line && position.x < layout.bounds().left() => {
                        return Some(hit.range.start);
                    }
                    HitKind::Words(layout, text, map) => {
                        let (shown, left) = closest(layout, text, position);
                        return Some(
                            map.at(shown, left)
                                .unwrap_or(hit.range.start)
                                .clamp(hit.range.start, hit.range.end),
                        );
                    }
                    HitKind::Row(line, _) => return Some(line.start),
                    // A press on an item's mark goes to its words.
                    HitKind::Mark { .. } => {}
                    HitKind::Block => above = Some((hit.bounds.bottom(), hit.range.start)),
                }
            } else if above.is_none_or(|(bottom, _)| bottom <= hit.bounds.bottom()) {
                above = Some((hit.bounds.bottom(), hit.range.end));
            }
        }
        above.map(|(_, at)| at).or(first).or(Some(SourceByte(0)))
    }
}

/// Tests: every caret place of the drawn words, row by row: the row's top and bottom, and each
/// shown position on it from its start to its end (a soft wrap's too, where the row ends) with
/// the source bytes on its two sides and its x. Unlike `DrawnRow` stops, no place is left out
/// for a source byte seen before, so a drawn thing with no source of its own keeps both edges.
/// The last says whether the row ends its line (no soft wrap comes after it).
#[cfg(test)]
pub(crate) type CaretRow = (Pixels, Pixels, Vec<(usize, usize, Pixels)>, bool);

#[cfg(test)]
impl Presses {
    pub fn carets(&self) -> Vec<CaretRow> {
        let mut rows = Vec::new();
        for hit in self.hits.borrow().iter() {
            let HitKind::Words(layout, text, map) = &hit.kind else {
                continue;
            };
            let origin = layout.bounds().origin;
            let height = layout.line_height();
            let side = |shown: usize, left: bool| {
                map.at(ShownByte(shown), left)
                    .unwrap_or(hit.range.start)
                    .clamp(hit.range.start, hit.range.end)
                    .0
            };
            let (mut top, mut start) = (origin.y, 0);
            for line in layout.line_layouts().iter() {
                let len = line.len().min(text.len().saturating_sub(start));
                let words = &text[start..start + len];
                let ends = line
                    .wrap_boundaries()
                    .iter()
                    .map(|wrap| line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index)
                    .chain([len]);
                let mut row_start = 0;
                for (n, row_end) in ends.enumerate() {
                    let places: Vec<_> = (row_start..=row_end)
                        .filter(|at| words.is_char_boundary(*at))
                        .map(|at| {
                            let x = if at == row_start {
                                px(0.0)
                            } else {
                                line.position_for_index(at, height).map_or(px(0.0), |p| p.x)
                            };
                            (
                                side(start + at, true),
                                side(start + at, false),
                                origin.x + x,
                            )
                        })
                        .collect();
                    let row_top = top + height * n as f32;
                    rows.push((row_top, row_top + height, places, row_end == len));
                    row_start = row_end;
                }
                top += line.size(height).height;
                start += len + 1;
            }
        }
        rows
    }
}

/// A space's width in a font at a size, for a selected line break's cell; `None`: in the prose
/// type, for a row with no words.
pub(super) type SpaceWidth<'a> = &'a dyn Fn(Option<(gpui::FontId, Pixels)>) -> Pixels;

impl Presses {
    /// The boxes that show source bytes `range` selected on the rows this frame built (`tint`),
    /// in window coordinates.
    pub fn tint(
        &self,
        source: &str,
        range: &Range<usize>,
        space: SpaceWidth<'_>,
    ) -> Vec<Bounds<Pixels>> {
        let range = SourceByte(range.start)..SourceByte(range.end);
        tint(&self.hits.borrow(), source, &range, space)
    }

    /// The boxes of each of a find's `found` matches (in draw order, by block) on the visible rows,
    /// as `each(index, box)`, from where each is drawn (`found::Place`): a paragraph's words by
    /// their shown bytes, a cell by its bounds, a block drawn whole by its rows. One pass over the
    /// frame's hits and cells, each finding its block's matches by a binary search: O(hits × log
    /// matches + boxes), so the matches off the built rows are never visited.
    pub fn tint_found(
        &self,
        found: &[Match],
        clip: Bounds<Pixels>,
        mut each: impl FnMut(usize, Bounds<Pixels>),
    ) {
        let of_block = |block: usize| {
            found.partition_point(|found| found.block < block)
                ..found.partition_point(|found| found.block <= block)
        };
        for hit in self.hits.borrow().iter() {
            // Placement also builds a screenful on either side for scrolling,
            // and rows for Tab. None of those need highlight geometry.
            if !hit.bounds.intersects(&clip) {
                continue;
            }
            for at in of_block(hit.block) {
                #[cfg(test)]
                super::placed::VISITED.with(|visited| visited.set(visited.get() + 1));
                match (&found[at].place, &hit.kind) {
                    (Place::Words(shown), HitKind::Words(layout, text, _)) => {
                        let origin = layout.bounds().origin;
                        for bounds in super::words::line_boxes(layout, shown.clone(), text, origin)
                        {
                            each(at, Bounds::new(bounds.origin + origin, bounds.size));
                        }
                    }
                    (Place::Whole, HitKind::Row(..) | HitKind::Block) => each(at, hit.bounds),
                    _ => {}
                }
            }
        }
        for cell in self.cells.borrow().iter() {
            for at in of_block(cell.block) {
                if found[at].place
                    == (Place::Cell {
                        row: cell.row,
                        position: cell.position,
                    })
                {
                    each(at, cell.bounds);
                }
            }
        }
    }
}

/// The boxes that show `range` of `source` selected, from one frame's hits: the one rule for
/// each kind of hit. Words are tinted from the first drawn character in the range to the last,
/// line by line; a drawn line whose line break is in the range ends in a one-space cell, as the
/// text area shows a selected line break. A list item's mark is tinted when the range holds its
/// line's start; a row with ink of its own (a figure, a managed block, a rule, a table row)
/// whole, when the range holds any of its bytes before its line break; a row with none (a blank
/// line, a hidden line) by its line break's cell. Only the rows built have hits: it costs
/// O(rows built).
fn tint(
    hits: &[Hit],
    source: &str,
    range: &SourceRange,
    space: SpaceWidth<'_>,
) -> Vec<Bounds<Pixels>> {
    let mut boxes = Vec::new();
    #[cfg(test)]
    crate::gui::kit::note_editor::TINT_VISITS.with(|visits| visits.set(visits.get() + hits.len()));
    for hit in hits {
        tint_hit(hit, source, range, space, &mut boxes);
    }
    boxes
}

/// The boxes of `range` on one hit (`tint`'s rule for each kind), added to `boxes`.
fn tint_hit(
    hit: &Hit,
    source: &str,
    range: &SourceRange,
    space: SpaceWidth<'_>,
    boxes: &mut Vec<Bounds<Pixels>>,
) {
    let meets = |bytes: &SourceRange| bytes.start < range.end && range.start < bytes.end;
    let holds = |at: SourceByte| range.start <= at && at < range.end;
    if meets(&hit.range) {
        match &hit.kind {
            HitKind::Words(layout, text, map) => {
                let words = Drawn { layout, text, map };
                words.tint((source, &hit.range), range, space, boxes);
            }
            HitKind::Row(line, look) => match look {
                Look::Table(visible) => {
                    if !visible.is_empty() && meets(&before_break(source, line)) {
                        boxes.push(*visible);
                    }
                }
                Look::Whole => {
                    if meets(&before_break(source, line)) {
                        boxes.push(hit.bounds);
                    }
                }
                Look::Blank => {
                    if line_break(source, line).is_some_and(holds) {
                        let width = space(None);
                        let cell =
                            Bounds::new(hit.bounds.origin, size(width, hit.bounds.size.height));
                        add_cell(boxes, cell);
                    }
                }
            },
            HitKind::Mark { .. } => {
                if holds(hit.range.start) {
                    boxes.push(hit.bounds);
                }
            }
            HitKind::Block => {
                if meets(&before_break(source, &hit.range)) {
                    boxes.push(hit.bounds);
                }
            }
        }
    }
}

/// The line break that ends source line `line`, if it has one.
fn line_break(source: &str, line: &SourceRange) -> Option<SourceByte> {
    let last = line
        .end
        .0
        .checked_sub(1)
        .filter(|last| *last >= line.start.0)?;
    (source.as_bytes().get(last) == Some(&b'\n')).then_some(SourceByte(last))
}

/// Source line `line` without its line break.
fn before_break(source: &str, line: &SourceRange) -> SourceRange {
    line.start..line_break(source, line).unwrap_or(line.end)
}

/// A line break's cell: it extends a box that ends where it starts on its row, else stands alone.
fn add_cell(boxes: &mut Vec<Bounds<Pixels>>, cell: Bounds<Pixels>) {
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    match boxes
        .iter_mut()
        .rev()
        .find(|bounds| near(bounds.top(), cell.top()) && near(bounds.right(), cell.left()))
    {
        Some(bounds) => bounds.size.width += cell.size.width,
        None => boxes.push(cell),
    }
}

/// Drawn words, as one frame laid them out.
struct Drawn<'a> {
    layout: &'a TextLayout,
    text: &'a str,
    map: &'a Map,
}

impl Drawn<'_> {
    /// The words' part of `tint`: the drawn characters whose source is in `range`, a box per
    /// laid-out row (`words::line_boxes`); and the cell of each line whose break is in it. `block`
    /// is the words' block: its source and its bytes.
    fn tint(
        &self,
        block: (&str, &SourceRange),
        range: &SourceRange,
        space: SpaceWidth<'_>,
        boxes: &mut Vec<Bounds<Pixels>>,
    ) {
        let (source, bytes) = block;
        let span = self.map.shown_span(range);
        let origin = self.layout.bounds().origin;
        let first = boxes.len();
        if span.start < span.end {
            boxes.extend(
                super::words::line_boxes(self.layout, span, self.text, origin)
                    .into_iter()
                    .map(|bounds| Bounds::new(bounds.origin + origin, bounds.size)),
            );
        }
        let height = self.layout.line_height();
        let mut start = 0;
        for line in self.layout.line_layouts().iter() {
            let end = start + line.len().min(self.text.len().saturating_sub(start));
            // The line's break: the first after its last drawn character (hidden markup may come
            // between), in the block.
            let after = self
                .map
                .at(ShownByte(end), true)
                .map_or(bytes.start, |at| at.clamp(bytes.start, bytes.end));
            let found = source
                .get(after.0..bytes.end.0)
                .and_then(|rest| rest.find('\n'))
                .map(|at| SourceByte(after.0 + at));
            if found.is_some_and(|at| range.start <= at && at < range.end)
                && let Some(place) = self.layout.position_for_index(end)
            {
                let font = line
                    .runs()
                    .first()
                    .map(|run| (run.font_id, line.font_size()));
                let cell = Bounds::new(place, size(space(font), height));
                let mut row = boxes.split_off(first);
                add_cell(&mut row, cell);
                boxes.append(&mut row);
            }
            start = end + 1;
        }
    }
}

pub(super) fn closest(
    layout: &TextLayout,
    text: &str,
    position: Point<Pixels>,
) -> (ShownByte, bool) {
    let mut relative = position - layout.bounds().origin;
    let height = layout.line_height();
    let lines = layout.line_layouts();
    let mut start = 0;
    for (at, line) in lines.iter().enumerate() {
        let line_height = line.size(height).height;
        if relative.y < line_height || at + 1 == lines.len() {
            relative.y = relative
                .y
                .clamp(px(0.0), (line_height - px(0.5)).max(px(0.0)));
            let (index, left) =
                closest_on_line(line, &text[start..start + line.len()], relative, height);
            return (ShownByte(start + index), left);
        }
        relative -= point(px(0.0), line_height);
        start += line.len() + 1;
    }
    (ShownByte(0), false)
}

/// GPUI's closest-index query gives the end for most hits on the last glyph. Use its
/// hit index and the drawn glyph edges to choose the nearer side, including at a wrap.
fn closest_on_line(
    line: &gpui::WrappedLineLayout,
    text: &str,
    position: Point<Pixels>,
    height: Pixels,
) -> (usize, bool) {
    let raw = match line.index_for_position(position, height) {
        Ok(raw) => raw,
        Err(edge) => return (text.floor_char_boundary(edge), position.x >= px(0.0)),
    };
    let raw = text.floor_char_boundary(raw);
    let row = (position.y / height) as usize;
    let boundaries = line.wrap_boundaries();
    let boundary = |row: usize| {
        boundaries
            .get(row)
            .map(|wrap| line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index)
    };
    let row_start = row.checked_sub(1).and_then(boundary).unwrap_or(0);
    let row_end = boundary(row).unwrap_or(text.len());
    let left = if raw == row_start {
        px(0.0)
    } else {
        line.position_for_index(raw, height)
            .map_or(position.x, |at| at.x)
    };
    let end = line
        .runs()
        .iter()
        .flat_map(|run| &run.glyphs)
        .filter(|glyph| glyph.index > raw)
        .map(|glyph| glyph.index)
        .min()
        .unwrap_or(row_end)
        .min(row_end);
    let end = text.floor_char_boundary(end);
    let right = line.position_for_index(end, height).map_or(left, |at| at.x);
    if raw >= end || right <= left {
        let index = line
            .closest_index_for_position(position, height)
            .unwrap_or_else(|edge| edge);
        return (text.floor_char_boundary(index), raw != index);
    }
    let glyph = &text[raw..end];
    let step =
        ((position.x - left) / (right - left) * glyph.chars().count() as f32).round() as usize;
    let nearest = glyph
        .char_indices()
        .nth(step)
        .map_or(end, |(at, _)| raw + at);
    (nearest, nearest == end)
}

/// `element` as a control of the document: a left press on it gives no source byte.
pub(super) fn control<E: InteractiveElement>(element: E, presses: Option<&Rc<Presses>>) -> E {
    match presses.cloned() {
        Some(presses) => element.capture_any_mouse_down(move |event, _, _| presses.control(event)),
        None => element,
    }
}

/// Record an existing box without taking space or mouse input.
pub(super) fn position(record: impl Fn(Bounds<Pixels>) + 'static) -> impl IntoElement {
    crate::gui::kit::on_prepaint(move |bounds, _, _| record(bounds))
}

/// Use actual line positions after wrapping. Placement builds extra rows above and below
/// the viewport, and a single paragraph can be taller than the viewport.
pub(super) fn spell_layout(
    layout: &TextLayout,
    text: &str,
    clip: Bounds<Pixels>,
    skip: impl Fn(&Range<usize>) -> bool,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
    mut draw: impl FnMut(Range<usize>, Bounds<Pixels>, &mut gpui::Window),
) {
    let visible = clip
        .intersect(&window.content_mask().bounds)
        .intersect(&layout.bounds());
    if visible.is_empty() || text.is_empty() {
        return;
    }
    let height = layout.line_height();
    let mut top = layout.bounds().top();
    let mut base = 0;
    for line in layout.line_layouts() {
        if top >= visible.bottom() || base >= text.len() {
            break;
        }
        // Jump straight to the visible wraps. GPUI's position_for_index walks every
        // earlier wrap and glyph, which is costly near the end of a long paragraph.
        let wraps = line.wrap_boundaries();
        let row_start = |row: usize| match row {
            0 => 0,
            _ => wraps.get(row - 1).map_or(line.len(), |wrap| {
                line.runs()[wrap.run_ix].glyphs[wrap.glyph_ix].index
            }),
        };
        let x = |at: usize| {
            let runs = line.runs();
            let run = runs.partition_point(|run| run.glyphs.last().is_none_or(|g| g.index < at));
            runs.get(run)
                .and_then(|run| run.glyphs.get(run.glyphs.partition_point(|g| g.index < at)))
                .map_or(line.unwrapped_layout.width, |glyph| glyph.position.x)
        };
        let first = ((visible.top() - top) / height).max(0.) as usize;
        let end = (((visible.bottom() - top) / height).ceil() as usize).min(wraps.len() + 1);
        let shown = base + row_start(first)..base + row_start(end);
        let bad = crate::gui::kit::spelling::check(text, shown, &skip, window, cx);
        for row in first..end {
            let start = row_start(row);
            let stop = row_start(row + 1);
            let left = layout.bounds().left() - x(start);
            let y = top + height * row as f32;
            let next = bad.partition_point(|word| word.end <= base + start);
            for word in bad[next..]
                .iter()
                .take_while(|word| word.start < base + stop)
            {
                let from = left + x(word.start.max(base + start) - base);
                let to = left + x(word.end.min(base + stop) - base);
                let bounds =
                    Bounds::new(point(from, y), size(to - from, height)).intersect(&visible);
                if !bounds.is_empty() {
                    draw(word.clone(), bounds, window);
                }
            }
        }
        top += line.size(height).height;
        base += line.len() + 1;
    }
}

impl Presses {
    pub(super) fn spelling(
        &self,
        draw: &super::Draw,
        marks: &crate::gui::kit::spelling::Marks,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        for hit in self.hits.borrow().iter() {
            let HitKind::Words(layout, text, map) = &hit.kind else {
                continue;
            };
            let super::Block::Paragraph(paragraph) = &draw.blocks[hit.block] else {
                continue;
            };
            let looks = &paragraph.words.looks;
            spell_layout(
                layout,
                text,
                hit.bounds,
                |word| {
                    if crate::gui::kit::spelling::skipped(&map.skip_spelling, word) {
                        return true;
                    }
                    let at = looks.partition_point(|(range, _)| range.end <= word.start);
                    looks.get(at).is_some_and(|(_, look)| {
                        look.icon || look.role == crate::gui::theme::Type::Mono
                    })
                },
                window,
                cx,
                |word, bounds, window| {
                    let source = super::found::exact_source(map, text, word, &draw.words);
                    marks.draw(bounds, source, None, window);
                },
            );
        }
        for hit in self.editable.borrow().values().flatten() {
            spell_layout(
                &hit.layout,
                &hit.words,
                hit.visible,
                |word| crate::gui::kit::spelling::skipped(&hit.map.skip_spelling, word),
                window,
                cx,
                |word, bounds, window| {
                    let source =
                        super::found::exact_source(&hit.map, &hit.words, word, &draw.words);
                    marks.draw(bounds, source, Some(hit.cell), window);
                },
            );
        }
    }
}
