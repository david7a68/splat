//! A document's rows: the blocks that start on one line, drawn as one element.
use super::parse::Block;
use super::source::BlockSource;
use std::ops::Range;

pub(super) struct Row {
    /// No quote mark is among them.
    pub blocks: Range<usize>,
    /// Its source, in whole lines. The rows' starts never go down.
    pub source: Range<usize>,
    /// How many block quotes hold it.
    pub quotes: usize,
}

pub(super) fn rows(blocks: &[Block], sources: &[Option<BlockSource>]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut quotes = 0_usize;
    let mut open = false;
    for (at, (block, source)) in blocks.iter().zip(sources).enumerate() {
        match block {
            Block::QuoteStart => quotes += 1,
            Block::QuoteEnd => quotes = quotes.saturating_sub(1),
            _ => {
                let source = source.as_ref().map(|source| source.range.clone());
                let end = rows.last().map_or(0, |row| row.source.end);
                match rows.last_mut().filter(|_| open) {
                    Some(row) if source.as_ref().is_none_or(|s| s.start == row.source.start) => {
                        row.blocks.end = at + 1;
                        row.source.end = source.map_or(end, |source| source.end.max(end));
                    }
                    _ => rows.push(Row {
                        blocks: at..at + 1,
                        source: source.unwrap_or(end..end),
                        quotes,
                    }),
                }
                open = true;
                continue;
            }
        }
        open = false;
    }
    rows
}

/// The first row whose source starts at or after byte `at`.
pub(super) fn first_from(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.source.start < at)
}

/// The row at a source byte, clamped to the rows this view draws.
pub(super) fn containing(rows: &[Row], drawn: Range<usize>, at: usize) -> Option<usize> {
    let row = rows.partition_point(|row| row.source.start <= at);
    (!drawn.is_empty()).then(|| row.saturating_sub(1).clamp(drawn.start, drawn.end - 1))
}

/// The rows that start in `range`. An empty range takes the rows at its start.
pub(super) fn in_range(rows: &[Row], range: &Range<usize>) -> Range<usize> {
    let first = first_from(rows, range.start);
    first..first_from(rows, range.end.max(range.start + 1)).max(first)
}

/// The row that block `at` is in.
pub(super) fn row_of(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.blocks.end <= at)
}
