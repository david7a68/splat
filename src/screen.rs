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
//! - [`Pins`]: the entry tile's pins, which change only through [`Pins::pin`] and
//!   [`Pins::close`]; the tab shown is a pin's reference ([`PinRef`]) in the UI state.
//! - [`Mode`]: Play or Arrange, one enum with one function for its moves.
//! - [`settings`]: the row height (this computer) and the grid shown (this window and campaign).
//! - [`DmScreen`]: the campaign's DM screen as Splat read it, following its file.
pub mod fight;
mod file;
mod grid;
mod kind;
mod mode;
mod pins;
mod settings;
mod state;
mod view;
mod write;

pub use grid::{COLUMNS, Change, Grid, GridId, Place, Span, Tile, TileId};
pub use kind::{CannotShow, Kind};
pub use mode::{Mode, Move};
pub use pins::{Pin, PinRef, Pinned, Pins};
pub use settings::{Kept, RowHeight, settings};
pub use state::{DmScreen, Screen, Unreadable};
pub use view::{ShownGrid, TileKey, View};
pub use write::Told;
pub use write::{Arrange, DraftRefused, SettingsDraft};
pub use write::{Footer, FooterAct};
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "the own change of a tile kind answers with them"
    )
)]
pub use write::{NotWritten, Why};

/// The room under which the grid shows as one column, every tile at the full width.
pub const STACK_BELOW: f32 = 720.0;

/// A tile's box on the page, in pixels from the grid's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Where each tile of `grid` stands in a room `width` wide, with rows `row_height` tall and `gap`
/// between tiles: by its place on the 12 columns, or, `stacked`, one under another at the full
/// width and at its own height, in reading order. With the grid's whole height.
pub fn lay(
    grid: &Grid,
    width: f32,
    row_height: f32,
    gap: f32,
    stacked: bool,
) -> (Vec<(TileId, Rect)>, f32) {
    let height_of = |rows: u32| rows as f32 * row_height + rows.saturating_sub(1) as f32 * gap;
    let mut laid = Vec::with_capacity(grid.tiles().len());
    let mut bottom = 0.0_f32;
    if stacked {
        let mut y = 0.0;
        for tile in grid.reading_order() {
            let height = height_of(tile.place.span().rows);
            laid.push((
                tile.id.clone(),
                Rect {
                    x: 0.0,
                    y,
                    width,
                    height,
                },
            ));
            bottom = y + height;
            y = bottom + gap;
        }
        return (laid, bottom);
    }
    let column = column_width(width, gap);
    for tile in grid.reading_order() {
        let rect = place_rect(tile.place, column, row_height, gap);
        bottom = bottom.max(rect.y + rect.height);
        laid.push((tile.id.clone(), rect));
    }
    (laid, bottom)
}

/// One column's width in a room `width` wide, with `gap` between columns.
pub fn column_width(width: f32, gap: f32) -> f32 {
    ((width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32).max(0.0)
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

/// The cell under a point `(x, y)` of the grid (from its top left corner), inside the 12
/// columns.
pub fn cell_at(x: f32, y: f32, column: f32, row_height: f32, gap: f32) -> (u16, u32) {
    let col = (x / (column + gap))
        .floor()
        .clamp(0.0, (COLUMNS - 1) as f32) as u16;
    let row = (y / (row_height + gap)).floor().max(0.0) as u32;
    (col, row)
}

#[cfg(test)]
mod tests;
