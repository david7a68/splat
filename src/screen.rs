//! The DM screen's plain data, with no GPUI (`docs/design-system.md`, The DM screen): tiles on
//! named grids of 12 columns, read from `DM screen.json` in the campaign's root.
//!
//! - [`Place`]: a tile's whole cells. A place cannot be outside the 12 columns once made.
//! - [`Grid`]: one arrangement. Its tiles change only through [`Grid::apply`], the one function
//!   that checks that no two tiles share a cell.
//! - [`Kind`]: what a tile shows. A new kind is one variant here and one module (its spec in
//!   [`Kind::spec`], its view in `gui::pages::screen::tiles`). A kind this Splat does not know,
//!   or has not built yet, keeps its JSON as it was ([`Unknown`]).
//! - [`file`]: the file's serde types, the lenient load and the built-in DM screen.
//! - [`Tabs`]: the ordered views of a tile. The selected tab is resolved from a local preference.
//! - [`Mode`]: Play or Arrange, one enum with one function for its moves.
//! - [`settings`]: the row height (this computer) and the grid shown (this window and campaign).
//! - [`DmScreen`]: the campaign's DM screen as Splat read it, following its file.
pub mod fight;
mod file;
mod grid;
mod hold;
mod kind;
mod mode;
/// The one type of a resolved reference (`splat_sessions_ui::resolved`), which the Sessions plan
/// resolves its lines to too.
pub use splat_sessions_ui::resolved;
mod pins;
mod settings;
mod state;
mod tabs;
mod view;
mod write;

pub use file::STARTER_ROWS;
pub use grid::{COLUMNS, Change, Grid, GridId, Place, Span, Tile, TileId};
pub use hold::{
    Committed, GridRename, Held, OnGrid, OnScreen, OnTab, OnTile, Pending, Reason, SettingsDraft,
    TabSelection,
};
pub use kind::{
    CannotShow, ENTRY, ENTRY_LEAST, Kind, Nine, QUICK_FULL, QuickActions, Section, Target, Title,
};
pub use mode::{Gauge, Ground, Mode, Move, PageMode, ScreenForm};
pub use pins::{Found, Pin, PinRef, resolve, resolve_at};
pub use settings::{Kept, RowHeight, settings};
#[cfg(test)]
pub(crate) use state::ASKS_FOR_ITS_WAKE;
pub(crate) use state::Follow;
pub use state::{DmScreen, FileName, Screen, ScreenFile, Unreadable};
pub use tabs::{SelectedTab, Tab, TabId, TabMove, Tabs};
pub use view::{GridKey, ScreenKey, ShownGrid, TabKey, TileKey, View};
pub use write::{FooterAct, FreeWords, Shows, TileAnswer, Undone, Why};

/// A two-column tile keeps 106 px at this width with the 16 px gap. Below this
/// width the viewport scrolls, leaving the grid and its targets in place.
pub const MIN_GRID_WIDTH: f32 = 720.0;

/// A tile's box on the page, in pixels from the grid's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Where each tile stands on the 12 columns. Keep the order of the given tiles and
/// return the height to the bottom of the last occupied row.
pub fn lay<T>(
    tiles: Vec<(T, Place)>,
    width: f32,
    row_height: f32,
    gap: f32,
) -> (Vec<(T, Rect)>, f32) {
    let mut laid = Vec::with_capacity(tiles.len());
    let mut bottom = 0.0_f32;
    let column = column_width(width, gap);
    for (name, place) in tiles {
        let rect = place_rect(place, column, row_height, gap);
        bottom = bottom.max(rect.y + rect.height);
        laid.push((name, rect));
    }
    (laid, bottom)
}

/// One column's width in a room `width` wide, with `gap` between columns.
pub fn column_width(width: f32, gap: f32) -> f32 {
    ((width.max(MIN_GRID_WIDTH) - gap * (COLUMNS - 1) as f32) / COLUMNS as f32).max(0.0)
}

/// The box of `place` on the 12 columns: the one rule for tiles, their outlines and the cells.
pub fn place_rect(place: Place, column: f32, row_height: f32, gap: f32) -> Rect {
    let span = place.span();
    Rect {
        x: place.col() as f32 * (column + gap),
        y: place.row() as f32 * (row_height + gap),
        width: span.cols as f32 * column + (span.cols - 1) as f32 * gap,
        height: span.rows as f32 * row_height + span.rows.saturating_sub(1) as f32 * gap,
    }
}

/// A cell of the page's grid, as the pointer and the dots name it: any row, as far down as the
/// page draws. It is not a [`Place`] (a tile's cells, which stop at the last row).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub col: u16,
    pub row: u32,
}

/// The cell under a point `(x, y)` of the grid (from its top left corner), inside the 12
/// columns.
pub fn cell_at(x: f32, y: f32, column: f32, row_height: f32, gap: f32) -> Cell {
    let col = (x / (column + gap))
        .floor()
        .clamp(0.0, (COLUMNS - 1) as f32) as u16;
    let row = (y / (row_height + gap)).floor().max(0.0) as u32;
    Cell { col, row }
}

/// Which cells of one grid a tile has: made once when the grid changes, and asked for each cell
/// the page draws (the dots of free cells in Arrange).
#[derive(Debug, Default)]
pub struct Occupied {
    /// For each row with a tile, the columns taken, one bit each.
    rows: std::collections::HashMap<u32, u16>,
    /// The row after the last taken.
    end: u32,
}

impl Occupied {
    pub fn of(grid: &Grid) -> Self {
        let mut rows = std::collections::HashMap::<u32, u16>::new();
        let mut end = 0;
        for tile in grid.tiles() {
            end = end.max(tile.place.end_row());
            let place = tile.place;
            let bits = (((1u32 << place.span().cols) - 1) << place.col()) as u16;
            for row in place.row()..place.end_row() {
                *rows.entry(row).or_default() |= bits;
            }
        }
        Self { rows, end }
    }

    /// The row after the last a tile has (0 for an empty grid).
    pub fn end(&self) -> u32 {
        self.end
    }

    pub fn is_free(&self, cell: Cell) -> bool {
        self.rows
            .get(&cell.row)
            .is_none_or(|bits| bits & (1 << cell.col) == 0)
    }
}

#[cfg(test)]
mod tests;
