//! Places, tiles and grids. A [`Place`] is whole cells inside the 12 columns; a [`Grid`]'s tiles
//! change only through [`Grid::apply`], so "no two tiles of a grid share a cell" is checked in
//! one place.
use super::{Kind, TabId, Tabs, Title};

/// The grid's columns. A place is always inside them.
pub const COLUMNS: u16 = 12;

/// The lowest first row a place may have: a file's place below it is brought up to it.
const LAST_ROW: u32 = 9_999;
/// The most rows one tile may span.
const MOST_ROWS: u32 = 99;

/// A span of whole cells: columns across, rows down. Never empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub cols: u16,
    pub rows: u32,
}

/// A tile's place: its first column and row and its span (`screen::Place`). Only
/// [`Place::new`] and [`Place::inside`] make one, so a place never reaches past column 12 and
/// never spans nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    col: u16,
    row: u32,
    span: Span,
}

impl Place {
    /// The place at column `col` and row `row` (from 0) spanning `span`, or `None` when it would
    /// not be inside the 12 columns or spans nothing.
    pub fn new(col: u16, row: u32, span: Span) -> Option<Self> {
        let inside = span.cols >= 1
            && span.rows >= 1
            && col.checked_add(span.cols).is_some_and(|end| end <= COLUMNS)
            && span.rows <= MOST_ROWS
            && row <= LAST_ROW;
        inside.then_some(Self { col, row, span })
    }

    /// A file's place, brought inside the 12 columns and up to `least` (the lenient load): a span
    /// wider than the grid is cut to it, a column past the edge moves left, a span under the
    /// kind's least grows to it.
    pub fn inside(col: i64, row: i64, cols: i64, rows: i64, least: Span) -> Self {
        let cols = cols.clamp(i64::from(least.cols.max(1)), i64::from(COLUMNS)) as u16;
        let rows = rows.clamp(i64::from(least.rows.max(1)), i64::from(MOST_ROWS)) as u32;
        let col = col.clamp(0, i64::from(COLUMNS - cols)) as u16;
        let row = row.clamp(0, i64::from(LAST_ROW)) as u32;
        Self {
            col,
            row,
            span: Span { cols, rows },
        }
    }

    pub fn col(self) -> u16 {
        self.col
    }

    pub fn row(self) -> u32 {
        self.row
    }

    pub fn span(self) -> Span {
        self.span
    }

    /// The row after its last.
    pub fn end_row(self) -> u32 {
        self.row + self.span.rows
    }

    /// Whether it shares a cell with `other`.
    pub fn overlaps(self, other: Self) -> bool {
        self.col < other.col + other.span.cols
            && other.col < self.col + self.span.cols
            && self.row < other.end_row()
            && other.row < self.end_row()
    }

    /// The same columns and span, from row `row`.
    fn at_row(self, row: u32) -> Self {
        Self { row, ..self }
    }
}

/// A grid's id in the file: the grid shown is kept by it (UI state).
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct GridId(pub String);

/// A tile's id in the file: its keyboard focus and scroll place are kept by it.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct TileId(pub String);

/// One tile: its id, its place, what it shows, and the fields of it that this Splat does not
/// know (a newer Splat wrote them), kept through every write. What the file said for it, word
/// for word, is the DM screen's (`file::FileSaid`), not the tile's.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub id: TileId,
    pub place: Place,
    tabs: Tabs,
    pub(super) extra: serde_json::Map<String, serde_json::Value>,
}

impl Tile {
    pub const EMPTY_TITLE: &str = "Empty tile";
    /// What `Add tile` says an empty tile is.
    pub const EMPTY_ABOUT: &str = "A tile with no tabs. Use Add tab to fill it.";

    /// A new tile, with no fields this Splat does not know.
    pub fn new(id: TileId, place: Place, kind: Kind) -> Self {
        Self::with_tabs(id, place, Tabs::single(kind), serde_json::Map::new())
    }

    pub fn empty(id: TileId, place: Place) -> Self {
        Self::with_tabs(id, place, Tabs::default(), serde_json::Map::new())
    }

    pub(super) fn with_tabs(
        id: TileId,
        place: Place,
        tabs: Tabs,
        extra: serde_json::Map<String, serde_json::Value>,
    ) -> Self {
        Self {
            id,
            place,
            tabs,
            extra,
        }
    }

    pub fn fits(&self, place: Place) -> bool {
        Grid::check_least(self.tabs.least(), place).is_ok()
    }

    pub fn tabs(&self) -> &Tabs {
        &self.tabs
    }

    pub(super) fn reading_position(&self) -> (u32, u16) {
        (self.place.row(), self.place.col())
    }

    pub fn title(&self) -> Title {
        match self.tabs.as_slice() {
            [] => Title::Kind(Self::EMPTY_TITLE.to_owned()),
            [one] => one.kind().title(),
            tabs if tabs.iter().all(|tab| matches!(tab.kind(), Kind::Entry(_))) => {
                Title::Kind("Entries".to_owned())
            }
            [first, ..] => first.kind().title(),
        }
    }
}

/// One change of a grid's tiles. [`Grid::apply`] makes each, or refuses it and changes nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A new tile at its place.
    Add(Tile),
    Swap(TileId, TileId),
    /// A tile to another place: a move, or a new span (a resize).
    Place {
        tile: TileId,
        to: Place,
    },
    /// A tile taken away.
    Remove(TileId),
}

/// Why [`Grid::apply`] changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another tile has a cell of the place.
    Taken,
    /// The span is under the kind's least.
    UnderLeast,
    /// No tile of the grid has that id.
    NoSuchTile,
    /// A tile of the grid already has that id.
    SameId,
    /// The grid has the Lookup tile already: it holds at most one.
    SecondLookup,
    SameEntry,
}

/// One named arrangement of tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub id: GridId,
    pub name: String,
    tiles: Vec<Tile>,
    /// The grid's fields that this Splat does not know, kept through every write.
    pub(super) extra: serde_json::Map<String, serde_json::Value>,
}

impl Grid {
    /// An empty grid.
    pub fn new(id: GridId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            tiles: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }

    /// Its tiles, in the order they were added.
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    /// On Undo's private copy, remove the affected tiles before replacing any of them.
    /// A swap thus frees both places at once. Add checks space and the one Lookup rule.
    pub(super) fn restore(
        &mut self,
        tiles: &[(TileId, Option<Tile>)],
        order: &std::collections::HashMap<TileId, usize>,
    ) -> Result<(), Refused> {
        for (id, _) in tiles {
            if self.tile(id).is_some() {
                self.apply(Change::Remove(id.clone()))?;
            }
        }
        for (_, tile) in tiles {
            if let Some(tile) = tile {
                self.apply(Change::Add(tile.clone()))?;
            }
        }
        self.tiles.sort_by_key(|tile| order[&tile.id]);
        Ok(())
    }

    /// Its tiles in reading order: by row, then by column. The keys (F6, Alt+1 to Alt+9) follow it.
    pub fn reading_order(&self) -> Vec<&Tile> {
        let mut tiles: Vec<&Tile> = self.tiles.iter().collect();
        tiles.sort_by_key(|tile| tile.reading_position());
        tiles
    }

    /// The tile with this id.
    pub fn tile(&self, id: &TileId) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.id == *id)
    }

    /// Whether it has the Lookup tile. Lookup is then drawn in it, and the side panel does not
    /// open while it is shown.
    pub fn has_lookup(&self) -> bool {
        self.tiles.iter().any(|tile| tile.tabs.has_lookup())
    }

    pub(super) fn edit_tabs<R>(
        &mut self,
        id: &TileId,
        edit: impl FnOnce(&mut Tabs) -> Result<R, super::Why>,
    ) -> Result<R, super::Why> {
        let at = self
            .tiles
            .iter()
            .position(|tile| &tile.id == id)
            .ok_or(super::Why::Grid(Refused::NoSuchTile))?;
        let mut tabs = self.tiles[at].tabs.clone();
        let result = edit(&mut tabs)?;
        if tabs.has_lookup()
            && self
                .tiles
                .iter()
                .enumerate()
                .any(|(other, tile)| other != at && tile.tabs.has_lookup())
        {
            return Err(super::Why::Grid(Refused::SecondLookup));
        }
        Self::check_least(tabs.least(), self.tiles[at].place).map_err(super::Why::Grid)?;
        self.tiles[at].tabs = tabs;
        Ok(result)
    }

    pub(super) fn add_tab(
        &mut self,
        id: &TileId,
        tab: TabId,
        kind: Kind,
    ) -> Result<TabId, super::Why> {
        self.edit_tabs(id, |tabs| {
            match &kind {
                Kind::Lookup if tabs.has_lookup() => {
                    return Err(super::Why::Grid(Refused::SecondLookup));
                }
                Kind::Entry(pin) if tabs.entry_ref_taken(pin, None) => {
                    return Err(super::Why::Grid(Refused::SameEntry));
                }
                _ => {}
            }
            Ok(tabs.push(tab, kind))
        })
    }

    /// Whether `place` has no cell of another tile than `except`.
    pub fn is_free(&self, place: Place, except: Option<&TileId>) -> bool {
        self.tiles
            .iter()
            .filter(|tile| Some(&tile.id) != except)
            .all(|tile| !tile.place.overlaps(place))
    }

    /// The first free place of `span` in reading order: the first row, then the first column,
    /// where every cell is free.
    pub fn first_free(&self, span: Span) -> Place {
        let cols = span.cols.clamp(1, COLUMNS);
        let span = Span { cols, ..span };
        let last = self
            .tiles
            .iter()
            .map(|tile| tile.place.end_row())
            .max()
            .unwrap_or(0);
        for row in 0..=last {
            for col in 0..=(COLUMNS - cols) {
                if let Some(place) = Place::new(col, row, span)
                    && self.is_free(place, None)
                {
                    return place;
                }
            }
        }
        // Under every tile: always free.
        Place::inside(
            0,
            i64::from(last),
            i64::from(cols),
            i64::from(span.rows),
            span,
        )
    }

    /// The place tile `id` reaches when the DM wants it `cols` by `rows` from its first cell (a
    /// resize): kept to the kind's least span and to the columns, and where another tile is in
    /// the way, it stops at that tile: the free span short of it with the most cells (then the
    /// most columns). `None` when the grid has no such tile. The resize's outline and its write
    /// both take this one answer.
    pub fn reach(&self, id: &TileId, cols: i64, rows: i64) -> Option<Place> {
        let tile = self.tile(id)?;
        let (col, row) = (tile.place.col(), tile.place.row());
        let least = tile.tabs.least();
        let least = Span {
            cols: least.cols.clamp(1, COLUMNS - col),
            rows: least.rows.max(1),
        };
        let cols = cols.clamp(i64::from(least.cols), i64::from(COLUMNS - col)) as u16;
        let rows = rows.clamp(i64::from(least.rows), i64::from(MOST_ROWS)) as u32;
        let free =
            |span: Span| Place::new(col, row, span).filter(|place| self.is_free(*place, Some(id)));
        // A free span holds only free spans, so for each width the tallest free one is found
        // by going down from the most rows wanted.
        let mut best: Option<Place> = None;
        for cols in (least.cols..=cols).rev() {
            let tallest = (least.rows..=rows)
                .rev()
                .find_map(|rows| free(Span { cols, rows }));
            if let Some(place) = tallest {
                let cells =
                    |place: Place| u64::from(place.span().cols) * u64::from(place.span().rows);
                if best.is_none_or(|best| cells(place) > cells(best)) {
                    best = Some(place);
                }
            }
        }
        Some(best.unwrap_or(tile.place))
    }

    /// The first free rows at `place`'s columns and span, from its own row down: where a tile
    /// that shares a cell with an earlier one goes on load.
    pub fn free_below(&self, place: Place) -> Place {
        let mut at = place;
        // Each step moves under one tile that is in the way, so it ends within the tiles' count.
        while let Some(blocking) = self
            .tiles
            .iter()
            .filter(|tile| tile.place.overlaps(at))
            .map(|tile| tile.place.end_row())
            .max()
        {
            at = at.at_row(blocking);
        }
        at
    }

    /// The one way a grid's tiles change: the change is made whole, or refused with nothing
    /// changed. A place must be free of every other tile and at least the kind's least span; a
    /// grid holds at most one Lookup tile.
    pub fn apply(&mut self, change: Change) -> Result<(), Refused> {
        match change {
            Change::Swap(a, b) => {
                let index = |id: &TileId| {
                    self.tiles
                        .iter()
                        .position(|tile| &tile.id == id)
                        .ok_or(Refused::NoSuchTile)
                };
                let (a, b) = (index(&a)?, index(&b)?);
                let (left, right) = (&self.tiles[a], &self.tiles[b]);
                if !left.fits(right.place) || !right.fits(left.place) {
                    return Err(Refused::UnderLeast);
                }
                let (first, second) = (left.place, right.place);
                self.tiles[a].place = second;
                self.tiles[b].place = first;
            }
            Change::Add(tile) => {
                if self.tile(&tile.id).is_some() {
                    return Err(Refused::SameId);
                }
                if tile.tabs.has_lookup() && self.has_lookup() {
                    return Err(Refused::SecondLookup);
                }
                Self::check_least(tile.tabs.least(), tile.place)?;
                if !self.is_free(tile.place, None) {
                    return Err(Refused::Taken);
                }
                self.tiles.push(tile);
            }
            Change::Place { tile, to } => {
                let at = self
                    .tiles
                    .iter()
                    .position(|t| t.id == tile)
                    .ok_or(Refused::NoSuchTile)?;
                Self::check_least(self.tiles[at].tabs.least(), to)?;
                if !self.is_free(to, Some(&tile)) {
                    return Err(Refused::Taken);
                }
                self.tiles[at].place = to;
            }
            Change::Remove(tile) => {
                let at = self
                    .tiles
                    .iter()
                    .position(|t| t.id == tile)
                    .ok_or(Refused::NoSuchTile)?;
                self.tiles.remove(at);
            }
        }
        Ok(())
    }

    fn check_least(least: Span, place: Place) -> Result<(), Refused> {
        if place.span().cols < least.cols || place.span().rows < least.rows {
            return Err(Refused::UnderLeast);
        }
        Ok(())
    }
}
