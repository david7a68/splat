//! Where the drawn words come from in the source, and where the last frame drew them.
use super::found::{Match, Place};
use super::placed::{Heights, Layout};
use super::rows::{self, Row};
use super::{Block, DrawnRow, words::Line};
use crate::gui::kit::{self, spelling};
use crate::gui::theme::{Type, XS};
use gpui::{
    App, Bounds, FocusHandle, InteractiveElement, Pixels, Point, SharedString, TextLayout, Window,
    point, px, size,
};
use splat_note_editor::table::Cell;
use std::cell::{self, RefCell};
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Debug)]
struct Stretch {
    shown: Range<usize>,
    source: Range<usize>,
    /// Drawn byte for byte. Else the two sides of a caret can have different source bytes.
    exact: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Map {
    stretches: Vec<Stretch>,
    pub skip_spelling: Vec<Range<usize>>,
    len: usize,
}

impl Map {
    /// Marks in the words that the note does not hold, such as an icon.
    pub fn additions(&self) -> impl Iterator<Item = Range<usize>> {
        let all = self.stretches.iter();
        let added = all.filter(|s| !s.exact && s.source.is_empty());
        added.map(|s| s.shown.clone())
    }

    pub fn push(&mut self, len: usize, source: Range<usize>, exact: bool) {
        if len == 0 {
            return;
        }
        let shown = self.len..self.len + len;
        self.len = shown.end;
        match self.stretches.last_mut() {
            Some(last) if exact && last.exact && last.source.end == source.start => {
                last.shown.end = shown.end;
                last.source.end = source.end;
            }
            _ => self.stretches.push(Stretch {
                shown,
                source,
                exact,
            }),
        }
    }

    pub fn skip(&mut self, len: usize) {
        self.skip_spelling.push(self.len..self.len + len);
    }

    /// The source byte at shown byte `at`, for the words on its left or on its right.
    pub fn at(&self, at: usize, left: bool) -> Option<usize> {
        let (stretch, offset) = self.stretch(at, left)?;
        Some(if stretch.exact {
            stretch.source.start + offset
        } else if offset * 2 < stretch.shown.len() {
            stretch.source.start
        } else {
            stretch.source.end
        })
    }

    /// The source of drawn words, with the marks between them. A name that the note does not hold,
    /// such as the label of a link to a session, counts as its whole link.
    pub fn under(&self, shown: Range<usize>) -> Option<Range<usize>> {
        let (first, from) = self.stretch(shown.start, false)?;
        let (last, to) = self.stretch(shown.end, true)?;
        let start = first.source.start + if first.exact { from } else { 0 };
        let end = if last.exact {
            last.source.start + to
        } else {
            last.source.end
        };
        Some(start..end.max(start))
    }

    fn stretch(&self, at: usize, left: bool) -> Option<(&Stretch, usize)> {
        let before = |s: &Stretch| s.shown.end < at || (!left && s.shown.end == at);
        let next = self.stretches.partition_point(before);
        let stretch = self.stretches.get(next).or(self.stretches.last())?;
        let offset = at.clamp(stretch.shown.start, stretch.shown.end) - stretch.shown.start;
        Some((stretch, offset))
    }

    fn shown(&self, at: usize) -> Option<usize> {
        let holds = |s: &&Stretch| s.source.start <= at && at <= s.source.end;
        let stretch = self.stretches.iter().find(holds)?;
        let offset = at - stretch.source.start;
        Some(stretch.shown.start + if stretch.exact { offset } else { 0 })
    }

    /// The shown bytes whose source is in `range`. A mark drawn as something else counts whole.
    fn shown_span(&self, range: &Range<usize>) -> Range<usize> {
        let mut spans = self.stretches.iter().filter_map(|stretch| {
            let Range { start, end } = stretch.source;
            if stretch.exact {
                let (from, to) = (start.max(range.start), end.min(range.end));
                let at = |byte| stretch.shown.start + byte - start;
                return (from < to).then(|| at(from)..at(to));
            }
            let holds = range.start <= start && end <= range.end && start < range.end;
            holds.then(|| stretch.shown.clone())
        });
        let first = spans.next().unwrap_or(0..0);
        let end = spans.next_back().map_or(first.end, |last| last.end);
        first.start..end
    }

    pub fn range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.at(range.start, false).unwrap_or(0);
        start..self.at(range.end, true).unwrap_or(start).max(start)
    }

    pub fn append(&mut self, other: &Self) {
        let base = self.len;
        let skips = other.skip_spelling.iter();
        self.skip_spelling
            .extend(skips.map(|skip| base + skip.start..base + skip.end));
        for stretch in &other.stretches {
            self.push(stretch.shown.len(), stretch.source.clone(), stretch.exact);
        }
    }

    pub fn truncate(&mut self, len: usize) {
        self.stretches.retain(|stretch| stretch.shown.start < len);
        if let Some(last) = self.stretches.last_mut()
            && last.shown.end > len
        {
            if last.exact {
                last.source.end -= last.shown.end - len;
            }
            last.shown.end = len;
        }
        self.len = self.len.min(len);
    }

    /// Code among words. The parser joins its lines with spaces and leaves out the marks that
    /// start each line.
    pub fn code(&mut self, shown: &str, parsed: &str, range: Range<usize>) {
        self.skip(shown.len());
        match code_lines(shown, &parsed[range.clone()]) {
            Some(lines) => {
                for (part, exact) in lines {
                    let part = range.start + part.start..range.start + part.end;
                    self.push(if exact { part.len() } else { 1 }, part, exact);
                }
            }
            None => self.push(shown.len(), range, false),
        }
    }
}

fn code_lines(shown: &str, raw: &str) -> Option<Vec<(Range<usize>, bool)>> {
    let ticks = raw.len() - raw.trim_start_matches('`').len();
    let mut body = ticks..raw.len().checked_sub(ticks)?;
    let words = raw.get(body.clone())?;
    if words.len() > shown.len() && words.starts_with(' ') && words.ends_with(' ') {
        body = body.start + 1..body.end - 1;
    }
    let (mut at, mut rest, mut parts) = (body.start, shown, Vec::new());
    for (n, line) in raw.get(body)?.split_inclusive('\n').enumerate() {
        let words = line.trim_end_matches(['\r', '\n']);
        let broken = words.len() < line.len();
        let marks = words.len() - words.trim_start_matches([' ', '\t', '>']).len();
        let (skip, after) = (0..=if n > 0 { marks } else { 0 }).find_map(|skip| {
            let after = rest.strip_prefix(&words[skip..])?;
            let after = after.strip_prefix(if broken { " " } else { "" })?;
            (broken || after.is_empty()).then_some((skip, after))
        })?;
        parts.push((at + skip..at + words.len(), true));
        if broken {
            parts.push((at + words.len()..at + line.len(), false));
        }
        rest = after;
        at += line.len();
    }
    rest.is_empty().then_some(parts)
}

/// The starts of the source lines. An empty last line counts.
#[derive(Default)]
pub(super) struct Lines {
    starts: Vec<usize>,
    end: usize,
}

impl Lines {
    pub fn new(source: &str) -> Self {
        let breaks = source.match_indices('\n').map(|(at, _)| at + 1);
        Self {
            starts: std::iter::once(0).chain(breaks).collect(),
            end: source.len(),
        }
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn line(&self, at: usize) -> usize {
        self.starts.partition_point(|&start| start <= at) - 1
    }

    pub fn start_at(&self, at: usize) -> usize {
        self.starts[self.line(at)]
    }

    pub fn block(&self, lines: Range<usize>) -> BlockSource {
        let at = |line: usize| self.starts.get(line).copied().unwrap_or(self.end);
        BlockSource {
            range: at(lines.start)..at(lines.end),
            lines: self.starts[lines].to_vec(),
            rows: Vec::new(),
        }
    }

    pub fn whole(&self, range: Range<usize>) -> BlockSource {
        let last = self.line(range.start.max(range.end.saturating_sub(1)));
        self.block(self.line(range.start)..last + 1)
    }
}

#[derive(Clone, Debug)]
pub(super) struct BlockSource {
    pub range: Range<usize>,
    pub lines: Vec<usize>,
    pub rows: Vec<usize>,
}

pub(super) enum Pressed {
    Words(usize),
    Control,
    Field,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Look {
    Table(Bounds<Pixels>),
    Whole,
    /// It has no ink: a cell of one space at its start stands for its line break.
    Blank,
}

enum Kind {
    Row(Range<usize>, Look),
    /// A list item's mark. With `stop`, the caret can stand at it.
    Mark {
        stop: bool,
    },
    Words(TextLayout, SharedString, Rc<Map>),
}

struct Hit {
    block: usize,
    bounds: Bounds<Pixels>,
    range: Range<usize>,
    kind: Kind,
}

pub(super) struct Editable {
    pub line: usize,
    pub visible: Bounds<Pixels>,
    pub bounds: Bounds<Pixels>,
    pub start: usize,
    pub cell: Cell,
    pub layout: TextLayout,
    pub words: SharedString,
    pub map: Rc<Map>,
}

/// The words of a table cell that has no editor.
pub(super) struct ReadCell {
    pub line: usize,
    pub visible: Bounds<Pixels>,
    pub layout: TextLayout,
    pub words: SharedString,
    pub map: Rc<Map>,
    /// The place for a caret when the words have no source, as in an empty cell.
    pub caret: Option<usize>,
}

/// A block, a row and a column.
type CellPlace = (usize, usize, usize);

pub(super) struct Placement {
    pub top: Pixels,
    pub bottom: Pixels,
    pub built: Vec<Range<Pixels>>,
    pub layout: Rc<Layout>,
    pub rows: Rc<Vec<Row>>,
    pub heights: Rc<RefCell<Heights>>,
}

/// A selection includes line breaks. A passage marks the words on either side.
pub(super) enum Tint {
    Selection,
    Passage,
}

#[derive(Default)]
pub(super) struct Presses {
    pub(super) blank_end: cell::Cell<Pixels>,
    hits: RefCell<Vec<Hit>>,
    links: RefCell<Vec<(Bounds<Pixels>, usize, FocusHandle)>>,
    cells: RefCell<Vec<(CellPlace, Bounds<Pixels>)>>,
    editable: RefCell<Vec<Editable>>,
    read_only: RefCell<Vec<ReadCell>>,
    control: cell::Cell<bool>,
    ignored: RefCell<Vec<Bounds<Pixels>>>,
    placement: RefCell<Option<Placement>>,
}

#[derive(Clone)]
pub(super) struct Recorder {
    pub presses: Rc<Presses>,
    pub block: usize,
}

impl Recorder {
    fn push(&self, bounds: Bounds<Pixels>, range: Range<usize>, kind: Kind) {
        let block = self.block;
        self.presses.hits.borrow_mut().push(Hit {
            block,
            bounds,
            range,
            kind,
        });
    }

    pub fn editable(&self, hit: Editable) {
        self.presses.editable.borrow_mut().push(hit);
    }

    pub fn read_only(&self, cell: ReadCell) {
        self.presses.read_only.borrow_mut().push(cell);
    }

    pub fn cell(&self, bounds: Bounds<Pixels>, row: usize, column: usize) {
        let place = (self.block, row, column);
        self.presses.cells.borrow_mut().push((place, bounds));
    }

    pub fn lines(&self, bounds: Bounds<Pixels>, range: Range<usize>, lines: &[usize], look: Look) {
        let height = bounds.size.height / lines.len().max(1) as f32;
        for (n, start) in lines.iter().enumerate() {
            let top = bounds.top() + height * n as f32;
            let row = Bounds::new(point(bounds.left(), top), size(bounds.size.width, height));
            let end = lines.get(n + 1).copied().unwrap_or(range.end);
            self.row(row, range.clone(), *start..end, look);
        }
        if lines.is_empty() {
            self.row(bounds, range.clone(), range, look);
        }
    }

    pub fn mark(&self, bounds: Bounds<Pixels>, range: Range<usize>, stop: bool) {
        self.push(bounds, range, Kind::Mark { stop });
    }

    pub fn row(&self, bounds: Bounds<Pixels>, block: Range<usize>, row: Range<usize>, look: Look) {
        self.push(bounds, block, Kind::Row(row, look));
    }

    pub fn words(&self, layout: TextLayout, text: SharedString, map: Rc<Map>, range: Range<usize>) {
        self.push(layout.bounds(), range, Kind::Words(layout, text, map));
    }
}

/// The caret stops of drawn words, line by line. A soft wrap's byte belongs to the later line.
fn word_rows(
    layout: &TextLayout,
    text: &str,
    map: &Map,
    range: &Range<usize>,
) -> impl Iterator<Item = DrawnRow> {
    Line::of(layout).into_iter().map(move |line| {
        let mut stops: Vec<(usize, Pixels)> = Vec::new();
        for shown in line.carets(text) {
            for left in [true, false] {
                let at = map.at(shown, left).unwrap_or(range.start);
                let at = at.clamp(range.start, range.end);
                if !stops.iter().any(|stop| stop.0 == at) {
                    stops.push((at, line.x(shown)));
                }
            }
        }
        DrawnRow {
            top: line.top,
            bottom: line.bottom(),
            stops,
        }
    })
}

impl Presses {
    pub fn link(&self, bounds: Bounds<Pixels>, at: usize, focus: FocusHandle) {
        self.links.borrow_mut().push((bounds, at, focus));
    }

    pub fn context_link(
        &self,
        point: Option<Point<Pixels>>,
        window: &Window,
    ) -> Option<(usize, Bounds<Pixels>)> {
        let links = self.links.borrow();
        let hit = |(bounds, _, focus): &&(Bounds<Pixels>, usize, FocusHandle)| {
            point.map_or_else(|| focus.is_focused(window), |point| bounds.contains(&point))
        };
        links.iter().find(hit).map(|(bounds, at, _)| (*at, *bounds))
    }

    pub fn cell_at(&self, position: Point<Pixels>) -> Option<(Cell, usize, Point<Pixels>)> {
        let cells = self.editable.borrow();
        let hit = cells.iter().find(|hit| hit.visible.contains(&position))?;
        let (shown, left) = Line::closest(&hit.layout, &hit.words, position);
        let at = hit.map.at(shown, left).unwrap_or(hit.start);
        let caret = hit.layout.position_for_index(shown);
        Some((hit.cell, at, caret.unwrap_or(hit.layout.bounds().origin)))
    }

    /// The place in the nearest cell of the table row at this height. `open` is the open cell of the
    /// row.
    pub fn in_cell(
        &self,
        position: Point<Pixels>,
        open: Option<Bounds<Pixels>>,
    ) -> Option<Point<Pixels>> {
        let hits = self.hits.borrow();
        let line = hits.iter().find_map(|hit| match &hit.kind {
            Kind::Row(row, Look::Table(_))
                if (hit.bounds.top()..hit.bounds.bottom()).contains(&position.y) =>
            {
                Some(row.start)
            }
            _ => None,
        })?;
        let away = |bounds: &Bounds<Pixels>| {
            let (left, right) = (bounds.left() - position.x, position.x - bounds.right());
            f32::from(left.max(right).max(px(0.0)))
        };
        let cells = self.editable.borrow();
        let row = cells.iter().filter(|hit| hit.line == line);
        let row = row.map(|hit| hit.visible).chain(open);
        let row = row.filter(|bounds| !bounds.is_empty());
        let near = row.min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let last = near.bottom_right() - point(px(0.5), px(0.5));
        Some(position.max(&near.origin).min(&last))
    }

    pub fn excerpt_top(&self, at: usize) -> Option<Pixels> {
        let hits = self.hits.borrow();
        let row = hits
            .iter()
            .find(|hit| matches!(&hit.kind, Kind::Row(row, Look::Table(_)) if row.contains(&at)));
        let Some(row) = row else {
            return self.point_at_source(at).map(|point| point.y);
        };
        let header = hits.iter().find(|hit| hit.block == row.block)?.bounds;
        Some((row.bounds.top() - header.size.height).max(header.top()))
    }

    pub fn point_at_source(&self, at: usize) -> Option<Point<Pixels>> {
        let hits = self.hits.borrow();
        let point = |hit: &Hit| match &hit.kind {
            Kind::Words(layout, text, map) => {
                layout.position_for_index(text.floor_char_boundary(map.shown(at)?))
            }
            Kind::Row(row, _) if row.start == at => Some(hit.bounds.origin),
            _ => None,
        };
        // The words that hold the byte come before the words that end at it.
        let mut held = hits.iter().filter(|hit| hit.range.contains(&at));
        let mut ended = hits.iter().filter(|hit| hit.range.end == at);
        held.find_map(point).or_else(|| ended.find_map(point))
    }

    pub fn reset_control(&self) {
        self.control.set(false);
    }

    pub fn ignore(&self, bounds: Bounds<Pixels>) {
        self.ignored.borrow_mut().push(bounds);
    }

    pub fn place(&self, placement: Placement) {
        *self.placement.borrow_mut() = Some(placement);
    }

    /// The top of the row that holds a byte, also of a row that is not built.
    pub fn row_top(&self, at: usize) -> Option<Pixels> {
        let placement = self.placement.borrow();
        let placement = placement.as_ref()?;
        Some(placement.top + placement.layout.top_of(&placement.rows, at)?)
    }

    pub fn document_extent(&self) -> Option<(Pixels, Pixels)> {
        let placement = self.placement.borrow();
        let placement = placement.as_ref()?;
        Some((placement.top, placement.bottom))
    }

    /// The heights of the drawn rows. The strip that adds a row to a table is no row.
    pub fn rows_extent(&self) -> Option<(Pixels, Pixels)> {
        let hits = self.hits.borrow();
        let rows = hits
            .iter()
            .map(|hit| (hit.bounds.top(), hit.bounds.bottom()));
        rows.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// Where the row of the open block is.
    pub fn open_row(&self) -> Option<Range<Pixels>> {
        let placement = self.placement.borrow();
        let Placement { top, layout, .. } = placement.as_ref()?;
        let row = layout.open_row()?;
        Some(*top + row.start..*top + row.end)
    }

    /// The height that the rows of `open` have as rows of their own. `None`: it is one row, or a
    /// height is not known.
    pub fn apart(&self, open: &Range<usize>) -> Option<Pixels> {
        let placement = self.placement.borrow();
        let Placement { rows, heights, .. } = placement.as_ref()?;
        let first = rows::containing(rows, 0..rows.len(), open.start)?;
        let covered = first..rows::first_from(rows, open.end);
        (covered.len() > 1).then(|| heights.borrow_mut().apart(covered))?
    }

    fn rows(&self, hit: &Hit) -> Vec<DrawnRow> {
        let mut stops = Vec::new();
        match &hit.kind {
            Kind::Mark { stop: false } => return Vec::new(),
            Kind::Mark { stop: true } => stops.push((hit.range.start, hit.bounds.left())),
            Kind::Words(layout, text, map) => {
                return word_rows(layout, text, map, &hit.range).collect();
            }
            Kind::Row(row, _) => {
                let cells = self.editable.borrow();
                for cell in cells.iter().filter(|cell| cell.line == row.start) {
                    if cell.words.is_empty() {
                        stops.push((cell.start, cell.bounds.left() + XS));
                    } else {
                        let rows = word_rows(&cell.layout, &cell.words, &cell.map, row);
                        stops.extend(rows.flat_map(|row| row.stops));
                    }
                }
                if stops.is_empty() {
                    stops.push((row.start, hit.bounds.left()));
                }
            }
        }
        let (top, bottom) = (hit.bounds.top(), hit.bounds.bottom());
        vec![DrawnRow { top, bottom, stops }]
    }

    pub fn row_beside(&self, edge: Pixels, down: bool, skip: Range<usize>) -> Option<DrawnRow> {
        let past = |row: &DrawnRow| match down {
            true => f32::from(row.top - edge),
            false => f32::from(edge - row.bottom),
        };
        let open = |hit: &Hit| {
            !skip.is_empty() && skip.start <= hit.range.start && hit.range.end <= skip.end
        };
        let hits = self.hits.borrow();
        let outside = hits.iter().filter(|hit| !open(hit));
        let mut rows: Vec<DrawnRow> = outside.flat_map(|hit| self.rows(hit)).collect();
        rows.retain(|row| past(row) >= -0.5);
        let near = rows.iter().map(past).min_by(f32::total_cmp)?;
        // An item's mark and its words are one row.
        let beside = rows.into_iter().filter(|row| past(row) <= near + 0.5);
        let mut row = beside.reduce(|mut row, other| {
            row.top = row.top.min(other.top);
            row.bottom = row.bottom.max(other.bottom);
            row.stops.extend(other.stops);
            row
        })?;
        row.stops.sort_by_key(|stop| (stop.1, stop.0));
        row.stops.dedup_by_key(|stop| stop.0);
        Some(row)
    }

    pub fn source_at(&self, position: Point<Pixels>) -> Pressed {
        let control = self.control.replace(false);
        let ignored = self.ignored.borrow();
        if ignored.iter().any(|bounds| bounds.contains(&position)) {
            return Pressed::Field;
        }
        if control {
            return Pressed::Control;
        }
        let at = self.source_at_point(position);
        at.map_or(Pressed::Control, Pressed::Words)
    }

    pub fn source_at_point(&self, position: Point<Pixels>) -> Option<usize> {
        if let Some(placement) = self.placement.borrow().as_ref() {
            let y = position
                .y
                .min(placement.bottom - px(0.5))
                .max(placement.top);
            if !placement.built.iter().any(|row| row.contains(&y)) {
                return None;
            }
        }
        let hits = self.hits.borrow();
        let mut above: Option<&Hit> = None;
        for hit in hits.iter().filter(|hit| hit.bounds.top() <= position.y) {
            if position.y >= hit.bounds.bottom() {
                if above.is_none_or(|above| above.bounds.bottom() <= hit.bounds.bottom()) {
                    above = Some(hit);
                }
                continue;
            }
            match &hit.kind {
                Kind::Words(layout, text, map) => {
                    let (shown, left) = Line::closest(layout, text, position);
                    let at = map.at(shown, left).unwrap_or(hit.range.start);
                    return Some(at.clamp(hit.range.start, hit.range.end));
                }
                Kind::Row(row, _) => return Some(row.start),
                Kind::Mark { .. } => {}
            }
        }
        let first = hits.iter().map(|hit| hit.range.start).min();
        above.map(|hit| hit.range.end).or(first).or(Some(0))
    }

    /// The place for a caret. In a table row that has no editor, it is in the nearest cell.
    pub fn caret_at(&self, position: Point<Pixels>) -> Option<usize> {
        let at = self.source_at_point(position)?;
        Some(self.in_read_only_row(at, position).unwrap_or(at))
    }

    fn in_read_only_row(&self, line: usize, position: Point<Pixels>) -> Option<usize> {
        let cells = self.read_only.borrow();
        let away = |cell: &&ReadCell| {
            let (left, right) = (cell.visible.left(), cell.visible.right());
            f32::from((left - position.x).max(position.x - right).max(px(0.0)))
        };
        let shown = cells.iter().filter(|cell| cell.line == line);
        let shown = shown.filter(|cell| !cell.visible.is_empty());
        let cell = shown.min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let (byte, left) = Line::closest(&cell.layout, &cell.words, position);
        cell.map.at(byte, left).or(cell.caret)
    }

    /// Whether the press that ends now was on a control in the words, such as a link.
    pub fn took_press(&self) -> bool {
        self.control.replace(false)
    }

    /// The letters of `range` in the one drawn cell that holds it.
    fn cell_letters(&self, range: &Range<usize>) -> Option<Vec<Bounds<Pixels>>> {
        let cells = self.editable.borrow();
        let hit = cells.iter().find(|hit| {
            let end = hit.map.at(hit.words.len(), true).unwrap_or(hit.start);
            hit.start <= range.start && range.end <= end
        })?;
        let (lines, shown) = (Line::of(&hit.layout), hit.map.shown_span(range));
        let parts = Line::parts(&lines, &shown).map(|part| part.intersect(&hit.visible));
        Some(parts.filter(|part| !part.is_empty()).collect())
    }

    pub fn tint(
        &self,
        source: &str,
        range: &Range<usize>,
        kind: Tint,
        window: &Window,
    ) -> Vec<Bounds<Pixels>> {
        if let Some(letters) = self.cell_letters(range) {
            return letters;
        }
        let space = matches!(kind, Tint::Selection)
            .then(|| kit::measure::width(window, Type::Prose, " ").max(px(3.0)));
        let meets = |bytes: Range<usize>| bytes.start < range.end && range.start < bytes.end;
        let line_break = |line: &Range<usize>| {
            let last = line.end.checked_sub(1).filter(|last| *last >= line.start)?;
            (source.as_bytes().get(last) == Some(&b'\n')).then_some(last)
        };
        let mut boxes = Vec::new();
        let hits = self.hits.borrow();
        for hit in hits.iter().filter(|hit| meets(hit.range.clone())) {
            match &hit.kind {
                Kind::Words(layout, _, map) => {
                    let span = map.shown_span(range);
                    for line in Line::of(layout) {
                        let mut tint = line.part(&span);
                        if let Some(space) = space
                            && !line.wraps
                        {
                            let end = map.at(line.bytes.end, true).unwrap_or(hit.range.start);
                            let rest = end.clamp(hit.range.start, hit.range.end)..hit.range.end;
                            let ends = source.get(rest.clone()).and_then(|rest| rest.find('\n'));
                            if ends.is_some_and(|at| range.contains(&(rest.start + at))) {
                                let end = line.x(line.bytes.end);
                                let left = tint.map_or(end, |tint| tint.left());
                                let size = size(end + space - left, line.height);
                                tint = Some(Bounds::new(point(left, line.top), size));
                            }
                        }
                        boxes.extend(tint);
                    }
                }
                Kind::Row(row, Look::Blank) => {
                    if let Some(space) = space
                        && line_break(row).is_some_and(|at| range.contains(&at))
                    {
                        let cell = size(space, hit.bounds.size.height);
                        boxes.push(Bounds::new(hit.bounds.origin, cell));
                    }
                }
                Kind::Row(row, look) => {
                    let bounds = match look {
                        Look::Table(visible) => *visible,
                        _ => hit.bounds,
                    };
                    let end = line_break(row).unwrap_or(row.end);
                    if meets(row.start..end) && !bounds.is_empty() {
                        boxes.push(bounds);
                    }
                }
                Kind::Mark { .. } if range.contains(&hit.range.start) => boxes.push(hit.bounds),
                Kind::Mark { .. } => {}
            }
        }
        boxes
    }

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
        let hits = self.hits.borrow();
        for hit in hits.iter().filter(|hit| hit.bounds.intersects(&clip)) {
            let mut lines = None;
            for at in of_block(hit.block) {
                match (&found[at].place, &hit.kind) {
                    (Place::Words(shown), Kind::Words(layout, ..)) => {
                        let lines = lines.get_or_insert_with(|| Line::of(layout));
                        Line::parts(lines, shown).for_each(|part| each(at, part));
                    }
                    (Place::Whole, Kind::Row(..)) => each(at, hit.bounds),
                    _ => {}
                }
            }
        }
        for ((block, row, position), bounds) in self.cells.borrow().iter() {
            let (row, position) = (*row, *position);
            let place = Place::Cell { row, position };
            for at in of_block(*block).filter(|at| found[*at].place == place) {
                each(at, *bounds);
            }
        }
    }

    pub fn spelling(
        &self,
        draw: &super::Draw,
        marks: &spelling::Marks,
        window: &mut Window,
        cx: &mut App,
    ) {
        let note = &draw.doc.source;
        for hit in self.hits.borrow().iter() {
            let Kind::Words(layout, text, map) = &hit.kind else {
                continue;
            };
            let Block::Paragraph(paragraph) = &draw.blocks[hit.block] else {
                continue;
            };
            let looks = &paragraph.words.looks;
            let skip = |word: &Range<usize>| {
                let at = looks.partition_point(|(range, _)| range.end <= word.start);
                spelling::skipped(&map.skip_spelling, word)
                    || looks
                        .get(at)
                        .is_some_and(|(_, look)| look.icon || look.role == Type::Mono)
            };
            let draw = |word, bounds, window: &mut Window| {
                marks.draw(bounds, exact_source(map, text, word, note), None, window);
            };
            misspelled(layout, text, hit.bounds, skip, window, cx, draw);
        }
        for hit in self.editable.borrow().iter() {
            let skip = |word: &Range<usize>| spelling::skipped(&hit.map.skip_spelling, word);
            let (layout, text) = (&hit.layout, &hit.words);
            let draw = |word, bounds, window: &mut Window| {
                let source = exact_source(&hit.map, text, word, note);
                marks.draw(bounds, source, Some(hit.cell), window);
            };
            misspelled(layout, text, hit.visible, skip, window, cx, draw);
        }
    }
}

fn exact_source(map: &Map, words: &str, shown: Range<usize>, source: &str) -> Option<Range<usize>> {
    let bytes = map.at(shown.start, false)?..map.at(shown.end, true)?;
    (source.get(bytes.clone())? == words.get(shown)?).then_some(bytes)
}

pub(super) fn misspelled(
    layout: &TextLayout,
    text: &str,
    clip: Bounds<Pixels>,
    skip: impl Fn(&Range<usize>) -> bool,
    window: &mut Window,
    cx: &mut App,
    mut draw: impl FnMut(Range<usize>, Bounds<Pixels>, &mut Window),
) {
    let clip = clip
        .intersect(&window.content_mask().bounds)
        .intersect(&layout.bounds());
    if clip.is_empty() {
        return;
    }
    let mut lines = Line::of(layout);
    lines.retain(|line| line.top < clip.bottom() && line.bottom() > clip.top());
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return;
    };
    let words = spelling::check(text, first.bytes.start..last.bytes.end, skip, window, cx);
    for word in words {
        for part in lines.iter().filter_map(|line| line.part(&word)) {
            draw(word.clone(), part.intersect(&clip), window);
        }
    }
}

pub(super) fn control<E: InteractiveElement>(element: E, presses: Option<&Rc<Presses>>) -> E {
    let Some(presses) = presses.cloned() else {
        return element;
    };
    let released = presses.clone();
    let element = element.capture_any_mouse_down(move |event, _, _| {
        if event.button == gpui::MouseButton::Left {
            presses.control.set(true);
        }
    });
    // A frame between the press and the release has new presses.
    element.capture_any_mouse_up(move |event, _, _| {
        if event.button == gpui::MouseButton::Left {
            released.control.set(true);
        }
    })
}
