//! A document's rows: the blocks that start on one line, drawn as one element.
use super::page::Quote;
use super::parse::Block;
use super::source::BlockSource;
use std::ops::Range;

pub(super) struct Row {
    /// No quote mark is among them.
    pub blocks: Range<usize>,
    /// Its source, in whole lines. The rows' starts never go down.
    pub source: Range<usize>,
    pub quotes: Vec<Quote>,
    /// It is the first row of the innermost quote.
    pub titled: bool,
    /// It is the first and the last row of the outermost quote.
    pub ends: [bool; 2],
}

pub(super) fn rows(blocks: &[Block], sources: &[Option<BlockSource>]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut quotes = Vec::new();
    let (mut open, mut fresh) = (false, false);
    for (at, (block, source)) in blocks.iter().zip(sources).enumerate() {
        match block {
            Block::QuoteStart(quote) => {
                fresh |= quotes.is_empty();
                quotes.push(*quote);
            }
            Block::QuoteEnd => {
                quotes.pop();
                if let Some(row) = rows.last_mut().filter(|_| quotes.is_empty()) {
                    row.ends[1] = true;
                }
            }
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
                        quotes: quotes.clone(),
                        titled: at > 0 && matches!(blocks[at - 1], Block::QuoteStart(_)),
                        ends: [std::mem::take(&mut fresh), false],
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

pub(super) fn first_from(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.source.start < at)
}

pub(super) fn containing(rows: &[Row], drawn: Range<usize>, at: usize) -> Option<usize> {
    let row = rows.partition_point(|row| row.source.start <= at);
    (!drawn.is_empty()).then(|| row.saturating_sub(1).clamp(drawn.start, drawn.end - 1))
}

/// The rows that start in `range`. An empty range takes the rows at its start.
pub(super) fn in_range(rows: &[Row], range: &Range<usize>) -> Range<usize> {
    let first = first_from(rows, range.start);
    first..first_from(rows, range.end.max(range.start + 1)).max(first)
}

pub(super) fn row_of(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.blocks.end <= at)
}
