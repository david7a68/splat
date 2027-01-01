//! What the last frame drew, for the tests of the pages.
pub use super::placed::PlacedReport;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

thread_local! {
    pub static LAST_PLACED: RefCell<Option<PlacedReport>> = const { RefCell::new(None) };
    /// Lay every row out alone, to compare the kept heights (`PlacedReport::fresh`).
    pub static CHECK_EVERY_ROW: Cell<bool> = const { Cell::new(false) };
    /// Rows measured as separate blocks underneath an open text area.
    pub static COVERED_ROWS: Cell<usize> = const { Cell::new(0) };
    pub(super) static ROWS_BUILT: RefCell<HashMap<String, (usize, usize)>> = RefCell::default();
}

#[derive(Debug)]
pub struct RowsBuilt {
    pub built: usize,
    pub rows: usize,
}

/// The rows that the documents of one frame built, of all their rows.
pub fn rows_built(draw: impl FnOnce()) -> RowsBuilt {
    ROWS_BUILT.take();
    draw();
    let counts = ROWS_BUILT.take();
    RowsBuilt {
        built: counts.values().map(|(built, _)| built).sum(),
        rows: counts.values().map(|(_, rows)| rows).sum(),
    }
}
