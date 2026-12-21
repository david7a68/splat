//! What Find searches in a document: the words it shows, each match kept where it is drawn.
use super::parse::{Block, Words};
use super::source::{BlockSource, Map};
use crate::gui::kit::{field::AreaLines, find::Needle};
use gpui::{App, Bounds, Entity, Pixels};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::projection::Projection;
use splat_content_ui::note_editor::table::Cell;
use std::ops::Range;
use std::sync::Arc;

pub(super) struct Shown<'a> {
    pub blocks: &'a [Block],
    pub sources: &'a [Option<BlockSource>],
    pub source: &'a str,
    /// The part the note editor has open.
    pub hole: Option<Range<usize>>,
    pub input: Option<&'a Input>,
}

/// The open block's text and layout. An open cell leaves its table drawn.
pub(crate) struct Input {
    pub range: Range<usize>,
    pub cell: Option<Cell>,
    pub projection: Option<Arc<Projection>>,
    pub editor: Entity<TextareaState>,
}

impl Input {
    fn local(&self, source: usize) -> usize {
        let at = source.saturating_sub(self.range.start);
        self.projection.as_ref().map_or(at, |map| map.shown(at))
    }

    pub(super) fn top(&self, at: usize, cx: &App) -> Option<Pixels> {
        if self.cell.is_some() || !self.range.contains(&at) {
            return None;
        }
        let here = self.local(at);
        let bounds = self.editor.read(cx).range_to_bounds(&(here..here))?;
        Some(bounds.top())
    }

    pub(crate) fn tint(
        &self,
        found: &[Match],
        clip: Bounds<Pixels>,
        cx: &App,
        mut each: impl FnMut(usize, Bounds<Pixels>),
    ) {
        let input = self.editor.read(cx);
        let map = self.projection.as_ref();
        let len = map.map_or(self.range.len(), |map| map.text().len());
        let lines = AreaLines::visible(input, clip, len).filter(|_| self.cell.is_none());
        let Some(lines) = lines else { return };
        let source = |at| self.range.start + map.map_or(at, |map| map.source(at, true));
        let visible = source(lines.shown.start)..source(lines.shown.end);
        // A match can start above the clip and wrap into view.
        let first = found
            .partition_point(|m| m.anchor < visible.start)
            .saturating_sub(1);
        let seen = found.iter().enumerate().skip(first);
        for (at, m) in seen.take_while(|(_, m)| m.anchor < visible.end) {
            if let Place::Source(range) = &m.place {
                let shown = self.local(range.start)..self.local(range.end);
                lines.each(input, &shown, |part| each(at, part));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Match {
    pub block: usize,
    pub place: Place,
    /// The source byte where its reveal goes.
    pub anchor: usize,
    /// The bytes a replace changes. None when the source does not hold the words as drawn.
    pub source: Option<Range<usize>>,
}

impl Match {
    /// Cells on one row share an anchor. This tells their matches apart.
    pub(crate) fn start(&self) -> usize {
        self.source
            .as_ref()
            .map_or(self.anchor, |source| source.start)
    }
}

/// Where a match is drawn in its block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Bytes of a paragraph's shown words.
    Words(Range<usize>),
    Cell {
        row: usize,
        position: usize,
    },
    Whole,
    /// Bytes of the open block, which can hold marks between the words.
    Source(Range<usize>),
}

/// The matches in drawn words, as shown bytes. A phrase is found across an icon.
fn searched(words: &Words, query: &Needle) -> Vec<Range<usize>> {
    let added: Vec<_> = words.source.additions().collect();
    let mut text = words.text.clone();
    added
        .iter()
        .rev()
        .for_each(|added| text.replace_range(added.clone(), ""));
    let shown = |at| {
        let past = |at, added: &Range<usize>| {
            if added.start <= at {
                at + added.len()
            } else {
                at
            }
        };
        added.iter().fold(at, past)
    };
    let found = query.matches(&text, 0..text.len()).into_iter();
    found
        .map(|found| shown(found.start)..shown(found.end - 1) + 1)
        .collect()
}

/// The source of `shown`, when it holds the shown words byte for byte.
pub(super) fn exact_source(
    map: &Map,
    words: &str,
    shown: Range<usize>,
    source: &str,
) -> Option<Range<usize>> {
    let bytes = map.at(shown.start, false)?..map.at(shown.end, true)?;
    (source.get(bytes.clone())? == words.get(shown)?).then_some(bytes)
}

impl Shown<'_> {
    /// The matches in the open block, each with its extent and the bytes a replace changes.
    fn in_input(
        &self,
        range: &Range<usize>,
        within: &Range<usize>,
        query: &Needle,
    ) -> Vec<(Range<usize>, Option<Range<usize>>)> {
        let part = range.start.max(within.start)..range.end.min(within.end);
        let Some(map) = self.input.and_then(|input| input.projection.as_deref()) else {
            let found = query.matches(self.source, part).into_iter();
            return found.map(|source| (source.clone(), Some(source))).collect();
        };
        let text = map.text();
        let found = query.matches(text, 0..text.len()).into_iter();
        let found = found.map(|visible| {
            let start = range.start + map.source(visible.start, false);
            let bytes = start..range.start + map.source(visible.end, true);
            let exact = self.source.get(bytes.clone()) == Some(&text[visible]);
            (bytes.clone(), exact.then_some(bytes))
        });
        found
            .filter(|(m, _)| m.start >= part.start && m.end <= part.end)
            .collect()
    }
}

/// The matches in the words drawn for source bytes `within`, in block order.
pub(super) fn matches(shown: &Shown<'_>, within: Range<usize>, query: &Needle) -> Vec<Match> {
    let mut found = Vec::new();
    let cell = shown.input.and_then(|input| input.cell);
    let mut hole = shown
        .hole
        .clone()
        .filter(|hole| cell.is_none() && hole.start < within.end && within.start < hole.end);
    let covered = hole.clone().unwrap_or(0..0);
    let inside = |at: usize| within.start <= at && at < within.end.max(within.start + 1);
    let count = |words: &str| query.matches(words, 0..words.len()).len();
    let input_matches = |found: &mut Vec<Match>, block, hole: Range<usize>| {
        for (range, source) in shown.in_input(&hole, &within, query) {
            let anchor = range.start;
            found.push(Match {
                block,
                place: Place::Source(range),
                anchor,
                source,
            });
        }
    };
    for (at, block) in shown.blocks.iter().enumerate() {
        let Some(source) = &shown.sources[at] else {
            continue;
        };
        let range = &source.range;
        let end = range.end.max(range.start + 1);
        // The open block's matches go where its first block would be drawn.
        if let Some(hole) = hole.take_if(|hole| end > hole.start) {
            input_matches(&mut found, at, hole);
        }
        if covered.start < end && range.start < covered.end {
            continue;
        }
        let whole = match block {
            Block::Paragraph(paragraph) => {
                let words = &paragraph.words;
                for bytes in searched(words, query) {
                    let anchor = words.source.at(bytes.start, false).filter(|at| inside(*at));
                    let Some(anchor) = anchor else { continue };
                    let source =
                        exact_source(&words.source, &words.text, bytes.clone(), shown.source);
                    let place = Place::Words(bytes);
                    found.push(Match {
                        block: at,
                        place,
                        anchor,
                        source,
                    });
                }
                continue;
            }
            Block::Table(table) => {
                for (row, start) in source
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, at)| inside(**at))
                {
                    for position in 0..table.columns {
                        let place = Place::Cell { row, position };
                        let open = cell.is_some_and(|cell| {
                            (cell.table, cell.row, cell.column) == (range.start, row, position)
                        });
                        if let Some(input) = shown.input.filter(|_| open) {
                            for (bytes, source) in shown.in_input(&input.range, &within, query) {
                                let (place, anchor) = (place.clone(), bytes.start);
                                found.push(Match {
                                    block: at,
                                    place,
                                    anchor,
                                    source,
                                });
                            }
                            continue;
                        }
                        let Some(cell) = table.cell(row, position) else {
                            continue;
                        };
                        let text = &cell.words.text;
                        for bytes in query.matches(text, 0..text.len()) {
                            found.push(Match {
                                block: at,
                                place: place.clone(),
                                anchor: *start,
                                source: exact_source(&cell.words.source, text, bytes, shown.source),
                            });
                        }
                    }
                }
                continue;
            }
            Block::Fields(rows) => rows
                .iter()
                .flat_map(|row| super::draw::field_row(row))
                .map(|c| count(&c))
                .sum(),
            Block::Section { title, .. } => count(title),
            _ => 0,
        };
        let whole = if inside(range.start) { whole } else { 0 };
        found.extend((0..whole).map(|_| Match {
            block: at,
            place: Place::Whole,
            anchor: range.start,
            source: None,
        }));
    }
    if let Some(hole) = hole {
        input_matches(&mut found, shown.blocks.len(), hole);
    }
    found
}
