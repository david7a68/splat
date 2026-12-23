//! What the last frame drew, for the tests of the pages.
pub(crate) use super::placed::PlacedReport;
use super::{DrawnRow, SourceProbe, parse};
use crate::gui::harness::Shell;
use gpui::{Bounds, Pixels};
use splat_content_ui::note_editor::Managed;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

thread_local! {
    pub(crate) static PREPARES: Cell<usize> = const { Cell::new(0) };
    /// The boxes painted for the matches of Find, and if each is of the current one.
    pub(crate) static FOUND: RefCell<Vec<(Bounds<Pixels>, bool)>> = const { RefCell::new(Vec::new()) };
    /// The boxes painted for the selection.
    pub(crate) static TINTED: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
    pub(crate) static LAST_PLACED: RefCell<Option<PlacedReport>> = const { RefCell::new(None) };
    /// Lay every row out alone, to compare the kept heights (`PlacedReport::fresh`).
    pub(crate) static CHECK_EVERY_ROW: Cell<bool> = const { Cell::new(false) };
    pub(super) static ROWS_BUILT: RefCell<HashMap<String, (usize, usize)>> = RefCell::default();
}

#[derive(Debug)]
pub(crate) struct RowsBuilt {
    pub built: usize,
    pub rows: usize,
    pub documents: usize,
}

/// The rows that the documents of one frame built, of all their rows.
pub(crate) fn rows_built(shell: &mut Shell) -> RowsBuilt {
    ROWS_BUILT.take();
    shell.settle();
    let counts = ROWS_BUILT.take();
    RowsBuilt {
        built: counts.values().map(|(built, _)| built).sum(),
        rows: counts.values().map(|(_, rows)| rows).sum(),
        documents: counts.len(),
    }
}

/// Where the editor's blocks start in the source, and whether each is blank; and where the rows
/// start.
pub(crate) fn written_starts(
    source: &str,
    managed: Option<Managed>,
) -> (Vec<(usize, bool)>, Vec<usize>) {
    let inputs = parse::Inputs {
        managed,
        source: parse::Source::Visual,
        ..parse::Inputs::default()
    };
    let prepared = parse::prepare(source, &inputs);
    let blocks = prepared.blocks.iter().zip(&prepared.source);
    let blocks = blocks
        .filter(|(block, _)| !matches!(block, parse::Block::QuoteStart(_) | parse::Block::QuoteEnd))
        .filter_map(|(block, source)| {
            let start = source.as_ref()?.range.start;
            Some((start, matches!(block, parse::Block::Blank(_))))
        })
        .collect();
    let rows = prepared.rows.iter().map(|row| row.source.start).collect();
    (blocks, rows)
}

pub enum RowStops {
    /// A table's row is one stop.
    Selection,
    Navigation,
}

impl SourceProbe {
    /// The drawn rows, from the top.
    pub(crate) fn rows(&self, stops: RowStops) -> Vec<DrawnRow> {
        self.ask(|presses| Some(presses.drawn(matches!(stops, RowStops::Navigation))))
            .unwrap_or_default()
    }

    /// The marks of list items, and the starts of their lines.
    pub(crate) fn marks(&self) -> Vec<(Bounds<Pixels>, usize)> {
        self.ask(|presses| Some(presses.marks()))
            .unwrap_or_default()
    }
}
