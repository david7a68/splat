//! What a find searches in a document: the words it shows, mapped back to the source.
//!
//! One function (`matches`) serves Read and the note editor's Write. A drawn block is searched
//! in its shown words (a paragraph's text, a table's cells, a section's title) and each match is
//! mapped to the source through the block's own source map, which `parse::prepare` makes. So a
//! match may cross a mark that is not drawn (`**bold** word`, a link's label next to other
//! words), and words that are not drawn (a link's target, a hidden comment, a URL) are not
//! found. The note editor's open block shows its Markdown source in the text area: there the
//! source itself is searched.
use super::parse::Block;
use super::source::{BlockSource, ShownByte, SourceByte};
use crate::gui::kit::find;
use std::ops::Range;

/// A document as it is drawn: its prepared blocks, each with its source when the blocks keep it,
/// the whole source, and the part of it the note editor's open block shows as source.
pub(super) struct Shown<'a> {
    pub blocks: &'a [Block],
    pub sources: Option<&'a [Option<BlockSource>]>,
    pub source: &'a str,
    pub hole: Option<Range<usize>>,
}

/// The matches of `query` in the words `shown` draws within source bytes `within`, as source
/// ranges in source order. It costs O(length of the words + matches log matches), once for each
/// change of the words, the query or the open block: never on a frame that changes nothing.
pub(super) fn matches(shown: &Shown<'_>, within: Range<usize>, query: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let hole = shown
        .hole
        .clone()
        .filter(|hole| hole.start < within.end && within.start < hole.end);
    let keep = |range: &Range<usize>| {
        within.start <= range.start
            && range.end <= within.end
            && !hole.as_ref().is_some_and(|hole| {
                hole.start < range.end.max(range.start + 1) && range.start < hole.end
            })
    };
    for (at, block) in shown.blocks.iter().enumerate() {
        let block_source = shown
            .sources
            .and_then(|sources| sources.get(at))
            .and_then(Option::as_ref);
        match block {
            Block::Paragraph(paragraph) => {
                let Some(map) = &paragraph.words.source else {
                    continue;
                };
                let text = &paragraph.words.text;
                for range in find::matches(text, 0..text.len(), query) {
                    let start = map.at(ShownByte(range.start), false);
                    let end = map.at(ShownByte(range.end), true);
                    if let (Some(SourceByte(start)), Some(SourceByte(end))) = (start, end) {
                        let range = start..end.max(start);
                        if keep(&range) {
                            found.push(range);
                        }
                    }
                }
            }
            Block::Table(table) => {
                let Some(block_source) = block_source else {
                    continue;
                };
                for (row, start) in block_source.rows.iter().enumerate() {
                    if row >= table.rows.len() {
                        break;
                    }
                    let line = line_of(shown.source, start.0, block_source.range.end.0);
                    let count: usize = (0..table.columns.len())
                        .map(|position| {
                            let cell = table.cell(row, position);
                            find::matches(cell, 0..cell.len(), query).len()
                        })
                        .sum();
                    if keep(&line) {
                        found.extend(std::iter::repeat_n(line, count));
                    }
                }
            }
            Block::Fields(rows) => {
                let Some(block_source) = block_source else {
                    continue;
                };
                let range = block_source.range.start.0..block_source.range.end.0;
                let count: usize = rows
                    .iter()
                    .flatten()
                    .map(|cell| find::matches(cell, 0..cell.len(), query).len())
                    .sum();
                if keep(&range) {
                    found.extend(std::iter::repeat_n(range, count));
                }
            }
            Block::Section { title, .. } => {
                let Some(block_source) = block_source else {
                    continue;
                };
                let range = line_of(
                    shown.source,
                    block_source.range.start.0,
                    block_source.range.end.0,
                );
                let count = find::matches(title, 0..title.len(), query).len();
                if keep(&range) {
                    found.extend(std::iter::repeat_n(range, count));
                }
            }
            // A figure's caption is its paragraph's words, searched there; a managed block's
            // name, a heading's jump words, rules, gaps and hidden lines are not the note's words.
            Block::Gap(_)
            | Block::Blank
            | Block::Hidden { .. }
            | Block::Managed(_)
            | Block::Rule { .. }
            | Block::Heading(_)
            | Block::Figures(..)
            | Block::QuoteStart
            | Block::QuoteEnd => {}
        }
    }
    if let Some(hole) = hole {
        let part = hole.start.max(within.start)..hole.end.min(within.end);
        found.extend(find::matches(shown.source, part, query));
    }
    found.sort_by_key(|range| (range.start, range.end));
    found
}

/// The source line that starts at `start`, without its line break, ending at `end` at most.
fn line_of(source: &str, start: usize, end: usize) -> Range<usize> {
    let end = end.min(source.len()).max(start);
    let rest = source.get(start..end).unwrap_or_default();
    let len = rest.find(['\r', '\n']).unwrap_or(rest.len());
    start..start + len
}

#[cfg(test)]
mod tests {
    use super::super::parse::{Inputs, Mode, Source, prepare};
    use super::*;

    /// The words of each match of `query` in `markdown`, as Read (or Write, `written`) draws it,
    /// with the open block at `hole`.
    fn found(
        markdown: &str,
        written: bool,
        hole: Option<Range<usize>>,
        query: &str,
    ) -> Vec<String> {
        let prepared = prepare(
            markdown,
            &Inputs {
                mode: Mode::Reader,
                index: None,
                from: None,
                art: &|_| None,
                managed: None,
                sections: None,
                source: if written {
                    Source::Written
                } else {
                    Source::Tracked
                },
            },
        );
        let shown = Shown {
            blocks: &prepared.blocks,
            sources: prepared.source.as_deref(),
            source: markdown,
            hole,
        };
        matches(&shown, 0..markdown.len(), query)
            .into_iter()
            .map(|range| markdown[range].to_owned())
            .collect()
    }

    #[test]
    fn a_find_searches_the_words_shown() {
        let note = "The **bold** word and [the gate](gate-notes) here.\n\n\
                    A [label](https://gate.example) and %% the gate is a trap %% done.\n\n\
                    | Who | Where |\n| --- | --- |\n| Ash | the gate |\n";
        for written in [false, true] {
            // A phrase across a mark that is not drawn is found, as its source.
            assert_eq!(found(note, written, None, "bold word"), ["bold** word"]);
            // A link's label is found, its target and a hidden comment are not; a table cell is
            // found, by its row.
            assert_eq!(
                found(note, written, None, "the gate"),
                ["the gate", "| Ash | the gate |"],
                "written: {written}"
            );
            assert!(found(note, written, None, "example").is_empty());
            assert!(found(note, written, None, "trap").is_empty());
            assert!(found(note, written, None, "gate-notes").is_empty());
        }
        // The open block shows its source: there the source is searched, marks and all.
        let first = 0..note.find("\n\n").unwrap();
        assert_eq!(
            found(note, true, Some(first.clone()), "**bold**"),
            ["**bold**"]
        );
        assert_eq!(found(note, true, Some(first), "gate-notes"), ["gate-notes"]);
    }
}
