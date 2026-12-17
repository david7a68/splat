//! What a find searches in a document: the words it shows, each match kept where it is drawn.
//!
//! One function (`matches`) serves the Reader and the note editor. A drawn block is searched
//! in its shown words (a paragraph's text, a table's cells, a section's title), so a match may
//! cross a mark that is not drawn (`**bold** word`, a link's label next to other words), and
//! words that are not drawn (a link's target, a hidden comment, a URL) are not found. The note
//! editor supplies the same projection it uses for text input. In Source, Find searches
//! the Markdown of every block this editor shows.
//!
//! Each match (`Match`) keeps its block and its place in what the block draws (bytes of a
//! paragraph's shown words, a table's cell, a block drawn whole), from which its mark is drawn,
//! and apart from that a source byte (`anchor`) for its reveal and for the find to keep the
//! current match by what it is, not by its number. A shown word that has no exact source (a
//! callout's title, drawn for its mark) is marked where it is drawn all the same.
use super::parse::Block;
use super::source::{BlockSource, ShownByte, SourceByte};
use crate::gui::kit::{field::AreaLines, find::Needle};
use gpui::{App, Bounds, Entity, Pixels};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::projection::Projection;
use std::ops::Range;
use std::sync::Arc;

/// A document as it is drawn: its prepared blocks, each with its source when the blocks keep it,
/// the whole source, and the part of it the note editor has open.
pub(super) struct Shown<'a> {
    pub blocks: &'a [Block],
    pub sources: Option<&'a [Option<BlockSource>]>,
    pub source: &'a str,
    pub hole: Option<Range<usize>>,
    pub input: Option<&'a Input>,
}

/// The open block's text and layout. A cell leaves the table drawn, so Find uses
/// its ordinary cell matches and marks there.
pub(crate) struct Input {
    pub range: Range<usize>,
    pub cell: Option<splat_content_ui::note_editor::table::Cell>,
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
        self.editor
            .read(cx)
            .range_to_bounds(&(here..here))
            .map(|bounds| bounds.top())
    }

    /// As for the Reader's matches, visit only the rows on screen. Each match's
    /// source range can include markup between its words.
    pub(in crate::gui::kit) fn tint(
        &self,
        found: &[Match],
        clip: Bounds<Pixels>,
        cx: &App,
        mut each: impl FnMut(usize, Bounds<Pixels>),
    ) {
        if self.cell.is_some() {
            return;
        }
        let input = self.editor.read(cx);
        let len = self
            .projection
            .as_ref()
            .map_or(self.range.len(), |map| map.text().len());
        let Some(lines) = AreaLines::visible(input, clip, len) else {
            return;
        };
        let start = |at| {
            self.range.start
                + self
                    .projection
                    .as_ref()
                    .map_or(at, |map| map.source(at, true))
        };
        let visible = start(lines.shown.start)..start(lines.shown.end);
        // A match can start above the clip and wrap into view.
        let first = found
            .partition_point(|m| m.anchor < visible.start)
            .saturating_sub(1);
        for (at, m) in found.iter().enumerate().skip(first) {
            if m.anchor >= visible.end {
                break;
            }
            let Place::Source(range) = &m.place else {
                continue;
            };
            let shown = self.local(range.start)..self.local(range.end);
            lines.each(input, &shown, |part| each(at, part));
        }
    }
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
    /// changes, as the parser carried them (`source::Map`). `None` where they are not one exact
    /// run (a match across a mark or a link, a field or a title drawn in other words): no
    /// replace reaches it.
    pub source: Option<Range<usize>>,
}

impl Match {
    /// Cells on the same row share a scroll anchor. Use the exact source
    /// position when choosing the selected occurrence or the next replacement.
    pub(crate) fn start(&self) -> usize {
        self.source.as_ref().map_or(self.anchor, |r| r.start)
    }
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
    /// The extent in the open block's source. Can span hidden markup.
    Source(Range<usize>),
}

/// The matches of `query` in a paragraph's drawn `text`, as shown bytes: what the layout adds
/// with no source of its own (the blanks after a short link, a link's icon) is left out of the
/// words searched, so a phrase is found across it. O(the text).
fn searched(text: &str, map: &super::source::Map, query: &Needle) -> Vec<Range<usize>> {
    if map.additions().next().is_none() {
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
    for added in map.additions() {
        keep(at..added.start, &mut words, &mut shown);
        at = added.end;
    }
    keep(at..text.len(), &mut words, &mut shown);
    shown.push(text.len());
    query
        .matches(&words, 0..words.len())
        .into_iter()
        .map(|range| shown[range.start]..shown[range.end - 1] + 1)
        .collect()
}

/// A block drawn whole (a section's title, field rows): one match for each of its `count`
/// matches, marked on its rows. Its words are not drawn as they are written, so no replace
/// reaches them.
fn whole(found: &mut Vec<Match>, block: usize, count: usize, range: Range<usize>) {
    found.extend((0..count).map(|_| Match {
        block,
        place: Place::Whole,
        anchor: range.start,
        source: None,
    }));
}

/// The source bytes of shown bytes `shown` of words whose map is `map`: only when they are one
/// run of the source that holds the shown words byte for byte. The parser carries where words
/// are (`source::Map`); nothing here finds them again by comparing text, so a match across a
/// mark or beside a link's hidden target has no source and no replace reaches it.
pub(super) fn exact_source(
    map: &super::source::Map,
    words: &str,
    shown: Range<usize>,
    source: &str,
) -> Option<Range<usize>> {
    let SourceByte(start) = map.at(ShownByte(shown.start), false)?;
    let SourceByte(end) = map.at(ShownByte(shown.end), true)?;
    (source.get(start..end)? == words.get(shown)?).then_some(start..end)
}

impl Shown<'_> {
    /// Both an open paragraph and an open table cell use the input's display
    /// map. Only source bytes that hold the entire displayed match can change.
    fn input_matches(
        &self,
        range: &Range<usize>,
        within: &Range<usize>,
        query: &Needle,
        mut report: impl FnMut(Range<usize>, Option<Range<usize>>),
    ) {
        let part = range.start.max(within.start)..range.end.min(within.end);
        let Some(map) = self.input.and_then(|input| input.projection.as_deref()) else {
            for source in query.matches(self.source, part) {
                report(source.clone(), Some(source));
            }
            return;
        };
        let text = map.text();
        for visible in query.matches(text, 0..text.len()) {
            let start = range.start + map.source(visible.start, false);
            let end = range.start + map.source(visible.end, true);
            if start >= part.start && end <= part.end {
                let exact =
                    (self.source.get(start..end) == Some(&text[visible])).then_some(start..end);
                report(start..end, exact);
            }
        }
    }
}

/// The matches of `query` in the words `shown` draws within source bytes `within`, in draw
/// order (by block). It costs O(length of the words + matches), once for each change of the
/// words, the query or the open block: never on a frame that changes nothing.
pub(super) fn matches(shown: &Shown<'_>, within: Range<usize>, query: &Needle) -> Vec<Match> {
    let mut found = Vec::new();
    let cell = shown.input.and_then(|input| input.cell);
    let hole = shown
        .hole
        .clone()
        .filter(|hole| cell.is_none() && hole.start < within.end && within.start < hole.end);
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
            shown.input_matches(&hole, &within, query, |range, source| {
                found.push(Match {
                    block,
                    anchor: range.start,
                    source,
                    place: Place::Source(range),
                });
            });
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
                        let source = exact_source(
                            map,
                            &paragraph.words.text,
                            shown_range.clone(),
                            shown.source,
                        );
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
                for (row, start) in block_source.rows.iter().enumerate().take(table.rows.len()) {
                    if !inside(start.0) {
                        continue;
                    }
                    for position in 0..table.columns.len() {
                        if let Some(input) = shown.input
                            && cell.is_some_and(|cell| {
                                cell.table == range.start
                                    && cell.row == row
                                    && cell.column == position
                            })
                        {
                            shown.input_matches(&input.range, &within, query, |span, source| {
                                found.push(Match {
                                    block: at,
                                    place: Place::Cell { row, position },
                                    anchor: span.start,
                                    source,
                                });
                            });
                            continue;
                        }
                        let cell = table.cell(row, position);
                        // The cell's own map, only while it draws its own words.
                        let map = table
                            .sources
                            .get(row)
                            .and_then(|maps| maps.get(table.columns[position]))
                            .filter(|_| {
                                table.rows[row]
                                    .get(table.columns[position])
                                    .map(String::as_str)
                                    == Some(cell)
                            });
                        for range in query.matches(cell, 0..cell.len()) {
                            found.push(Match {
                                block: at,
                                place: Place::Cell { row, position },
                                anchor: start.0,
                                source: map
                                    .and_then(|map| exact_source(map, cell, range, shown.source)),
                            });
                        }
                    }
                }
            }
            Block::Fields(rows) => {
                if !inside(range.start) {
                    continue;
                }
                let count = rows
                    .iter()
                    .flat_map(|row| super::field_row(row))
                    .map(|cell| query.matches(&cell, 0..cell.len()).len())
                    .sum();
                whole(&mut found, at, count, range);
            }
            Block::Section { title, .. } => {
                if !inside(range.start) {
                    continue;
                }
                let count = query.matches(title, 0..title.len()).len();
                whole(&mut found, at, count, range);
            }
            // A figure's caption is its paragraph's words, searched there; a managed block's
            // name, a heading's jump words, rules, gaps and hidden lines are not the note's words.
            // An embed's words are its own reader's, which the find searches too (`Draw::embed`).
            Block::Embed(_)
            | Block::Gap(_)
            | Block::Blank
            | Block::Hidden { .. }
            | Block::Managed(_)
            | Block::Rule { .. }
            | Block::Heading(_)
            | Block::Anchor(_)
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
    use super::super::parse::{Inputs, Source, prepare};
    use super::*;
    use crate::gui::kit::v_flex;

    /// Each match of `query` in `markdown`, as the reader or editor draws it, with the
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

    /// The source bytes a replace of each match changes (`Match::source`).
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
            &Inputs::reader(if written {
                Source::Written
            } else {
                Source::Tracked
            }),
        );
        let shown = Shown {
            blocks: &prepared.blocks,
            sources: prepared.source.as_deref(),
            source: markdown,
            hole,
            input: None,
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
        // The first frame of a note can precede the campaign index. Only
        // the two labels are replaceable, even when they repeat the target.
        let links =
            "[[Jon Reed|Jon Reed]]\n\n| Name | Job |\n| --- | --- |\n| [[Jon Reed\\|Jon]] | Sail |";
        for view in [Source::Visual, Source::Written, Source::Note] {
            let prepared = prepare(links, &Inputs::reader(view));
            let shown = Shown {
                blocks: &prepared.blocks,
                sources: prepared.source.as_deref(),
                source: links,
                hole: None,
                input: None,
            };
            let hits = matches(&shown, 0..links.len(), &Needle::new("Jon"));
            let labels = links.match_indices("|Jon").map(|(i, _)| Some(i + 1..i + 4));
            assert_eq!(
                hits.into_iter().map(|hit| hit.source).collect::<Vec<_>>(),
                labels.collect::<Vec<_>>(),
                "only the two labels before the index loads"
            );
        }
        let note = "Café 🐉 東京: the **bold** word and [the gate](gate-notes) here.\n\n\
                    A [label](https://gate.example) and %% the gate is a trap %% done.\n\n\
                    | Who | Where | See |\n| --- | --- | --- |\n\
                    | Ash | the ash gate | [Ford](ford-notes) |\n\
                    | Bo | [ir**on**](iron) | an iron bar | spare tusk |\n\n\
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
        // A replace changes the source bytes that hold a match as it is drawn, as the parser
        // carried them: a link's label, in a paragraph or a cell. Not a match across a mark,
        // even where a link's hidden target holds the same words.
        let some = |words: &str| Some(words.to_owned());
        assert_eq!(replaced(note, "the gate"), [some("the gate")]);
        assert_eq!(replaced(note, "東京"), [some("東京")]);
        assert_eq!(replaced(note, "bold word"), [None]);
        assert_eq!(replaced(note, "bold"), [some("bold")]);
        assert_eq!(replaced(note, "ash"), [some("Ash"), some("ash")]);
        assert_eq!(found(note, true, None, "ford"), ["1,2=Ford"]);
        assert_eq!(replaced(note, "ford"), [some("Ford")]);
        assert_eq!(replaced(note, "iron"), [None, some("iron")]);
        assert_eq!(replaced(note, "on"), [some("on"), some("on"), some("on")]);
        // A cell past the head's (`parse::excess_cells`) is found and replaced as any other.
        assert_eq!(found(note, true, None, "tusk"), ["2,3=spare tusk"]);
        assert_eq!(replaced(note, "tusk"), [some("tusk")]);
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
                v_flex()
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
                .visible_words()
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
