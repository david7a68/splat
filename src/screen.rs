//! The DM screen's data: tiles of tabs on named grids of 12 columns.
pub mod fight;
mod file;
mod kind;
mod pins;
mod settings;
mod store;

pub use file::{STARTER_ROWS, Screen};
pub use kind::{ENTRY, ENTRY_LEAST, Kind, QUICK_FULL, QUICK_MOST, Section, Target, Title, Why};
pub use pins::{Found, Pin, resolve, resolve_at};
use serde_json::{Map, Value};
pub use settings::{Kept, RowHeight};
pub use splat_sessions_ui::resolved;
#[cfg(test)]
pub(crate) use store::ASKS_FOR_ITS_WAKE;
pub(crate) use store::Follow;
pub use store::{DmScreen, FILE, Selection, ShownGrid, TabKey, TileKey, Unreadable, View};

/// Below this width the page scrolls the grid sideways.
pub const MIN_GRID_WIDTH: f32 = 720.0;
pub const COLUMNS: u16 = 12;
const LAST_ROW: u32 = 9_999;
const MOST_ROWS: u32 = 99;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub cols: u16,
    pub rows: u32,
}

impl Span {
    fn max(self, other: Self) -> Self {
        Self {
            cols: self.cols.max(other.cols),
            rows: self.rows.max(other.rows),
        }
    }
}

/// Whole cells inside the 12 columns.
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

    /// The nearest place inside the columns, of at least `least`.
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

    fn holds(self, least: Span) -> bool {
        self.span.cols >= least.cols && self.span.rows >= least.rows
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

/// The least span of a tile that shows its tabs' names.
const STRIP: Span = Span { cols: 3, rows: 2 };

impl Tile {
    /// The id of the tab in a new tile.
    pub const FIRST_TAB: &str = "view";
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

    /// A new tile with one tab, or with none.
    pub fn of(place: Place, kind: Option<Kind>) -> Self {
        let tabs = kind.map(|kind| Tab::new(Self::FIRST_TAB, kind));
        Self::new(new_id(), place, tabs.into_iter().collect())
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    /// The tab shown: the one chosen on this computer while it is there, else the first.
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

    pub fn title(&self) -> Title {
        match &self.tabs[..] {
            [] => Title::Kind(Self::EMPTY_TITLE.to_owned()),
            [_, _, ..] if self.tabs.iter().all(|t| matches!(t.kind, Kind::Entry(_))) => {
                Title::Kind("Entries".to_owned())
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

    /// The least span with one more tab.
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

fn new_id() -> String {
    crate::hermetic::new_uuid().to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub id: String,
    pub name: String,
    pub tiles: Vec<Tile>,
    extra: Map<String, Value>,
}

/// Why a tile cannot be on its grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clash {
    SameId,
    Taken,
    UnderLeast,
    SecondLookup,
}

impl Grid {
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

    pub fn has_lookup(&self) -> bool {
        self.tiles.iter().any(Tile::has_lookup)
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

    pub fn end_row(&self) -> u32 {
        let ends = self.tiles.iter().map(|tile| tile.place.end_row());
        ends.max().unwrap_or(0)
    }

    /// The first free place in reading order.
    pub fn first_free(&self, span: Span) -> Place {
        let last = self.end_row();
        (0..=last)
            .flat_map(|row| (0..COLUMNS).map(move |col| (row, col)))
            .filter_map(|(row, col)| Place::new(col, row, span))
            .find(|place| self.is_free(*place, None))
            .unwrap_or_else(|| Place::inside(0, last.into(), span.cols.into(), span.rows.into(), span))
    }

    /// The place a tile gets when the DM wants it `cols` by `rows` from its first cell: a tile
    /// in the way stops it, at the free span with the most cells.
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

/// A tile's box on the page, in pixels from the grid's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The boxes of the tiles, in their order, and the height down to the last row.
pub fn lay<T>(
    tiles: Vec<(T, Place)>,
    width: f32,
    row_height: f32,
    gap: f32,
) -> (Vec<(T, Rect)>, f32) {
    let column = column_width(width, gap);
    let laid: Vec<_> = tiles
        .into_iter()
        .map(|(name, place)| (name, place_rect(place, column, row_height, gap)))
        .collect();
    let bottom = laid.iter().map(|(_, rect)| rect.y + rect.height);
    let bottom = bottom.fold(0.0, f32::max);
    (laid, bottom)
}

pub fn column_width(width: f32, gap: f32) -> f32 {
    ((width.max(MIN_GRID_WIDTH) - gap * (COLUMNS - 1) as f32) / COLUMNS as f32).max(0.0)
}

pub fn place_rect(place: Place, column: f32, row_height: f32, gap: f32) -> Rect {
    let Span { cols, rows } = place.span;
    Rect {
        x: place.col as f32 * (column + gap),
        y: place.row as f32 * (row_height + gap),
        width: cols as f32 * column + (cols - 1) as f32 * gap,
        height: rows as f32 * row_height + (rows - 1) as f32 * gap,
    }
}

/// The column and row under a point of the grid.
pub fn cell_at(x: f32, y: f32, column: f32, row_height: f32, gap: f32) -> (u16, u32) {
    let col = (x / (column + gap)).floor();
    let row = (y / (row_height + gap)).floor().max(0.0);
    (col.clamp(0.0, (COLUMNS - 1) as f32) as u16, row as u32)
}

#[cfg(test)]
mod tests;
