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
    pub hole: Option<Range<usize>>,
    pub input: Option<&'a Input>,
}

pub(crate) struct Input {
    pub range: Range<usize>,
    pub cell: Option<Cell>,
    pub projection: Option<Arc<Projection>>,
    pub editor: Entity<TextareaState>,
}

impl Input {
    fn len(&self) -> usize {
        let map = self.projection.as_ref();
        map.map_or(self.range.len(), |map| map.text().len())
    }

    pub(super) fn has_in_cell(&self, bytes: &Range<usize>) -> bool {
        self.cell.is_some() && self.range.start <= bytes.start && bytes.end <= self.range.end
    }

    /// The places of the bytes of a passage that are in the text area.
    pub(super) fn passage(
        &self,
        bytes: &Range<usize>,
        clip: Bounds<Pixels>,
        cx: &App,
        each: impl FnMut(Bounds<Pixels>),
    ) {
        let range = bytes.start.max(self.range.start)..bytes.end.min(self.range.end);
        let input = self.editor.read(cx);
        let lines = AreaLines::visible(input, clip, self.len()).filter(|_| !range.is_empty());
        if let Some(lines) = lines {
            lines.each(
                input,
                &(self.local(range.start)..self.local(range.end)),
                each,
            );
        }
    }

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
        let lines = AreaLines::visible(input, clip, self.len()).filter(|_| self.cell.is_none());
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
    /// Where its first letter stands in the source (`Map::start`). It tells a match from the others in
    /// its row.
    pub start: usize,
    /// The place to scroll to. The cells of a row share it.
    pub anchor: usize,
    /// The bytes a replace changes. None when the source does not hold the words as drawn.
    pub source: Option<Range<usize>>,
}

impl Match {
    pub(in crate::gui::kit) fn new(
        block: usize,
        place: Place,
        start: usize,
        source: Option<Range<usize>>,
    ) -> Self {
        Self {
            block,
            place,
            start,
            anchor: start,
            source,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Words(Range<usize>),
    Cell { row: usize, position: usize },
    Whole,
    Source(Range<usize>),
}

/// The matches in drawn words, as shown bytes. A phrase is found across an icon (`added`) and
/// across the hair spaces of capitals. A space or a hyphen that keeps a measure together is a
/// plain one.
pub(in crate::gui::kit) fn in_words(
    text: &str,
    added: &[Range<usize>],
    query: &Needle,
) -> Vec<Range<usize>> {
    if added.is_empty() && !text.contains(['\u{a0}', '\u{200a}', '\u{2011}']) {
        return query.matches(text, 0..text.len());
    }
    let (mut plain, mut places) = (String::with_capacity(text.len()), Vec::new());
    for (at, letter) in text.char_indices() {
        if letter == '\u{200a}' || added.iter().any(|added| added.contains(&at)) {
            continue;
        }
        plain.push(match letter {
            '\u{a0}' => ' ',
            '\u{2011}' => '-',
            _ => letter,
        });
        places.resize(plain.len(), at..at + letter.len_utf8());
    }
    let found = query.matches(&plain, 0..plain.len()).into_iter();
    found
        .map(|found| places[found.start].start..places[found.end - 1].end)
        .collect()
}

fn searched(words: &Words, query: &Needle) -> Vec<Range<usize>> {
    let added: Vec<_> = words.source.additions().collect();
    in_words(&words.text, &added, query)
}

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

pub(super) fn matches(shown: &Shown<'_>, within: Range<usize>, query: &Needle) -> Vec<Match> {
    let mut found = Vec::new();
    let cell = shown.input.and_then(|input| input.cell);
    let mut hole = shown
        .hole
        .clone()
        .filter(|hole| cell.is_none() && hole.start < within.end && within.start < hole.end);
    let covered = hole.clone().unwrap_or(0..0);
    let inside = |at: usize| within.start <= at && at < within.end.max(within.start + 1);
    let count = |words: &str| in_words(words, &[], query).len();
    let input_matches = |found: &mut Vec<Match>, block, hole: Range<usize>| {
        for (range, source) in shown.in_input(&hole, &within, query) {
            let start = range.start;
            found.push(Match::new(block, Place::Source(range), start, source));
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
                    let start = words.source.start(bytes.start).filter(|at| inside(*at));
                    let Some(start) = start else { continue };
                    let source =
                        exact_source(&words.source, &words.text, bytes.clone(), shown.source);
                    found.push(Match::new(at, Place::Words(bytes), start, source));
                }
                continue;
            }
            Block::Table(table) => {
                let rows = source.rows.iter().enumerate();
                for (row, anchor) in rows.filter(|(_, at)| inside(**at)) {
                    for position in 0..table.columns {
                        let place = Place::Cell { row, position };
                        let open = cell.is_some_and(|cell| {
                            (cell.table, cell.row, cell.column) == (range.start, row, position)
                        });
                        if let Some(input) = shown.input.filter(|_| open) {
                            for (bytes, source) in shown.in_input(&input.range, &within, query) {
                                found.push(Match::new(at, place.clone(), bytes.start, source));
                            }
                            continue;
                        }
                        let Some(cell) = table.cell(row, position) else {
                            continue;
                        };
                        let (text, map) = (&cell.words.text, &cell.words.source);
                        for bytes in in_words(text, &[], query) {
                            let start = map.start(bytes.start).unwrap_or(*anchor);
                            let source = exact_source(map, text, bytes, shown.source);
                            found.push(Match {
                                anchor: *anchor,
                                ..Match::new(at, place.clone(), start, source)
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
        let whole = (0..whole).map(|_| Match::new(at, Place::Whole, range.start, None));
        found.extend(whole);
    }
    if let Some(hole) = hole {
        input_matches(&mut found, shown.blocks.len(), hole);
    }
    found
}
