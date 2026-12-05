//! What a find searches in a document: the words it shows, each match kept where it is drawn.
//!
//! One function (`matches`) serves Read and the note editor's Write. A drawn block is searched
//! in its shown words (a paragraph's text, a table's cells, a section's title), so a match may
//! cross a mark that is not drawn (`**bold** word`, a link's label next to other words), and
//! words that are not drawn (a link's target, a hidden comment, a URL) are not found. The note
//! editor's open block shows its Markdown source in the text area: there the source itself is
//! searched.
//!
//! Each match (`Match`) keeps its block and its place in what the block draws (bytes of a
//! paragraph's shown words, a table's cell, a block drawn whole), from which its mark is drawn,
//! and apart from that a source byte (`anchor`) for its reveal and for the find to keep the
//! current match by what it is, not by its number. A shown word that has no exact source (a
//! callout's title, drawn for its mark) is marked where it is drawn all the same.
use super::parse::Block;
use super::source::{BlockSource, ShownByte, SourceByte};
use crate::gui::kit::find::Needle;
use std::ops::Range;

/// A document as it is drawn: its prepared blocks, each with its source when the blocks keep it,
/// the whole source, and the part of it the note editor's open block shows as source.
pub(super) struct Shown<'a> {
    pub blocks: &'a [Block],
    pub sources: Option<&'a [Option<BlockSource>]>,
    pub source: &'a str,
    pub hole: Option<Range<usize>>,
}

/// One match of a find in a document: the block it is in, where in what the block draws, and a
/// source byte at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Match {
    pub block: usize,
    pub place: Place,
    /// The source byte at the match's start: where its reveal goes, and what the find keeps
    /// the current match by when the matches are found again.
    pub anchor: usize,
    /// The source bytes that hold the matched words exactly as they are drawn: what a replace
    /// changes. `None` where they do not (a match across a mark, a field drawn in other words,
    /// a cell whose row the source does not pair match for match): no replace reaches it.
    pub source: Option<Range<usize>>,
}

/// Where a match is drawn in its block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Bytes of a paragraph's shown words.
    Words(Range<usize>),
    /// A table's cell, by its row and its shown column.
    Cell { row: usize, position: usize },
    /// A block drawn whole (a section's title, a field row): its rows are marked.
    Whole,
    /// Source bytes of the note editor's open block, which draws its own words (no mark).
    Source(Range<usize>),
}

/// The matches of `query` in a paragraph's drawn `text`, as shown bytes: what the layout adds
/// with no source of its own (the blanks after a short link, a link's icon) is left out of the
/// words searched, so a phrase is found across it. O(the text).
fn searched(text: &str, map: &super::source::Map, query: &Needle) -> Vec<Range<usize>> {
    let added = |stretch: &super::source::Stretch| {
        !stretch.exact && stretch.source.start == stretch.source.end
    };
    if !map.stretches.iter().any(added) {
        return query.matches(text, 0..text.len());
    }
    // The words without what was added, and for each of their bytes (and their end) its
    // shown byte.
    let mut words = String::with_capacity(text.len());
    let mut shown = Vec::with_capacity(text.len() + 1);
    let mut at = 0;
    let keep = |range: Range<usize>, words: &mut String, shown: &mut Vec<usize>| {
        if let Some(part) = text.get(range.clone()) {
            words.push_str(part);
            shown.extend(range);
        }
    };
    for stretch in map.stretches.iter().filter(|stretch| added(stretch)) {
        keep(at..stretch.shown.start, &mut words, &mut shown);
        at = stretch.shown.end;
    }
    keep(at..text.len(), &mut words, &mut shown);
    shown.push(text.len());
    query
        .matches(&words, 0..words.len())
        .into_iter()
        .map(|range| shown[range.start]..shown[range.end - 1] + 1)
        .collect()
}

/// A block drawn whole (a section's title, field rows) matched the words `drawn`, in order.
fn whole(
    found: &mut Vec<Match>,
    block: usize,
    drawn: &[String],
    source: &str,
    range: Range<usize>,
    query: &Needle,
) {
    let first = found.len();
    found.extend(drawn.iter().map(|_| Match {
        block,
        place: Place::Whole,
        anchor: range.start,
        source: None,
    }));
    paired(&mut found[first..], drawn, source, range, query);
}

/// A block's matches drawn in other places than its source's words (a table's cells, field
/// rows, a title): each takes the source match at its number in the block's source `range`,
/// only when the source holds as many matches as the block draws, and only where that source
/// match holds the drawn words byte for byte. So a replace changes no word but the one drawn.
fn paired(
    found: &mut [Match],
    drawn: &[String],
    source: &str,
    range: Range<usize>,
    query: &Needle,
) {
    let Some(range) = source.get(range.clone()).map(|_| range) else {
        return;
    };
    let sourced = query.matches(source, range);
    if sourced.len() != found.len() {
        return;
    }
    for ((found, drawn), sourced) in found.iter_mut().zip(drawn).zip(sourced) {
        if source.get(sourced.clone()) == Some(drawn.as_str()) {
            found.source = Some(sourced);
        }
    }
}

/// The matches of `query` in the words `shown` draws within source bytes `within`, in draw
/// order (by block). It costs O(length of the words + matches), once for each change of the
/// words, the query or the open block: never on a frame that changes nothing.
pub(super) fn matches(shown: &Shown<'_>, within: Range<usize>, query: &Needle) -> Vec<Match> {
    let mut found = Vec::new();
    let hole = shown
        .hole
        .clone()
        .filter(|hole| hole.start < within.end && within.start < hole.end);
    let inside = |at: usize| within.start <= at && at < within.end.max(within.start + 1);
    let in_hole = |range: &Range<usize>| {
        hole.as_ref().is_some_and(|hole| {
            hole.start < range.end.max(range.start + 1) && range.start < hole.end
        })
    };
    // The open block's matches go where its first block would be drawn.
    let mut hole_pending = hole.clone();
    let mut hole_matches = |found: &mut Vec<Match>, block: usize| {
        if let Some(hole) = hole_pending.take() {
            let part = hole.start.max(within.start)..hole.end.min(within.end);
            found.extend(
                query
                    .matches(shown.source, part)
                    .into_iter()
                    .map(|range| Match {
                        block,
                        anchor: range.start,
                        source: Some(range.clone()),
                        place: Place::Source(range),
                    }),
            );
        }
    };
    for (at, block) in shown.blocks.iter().enumerate() {
        let Some(block_source) = shown
            .sources
            .and_then(|sources| sources.get(at))
            .and_then(Option::as_ref)
        else {
            continue;
        };
        let range = block_source.range.start.0..block_source.range.end.0;
        if hole
            .as_ref()
            .is_some_and(|hole| range.end.max(range.start + 1) > hole.start)
        {
            hole_matches(&mut found, at);
        }
        if in_hole(&range) {
            continue;
        }
        match block {
            Block::Paragraph(paragraph) => {
                let Some(map) = &paragraph.words.source else {
                    continue;
                };
                for shown_range in searched(&paragraph.words.text, map, query) {
                    let Some(SourceByte(anchor)) = map.at(ShownByte(shown_range.start), false)
                    else {
                        continue;
                    };
                    if inside(anchor) {
                        let source = map
                            .at(ShownByte(shown_range.end), true)
                            .map(|SourceByte(end)| anchor..end)
                            .filter(|source| {
                                shown.source.get(source.clone())
                                    == paragraph.words.text.get(shown_range.clone())
                            });
                        found.push(Match {
                            block: at,
                            place: Place::Words(shown_range),
                            anchor,
                            source,
                        });
                    }
                }
            }
            Block::Table(table) => {
                let first = found.len();
                let mut drawn = Vec::new();
                for (row, start) in block_source.rows.iter().enumerate().take(table.rows.len()) {
                    if !inside(start.0) {
                        continue;
                    }
                    for position in 0..table.columns.len() {
                        let cell = table.cell(row, position);
                        for range in query.matches(cell, 0..cell.len()) {
                            drawn.push(cell[range].to_owned());
                            found.push(Match {
                                block: at,
                                place: Place::Cell { row, position },
                                anchor: start.0,
                                source: None,
                            });
                        }
                    }
                }
                paired(&mut found[first..], &drawn, shown.source, range, query);
            }
            Block::Fields(rows) => {
                if !inside(range.start) {
                    continue;
                }
                let drawn: Vec<String> = rows
                    .iter()
                    .flat_map(|row| super::field_row(row))
                    .flat_map(|cell| {
                        query
                            .matches(&cell, 0..cell.len())
                            .into_iter()
                            .map(|found| cell[found].to_owned())
                            .collect::<Vec<_>>()
                    })
                    .collect();
                whole(&mut found, at, &drawn, shown.source, range, query);
            }
            Block::Section { title, .. } => {
                if !inside(range.start) {
                    continue;
                }
                let drawn: Vec<String> = query
                    .matches(title, 0..title.len())
                    .into_iter()
                    .map(|found| title[found].to_owned())
                    .collect();
                whole(&mut found, at, &drawn, shown.source, range, query);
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
    hole_matches(&mut found, shown.blocks.len());
    found
}

#[cfg(test)]
mod tests {
    use super::super::parse::{Inputs, Mode, Source, prepare};
    use super::*;

    /// Each match of `query` in `markdown`, as Read (or Write, `written`) draws it, with the
    /// open block at `hole`: the drawn words it marks (a cell as `row,column=words`), else its
    /// source.
    fn found(
        markdown: &str,
        written: bool,
        hole: Option<Range<usize>>,
        query: &str,
    ) -> Vec<String> {
        found_with_source(markdown, written, hole, query)
            .into_iter()
            .map(|(drawn, _)| drawn)
            .collect()
    }

    /// The source bytes a replace of each match changes (`Match::source`), in Write.
    fn replaced(markdown: &str, query: &str) -> Vec<Option<String>> {
        found_with_source(markdown, true, None, query)
            .into_iter()
            .map(|(_, source)| source)
            .collect()
    }

    fn found_with_source(
        markdown: &str,
        written: bool,
        hole: Option<Range<usize>>,
        query: &str,
    ) -> Vec<(String, Option<String>)> {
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
        matches(&shown, 0..markdown.len(), &Needle::new(query))
            .into_iter()
            .map(|found| {
                let source = found.source.clone().map(|range| markdown[range].to_owned());
                let drawn = match (
                    &prepared.blocks[found.block.min(prepared.blocks.len() - 1)],
                    found.place,
                ) {
                    (Block::Paragraph(paragraph), Place::Words(range)) => {
                        paragraph.words.text[range].to_owned()
                    }
                    (Block::Table(table), Place::Cell { row, position }) => {
                        format!("{row},{position}={}", table.cell(row, position))
                    }
                    (_, Place::Source(range)) => format!("source {}", &markdown[range]),
                    (_, place) => format!("{place:?}"),
                };
                (drawn, source)
            })
            .collect()
    }

    #[test]
    fn a_find_searches_the_words_shown() {
        let note = "Café 🐉 東京: the **bold** word and [the gate](gate-notes) here.\n\n\
                    A [label](https://gate.example) and %% the gate is a trap %% done.\n\n\
                    | Who | Where | See |\n| --- | --- | --- |\n\
                    | Ash | the ash gate | [Ford](ford-notes) |\n\n\
                    > [!warning] Bridge out\n> The river rose.\n";
        for written in [false, true] {
            // A phrase across a mark that is not drawn is found where it is drawn.
            assert_eq!(found(note, written, None, "bold word"), ["bold word"]);
            assert_eq!(
                found(note, written, None, "東京: the bold"),
                ["東京: the bold"]
            );
            // A link's label is found, its target and a hidden comment are not: each beside a
            // match in the same paragraph.
            assert_eq!(
                found(note, written, None, "the gate"),
                ["the gate"],
                "written: {written}"
            );
            assert_eq!(found(note, written, None, "label"), ["label"]);
            assert!(found(note, written, None, "example").is_empty());
            assert_eq!(found(note, written, None, "done"), ["done"]);
            assert!(found(note, written, None, "trap").is_empty());
            assert_eq!(found(note, written, None, "here."), ["here."]);
            assert!(found(note, written, None, "gate-notes").is_empty());
            // Two cells of one row are two matches, each at its cell.
            assert_eq!(
                found(note, written, None, "ash"),
                ["1,0=Ash", "1,1=the ash gate"]
            );
            assert_eq!(found(note, written, None, "ash gate"), ["1,1=the ash gate"]);
        }
        // A callout's title, drawn for its mark, is marked where it is drawn.
        let war = found(note, false, None, "war");
        assert_eq!(war.len(), 1, "{war:?}");
        assert!(war[0].eq_ignore_ascii_case("war"), "{war:?}");
        // A replace changes the source bytes that hold a match as it is drawn: a link's label,
        // a cell whose row the source pairs match for match. Not a match across a mark, nor a
        // cell whose source holds the words more often than it draws them (a link's target).
        let some = |words: &str| Some(words.to_owned());
        assert_eq!(replaced(note, "the gate"), [some("the gate")]);
        assert_eq!(replaced(note, "東京"), [some("東京")]);
        assert_eq!(replaced(note, "bold word"), [None]);
        assert_eq!(replaced(note, "bold"), [some("bold")]);
        assert_eq!(replaced(note, "ash"), [some("Ash"), some("ash")]);
        assert_eq!(found(note, true, None, "ford"), ["1,2=Ford"]);
        assert_eq!(replaced(note, "ford"), [None]);
        // The open block shows its source: there the source is searched, marks and all.
        let first = 0..note.find("\n\n").unwrap();
        assert_eq!(
            found(note, true, Some(first.clone()), "**bold**"),
            ["source **bold**"]
        );
        assert_eq!(
            found(note, true, Some(first.clone()), "gate-notes"),
            ["source gate-notes"]
        );
        assert_eq!(
            found_with_source(note, true, Some(first), "**bold**")[0].1,
            some("**bold**")
        );
    }

    /// Through the Reader as it draws: a phrase after a short link (the layout puts blanks
    /// after it) is found, and field rows are searched in the words they show (`hit points`,
    /// `Yes`), not their source (`hit_points`, `true`). Each count stands beside one that
    /// differs in the same words.
    #[test]
    fn a_find_in_a_reader_searches_what_it_draws() {
        use crate::fixtures::Seed;
        use crate::gui::harness::Shell;
        use crate::gui::kit::find::{FindBar, FindHandle};
        use gpui::{IntoElement as _, ParentElement as _, Styled as _, div};
        let mut shell = Shell::new("markdown-find", Seed::Empty);
        let find = FindHandle::default();
        let draw = find.clone();
        shell.update(move |root, _, cx| {
            let find = draw.clone();
            root.pages.reader.preview = Some(std::rc::Rc::new(move |_, _, _| {
                div()
                    .flex()
                    .flex_col()
                    .w(gpui::px(600.0))
                    .child(FindBar::new("find", &find))
                    .child(
                        super::super::Markdown::new(
                            "prose",
                            "See [A](https://example.org) gate, and Café 🐉 東京.\n",
                        )
                        .find(&find),
                    )
                    .child(
                        super::super::Markdown::new(
                            "fields",
                            "| Field | Value |\n| --- | --- |\n| hit_points | 22 |\n| flying | true |\n",
                        )
                        .fields()
                        .find(&find),
                    )
                    .into_any_element()
            }));
            cx.notify();
        });
        let opened = find.clone();
        shell.update(move |_, window, cx| opened.open(window, cx));
        let count = |shell: &mut Shell, words: &str| {
            shell.press("ctrl-a");
            shell.type_text(words);
            shell
                .texts()
                .into_iter()
                .map(|(text, _)| text)
                .find(|text| text.contains(" of ") || text == "No matches")
        };
        assert_eq!(count(&mut shell, "A gate").as_deref(), Some("1 of 1"));
        assert_eq!(count(&mut shell, "A  gate").as_deref(), Some("No matches"));
        assert_eq!(count(&mut shell, "東京").as_deref(), Some("1 of 1"));
        assert_eq!(count(&mut shell, "hit points").as_deref(), Some("1 of 1"));
        assert_eq!(
            count(&mut shell, "hit_points").as_deref(),
            Some("No matches")
        );
        assert_eq!(count(&mut shell, "yes").as_deref(), Some("1 of 1"));
        assert_eq!(count(&mut shell, "true").as_deref(), Some("No matches"));
    }
}
