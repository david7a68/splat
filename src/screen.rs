//! The DM screen's data: tiles of tabs on named grids of 12 columns.
#[path = "screen/file.rs"]
mod file;
#[path = "screen/kind.rs"]
mod kind;
#[path = "screen/pins.rs"]
mod pins;
#[path = "screen/settings.rs"]
mod settings;
#[path = "screen/store.rs"]
mod store;
#[cfg(test)]
#[path = "screen/tests.rs"]
mod tests;

pub use crate::design::resolved;
pub use file::{STARTER_ROWS, Screen};
pub use kind::{ENTRY, Kind, QUICK_FULL, QUICK_MOST, Section, Spec, Target, Why};
pub use pins::{Found, Pin, resolve, resolve_at};
use serde_json::{Map, Value};
pub use settings::{Kept, RowHeight};
use std::ops::Range;
#[cfg(feature = "test-support")]
pub use store::ASKS_FOR_ITS_WAKE;
pub use store::{
    By, DmScreen, FILE, Follow, New, Selection, ShownGrid, TabKey, TileKey, Turned, Unreadable,
    View,
};

pub const MIN_GRID_WIDTH: f32 = 720.0;
/// Between two tiles.
pub const GAP: f32 = 16.0;
pub const COLUMNS: u16 = 12;
const LAST_ROW: u32 = 9_999;
const MOST_ROWS: u32 = 99;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub cols: u16,
    pub rows: u32,
}

impl Span {
    pub fn max(self, other: Self) -> Self {
        Self {
            cols: self.cols.max(other.cols),
            rows: self.rows.max(other.rows),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub col: u16,
    pub row: u32,
    pub span: Span,
}

impl Place {
    pub fn new(col: u16, row: u32, span: Span) -> Option<Self> {
        let inside = (1..=COLUMNS).contains(&span.cols)
            && col <= COLUMNS - span.cols
            && (1..=MOST_ROWS).contains(&span.rows)
            && row <= LAST_ROW;
        inside.then_some(Self { col, row, span })
    }

    pub fn inside(col: i64, row: i64, cols: i64, rows: i64, least: Span) -> Self {
        let cols = cols.clamp(i64::from(least.cols.max(1)), i64::from(COLUMNS)) as u16;
        let rows = rows.clamp(i64::from(least.rows.max(1)), i64::from(MOST_ROWS)) as u32;
        Self {
            col: col.clamp(0, i64::from(COLUMNS - cols)) as u16,
            row: row.clamp(0, i64::from(LAST_ROW)) as u32,
            span: Span { cols, rows },
        }
    }

    pub fn end_row(self) -> u32 {
        self.row + self.span.rows
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.col < other.col + other.span.cols
            && other.col < self.col + self.span.cols
            && self.row < other.end_row()
            && other.row < self.end_row()
    }

    pub fn holds(self, least: Span) -> bool {
        self.span.cols >= least.cols && self.span.rows >= least.rows
    }

    /// The rows of the place, or its columns.
    fn cells(self, rows: bool) -> Range<u32> {
        match rows {
            true => self.row..self.end_row(),
            false => self.col.into()..u32::from(self.col + self.span.cols),
        }
    }

    fn with_cells(self, rows: bool, to: Range<u32>) -> Option<Self> {
        let Self {
            mut col,
            mut row,
            mut span,
        } = self;
        let count = to.end.checked_sub(to.start)?;
        if rows {
            (row, span.rows) = (to.start, count);
        } else {
            col = u16::try_from(to.start).ok()?;
            span.cols = u16::try_from(count).ok()?;
        }
        Self::new(col, row, span)
    }
}

/// The line where tiles meet. When it moves, the tiles at one side get what the others give.
#[derive(Clone, Debug, PartialEq)]
pub struct Seam {
    /// The line goes across, between two rows. Else it goes down, between two columns.
    pub across: bool,
    pub at: u32,
    /// The cells beside the line.
    pub along: Range<u32>,
    before: Vec<String>,
    after: Vec<String>,
}

impl Seam {
    pub fn tiles(&self) -> impl Iterator<Item = &String> {
        self.before.iter().chain(&self.after)
    }

    /// The line at the right edge of a tile, or at its lower edge.
    pub fn ends(&self, tile: &str, across: bool) -> bool {
        self.across == across && self.before.iter().any(|id| id == tile)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: String,
    pub kind: Kind,
    /// Fields that this Splat does not know, here and below: every write keeps them.
    extra: Map<String, Value>,
}

impl Tab {
    pub fn new(id: impl Into<String>, kind: Kind) -> Self {
        Self {
            id: id.into(),
            kind,
            extra: Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub id: String,
    pub place: Place,
    pub tabs: Vec<Tab>,
    extra: Map<String, Value>,
}

const STRIP: Span = Span { cols: 3, rows: 2 };

impl Tile {
    pub const EMPTY_TITLE: &str = "Empty tile";
    pub const EMPTY_ABOUT: &str = "A tile with no tabs. Use Add tab to fill it.";

    pub fn new(id: impl Into<String>, place: Place, tabs: Vec<Tab>) -> Self {
        Self {
            id: id.into(),
            place,
            tabs,
            extra: Map::new(),
        }
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn selected(&self, preferred: Option<&str>) -> Option<&Tab> {
        preferred
            .and_then(|id| self.tab(id))
            .or_else(|| self.tabs.first())
    }

    pub fn has_lookup(&self) -> bool {
        self.tabs.iter().any(|tab| tab.kind == Kind::Lookup)
    }

    pub fn entry(&self, index: &crate::lookup::ContentIndex, entry: Found) -> Option<&Tab> {
        self.tabs.iter().find(|tab| {
            matches!(&tab.kind, Kind::Entry(pin) if matches!(pin.entry.resolve(index),
                resolved::Resolved::One(held) if held.id() == entry.id()))
        })
    }

    pub fn title(&self) -> String {
        match &self.tabs[..] {
            [] => Self::EMPTY_TITLE.to_owned(),
            [_, _, ..] if self.tabs.iter().all(|t| matches!(t.kind, Kind::Entry(_))) => {
                "Entries".to_owned()
            }
            [first, ..] => first.kind.title(),
        }
    }

    pub fn least(&self) -> Span {
        let start = match self.tabs.len() {
            0 | 1 => Span { cols: 1, rows: 1 },
            _ => STRIP,
        };
        let spans = self.tabs.iter().map(|tab| tab.kind.spec().least);
        spans.fold(start, Span::max)
    }

    pub fn least_with(&self, body: Span) -> Span {
        let least = self.least().max(body);
        if self.tabs.is_empty() {
            least
        } else {
            least.max(STRIP)
        }
    }

    pub fn fits(&self, place: Place) -> bool {
        place.holds(self.least())
    }
}

pub fn new_id() -> String {
    crate::hermetic::new_uuid().to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub id: String,
    pub name: String,
    pub tiles: Vec<Tile>,
    extra: Map<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clash {
    SameId,
    Taken,
    UnderLeast,
    SecondLookup,
}

impl Grid {
    /// The tiles count by their ids. Their order in the file says nothing.
    fn same_as(&self, other: &Self) -> bool {
        let mut tiles = self.tiles.iter();
        (&self.id, &self.name, &self.extra) == (&other.id, &other.name, &other.extra)
            && self.tiles.len() == other.tiles.len()
            && tiles.all(|tile| other.tile(&tile.id) == Some(tile))
    }

    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            tiles: Vec::new(),
            extra: Map::new(),
        }
    }

    pub fn tile(&self, id: &str) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.id == id)
    }

    pub fn reading_order(&self) -> Vec<&Tile> {
        let mut tiles: Vec<&Tile> = self.tiles.iter().collect();
        tiles.sort_by_key(|tile| (tile.place.row, tile.place.col));
        tiles
    }

    /// Whether a tab of the kind of `kind` is on this grid, with any settings.
    pub fn has(&self, kind: &Kind) -> bool {
        let kind = std::mem::discriminant(kind);
        let mut tabs = self.tiles.iter().flat_map(|tile| &tile.tabs);
        tabs.any(|tab| std::mem::discriminant(&tab.kind) == kind)
    }

    fn clash(&self, at: usize) -> Option<Clash> {
        let tile = &self.tiles[at];
        let before = &self.tiles[..at];
        let lookups = |tile: &Tile| tile.tabs.iter().filter(|t| t.kind == Kind::Lookup).count();
        if before.iter().any(|other| other.id == tile.id) {
            Some(Clash::SameId)
        } else if before.iter().any(|other| other.place.overlaps(tile.place)) {
            Some(Clash::Taken)
        } else if !tile.fits(tile.place) {
            Some(Clash::UnderLeast)
        } else if lookups(tile) > 0 && lookups(tile) + before.iter().map(lookups).sum::<usize>() > 1
        {
            Some(Clash::SecondLookup)
        } else {
            None
        }
    }

    pub fn is_free(&self, place: Place, except: Option<&str>) -> bool {
        let mut others = self.tiles.iter().filter(|tile| Some(&*tile.id) != except);
        others.all(|tile| !tile.place.overlaps(place))
    }

    /// `place` when it is free, else the first free place of its size.
    fn room_for(&self, place: Place) -> Place {
        let rows = 0..=self.end_row();
        let mut places = rows.flat_map(|row| {
            let cols = 0..=COLUMNS - place.span.cols;
            cols.map(move |col| Place { col, row, ..place })
        });
        let free = |place: &Place| self.is_free(*place, None);
        let same = Some(place).filter(free);
        same.or_else(|| places.find(free)).unwrap_or(place)
    }

    pub fn end_row(&self) -> u32 {
        let ends = self.tiles.iter().map(|tile| tile.place.end_row());
        ends.max().unwrap_or(0)
    }

    pub fn seams(&self) -> Vec<Seam> {
        let mut seams: Vec<Seam> = Vec::new();
        for across in [false, true] {
            for tile in &self.tiles {
                if !seams.iter().any(|seam| seam.ends(&tile.id, across)) {
                    seams.extend(self.seam(tile, across));
                }
            }
        }
        seams
    }

    /// The line at the end of `tile`, with each tile that must change with it.
    fn seam(&self, tile: &Tile, across: bool) -> Option<Seam> {
        let at = tile.place.cells(across).end;
        let beside = |side: &[&Tile], tile: &Tile| {
            let cells = tile.place.cells(!across);
            side.iter().any(|other| {
                let other = other.place.cells(!across);
                cells.start < other.end && other.start < cells.end
            })
        };
        let (mut before, mut after) = (vec![tile], Vec::new());
        loop {
            let count = before.len() + after.len();
            let starts = self.tiles.iter();
            let starts = starts.filter(|tile| tile.place.cells(across).start == at);
            after = starts.filter(|tile| beside(&before, tile)).collect();
            let ends = self.tiles.iter();
            let ends = ends.filter(|tile| tile.place.cells(across).end == at);
            before = ends
                .filter(|other| other.id == tile.id || beside(&after, other))
                .collect();
            if before.len() + after.len() == count {
                break;
            }
        }
        let cells = || before.iter().chain(&after).map(|t| t.place.cells(!across));
        let along = cells().map(|c| c.start).min()?..cells().map(|c| c.end).max()?;
        let ids = |tiles: &[&Tile]| tiles.iter().map(|tile| tile.id.clone()).collect();
        (!after.is_empty()).then(|| Seam {
            across,
            at,
            along,
            before: ids(&before),
            after: ids(&after),
        })
    }

    /// The new places when the line goes to `to`, or as far as each tile keeps its least size and
    /// takes no cell of another. Empty when the line cannot move.
    pub fn slide(&self, seam: &Seam, to: u32) -> Vec<(String, Place)> {
        let mut places = Vec::new();
        let mut at = seam.at;
        while at != to {
            at = if to > at { at + 1 } else { at - 1 };
            match self.slid(seam, at) {
                Some(next) => places = next,
                None => break,
            }
        }
        places
    }

    fn slid(&self, seam: &Seam, at: u32) -> Option<Vec<(String, Place)>> {
        let mut places = Vec::with_capacity(seam.before.len() + seam.after.len());
        for (ids, before) in [(&seam.before, true), (&seam.after, false)] {
            for id in ids {
                let tile = self.tile(id)?;
                let cells = tile.place.cells(seam.across);
                let cells = match before {
                    true => cells.start..at,
                    false => at..cells.end,
                };
                let place = tile.place.with_cells(seam.across, cells)?;
                if !tile.fits(place) {
                    return None;
                }
                places.push((id.clone(), place));
            }
        }
        let moves = |tile: &Tile| places.iter().any(|(id, _)| *id == tile.id);
        let mut others = self.tiles.iter().filter(|tile| !moves(tile));
        let clear = others.all(|other| {
            let mut places = places.iter();
            places.all(|(_, place)| !place.overlaps(other.place))
        });
        clear.then_some(places)
    }

    /// The largest place, up to the usual size, that has the cell in it and starts nearest to it.
    pub fn place_at(&self, (col, row): (u16, u32), spec: Spec) -> Option<Place> {
        let Spec { least, default, .. } = spec;
        let mut best = None;
        for cols in least.cols..=default.cols {
            for rows in least.rows..=default.rows {
                for (left, up) in (0..cols).flat_map(|left| (0..rows).map(move |up| (left, up))) {
                    let Some((col, row)) = col.checked_sub(left).zip(row.checked_sub(up)) else {
                        continue;
                    };
                    let place = Place::new(col, row, Span { cols, rows });
                    let Some(place) = place.filter(|place| self.is_free(*place, None)) else {
                        continue;
                    };
                    let size = u32::from(cols) * rows;
                    let score = (size, std::cmp::Reverse(u32::from(left) + up));
                    if best.is_none_or(|(least, _)| score > least) {
                        best = Some((score, place));
                    }
                }
            }
        }
        best.map(|(_, place)| place)
    }

    pub fn reach(&self, tile: &Tile, cols: i64, rows: i64) -> Place {
        let Place { col, row, .. } = tile.place;
        let least = tile.least();
        let most = Place::inside(col.into(), row.into(), cols, rows, least).span;
        let mut best: Option<Place> = None;
        for cols in (least.cols..=most.cols.min(COLUMNS - col)).rev() {
            let tallest = (least.rows..=most.rows).rev().find_map(|rows| {
                Place::new(col, row, Span { cols, rows })
                    .filter(|place| self.is_free(*place, Some(&tile.id)))
            });
            let cells = |place: Place| u32::from(place.span.cols) * place.span.rows;
            if let Some(place) = tallest
                && best.is_none_or(|best| cells(place) > cells(best))
            {
                best = Some(place);
            }
        }
        best.unwrap_or(tile.place)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub fn lay<T>(tiles: Vec<(T, Place)>, width: f32, row_height: f32) -> (Vec<(T, Rect)>, f32) {
    let column = column_width(width);
    let laid: Vec<_> = tiles
        .into_iter()
        .map(|(name, place)| (name, place_rect(place, column, row_height)))
        .collect();
    let bottom = laid.iter().map(|(_, rect)| rect.y + rect.height);
    let bottom = bottom.fold(0.0, f32::max);
    (laid, bottom)
}

pub fn column_width(width: f32) -> f32 {
    ((width.max(MIN_GRID_WIDTH) - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32).max(0.0)
}

pub fn place_rect(place: Place, column: f32, row_height: f32) -> Rect {
    let Span { cols, rows } = place.span;
    Rect {
        x: place.col as f32 * (column + GAP),
        y: place.row as f32 * (row_height + GAP),
        width: cols as f32 * column + (cols - 1) as f32 * GAP,
        height: rows as f32 * row_height + (rows - 1) as f32 * GAP,
    }
}

pub fn cell_at(x: f32, y: f32, column: f32, row_height: f32) -> (u16, u32) {
    let col = (x / (column + GAP)).floor();
    let row = (y / (row_height + GAP)).floor().max(0.0);
    (col.clamp(0.0, (COLUMNS - 1) as f32) as u16, row as u32)
}
