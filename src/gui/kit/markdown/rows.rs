//! The Reader's rows. A row is the prepared blocks of one segment of the note (a paragraph, a
//! heading, one list item, one table, one code block, a blank run: the unit of
//! `note_editor::segments`), made once in the prepare from the parse. The document draws one
//! element for each row, and a row drawn alone looks as it does among the others: every fact it
//! needs is on its blocks (a list item's mark and number, its level, the space after it, all
//! from the parse) or on the row (the block quotes that hold it).
//!
//! A row is not a `DrawnRow`: that is one line of drawn words (rule V, Up and Down).
use super::parse::Block;
use super::source::BlockSource;
use std::ops::Range;

/// One row of a document: its blocks and what it needs to be drawn alone.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// Its blocks, as indices of the prepared blocks. No quote mark is among them: a quote's
    /// start and end lie between rows, and they are the rows' `quotes`.
    pub blocks: Range<usize>,
    /// Its source bytes, in whole lines, when the blocks keep their source (`Source::Tracked`
    /// or `Written`). The rows' starts never go down, so the row at a source byte is a binary
    /// search (`first_from`).
    pub source: Option<Range<usize>>,
    /// How many block quotes hold it. The row draws a bar for each, as wide as its own height,
    /// so the bars of rows one under the other join with no gap.
    pub quotes: usize,
    /// The kinds of Tab stop its blocks can draw (`placed::TabRows`).
    pub stops: Stops,
}

/// The kinds of Tab stop a row's blocks can draw; which of them are Tab stops depends on the
/// document (`Stops::any`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Stops {
    /// A link that goes somewhere.
    pub links: bool,
    /// A figure, which opens full size.
    pub figures: bool,
    /// A task's box.
    pub tasks: bool,
    /// A roll table's Roll button and typed roll.
    pub controls: bool,
    /// A foldable callout's fold control.
    pub folds: bool,
    /// An embed's `From` link or the editor's action to repair it.
    pub embeds: bool,
}

impl Stops {
    fn of(block: &Block) -> Self {
        let active = |link: &super::parse::Link| {
            !matches!(link.target, crate::markdown_view::LinkTarget::Missing(_))
        };
        match block {
            Block::Paragraph(paragraph) => Self {
                links: paragraph.links.iter().any(active),
                tasks: paragraph.task.is_some() && paragraph.task_source.is_some(),
                folds: paragraph.fold.is_some(),
                ..Self::default()
            },
            Block::Section { fold, .. } => Self {
                folds: fold.is_some(),
                ..Self::default()
            },
            Block::Figures(figures, _) => Self {
                figures: !figures.is_empty(),
                ..Self::default()
            },
            Block::Table(table) => Self {
                links: table.links.values().flatten().any(active),
                controls: matches!(table.roll(), Some(Ok(_))),
                ..Self::default()
            },
            Block::Embed(embed) => Self {
                embeds: embed.interactive(),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            links: self.links || other.links,
            figures: self.figures || other.figures,
            tasks: self.tasks || other.tasks,
            controls: self.controls || other.controls,
            folds: self.folds || other.folds,
            embeds: self.embeds || other.embeds,
        }
    }

    /// Whether the row holds a Tab stop in a document whose links and figures are Tab stops
    /// (`linked`: it knows its scroll column) and whose task boxes are (`ticked`). A roll table's
    /// controls, a callout's fold control and an embed's `From` link always are.
    pub fn any(self, linked: bool, ticked: bool) -> bool {
        (linked && (self.links || self.figures))
            || (ticked && self.tasks)
            || self.controls
            || self.folds
            || self.embeds
    }
}

/// A row of the document, by its place in the rows: what a drawn block's geometry is kept under
/// (`source::Presses`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RowAt(pub usize);

/// The rows of prepared `blocks`. `lines[at]` is the first byte of the line where block `at`
/// starts (in the source when the blocks keep it, else in the parsed words), or `None` for a
/// block with no place of its own: a block joins the row before it while it starts on that
/// row's line, and a quote mark ends the row. In written spacing every block starts where its
/// segment starts (`segments_and_reader_blocks_start_on_the_same_lines`), so each row is one
/// segment; a segment whose line opens a quote (`- > words`) is a row on each side of the mark.
pub(super) fn rows(
    blocks: &[Block],
    lines: &[Option<usize>],
    sources: Option<&[Option<BlockSource>]>,
) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut quotes = 0_usize;
    // The open row: its first block, and the line it started on.
    let mut open: Option<(usize, Option<usize>)> = None;
    let close = |rows: &mut Vec<Row>, open: &mut Option<(usize, Option<usize>)>, end, quotes| {
        let Some((first, _)) = open.take() else {
            return;
        };
        let source = sources.map(|sources| {
            let mut starts = sources[first..end].iter().flatten();
            match starts.next() {
                Some(block) => starts.fold(block.range.start.0..block.range.end.0, |row, block| {
                    row.start.min(block.range.start.0)..row.end.max(block.range.end.0)
                }),
                // A row with no source of its own sits where the row before it ends.
                None => {
                    let end = rows
                        .last()
                        .and_then(|row| row.source.as_ref())
                        .map_or(0, |row| row.end);
                    end..end
                }
            }
        });
        let stops = blocks[first..end]
            .iter()
            .fold(Stops::default(), |stops, block| stops.or(Stops::of(block)));
        rows.push(Row {
            blocks: first..end,
            source,
            quotes,
            stops,
        });
    };
    for (at, block) in blocks.iter().enumerate() {
        match block {
            Block::QuoteStart => {
                close(&mut rows, &mut open, at, quotes);
                quotes += 1;
                continue;
            }
            Block::QuoteEnd => {
                close(&mut rows, &mut open, at, quotes);
                quotes = quotes.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        let line = lines.get(at).copied().flatten();
        match open {
            Some((_, open_line)) if line.is_none() || line == open_line => {}
            _ => {
                close(&mut rows, &mut open, at, quotes);
                open = Some((at, line));
            }
        }
    }
    close(&mut rows, &mut open, blocks.len(), quotes);
    rows
}

/// A document's rows with the blocks and block sources they index.
#[derive(Clone, Copy)]
pub(super) struct Document<'a> {
    pub rows: &'a [Row],
    pub blocks: &'a [Block],
    pub sources: Option<&'a [Option<BlockSource>]>,
}

/// Row `a` of `old` draws as row `b` of `new` does, at one measure key: the same blocks drawn
/// the same way (`Block::drawn_eq`), each over as many source lines, in as many quotes, and
/// both the document's last or neither (field rows end with no space). Their source places may
/// differ: a row below an edit keeps its height.
pub(super) fn same(old: Document<'_>, a: usize, new: Document<'_>, b: usize) -> bool {
    let (one, other) = (&old.rows[a], &new.rows[b]);
    let lines = |document: Document<'_>, at: usize| {
        document
            .sources
            .and_then(|sources| sources.get(at)?.as_ref())
            .map(|source| source.line_count)
    };
    one.quotes == other.quotes
        && one.blocks.len() == other.blocks.len()
        && (one.blocks.end == old.blocks.len()) == (other.blocks.end == new.blocks.len())
        && one
            .blocks
            .clone()
            .zip(other.blocks.clone())
            .all(|(x, y)| old.blocks[x].drawn_eq(&new.blocks[y]) && lines(old, x) == lines(new, y))
}

/// The first of `rows` whose source starts at or after byte `at`: every row before it starts
/// before `at`. Rows with no source (an untracked document) count as starting at 0.
pub(super) fn first_from(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.source.as_ref().is_some_and(|source| source.start < at))
}

/// The first row whose source starts strictly after byte `at`.
fn after(rows: &[Row], at: usize) -> usize {
    rows.partition_point(|row| row.source.as_ref().is_some_and(|source| source.start <= at))
}

/// The row at a source byte, clamped to the rows this view draws.
pub(super) fn containing(rows: &[Row], drawn: Range<usize>, at: usize) -> Option<usize> {
    (!drawn.is_empty()).then(|| {
        after(rows, at)
            .saturating_sub(1)
            .clamp(drawn.start, drawn.end - 1)
    })
}

/// Rows starting in `range`. An empty editor hole takes the rows at its start.
pub(super) fn in_range(rows: &[Row], range: &Range<usize>) -> Range<usize> {
    let first = first_from(rows, range.start);
    let end = if range.is_empty() {
        after(rows, range.start)
    } else {
        first_from(rows, range.end)
    };
    first..end.max(first)
}

/// The row that block `at` is in.
pub(super) fn row_of(rows: &[Row], at: usize) -> RowAt {
    RowAt(rows.partition_point(|row| row.blocks.end <= at))
}
