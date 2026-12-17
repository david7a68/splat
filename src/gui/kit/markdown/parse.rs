//! Markdown made into the reader's blocks: the links resolved, the figures found, each
//! paragraph's words styled. Nothing here lays out or draws; `super` draws the blocks.
mod literal;
use super::rows::{self, Row};
use super::source::{self, BlockSource, Lines, Map, ShownByte, SourceByte};
use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{L, M, S, Type, XL, XS, colors};
use crate::markdown_view::{FILE_LINK, LinkTarget};
use gpui::{Hsla, Pixels};
use pulldown_cmark::{CowStr, Event, HeadingLevel, Tag, TagEnd};
use splat_content_ui::note_editor::{callout, excess_cells};
use std::borrow::Cow;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

/// The text shown in place of a folded comment.
pub(super) const COMMENT_MARK: &str = "\u{22ef}";

/// How a stretch of words looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// The face: its family, weight and style (its size is its paragraph's).
    pub role: Type,
    pub color: Hsla,
    pub underline: bool,
    pub struck: bool,
    /// The fill behind code among words.
    pub fill: Option<Hsla>,
    /// Italic in the chosen face and weight, including bold italic.
    pub slant: bool,
    /// Set in the icon font (a task's box, a missing link's warning).
    pub icon: bool,
    /// Inside strong marks (`**`) and inside emphasis marks (`*`), as the words say: a
    /// heading's words show no bold of their own and a quote's no slant of their own, but they
    /// hold the marks all the same (the Markdown keys' guard reads them).
    pub strong: bool,
    pub emphasis: bool,
}

impl Look {
    fn plain(role: Type, color: Hsla) -> Self {
        Self {
            role,
            color,
            underline: false,
            struck: false,
            fill: None,
            slant: false,
            icon: false,
            strong: false,
            emphasis: false,
        }
    }
}

pub(super) type Looks = Vec<(Range<usize>, Look)>;

/// Styled words: their text and the look of each stretch, in order and covering all of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    pub text: String,
    pub looks: Looks,
    pub(super) source: Option<Rc<Map>>,
    /// The tallest line any stretch asked for.
    pub line: Pixels,
}

impl Words {
    fn append(&mut self, words: &str, look: Look, line: Pixels) {
        if words.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(words);
        self.looks.push((start..self.text.len(), look));
        self.line = self.line.max(line);
    }

    fn append_event(
        &mut self,
        words: &str,
        look: Look,
        line: Pixels,
        parsed: &str,
        range: Range<usize>,
        source: Option<&Map>,
    ) {
        self.append(words, look, line);
        if let Some(source) = source {
            Rc::make_mut(self.source.get_or_insert_with(Rc::default))
                .append_words(source, words, parsed, range);
        }
    }

    fn append_code(
        &mut self,
        text: &CowStr<'_>,
        look: Look,
        line: Pixels,
        parsed: &str,
        range: Range<usize>,
        source: Option<&Map>,
    ) {
        if let Some(source) = source
            && let Some(range) = splat_content::markdown_events::borrowed_range(text, parsed)
        {
            self.append_event(text, look, line, parsed, range, Some(source));
        } else {
            self.append(text, look, line);
            if let Some(source) = source {
                let map = Rc::make_mut(self.source.get_or_insert_with(Rc::default));
                source::code_span(map, text, parsed, range, source);
            }
        }
    }

    /// Only `shorten` calls this: it cuts the paragraph's links with the words.
    fn truncate(&mut self, len: usize) {
        self.text.truncate(len);
        self.looks
            .truncate(self.looks.partition_point(|(range, _)| range.start < len));
        if let Some((range, _)) = self.looks.last_mut() {
            range.end = range.end.min(len);
        }
        if let Some(map) = &mut self.source {
            *Rc::make_mut(map) = map.slice(0..len);
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The words cut at byte `cut` (a stretch boundary) into the head and the rest.
    fn split(self, cut: usize) -> (Self, Self) {
        let part = |range: Range<usize>| Words {
            text: self.text[range.clone()].to_owned(),
            looks: self
                .looks
                .iter()
                .filter(|(stretch, _)| stretch.start < range.end && stretch.end > range.start)
                .map(|(stretch, look)| {
                    (
                        stretch.start.max(range.start) - range.start
                            ..stretch.end.min(range.end) - range.start,
                        *look,
                    )
                })
                .collect(),
            source: self.source.as_ref().map(|map| Rc::new(map.slice(range))),
            line: self.line,
        };
        (part(0..cut), part(cut..self.text.len()))
    }
}

/// A control of a document (a link, a figure, a task box, a roll table's Roll button), by the
/// source byte it starts at: what a held press (`Held`) is on. Only the preparation makes one
/// (`Controls::at`), from the map of the shown words to the source, so a new link index or new
/// art that draws the same words another way, and adds or takes away other controls, keeps this
/// one. Two controls of one preparation never share a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Control(SourceByte);

impl Control {
    /// The source byte the control starts at.
    pub(super) fn source(self) -> SourceByte {
        self.0
    }
}

/// The controls one preparation made, by their source bytes, and where each one's own source
/// ends: the one maker of `Control`.
#[derive(Default)]
struct Controls(std::collections::HashMap<SourceByte, SourceByte>);

impl Controls {
    /// The control whose own words are the bytes `at` of the parsed words, or none when `map`
    /// does not place its start or another control starts there: those words are then not a
    /// control. Words that the preparation rewrites into more than one control are a fault of
    /// the rewrite (`world::with_links` gives its messages as plain words).
    fn at(&mut self, map: &Map, at: Range<usize>) -> Option<Control> {
        let byte = map.at(ShownByte(at.start), false)?;
        let end = map
            .at(ShownByte(at.end), true)
            .filter(|end| end.0 >= byte.0)
            .unwrap_or(byte);
        let new = !self.0.contains_key(&byte);
        debug_assert!(new, "two controls start at source byte {}", byte.0);
        new.then(|| {
            self.0.insert(byte, end);
            Control(byte)
        })
    }
}

/// Where each control of one preparation starts and ends in the source: what a change of the
/// words must leave whole for the control to stay the same one (`controls::Controls::carry`).
#[derive(Default)]
pub(super) struct Spans(std::collections::HashMap<SourceByte, SourceByte>);

impl Spans {
    /// The source bytes of `control`'s own words.
    pub fn span(&self, control: Control) -> Range<usize> {
        let start = control.source().0;
        start..self.0.get(&control.source()).map_or(start, |end| end.0)
    }
}

/// A link in a paragraph's words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    /// Its bytes in the words.
    pub range: Range<usize>,
    pub target: LinkTarget,
    pub control: Control,
}

impl Link {
    /// The same link drawn the same way, wherever its source lies.
    fn drawn_eq(&self, other: &Self) -> bool {
        self.range == other.range && self.target == other.target
    }
}

/// An image in the flow of a note.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Figure {
    pub path: PathBuf,
    pub control: Control,
}

/// One paragraph: a list item's words, a heading, a code block or prose.
#[derive(Clone, Debug)]
pub(crate) struct Paragraph {
    pub words: Words,
    /// The links in the words, by their bytes.
    pub links: Vec<Link>,
    /// A list item's mark (a bullet, a number, a task's box) in its own column, or in a plan
    /// row's words a missing link's icon.
    pub lead: Option<Words>,
    /// A task's box: whether it is done.
    pub task: Option<bool>,
    /// A task box's control, at its `[`, when the blocks keep their source.
    pub task_source: Option<Control>,
    /// A list item's words' first byte in a written document's source, after the item's mark
    /// (`note_editor::Segment::mark`): the stop of the mark for Up and Down (rule V), and
    /// where a note editor's open item starts.
    pub words_at: Option<usize>,
    /// How many lists it is in. Its words keep their item's edge.
    pub depth: usize,
    /// The space after it.
    pub after: Pixels,
    /// The type size of its words.
    pub size: Pixels,
    pub section_rule: bool,
    /// A complete code block, distinct from an inline code span.
    pub code_block: bool,
    /// A foldable callout's fold control (`[!kind]-` or `[!kind]+`), on the paragraph that
    /// holds its title.
    pub fold: Option<FoldMark>,
}

/// A foldable callout's fold control, as one preparation drew it: the control (its marker's
/// bytes), the callout's identity in its document (`FoldKey`), whether the callout is open, and
/// the source bytes of its body (after its title line, to the quote's end).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FoldMark {
    pub control: Control,
    pub key: FoldOf,
    pub open: bool,
    /// Open only because a find's words match in its body: the DM's own state is closed.
    pub found: bool,
    pub body: Range<usize>,
}

impl FoldMark {
    /// The DM's own state, without the find: closed while the DM has not opened it.
    pub(crate) fn closed_by_dm(&self) -> bool {
        !self.open || self.found
    }
}

/// What a fold control folds: a callout the reader holds (Read), or a heading's section, by the
/// start of the heading's line in the document (`Markdown::heading_folds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FoldOf {
    Callout(FoldKey),
    Heading(usize),
}

#[cfg(test)]
impl FoldOf {
    /// The callout's key, for a test that has only callouts.
    pub(crate) fn callout(self) -> FoldKey {
        match self {
            Self::Callout(key) => key,
            Self::Heading(_) => panic!("the fold of a heading, not of a callout"),
        }
    }
}

/// One foldable callout of a document's words: its place among every foldable callout of the
/// source, in order (also one inside a closed callout, which draws nothing), and its title
/// line's words. A reader holds a callout another way than written by this key, so the state
/// stays with its callout while the callouts around it open and close; a callout the key does
/// not find again (another callout before it, its title changed) is as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FoldKey {
    pub at: usize,
    pub title: u64,
}

/// How the reader holds one foldable callout, by its key: the one input a preparation reads
/// for it (`Inputs::folds`). The DM's state is the written one (`-` closed,
/// `+` open) unless `flipped`; `found` opens one the DM keeps closed while a find matches in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FoldState {
    pub flipped: bool,
    pub found: bool,
}

/// No callout held another way: each as its marker says.
pub(crate) fn as_written(_: FoldKey) -> FoldState {
    FoldState::default()
}

/// A table's cells, its shown columns, and its roll marker.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub rows: Vec<Vec<String>>,
    /// The inline marks of each cell, in the same row and column order as its text.
    pub looks: Vec<Vec<Looks>>,
    /// Link ranges are local to the cell. Controls still use the document's source bytes.
    pub links: std::collections::BTreeMap<(usize, usize), Vec<Link>>,
    /// Each cell's map from its words to the source, by row and column as `rows` holds them:
    /// the parser carries where a cell's words are, so a find's replace changes only bytes
    /// that hold the words drawn. Empty when the source is not tracked; a cell drawn in other
    /// words than its own (a dice header, a compact table's Yes) has no map.
    pub sources: Vec<Vec<Map>>,
    pub columns: Vec<usize>,
    /// An inventory table, shown by its item, quantity, equipment and attunement.
    pub compact: bool,
    /// How it rolls, made once when it is read (`Rolls::of`): its marker and checked rows, or
    /// the warning drawn in their place.
    pub rolls: Option<Result<Rolls, String>>,
    /// Its marker is read from its rows (`roll_table::implied_marker`), not written above it:
    /// it rolls in the reader, and `Add to roll tables` can write its marker.
    pub implied: bool,
    /// The Roll button’s control starts at the table, or at its rule for a linked first heading.
    pub control: Option<Control>,
}

/// A marked table as it rolls: its marker, and its rows checked against its dice, each with its
/// row as written (`roll_table::table_rows_at`). Made once when the table is read, and shared
/// with the Roll's handler, so a draw builds nothing.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rolls {
    pub marker: crate::roll_table::Marker,
    pub rows: std::rc::Rc<[(usize, crate::roll_table::RollRow)]>,
}

impl Rolls {
    /// The one place a table's roll rows are made.
    fn of(
        marker: Result<crate::roll_table::Marker, String>,
        rows: &[Vec<String>],
    ) -> Result<Self, String> {
        #[cfg(test)]
        ROLLS_MADE.with(|made| made.set(made.get() + 1));
        let marker = marker?;
        let rows = crate::roll_table::table_rows_at(&marker.dice, rows)?.into();
        Ok(Self { marker, rows })
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread made a table's roll rows (`Rolls::of`).
    pub(crate) static ROLLS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Table {
    /// What a marked table offers under it: how it rolls when the marker reads and the rows
    /// cover its dice (the Roll button and a typed roll), else the warning drawn in their place.
    /// The one decision between controls and a warning (`Draw::roll_control`, `rows::Stops`).
    pub(crate) fn roll(&self) -> Option<Result<&Rolls, &str>> {
        Some(self.rolls.as_ref()?.as_ref().map_err(String::as_str))
    }

    /// A cell's words as the table shows them.
    pub(crate) fn display<'a>(&self, cell: &'a str) -> &'a str {
        if !self.compact {
            return cell;
        }
        match cell {
            "Link" => "Item",
            "true" => "Yes",
            "false" => "—",
            other => other,
        }
    }

    /// The cell at `row` in shown column `position`.
    pub(crate) fn cell(&self, row: usize, position: usize) -> &str {
        let column = self.columns[position];
        self.display(
            self.rows[row]
                .get(column)
                .map(String::as_str)
                .unwrap_or_default(),
        )
    }

    /// Synthetic labels (a die or a compact inventory's Yes) have no inline marks.
    pub(super) fn cell_looks(&self, row: usize, position: usize) -> &[(Range<usize>, Look)] {
        let column = self.columns[position];
        if self.rows[row]
            .get(column)
            .is_some_and(|text| self.display(text) == text)
        {
            return self.looks[row].get(column).map_or(&[], Vec::as_slice);
        }
        &[]
    }
}

/// One block of a document.
#[derive(Clone, Debug)]
pub(crate) enum Block {
    Gap(Pixels),
    /// Source lines that have no ink in the Reader.
    Blank,
    Hidden {
        comment: bool,
    },
    /// A block the caller manages (`Markdown::managed`), drawn as one muted line with its name.
    Managed(String),
    /// A hairline: a thematic break, or the rule under a heading in the Reader's spacing
    /// (`heading`), which a host may leave out (`Markdown::unruled_headings`).
    Rule {
        heading: bool,
    },
    /// A heading's words: a typed jump to it lands at the next block.
    Heading(String),
    /// A block's id (`^id` at a paragraph's end): a `[[Note#^id]]` jump lands at the next block.
    /// It is never a heading: a heading's key and a block's id never meet (`LinkHeading`).
    Anchor(String),
    /// A section's heading in a document that holds a note's or an entry's sections
    /// (`Inputs::sections`): its title, drawn in the look of its readers' section headings.
    /// `first`: the document starts with it at its reader's top, so it takes no room above.
    Section {
        title: String,
        look: SectionLook,
        first: bool,
        fold: Option<Box<FoldMark>>,
    },
    /// Images before the words of their block, which are their caption.
    Figures(Vec<Figure>, String),
    Paragraph(Box<Paragraph>),
    QuoteStart,
    QuoteEnd,
    Table(Box<Table>),
    /// A compact reader's `Field`/`Value` table, as field rows.
    Fields(Vec<Vec<String>>),
    /// A paragraph that is only an embed of a note or of its heading (`lookup::embed`): the
    /// note's words under `From <note>`, or why it shows nothing.
    Embed(Box<Embed>),
}

/// An embed of a note as one preparation found it (`lookup::embed::shown`, read from the index).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Embed {
    /// The embed's own bytes: its identity, which keys the embedded words' reader.
    pub control: Control,
    /// The reference in the host editor. A borrowed note cannot edit its own embeds.
    pub edit: Option<Range<usize>>,
    pub shown: Embedded,
}

impl Embed {
    pub(super) fn interactive(&self) -> bool {
        self.edit.is_some() || matches!(self.shown, Embedded::Note { .. })
    }
}

/// What an embed draws.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Embedded {
    /// A compact plan in a session. The count belongs to the page.
    Summary(gpui::SharedString),
    /// The note's words, or its heading's, under `From` and a link to the note.
    Note {
        /// The embedded note's file: its words' links resolve from it.
        file: crate::lookup::NoteFile,
        label: gpui::SharedString,
        caption: gpui::SharedString,
        words: gpui::SharedString,
    },
    /// A compact warning that says why it shows nothing (`lookup::embed::Fault`).
    Fault(String),
}

impl Embedded {
    /// A section names both its note and its heading. Keep the note's own
    /// name for rolls and other actions inside the embedded reader.
    fn note(
        file: crate::lookup::NoteFile,
        label: gpui::SharedString,
        heading: Option<&str>,
        words: gpui::SharedString,
    ) -> Self {
        let caption = match heading {
            Some(heading) => format!("{label} · {heading}").into(),
            None => label.clone(),
        };
        Self::Note {
            file,
            label,
            caption,
            words,
        }
    }
}

impl Words {
    /// The same words drawn the same way: their source places aside.
    fn drawn_eq(&self, other: &Self) -> bool {
        self.text == other.text && self.looks == other.looks && self.line == other.line
    }
}

impl Paragraph {
    pub(super) fn drawn_eq(&self, other: &Self) -> bool {
        let Self {
            words,
            links,
            lead,
            task,
            task_source: _,
            words_at: _,
            depth,
            after,
            size,
            section_rule,
            code_block,
            fold,
        } = self;
        words.drawn_eq(&other.words)
            && fold.as_ref().map(|fold| fold.open) == other.fold.as_ref().map(|fold| fold.open)
            && links.len() == other.links.len()
            && links.iter().zip(&other.links).all(|(a, b)| a.drawn_eq(b))
            && match (lead, &other.lead) {
                (Some(lead), Some(other)) => lead.drawn_eq(other),
                (None, None) => true,
                _ => false,
            }
            && *task == other.task
            && *depth == other.depth
            && *after == other.after
            && *size == other.size
            && *section_rule == other.section_rule
            && *code_block == other.code_block
    }
}

impl Block {
    /// The same block drawn the same way, wherever its source lies: an edit above a block moves
    /// its source bytes and changes nothing it draws (`placed::Heights::carry`). Total over the
    /// kinds: a new kind does not compile until it says.
    pub(super) fn drawn_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Block::Gap(a), Block::Gap(b)) => a == b,
            (Block::Rule { heading: a }, Block::Rule { heading: b }) => a == b,
            (Block::Blank, Block::Blank)
            | (Block::QuoteStart, Block::QuoteStart)
            | (Block::QuoteEnd, Block::QuoteEnd) => true,
            (Block::Hidden { comment: a }, Block::Hidden { comment: b }) => a == b,
            (Block::Managed(a), Block::Managed(b))
            | (Block::Heading(a), Block::Heading(b))
            | (Block::Anchor(a), Block::Anchor(b)) => a == b,
            (
                Block::Section {
                    title,
                    look,
                    first,
                    fold,
                },
                Block::Section {
                    title: other,
                    look: other_look,
                    first: other_first,
                    fold: other_fold,
                },
            ) => {
                title == other
                    && look == other_look
                    && first == other_first
                    && fold.is_some() == other_fold.is_some()
            }
            (Block::Figures(a, caption), Block::Figures(b, other)) => {
                caption == other
                    && a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| a.path == b.path)
            }
            (Block::Paragraph(a), Block::Paragraph(b)) => a.drawn_eq(b),
            (Block::Table(a), Block::Table(b)) => {
                let Table {
                    rows,
                    looks,
                    links: _,
                    sources: _,
                    columns,
                    compact,
                    rolls,
                    implied,
                    control: _,
                } = &**a;
                *rows == b.rows
                    && *looks == b.looks
                    && *columns == b.columns
                    && *compact == b.compact
                    && *rolls == b.rolls
                    && *implied == b.implied
            }
            (Block::Fields(a), Block::Fields(b)) => a == b,
            (Block::Embed(a), Block::Embed(b)) => {
                a.shown == b.shown && a.edit.is_some() == b.edit.is_some()
            }
            (
                Block::Gap(_)
                | Block::Blank
                | Block::Hidden { .. }
                | Block::Managed(_)
                | Block::Rule { .. }
                | Block::Heading(_)
                | Block::Anchor(_)
                | Block::Section { .. }
                | Block::Figures(..)
                | Block::Paragraph(_)
                | Block::QuoteStart
                | Block::QuoteEnd
                | Block::Table(_)
                | Block::Fields(_)
                | Block::Embed(_),
                _,
            ) => false,
        }
    }
}

/// How a document's words are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    /// The Reader's prose: `Prose`, or `ProseCompact` in a side panel.
    #[default]
    Reader,
    /// DM screen prose keeps the editable Section’s type and list spacing at all widths.
    Tile,
    /// The Reader's prose one step smaller (`ProseCompact`).
    Compact,
    /// Compact prose in a link card. No nested links, rolls or folds.
    Card,
    /// Compact field rows in `Stat` type (`show_compact`, `show_skills`).
    Dense,
    /// A plan row's words (`show_row_words`): `Body` on `XL` lines; `muted` for a done scene.
    Row { muted: bool },
}

/// What the preparation keeps of the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// Nothing: a plain Reader.
    Untracked,
    /// Each block's source range (a press reports its byte, a hole hides blocks).
    Tracked,
    /// A read-only note keeps the ranges and single line breaks within paragraphs.
    Note,
    /// The ranges, and every source line keeps its line (`Markdown::written`).
    Written,
    /// The editor shows the Markdown of every segment, including the ones outside the input.
    Literal,
    /// The editor's formatted view. Lines keep their source positions and
    /// callouts can fold, as in a read-only document.
    Visual,
}

impl Source {
    fn tracked(self) -> bool {
        self != Source::Untracked
    }

    fn written(self) -> bool {
        self.source_view() || self == Source::Visual
    }

    /// Both read-only and editable notes keep line breaks and links while the index loads.
    fn is_note(self) -> bool {
        self.written() || self == Self::Note
    }

    pub(super) fn source_view(self) -> bool {
        matches!(self, Source::Written | Source::Literal)
    }
}

/// What the preparation reads besides the Markdown.
pub(crate) struct Inputs<'a> {
    pub mode: Mode,
    /// The link index: notes' links resolve in it, and bold words that name one entry link to
    /// Lookup.
    pub index: Option<&'a crate::lookup::ContentIndex>,
    /// The file of the document shown, for its links' resolution.
    pub from: Option<&'a crate::lookup::NoteFile>,
    /// Whether each block keeps its source range, and whether every source line keeps its line.
    pub source: Source,
    /// The local copy of an image a link names, which shows in place.
    pub art: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// The blocks the caller manages: in written spacing, each is one muted line.
    pub managed: Option<splat_content_ui::note_editor::Managed>,
    /// The document holds a note's or an entry's sections, each under its H2 heading: each
    /// such heading is a [`Block::Section`] in the reader's look (`Markdown::sections`).
    pub sections: Option<Sections>,
    /// How the reader holds each foldable callout, by its key (`as_written` for none held
    /// another way). Source view draws every callout whole.
    pub folds: &'a dyn Fn(FoldKey) -> FoldState,
    /// Each heading of the note's own words (outside quotes, lists, footnotes and comments)
    /// that has words under it draws a fold control (`FoldOf::Heading`): when the reader enables heading
    /// folds (`Markdown::heading_folds`).
    pub fold_headings: bool,
    /// The notes shown around this document's embeds, the outermost first and this document
    /// last (`lookup::embed::shown`): a paragraph that is only an embed of a note draws the
    /// note's words. None: every embed is a link.
    pub embeds: Option<&'a [uuid::Uuid]>,
    /// In the formatted editor, the whole source ranges the page presents another way.
    pub previews: Option<&'a super::Previews>,
}

impl Inputs<'_> {
    /// Read prose without a link index or an image resolver.
    pub(super) fn reader(source: Source) -> Self {
        Self {
            mode: Mode::Reader,
            index: None,
            from: None,
            art: &|_| None,
            managed: None,
            sections: None,
            folds: &as_written,
            fold_headings: false,
            embeds: None,
            previews: None,
            source,
        }
    }
}

/// How a document of sections draws their headings (`Markdown::sections`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sections {
    pub look: SectionLook,
    /// The document starts at its reader's top: a first heading takes no room above it.
    pub at_top: bool,
}

/// The look of a section's heading, as its readers draw one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionLook {
    /// A plain note's (World, Lookup): the title (`kit::heading`), with the
    /// note's gap `S` above and below it.
    Note,
    /// An entry's: the title over a rule (`kit::ruled_heading`).
    Entry,
}

/// What the words waiting to become a paragraph link to.
#[derive(Default)]
struct Targets {
    links: Vec<Link>,
    task: Option<bool>,
    task_source: Option<Control>,
    row: bool,
    code_block: bool,
    /// The bytes of the mark that starts the words, in its own column.
    lead: Option<usize>,
    depth: usize,
    span: Option<Range<usize>>,
    heading: Option<(Type, bool)>,
    /// The fold control of the callout whose title these words hold.
    fold: Option<FoldMark>,
}

/// A heading's own marker bytes, its fold control's (`FoldOf::Heading`): its `#` marks, or the
/// underline of an underlined heading. No link starts there.
fn heading_marker(parsed: &str, line: &Range<usize>) -> Range<usize> {
    let words = parsed.get(line.clone()).unwrap_or_default();
    let marks = words.len() - words.trim_start_matches('#').len();
    if marks > 0 {
        return line.start..line.start + marks;
    }
    let under = words.rfind('\n').map_or(0, |at| at + 1);
    line.start + under..line.end
}

/// The headings that fold (`Inputs::fold_headings`), read in the parse's one walk: each heading
/// of the note's own words (outside quotes, lists, footnotes and comments) whose section has
/// words under it draws a fold control on its marks (`FoldOf::Heading`). A section ends at the
/// next such heading of its level or higher, so it is known to have words, or none, only then:
/// its control is given then, to the heading's paragraph. No second parse, and each heading is
/// taken once.
#[derive(Default)]
struct HeadingSections {
    /// The sections being read, the outermost first.
    open: Vec<OpenSection>,
    /// How deep the parse is in quotes, lists and footnotes.
    nest: usize,
}

struct OpenSection {
    level: HeadingLevel,
    /// The heading's own range, and the start of its line.
    range: Range<usize>,
    line: usize,
    /// The heading's paragraph, once made (`HeadingSections::headed`).
    block: Option<usize>,
    /// Whether an event came after the heading inside the section.
    words: bool,
}

impl HeadingSections {
    fn event(
        &mut self,
        event: &Event<'_>,
        range: &Range<usize>,
        in_heading: bool,
        (parsed, comments): (&str, &[Range<usize>]),
        blocks: &mut Blocks,
    ) {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => {
                self.nest += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                self.nest = self.nest.saturating_sub(1);
                return;
            }
            Event::Start(Tag::Heading { level, .. })
                if self.nest == 0 && !commented(comments, range.start) =>
            {
                while self.open.last().is_some_and(|open| open.level >= *level) {
                    let open = self.open.pop().expect("one is open");
                    Self::close(open, range.start, parsed, blocks);
                }
                self.words();
                let line = parsed[..range.start].rfind('\n').map_or(0, |at| at + 1);
                let end = range.start + parsed[range.clone()].trim_end_matches(['\n', '\r']).len();
                self.open.push(OpenSection {
                    level: *level,
                    range: range.start..end,
                    line,
                    block: None,
                    words: false,
                });
                return;
            }
            Event::End(TagEnd::Heading(_)) => return,
            _ if in_heading => return,
            _ => {}
        }
        self.words();
    }

    /// The heading being read is the paragraph `block`.
    fn headed(&mut self, block: usize) {
        if let Some(open) = self.open.last_mut()
            && open.block.is_none()
            && !open.words
        {
            open.block = Some(block);
        }
    }

    /// Every open section has words under it (they are nested: the first one that has them
    /// ends the walk).
    fn words(&mut self) {
        for open in self.open.iter_mut().rev() {
            if open.words {
                break;
            }
            open.words = true;
        }
    }

    /// The parse ends at byte `end`: every open section ends there.
    fn end(&mut self, end: usize, parsed: &str, blocks: &mut Blocks) {
        while let Some(open) = self.open.pop() {
            Self::close(open, end, parsed, blocks);
        }
    }

    /// A section ends at byte `end`: with words under its heading, the heading draws its
    /// control.
    fn close(open: OpenSection, end: usize, parsed: &str, blocks: &mut Blocks) {
        let (true, Some(block)) = (open.words, open.block) else {
            return;
        };
        let Some(control) = blocks.control(heading_marker(parsed, &open.range)) else {
            return;
        };
        let body = parsed[open.range.end..]
            .find('\n')
            .map_or(end, |at| open.range.end + at + 1)
            .min(end);
        let mark = FoldMark {
            control,
            key: FoldOf::Heading(open.line),
            open: true,
            found: false,
            body: body..end,
        };
        match &mut blocks.prepared.blocks[block] {
            Block::Paragraph(paragraph) => paragraph.fold = Some(mark),
            Block::Section { fold, .. } => *fold = Some(Box::new(mark)),
            _ => {}
        }
    }
}

/// Whether byte `at` is inside one of `comments` (in order and apart).
fn commented(comments: &[Range<usize>], at: usize) -> bool {
    comments
        .get(comments.partition_point(|comment| comment.end <= at))
        .is_some_and(|comment| comment.contains(&at))
}

/// The words waiting to be drawn become a paragraph block.
fn paragraph(blocks: &mut Blocks, words: &mut Words, target: &mut Targets, size: Pixels) {
    let span = target.span.take();
    let code_block = std::mem::take(&mut target.code_block);
    let heading = target.heading.take();
    let fold = target.fold.take();
    let line = blocks
        .source
        .written()
        .then(|| heading.map_or(Type::Prose, |(role, _)| role).line_px());
    if words.is_empty() && !(blocks.source.written() && span.is_some()) {
        return;
    }
    let mut links = std::mem::take(&mut target.links);
    let task = target.task.take();
    let task_source = target.task_source.take();
    let mut words = std::mem::take(words);
    let lead = target.lead.take().map(|cut| {
        let (mut mark, rest) = std::mem::take(&mut words).split(cut);
        for Link { range, .. } in &mut links {
            *range = range.start.saturating_sub(cut)..range.end.saturating_sub(cut);
        }
        words = rest;
        if let Some(line) = line {
            mark.line = line;
        } else if !links.is_empty() {
            // A link lifts its paragraph's lines to `XL`: the mark's line with them.
            mark.line = mark.line.max(XL);
        }
        mark
    });
    if let Some(line) = line {
        words.line = line;
    } else if !links.is_empty() {
        // A line with a link is a full target tall.
        words.line = words.line.max(XL);
    }
    if let Some((caret, id)) = block_id(&words, &links) {
        // A `[[Note#^id]]` jump lands here, as on a heading. Only source view shows the id.
        if !blocks.source.source_view() {
            let len = words.text[..caret].trim_end().len();
            shorten(&mut words, &mut links, len);
        }
        blocks.push_at(Block::Anchor(id.to_string()), span.clone());
    }
    blocks.push_at(
        Block::Paragraph(Box::new(Paragraph {
            words,
            links,
            lead,
            task,
            task_source,
            words_at: None,
            depth: target.depth,
            after: S,
            size,
            section_rule: blocks.source.written() && heading.is_some_and(|(_, rule)| rule),
            code_block,
            fold,
        })),
        span,
    );
}

/// The space after the block before, when that block is a list's words.
fn gap_after_listed(blocks: &mut [Block], gap: Pixels) {
    if let Some(Block::Paragraph(paragraph)) = blocks.last_mut()
        && paragraph.depth > 0
    {
        paragraph.after = gap;
    }
}

/// The images found in a block, before its words.
fn figures_block(
    blocks: &mut Blocks,
    figures: &mut Vec<Figure>,
    caption: &Words,
    span: Option<Range<usize>>,
) {
    if !figures.is_empty() {
        blocks.push_at(
            Block::Figures(std::mem::take(figures), caption.text.clone()),
            span,
        );
    }
}

/// How the Reader draws the `[[link]]` being read (`ReaderEvents`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wiki {
    /// Literal syntax outside a note with no index, or across a line break.
    Plain,
    /// The note's own label, before the index can resolve an embed.
    Label,
    /// A link whose own words are drawn.
    Link,
    /// A link whose words the index gave, drawn at its start: its own events are skipped.
    Named,
    /// Plain words the index gave, drawn at its start: its own events are skipped.
    Words,
}

/// The Reader's events: the one parse of a note's words (`note_editor::parse`), with each
/// `[[link]]` drawn as the index resolves it (`ContentIndex::wiki_link`), a `splat-note:`
/// destination to nothing marked missing, and the brackets of a captioned figure
/// (`*caption* ([image](url))`, where the image shows in place) taken away. Every event it
/// changes, drops or adds is inline (words, a link's start and end, or one in a `[[link]]`):
/// each block event passes as the parse gives it, so the blocks, the tables, the headings and
/// the code are the parse's with any index and any art, and every event's range is a range of
/// the words themselves.
struct ReaderEvents<'a, 'i> {
    events: std::iter::Peekable<splat_content::markdown_events::OffsetEvents<'a>>,
    words: &'a str,
    source: Source,
    index: Option<&'i crate::lookup::ContentIndex>,
    from: Option<&'i crate::lookup::NoteFile>,
    art: &'i dyn Fn(&str) -> Option<PathBuf>,
    /// Events made for one of the parse's, to give before the parse's next.
    queued: std::collections::VecDeque<(Event<'a>, Range<usize>)>,
    /// The `[[link]]` being read: its bytes, and how it is drawn.
    wiki: Option<(Range<usize>, Wiki)>,
    /// Where the closing bracket of a figure's brackets is.
    figure_close: Option<usize>,
    /// Bare destination to mark in the source map before drawing its resolved words.
    destination: Option<Range<usize>>,
}

impl<'a, 'i> ReaderEvents<'a, 'i> {
    fn new(words: &'a str, inputs: &'i Inputs<'i>) -> Self {
        Self {
            events: splat_content_ui::note_editor::parse(words).peekable(),
            words,
            source: inputs.source,
            index: inputs.index,
            from: inputs.from,
            art: inputs.art,
            queued: std::collections::VecDeque::new(),
            wiki: None,
            figure_close: None,
            destination: None,
        }
    }

    /// Whether the link that starts at `range` with `destination` is a captioned figure's:
    /// `([image](url))` where the image shows in place.
    fn figure_brackets(
        words: &str,
        art: &dyn Fn(&str) -> Option<PathBuf>,
        range: &Range<usize>,
        destination: &str,
    ) -> bool {
        let bytes = words.as_bytes();
        range.start > 0
            && bytes[range.start - 1] == b'('
            && bytes.get(range.end) == Some(&b')')
            && words[range.clone()].starts_with("[image](")
            && art(destination).is_some()
    }

    /// The `[[link]]` that starts at `range`: the events that draw its start.
    fn wiki_start(&mut self, range: Range<usize>, target: &str, embed: bool, pothole: bool) {
        let single_line = !self.words[range.clone()].contains('\n');
        let resolved = self
            .index
            .filter(|_| single_line)
            .map(|index| index.wiki_link(target, embed, self.from));
        let text = |words: String, at: Range<usize>| (Event::Text(CowStr::from(words)), at);
        match resolved {
            None if single_line && self.source.is_note() => {
                // The parser already gives the label and its exact source bytes.
                // Keep the link usable while Lookup reads the campaign.
                if embed {
                    self.wiki = Some((range, Wiki::Label));
                } else {
                    let target = crate::lookup::WikiLink::target(target);
                    self.start_link(
                        &range,
                        format!("{}{target}", crate::markdown_view::NOTE_LINK),
                    );
                    self.wiki = Some((range, Wiki::Link));
                }
            }
            None => {
                let words = if pothole {
                    self.words[range.clone()]
                        .find('|')
                        .map_or(range.start + 2, |at| range.start + at + 1)
                } else {
                    range.start + 2
                };
                let source = &self.words[range.start..words];
                self.queued
                    .push_back((Event::Text(CowStr::Borrowed(source)), range.start..words));
                self.wiki = Some((range, Wiki::Plain));
            }
            Some(crate::lookup::WikiLink::Words(words)) => {
                self.queued.push_back(text(words, range.clone()));
                self.wiki = Some((range, Wiki::Words));
            }
            Some(crate::lookup::WikiLink::Link { destination, words }) => {
                self.start_link(&range, destination);
                if pothole {
                    self.wiki = Some((range, Wiki::Link));
                } else {
                    // The shown words map to their own bytes where the link holds them.
                    let at = self.words[range.clone()]
                        .rfind(words.as_str())
                        .filter(|_| !words.is_empty())
                        .map_or(range.clone(), |at| {
                            range.start + at..range.start + at + words.len()
                        });
                    self.queued.push_back(text(words, at));
                    self.wiki = Some((range, Wiki::Named));
                }
            }
        }
    }

    fn start_link(&mut self, range: &Range<usize>, destination: String) {
        self.queued.push_back((
            Event::Start(Tag::Link {
                link_type: pulldown_cmark::LinkType::Inline,
                dest_url: CowStr::from(destination),
                title: CowStr::Borrowed(""),
                id: CowStr::Borrowed(""),
            }),
            range.clone(),
        ));
    }
}

impl<'a> Iterator for ReaderEvents<'a, '_> {
    type Item = (Event<'a>, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(event) = self.queued.pop_front() {
                return Some(event);
            }
            let (event, range) = self.events.next()?;
            if splat_content_ui::spelling::destination(&event) {
                self.destination = Some(range.clone());
            }
            if let Some((link, how)) = self.wiki.clone() {
                if matches!(event, Event::End(TagEnd::Link | TagEnd::Image)) && range == link {
                    self.wiki = None;
                    return match how {
                        Wiki::Plain => Some((
                            Event::Text(CowStr::Borrowed(&self.words[link.end - 2..link.end])),
                            link.end - 2..link.end,
                        )),
                        Wiki::Link | Wiki::Named => Some((Event::End(TagEnd::Link), range)),
                        Wiki::Label | Wiki::Words => continue,
                    };
                }
                if matches!(how, Wiki::Named | Wiki::Words) {
                    continue;
                }
            }
            match event {
                Event::Start(
                    Tag::Link {
                        link_type: pulldown_cmark::LinkType::WikiLink { has_pothole },
                        ref dest_url,
                        ..
                    }
                    | Tag::Image {
                        link_type: pulldown_cmark::LinkType::WikiLink { has_pothole },
                        ref dest_url,
                        ..
                    },
                ) => {
                    let embed = matches!(event, Event::Start(Tag::Image { .. }));
                    self.wiki_start(range, dest_url, embed, has_pothole);
                }
                Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }) => {
                    // A relative link to a note (`[Gate](Gate.md)`) is a note link, as Obsidian
                    // follows it.
                    let dest_url = match self
                        .index
                        .and_then(|index| relative_note(&dest_url, index, self.from))
                    {
                        Some(note) => CowStr::from(note),
                        None => dest_url,
                    };
                    let dest_url = match self.index {
                        Some(index) => match index.reader_destination(&dest_url, self.from) {
                            Cow::Owned(marked) => CowStr::from(marked),
                            Cow::Borrowed(_) => dest_url,
                        },
                        None => dest_url,
                    };
                    if Self::figure_brackets(self.words, self.art, &range, &dest_url) {
                        self.figure_close = Some(range.end);
                    }
                    return Some((
                        Event::Start(Tag::Link {
                            link_type,
                            dest_url,
                            title,
                            id,
                        }),
                        range,
                    ));
                }
                Event::Text(text) => {
                    let mut range = range;
                    let mut text = text;
                    if self.figure_close == Some(range.start) && text.starts_with(')') {
                        self.figure_close = None;
                        range.start += 1;
                        text = without_bracket(text, true);
                    }
                    // The opening bracket is the last byte before a figure's link.
                    if text.ends_with('(')
                        && let Some((Event::Start(Tag::Link { dest_url, .. }), link)) =
                            self.events.peek()
                        && link.start == range.end
                        && Self::figure_brackets(self.words, self.art, link, dest_url)
                    {
                        range.end -= 1;
                        text = without_bracket(text, false);
                    }
                    if !text.is_empty() {
                        return Some((Event::Text(text), range));
                    }
                }
                event => return Some((event, range)),
            }
        }
    }
}

/// A callout's title line (`note_editor::callout`), drawn in place of its first line's words:
/// the title in the strong prose face, after the kind in muted words when the title is its own
/// (`Warning · Bridge out`). A foldable one's caret is its fold control (`FoldMark`), drawn
/// beside the words. The kind maps to the marker's bytes and the title to its own. A comment in
/// the line (`comments`, the note's one answer) is left out as the Reader leaves it out
/// everywhere. The source view shows a mark for a comment. If a comment hides the callout
/// marker, there is no title and the function returns false.
fn callout_title(
    words: &mut Words,
    found: &callout::Callout,
    start: usize,
    parsed: &str,
    (prose, line): (Type, Pixels),
    blocks: &Blocks,
    comments: &[Range<usize>],
) -> bool {
    let c = colors();
    let quote = &parsed[start..];
    let at = |range: &Range<usize>| start + range.start..start + range.end;
    let marker = at(&found.marker);
    if !outside(marker.clone(), comments).eq([marker.clone()]) {
        return false;
    }
    let muted = Look::plain(prose, c.muted);
    let mut draw = |text: &str, look: Look, range: Range<usize>| {
        words.append_event(text, look, line, parsed, range, blocks.offsets.as_ref());
    };
    let strong = Look {
        strong: true,
        ..Look::plain(Type::ProseStrong, c.text)
    };
    // The title's words outside the comments, each piece at its own bytes.
    let title = found.title.as_ref().map(|title| {
        let title = at(title);
        outside(title.clone(), comments).collect::<Vec<_>>()
    });
    let title_words = title.as_ref().map(|pieces| {
        pieces
            .iter()
            .map(|piece| &parsed[piece.clone()])
            .collect::<String>()
    });
    if blocks.source.source_view() {
        // The source view draws the line with a faint marker. Each drawn letter is
        // its own source byte, as the Markdown keys' guard reads the words; a comment draws its
        // mark at its start, as the Reader's comments do (`Uncommented`).
        let end = found
            .title
            .as_ref()
            .map_or(marker.end, |title| at(title).start);
        draw(&parsed[marker.start..end], muted, marker.start..end);
        if let Some(title) = &found.title {
            let title = at(title);
            let mark = Look::plain(Type::Small, c.muted);
            let mut from = title.start;
            for piece in outside(title.clone(), comments) {
                if piece.start > from {
                    draw(COMMENT_MARK, mark, from..from);
                }
                draw(&parsed[piece.clone()], strong, piece.clone());
                from = piece.end;
            }
            if from < title.end {
                draw(COMMENT_MARK, mark, from..from);
            }
        }
        return true;
    }
    match (title, title_words) {
        (Some(pieces), Some(title_words)) if !title_words.trim().is_empty() => {
            let kind = found.kind_words(quote);
            if !kind.eq_ignore_ascii_case(title_words.trim()) {
                draw(&format!("{kind} \u{b7} "), muted, marker);
            }
            for piece in pieces {
                draw(&parsed[piece.clone()], strong, piece);
            }
        }
        _ => draw(&found.kind_words(quote), strong, marker),
    }
    true
}

/// The parts of `range` outside the comments (in order and apart, as `comments` gives them),
/// in order: one search for the first comment that can touch it, then only the ones that do.
fn outside(range: Range<usize>, comments: &[Range<usize>]) -> impl Iterator<Item = Range<usize>> {
    let first = comments.partition_point(|comment| comment.end <= range.start);
    let touching = comments[first..]
        .iter()
        .take_while(move |comment| comment.start < range.end);
    let mut at = range.start;
    let mut pieces = Vec::new();
    for comment in touching {
        if comment.start > at {
            pieces.push(at..comment.start);
        }
        at = at.max(comment.end);
    }
    if at < range.end {
        pieces.push(at..range.end);
    }
    pieces.into_iter()
}

/// The Reader's events with Obsidian's comments (`note_editor::comments`) taken out: a word in
/// a comment draws nothing. The reader skips every event wholly inside a comment, so a
/// comment over whole blocks draws none of them. In the editor every source line
/// keeps its line: only the comment's words go, and its start draws the folded comment's mark,
/// as an HTML comment's does.
struct Uncommented<'a, 'c, I> {
    events: I,
    words: &'a str,
    comments: &'c [Range<usize>],
    written: bool,
    queued: std::collections::VecDeque<(Event<'a>, Range<usize>)>,
}

impl<'a, 'c, I: Iterator<Item = (Event<'a>, Range<usize>)>> Uncommented<'a, 'c, I> {
    fn new(events: I, words: &'a str, comments: &'c [Range<usize>], written: bool) -> Self {
        Self {
            events,
            words,
            comments,
            written,
            queued: std::collections::VecDeque::new(),
        }
    }
}

impl<'a, I: Iterator<Item = (Event<'a>, Range<usize>)>> Iterator for Uncommented<'a, '_, I> {
    type Item = (Event<'a>, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(event) = self.queued.pop_front() {
                return Some(event);
            }
            let (event, range) = self.events.next()?;
            if self.comments.is_empty() {
                return Some((event, range));
            }
            // The comments that share bytes with the event, or hold its empty place.
            let first = self
                .comments
                .partition_point(|comment| comment.end <= range.start);
            let touching = self.comments[first..]
                .iter()
                .take_while(|comment| {
                    comment.start < range.end || (range.is_empty() && comment.start <= range.start)
                })
                .cloned()
                .collect::<Vec<_>>();
            if touching.is_empty() {
                return Some((event, range));
            }
            let whole = touching
                .iter()
                .any(|comment| comment.start <= range.start && range.end <= comment.end);
            match event {
                Event::Text(_) => {
                    let mut at = range.start;
                    for comment in touching {
                        if comment.start > at {
                            self.queued.push_back((
                                Event::Text(CowStr::Borrowed(&self.words[at..comment.start])),
                                at..comment.start,
                            ));
                        }
                        if self.written && comment.start >= range.start {
                            self.queued.push_back((
                                Event::InlineHtml(CowStr::Borrowed("<!--")),
                                comment.start..comment.start,
                            ));
                        }
                        at = at.max(comment.end);
                    }
                    if at < range.end {
                        self.queued.push_back((
                            Event::Text(CowStr::Borrowed(&self.words[at..range.end])),
                            at..range.end,
                        ));
                    }
                }
                Event::Code(_) | Event::InlineHtml(_) if whole => {}
                _ if whole && !self.written => {}
                event => return Some((event, range)),
            }
        }
    }
}

/// The destination a relative Markdown link to a note (`Gate.md`, `Places/Gate%20House.md#Door`,
/// `../Gate`) draws, as Obsidian follows it: its `%` escapes read, its path taken from the folder
/// of the note it is in (`from`; the campaign's root without one). A note at that path is a note
/// link to its path, with the heading. A path that starts with `./` or `../` names only that
/// place: none there, or a path that leaves the campaign's folder, is a missing link. Any other
/// path that names no note there is then read from the campaign's root, and then as a name, as
/// a `[[link]]` is. None for a link with a scheme (`https:`, `splat-note:`), one to a place in
/// the same note (`#Door`), and one to a file that is not a note (`map.png`).
pub(crate) fn relative_note(
    destination: &str,
    index: &crate::lookup::ContentIndex,
    from: Option<&crate::lookup::NoteFile>,
) -> Option<String> {
    Some(
        match index.relative_link(destination, from)?.target(index) {
            Ok(note) => format!("{}{note}", crate::markdown_view::NOTE_LINK),
            Err(missing) => format!("{}{missing}", crate::lookup::MISSING_LINK),
        },
    )
}

/// Where an Obsidian block id (` ^id` at the end of a paragraph or a list item) starts in drawn
/// `words`: a `[[Note#^id]]` link lands on its block. The id is the paragraph's own plain words
/// after its last inline part: after every link (`links`, so never in a link's words), and in
/// words with no mark (no code, emphasis, strong, struck or icon look).
fn block_id(words: &Words, links: &[Link]) -> Option<(usize, String)> {
    let text = words.text.trim_end();
    let caret = splat_content_ui::note_draft::headings::block_id_start(text)?;
    let id = &text[caret + 1..];
    let after_links = links.iter().all(|link| link.range.end <= caret);
    let plain = words
        .looks
        .iter()
        .filter(|(range, _)| range.end > caret && range.start < text.len())
        .all(|(_, look)| {
            look.role != Type::Mono
                && !(look.strong || look.emphasis || look.struck || look.icon || look.underline)
                && look.fill.is_none()
        });
    (after_links && plain).then(|| (caret, id.to_owned()))
}

/// The paragraph's words cut to their first `len` bytes, together with every range over them:
/// the looks, the map to the source (`Words::truncate`) and the links, so no range can reach
/// past the words. The one way a paragraph's words get shorter.
fn shorten(words: &mut Words, links: &mut Vec<Link>, len: usize) {
    words.truncate(len);
    links.retain(|link| link.range.start < len);
    for link in links {
        link.range.end = link.range.end.min(len);
    }
}

/// `text` without its first byte (`first`) or its last: an ASCII bracket.
fn without_bracket(text: CowStr<'_>, first: bool) -> CowStr<'_> {
    let part = |words: &str| -> Range<usize> {
        if first {
            1..words.len()
        } else {
            0..words.len() - 1
        }
    };
    match text {
        CowStr::Borrowed(words) => CowStr::Borrowed(&words[part(words)]),
        owned => CowStr::from(owned[part(&owned)].to_owned()),
    }
}

#[cfg(test)]
thread_local! {
    /// How many times a document was prepared (a test reads it: a repaint prepares none).
    pub(crate) static PREPARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) struct PreparedBlocks {
    pub blocks: Vec<Block>,
    pub source: Option<Vec<Option<BlockSource>>>,
    /// The blocks by segment: what the document draws, one element each.
    pub rows: Vec<Row>,
    /// Where the controls' own words are in the source.
    pub spans: Spans,
    /// Every foldable callout of the source, in order: the ones a closed callout hides too.
    pub folds: Vec<FoldKey>,
}

/// The blocks as the parse makes them, before they are put in rows.
struct Parsed {
    blocks: Vec<Block>,
    source: Option<Vec<Option<BlockSource>>>,
    /// The first byte of the line where each block starts (`rows::rows`).
    lines: Vec<Option<usize>>,
}

impl Parsed {
    fn new(tracked: bool) -> Self {
        Self {
            blocks: Vec::new(),
            source: tracked.then(Vec::new),
            lines: Vec::new(),
        }
    }

    fn push(&mut self, block: Block, source: Option<BlockSource>, line: Option<usize>) {
        self.blocks.push(block);
        self.lines.push(line);
        if let Some(sources) = &mut self.source {
            sources.push(source);
        }
    }

    /// Merge the page's previews with the blocks in one walk before measuring
    /// rows or collecting controls. The parse still sees the entire file, so a
    /// reference definition and all positions outside a preview stay intact.
    fn previews(self, items: Option<&super::Previews>, spans: &mut Spans, markdown: &str) -> Self {
        use super::PreviewContent;
        let mut pending = items
            .into_iter()
            .flat_map(super::Previews::items)
            .peekable();
        if pending.peek().is_none() {
            return self;
        }
        let Some(sources) = self.source else {
            return self;
        };
        let mut out = Self::new(true);
        let mut covered = 0;
        for ((block, source), line) in self.blocks.into_iter().zip(sources).zip(self.lines) {
            // Quote boundaries are structural. Keeping them balanced also
            // keeps the indentation of the first row after a preview.
            let Some(start) = line else {
                out.push(block, source, line);
                continue;
            };
            if start < covered {
                continue;
            }
            while pending.next_if(|item| item.range.end <= start).is_some() {}
            let Some(item) = pending.next_if(|item| item.range.contains(&start)) else {
                out.push(block, source, line);
                continue;
            };
            covered = item.range.end;
            let edit = crate::lookup::embed::reference(markdown, start..covered);
            let shown = match &item.content {
                PreviewContent::Hidden | PreviewContent::EmptySection => continue,
                PreviewContent::Warning(words) => Embedded::Fault(words.to_string()),
                PreviewContent::Summary(words) => Embedded::Summary(words.clone()),
                PreviewContent::Embed { file, label, words } => {
                    let heading = edit
                        .clone()
                        .and_then(|at| markdown[at].split_once('#'))
                        .map(|(_, heading)| heading.trim());
                    Embedded::note(file.clone(), label.clone(), heading, words.clone())
                }
            };
            // The embed takes the place of its original link, including its
            // control. The preview's own words are never mapped onto that link.
            let at = SourceByte(start);
            let end = SourceByte(covered);
            spans.0.insert(at, end);
            out.push(
                Block::Embed(Box::new(Embed {
                    control: Control(at),
                    edit: match &shown {
                        Embedded::Summary(_) => None,
                        _ => edit,
                    },
                    shown,
                })),
                Some(BlockSource {
                    range: at..end,
                    line_count: 1,
                    rows: Vec::new(),
                    lines: vec![at],
                }),
                line,
            );
        }
        out
    }

    fn rows(self) -> PreparedBlocks {
        let rows = rows::rows(&self.blocks, &self.lines, self.source.as_deref());
        PreparedBlocks {
            blocks: self.blocks,
            source: self.source,
            rows,
            spans: Spans::default(),
            folds: Vec::new(),
        }
    }
}

struct Blocks {
    prepared: Parsed,
    /// The parsed words' bytes in the source, for every document: each control's place.
    anchors: Map,
    /// The controls made so far (`Controls::at`).
    controls: Controls,
    offsets: Option<Map>,
    lines: Lines,
    source: Source,
}

impl Blocks {
    /// The control whose own words are the bytes `at` of the parsed words (`Controls::at`).
    fn control(&mut self, at: Range<usize>) -> Option<Control> {
        self.controls.at(&self.anchors, at)
    }

    fn mapped_lines(&self, at: Range<usize>) -> Option<(source::SourceRange, usize)> {
        Some(self.lines.whole(self.offsets.as_ref()?.range(at)))
    }

    fn quote(&mut self, block: Block, at: Range<usize>) {
        let opening = matches!(block, Block::QuoteStart);
        let anchor = self
            .source
            .written()
            .then(|| self.mapped_lines(at))
            .flatten()
            .map(|(lines, _)| {
                let at = if opening { lines.start } else { lines.end };
                BlockSource {
                    range: at..at,
                    line_count: 0,
                    rows: Vec::new(),
                    lines: Vec::new(),
                }
            });
        self.prepared.push(block, anchor, None);
    }

    fn push_at(&mut self, block: Block, at: Option<Range<usize>>) {
        self.push_with_source(block, at, Vec::new());
    }

    fn push_with_source(
        &mut self,
        block: Block,
        at: Option<Range<usize>>,
        rows: Vec<source::SourceByte>,
    ) {
        let parsed_line = at
            .as_ref()
            .filter(|_| self.offsets.is_none())
            .map(|at| self.lines.line_start(at.start));
        let mapped = at
            .and_then(|at| self.mapped_lines(at))
            .map(|(range, line_count)| BlockSource {
                lines: self.lines.starts_of(&range, line_count),
                range,
                line_count,
                rows,
            });
        let line = mapped.as_ref().map(|mapped| mapped.range.start.0);
        self.prepared.push(block, mapped, line.or(parsed_line));
    }
}

/// What a paragraph whose words are `words` embeds (`lookup::embed`): none when it is not only
/// an embed of a note, or when the embed stays a link.
fn embedded(words: &str, inputs: &Inputs<'_>) -> Option<Embedded> {
    let (chain, index) = inputs.embeds.zip(inputs.index)?;
    let (name, heading) = crate::lookup::embed::target(words)?;
    match crate::lookup::embed::shown(index, (name, heading), inputs.from, chain) {
        crate::lookup::embed::Shown::Note { file, label, words } => {
            Some(Embedded::note(file, label.into(), heading, words.into()))
        }
        crate::lookup::embed::Shown::Fault(fault) => Some(Embedded::Fault(
            crate::design::outcome::fault_words(&fault)
                .as_str()
                .to_owned(),
        )),
        crate::lookup::embed::Shown::Link => None,
    }
}

/// The blocks of `markdown` as the reader draws them.
pub(super) fn prepare(markdown: &str, inputs: &Inputs<'_>) -> PreparedBlocks {
    #[cfg(test)]
    PREPARES.with(|prepares| prepares.set(prepares.get() + 1));
    let c = colors();
    let dense = inputs.mode == Mode::Dense;
    let tile = inputs.mode == Mode::Tile;
    let row = match inputs.mode {
        Mode::Row { muted } => Some(muted),
        _ => None,
    };
    let prose = match inputs.mode {
        Mode::Compact if inputs.source.written() => Type::Prose,
        Mode::Dense => Type::Stat,
        Mode::Row { .. } => Type::Body,
        Mode::Compact | Mode::Card => Type::ProseCompact,
        Mode::Reader | Mode::Tile => Type::Prose,
    };
    let line = if row.is_some() { XL } else { prose.line_px() };
    // A done scene's words and links are muted; a link keeps its underline.
    let (text_color, link_color) = if row == Some(true) {
        (c.muted, c.muted)
    } else {
        (c.text, c.accent)
    };
    let mut quote_depth = 0_usize;
    let mut words = Words::default();
    let mut heading: Option<HeadingLevel> = None;
    // The words of a section's heading being read (`Inputs::sections`): its inline marks are
    // left out, as the reader's own section headings draw plain words.
    let mut section: Option<String> = None;
    let mut inventory_table = false;
    let mut target = Targets {
        row: row.is_some(),
        ..Targets::default()
    };
    let mut link: Option<(usize, LinkTarget, Control)> = None;
    let mut strong_link: Option<(usize, usize)> = None;
    let mut rolls = None;
    let mut in_link = false;
    let mut code = false;
    // Each style can nest inside itself. Only its outermost end clears it.
    let mut strong_depth = 0_usize;
    let mut emphasis_depth = 0_usize;
    let mut strike_depth = 0_usize;
    let mut lists: Vec<Option<u64>> = Vec::new();
    // The Reader sets an item in by its level, its mark in its own column. A plan row's words
    // are one line of its row: a mark stays in that line, after two spaces for each level.
    let in_row = row.is_some();
    let depth = |lists: usize| if in_row { 0 } else { lists };
    let row_indent = |lists: usize| {
        if in_row {
            "  ".repeat(lists.saturating_sub(1))
        } else {
            String::new()
        }
    };
    let mut table: Option<Vec<Vec<String>>> = None;
    // The open table's columns, as the parse counts them (its delimiter row's): a comment can
    // leave a cell of its header out of `table`, never out of this count.
    let mut head = 0;
    let mut row_starts = Vec::new();
    let mut cell_sources: Vec<Vec<Map>> = Vec::new();
    let mut cell_looks: Vec<Vec<Looks>> = Vec::new();
    let mut cell_links = std::collections::BTreeMap::<_, Vec<Link>>::new();
    let mut figures: Vec<Figure> = Vec::new();
    let mut in_figure = false;
    // The size of the words of the paragraph being read: a heading's own, else the prose's.
    let mut size = prose.size_px();
    // The words are parsed as they are (`ReaderEvents`): every event's range is a range of
    // the source, so the map from the parsed words to the source is the same bytes.
    let parsed: &str = markdown;
    let anchors = source::identity(markdown.len());
    let offsets = inputs.source.tracked().then(|| anchors.clone());
    let mut blocks = Blocks {
        anchors,
        controls: Controls::default(),
        prepared: Parsed::new(inputs.source.tracked()),
        offsets,
        lines: Lines::new(markdown),
        source: inputs.source,
    };
    let mark_look = Look::plain(prose, c.muted);
    // A managed block's end: the events inside it draw nothing of their own.
    let mut skip_to = 0;
    // The headings that fold, read as the parse goes (`HeadingSections`).
    let mut sections = HeadingSections::default();
    // The end of a callout's first line (`callout_title`): its own words are drawn as the
    // callout's title, so the parse's inline events before it draw nothing, and the line break
    // after it always breaks the line.
    let mut callout_line: Option<usize> = None;
    // The note's comments, found once (`note_editor::comments`): the events and the callout
    // titles both ask this one answer.
    let comments = splat_content_ui::note_editor::comments::comments(markdown);
    let mut events = Uncommented::new(
        ReaderEvents::new(markdown, inputs),
        markdown,
        &comments,
        inputs.source.written(),
    );
    // Every foldable callout of the source, counted also where the parse draws nothing.
    let mut folds: Vec<FoldKey> = Vec::new();
    while let Some((event, range)) = events.next() {
        if let Some(range) = events.events.destination.take()
            && let Some(offsets) = &mut blocks.offsets
        {
            offsets.skip_spelling.push(range);
        }
        let fold_key = matches!(event, Event::Start(Tag::BlockQuote(_)))
            .then(|| callout::callout(&parsed[range.clone()]))
            .flatten()
            .filter(|found| found.fold != callout::Fold::None)
            .map(|found| {
                use std::hash::{Hash as _, Hasher as _};
                let mut title = std::collections::hash_map::DefaultHasher::new();
                parsed[range.start..(range.start + found.line_end).min(range.end)].hash(&mut title);
                let key = FoldKey {
                    at: folds.len(),
                    title: title.finish(),
                };
                folds.push(key);
                key
            });
        // Even a closed callout or managed quote has an end event.
        // Count it before skipping its contents or later headings look quoted.
        if inputs.fold_headings {
            sections.event(
                &event,
                &range,
                heading.is_some() || section.is_some(),
                (parsed, &comments),
                &mut blocks,
            );
        }
        if range.start < skip_to {
            continue;
        }
        if let Some(line_end) = callout_line {
            let inline = !matches!(
                event,
                Event::Start(_) | Event::End(_) | Event::SoftBreak | Event::HardBreak
            ) || matches!(
                event,
                Event::Start(
                    Tag::Link { .. }
                        | Tag::Image { .. }
                        | Tag::Emphasis
                        | Tag::Strong
                        | Tag::Strikethrough
                ) | Event::End(
                    TagEnd::Link
                        | TagEnd::Image
                        | TagEnd::Emphasis
                        | TagEnd::Strong
                        | TagEnd::Strikethrough
                )
            );
            if inline && range.start < line_end {
                if let Some(span) = &mut target.span {
                    span.end = span.end.max(range.end);
                }
                continue;
            }
            if matches!(event, Event::SoftBreak | Event::HardBreak) && range.start >= line_end {
                callout_line = None;
                words.append_event(
                    "\n",
                    Look::plain(prose, text_color),
                    line,
                    parsed,
                    range,
                    blocks.offsets.as_ref(),
                );
                continue;
            }
            // The title ends with its paragraph, or at a block after its line (a list).
            if !inline
                && (matches!(event, Event::End(TagEnd::Paragraph))
                    || (matches!(event, Event::Start(_)) && range.start >= line_end))
            {
                callout_line = None;
            }
        }
        // A comment between paragraphs can cover whole tables, headings and blank
        // lines. Give the formatted editor one source range and one row for all of it.
        // Inline comments still share their paragraph with the words around them.
        if inputs.source == Source::Visual
            && quote_depth == 0
            && lists.is_empty()
            && matches!(event, Event::Start(Tag::Paragraph))
            && let Some(comment) = comments.get(comments.partition_point(|c| c.start < range.start))
            && comment.start == range.start
            && parsed[comment.clone()].contains('\n')
            && (matches!(&parsed[comment.end..], "" | "\n")
                || parsed[comment.end..].starts_with("\n\n"))
        {
            paragraph(&mut blocks, &mut words, &mut target, size);
            blocks.push_at(Block::Hidden { comment: true }, Some(comment.clone()));
            skip_to = comment.end;
            continue;
        }
        if inputs.source.written()
            && quote_depth == 0
            && matches!(event, Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock))
            && let Some(name) = inputs
                .managed
                .and_then(|managed| managed(&parsed[range.clone()]))
        {
            paragraph(&mut blocks, &mut words, &mut target, size);
            blocks.push_at(Block::Managed(name), Some(range.clone()));
            skip_to = range.end;
            // A roll marker drawn as a managed line still belongs to the table after it.
            rolls = crate::roll_table::rolls_marker(&parsed[range.clone()]);
            continue;
        }
        if let Some(title) = section.as_mut() {
            match &event {
                Event::Text(text) | Event::Code(text) => {
                    title.push_str(text);
                    continue;
                }
                Event::End(TagEnd::Heading(_)) => {}
                _ => continue,
            }
        }
        // A roll marker belongs to the table right after it, not to a later one.
        if matches!(
            event,
            Event::Start(
                Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::List(_)
                    | Tag::CodeBlock(_)
                    | Tag::BlockQuote(_)
            )
        ) {
            rolls = None;
        }
        if matches!(event, Event::Code(_) | Event::Start(Tag::Image { .. })) {
            strong_link = None;
        }
        // Tight list items have no paragraph event. Their inline events set the end of
        // their own words, before a nested list starts.
        if let Some(span) = &mut target.span
            && matches!(
                event,
                Event::Text(_)
                    | Event::Code(_)
                    | Event::HardBreak
                    | Event::SoftBreak
                    | Event::InlineHtml(_)
                    | Event::TaskListMarker(_)
                    | Event::End(
                        TagEnd::Link
                            | TagEnd::Strong
                            | TagEnd::Emphasis
                            | TagEnd::Strikethrough
                            | TagEnd::Image
                    )
            )
        {
            span.end = span.end.max(range.end);
        }
        let strong = strong_depth > 0;
        let emphasis = emphasis_depth > 0;
        match event {
            // Every block keeps its parsed bytes, for its row; only a tracked one maps them to
            // its source.
            // A paragraph that is only an embed of a note, outside lists and quotes, draws the
            // note's words, or why it shows none (`lookup::embed`). Another embed is a link.
            Event::Start(Tag::Paragraph)
                if lists.is_empty()
                    && quote_depth == 0
                    && !inputs.source.source_view()
                    && !commented(&comments, range.start)
                    && let Some(embed) = embedded(&parsed[range.clone()], inputs) =>
            {
                paragraph(&mut blocks, &mut words, &mut target, size);
                if let Some(control) = blocks.control(range.clone()) {
                    blocks.push_at(
                        Block::Embed(Box::new(Embed {
                            control,
                            edit: if inputs.source == Source::Visual {
                                crate::lookup::embed::reference(markdown, range.clone())
                            } else {
                                None
                            },
                            shown: embed,
                        })),
                        Some(range.clone()),
                    );
                }
                skip_to = range.end;
            }
            Event::Start(Tag::Paragraph) => {
                let start = target.span.as_ref().map_or(range.start, |span| span.start);
                target.span = Some(start..range.end);
            }
            Event::Start(Tag::HtmlBlock) if inputs.source.written() => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                let comment = parsed[range.clone()].trim_start().starts_with("<!--");
                blocks.push_at(Block::Hidden { comment }, Some(range));
            }
            Event::InlineHtml(ref text)
                if inputs.source.written() && table.is_none() && text.starts_with("<!--") =>
            {
                let look = Look::plain(Type::Small, c.muted);
                words.append_event(
                    COMMENT_MARK,
                    look,
                    line,
                    parsed,
                    range.start..range.start,
                    blocks.offsets.as_ref(),
                );
                let mut start = range.start;
                for (newline, _) in parsed[range.clone()].match_indices('\n') {
                    let end = range.start + newline + 1;
                    words.append_event(
                        "\n",
                        look,
                        line,
                        parsed,
                        start..end,
                        blocks.offsets.as_ref(),
                    );
                    start = end;
                }
            }
            Event::Html(ref text) if text.trim().starts_with("<!-- splat:inventory") => {
                inventory_table = true;
            }
            Event::Html(ref text)
                if inputs.mode != Mode::Card && crate::roll_table::rolls_marker(text).is_some() =>
            {
                rolls = crate::roll_table::rolls_marker(text);
            }
            Event::Text(ref text) if in_figure && &**text == "image" => {}
            Event::Start(Tag::Link { .. }) if inputs.mode == Mode::Card => {}
            Event::Start(Tag::Link { dest_url, .. }) => {
                let destination = || {
                    LinkTarget::from_destination(&dest_url).or_else(|| {
                        if inputs.index.is_none() && inputs.source.is_note() {
                            LinkTarget::relative(&dest_url)
                        } else {
                            None
                        }
                    })
                };
                if let Some(cell) = table.as_ref().and_then(|rows| rows.last()?.last()) {
                    link = destination().and_then(|target| {
                        Some((cell.len(), target, blocks.control(range.clone())?))
                    });
                    in_link = link.is_some();
                    continue;
                }
                // An explicit destination wins over the bold words around it.
                strong_link = None;
                in_link = true;
                // A link to an image with a local copy shows the image instead of opening a page.
                let local = (inputs.art)(&dest_url)
                    .or_else(|| dest_url.strip_prefix(FILE_LINK).map(Into::into));
                if let Some(path) = local
                    && let Some(control) = blocks.control(range.clone())
                {
                    figures.push(Figure { path, control });
                    in_figure = true;
                    continue;
                }
                if let Some(name) = dest_url.strip_prefix(crate::lookup::MISSING_LINK) {
                    let name = name.to_owned();
                    // The warning is in the link's marks, as its words are: a key's style
                    // around the link holds it too.
                    let marked = Look {
                        strong,
                        emphasis,
                        ..Look::plain(prose, c.result.warning)
                    };
                    let icon = Look {
                        icon: true,
                        ..marked
                    };
                    words.append_event(
                        icons::WARN,
                        icon,
                        line,
                        parsed,
                        range.start..range.start,
                        blocks.offsets.as_ref(),
                    );
                    words.append_event(
                        " ",
                        marked,
                        line,
                        parsed,
                        range.start..range.start,
                        blocks.offsets.as_ref(),
                    );
                    if target.row && words.text.len() == icons::WARN.len() + 1 {
                        target.lead = Some(words.text.len());
                    }
                    link = blocks
                        .control(range.clone())
                        .map(|control| (words.text.len(), LinkTarget::Missing(name), control));
                    continue;
                }
                if let Some(destination) = destination() {
                    link = blocks
                        .control(range.clone())
                        .map(|control| (words.text.len(), destination, control));
                }
            }
            Event::End(TagEnd::Link) => {
                in_link = false;
                in_figure = false;
                if let Some((start, target_of, control)) = link.take() {
                    let (links, end) = if let Some(rows) = &table
                        && let Some(row) = rows.last()
                        && let Some(cell) = row.last()
                    {
                        (
                            cell_links
                                .entry((rows.len() - 1, row.len() - 1))
                                .or_default(),
                            cell.len(),
                        )
                    } else {
                        (&mut target.links, words.text.len())
                    };
                    links.push(Link {
                        range: start..end,
                        target: target_of,
                        control,
                    });
                }
            }
            Event::Start(Tag::Table(ref alignments)) => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                // A folded comment can cover the entire table except its final newline.
                // The editor keeps source lines through `fill_source_lines`.
                if !comments.is_empty()
                    && outside(range.clone(), &comments).all(|part| parsed[part].trim().is_empty())
                {
                    skip_to = range.end;
                    rolls = None;
                    continue;
                }
                table = Some(Vec::new());
                head = alignments.len();
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                if let Some(rows) = &mut table {
                    rows.push(Vec::new());
                    cell_looks.push(Vec::new());
                    if let Some(offsets) = &blocks.offsets {
                        cell_sources.push(Vec::new());
                        let at = offsets
                            .at(ShownByte(range.start), false)
                            .unwrap_or(source::SourceByte(0));
                        row_starts.push(blocks.lines.start_at(at));
                    }
                }
            }
            Event::Start(Tag::TableCell) => {
                if let Some(row) = table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(String::new());
                    cell_looks
                        .last_mut()
                        .expect("cell in a row")
                        .push(Vec::new());
                    if let Some(row) = cell_sources.last_mut() {
                        row.push(Map::default());
                    }
                }
            }
            // A row's cells past its table's columns, which the parse drops: drawn as written,
            // less comments (`note_editor::excess_cells`).
            Event::End(TagEnd::TableRow) if table.is_some() => {
                for cell in excess_cells(&parsed[range.clone()], range.start, head) {
                    let mut text = String::new();
                    let mut map = Map::default();
                    for piece in outside(cell, &comments) {
                        let words = parsed[piece.clone()].replace("\\|", "|");
                        if let Some(offsets) = blocks.offsets.as_ref() {
                            map.append_words(offsets, &words, parsed, piece);
                        }
                        text.push_str(&words);
                    }
                    if let Some(maps) = cell_sources.last_mut() {
                        maps.push(map);
                    }
                    if let Some(row) = table.as_mut().and_then(|rows| rows.last_mut()) {
                        row.push(text);
                    }
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(mut rows) = table.take() {
                    let mut sources = std::mem::take(&mut cell_sources);
                    let looks = std::mem::take(&mut cell_looks);
                    let mut links = std::mem::take(&mut cell_links);
                    if dense
                        && links.is_empty()
                        && rows.first().is_some_and(|row| row == &["Field", "Value"])
                    {
                        rows.remove(0);
                        blocks.push_at(Block::Fields(rows), Some(range));
                        row_starts.clear();
                        inventory_table = false;
                        continue;
                    }
                    let compact = inventory_table
                        && rows
                            .first()
                            .is_some_and(|row| row.iter().any(|cell| cell == "Link"))
                        && rows.iter().skip(1).all(|row| {
                            rows[0]
                                .iter()
                                .position(|cell| cell == "Link")
                                .and_then(|i| row.get(i))
                                .is_some_and(|name| !name.is_empty())
                        });
                    let columns: Vec<_> = if compact {
                        ["Link", "Quantity", "Equipment", "Attuned"]
                            .iter()
                            .filter_map(|name| rows.first()?.iter().position(|cell| cell == name))
                            .collect()
                    } else {
                        (0..rows.iter().map(Vec::len).max().unwrap_or(0)).collect()
                    };
                    if compact {
                        links.retain(|&(row, column), _| {
                            columns.contains(&column)
                                && !matches!(rows[row][column].as_str(), "Link" | "true" | "false")
                        });
                    }
                    // A table with no marker that reads safely as a die table rolls as it stands.
                    let implied = if inputs.mode != Mode::Card
                        && rolls.is_none()
                        && !compact
                        && let Some(marker) = crate::roll_table::implied_marker(&rows)
                    {
                        rolls = Some(Ok(marker));
                        true
                    } else {
                        false
                    };
                    // A marked table's empty first header shows its dice; an implied table's
                    // header is as written, since its marker is read from it.
                    if let Some(Ok(crate::roll_table::Marker { dice, .. })) = &rolls
                        && !implied
                        && let Some(header) = rows.first_mut().and_then(|row| row.first_mut())
                        && header.trim().is_empty()
                    {
                        if let Some(map) = sources.first_mut().and_then(|row| row.first_mut()) {
                            *map = Map::default();
                        }
                        *header = dice
                            .strip_prefix('1')
                            .filter(|value| value.starts_with('d'))
                            .unwrap_or(dice)
                            .to_owned();
                    }
                    // The table's own words end at its last row: the line break after it is
                    // the next block's edge, so words added after the table (a Log line) leave
                    // its place certain and its roll state with it (`Controls::carry`).
                    let control = rolls
                        .is_some()
                        .then(|| {
                            let text = parsed[range.clone()].trim_end();
                            // A table can start directly with a linked header, without a leading
                            // bar. In that case the link owns byte zero. Anchor Roll to the rule.
                            let start = if links.contains_key(&(0, 0)) {
                                text.find('\n').unwrap_or(0)
                            } else {
                                0
                            };
                            blocks.control(range.start + start..range.start + text.len())
                        })
                        .flatten();
                    // It rolls from its columns only, as `roll_table::tables_in` reads it.
                    let rolls = rolls.take().map(|marker| {
                        if rows.iter().all(|row| row.len() <= head) {
                            return Rolls::of(marker, &rows);
                        }
                        let named = rows
                            .iter()
                            .map(|row| row[..head.min(row.len())].to_vec())
                            .collect::<Vec<_>>();
                        Rolls::of(marker, &named)
                    });
                    blocks.push_with_source(
                        Block::Table(Box::new(Table {
                            rows,
                            looks,
                            links,
                            sources,
                            columns,
                            compact,
                            control,
                            rolls,
                            implied,
                        })),
                        Some(range),
                        std::mem::take(&mut row_starts),
                    );
                }
                inventory_table = false;
            }
            event @ (Event::Text(_) | Event::Code(_)) if table.is_some() => {
                let (Event::Text(text) | Event::Code(text)) = &event else {
                    continue;
                };
                if let Some(cell) = table
                    .as_mut()
                    .and_then(|rows| rows.last_mut())
                    .and_then(|row| row.last_mut())
                {
                    if let Some((map, offsets)) = cell_sources
                        .last_mut()
                        .and_then(|row| row.last_mut())
                        .zip(blocks.offsets.as_ref())
                    {
                        if matches!(event, Event::Code(_)) {
                            source::code_span(map, text, parsed, range.clone(), offsets);
                        } else {
                            map.append_words(offsets, text, parsed, range.clone());
                        }
                    }
                    let header = cell_looks.len() == 1;
                    let role = if header || strong {
                        Type::StatLabel
                    } else {
                        Type::Stat
                    };
                    let look = Look {
                        strong,
                        emphasis,
                        slant: emphasis,
                        struck: strike_depth > 0,
                        underline: in_link,
                        ..Look::plain(role, if in_link { link_color } else { text_color })
                    };
                    if let Some(looks) = cell_looks.last_mut().and_then(|row| row.last_mut()) {
                        looks.push((cell.len()..cell.len() + text.len(), look));
                    }
                    cell.push_str(text);
                }
            }
            Event::Start(Tag::Heading {
                level: HeadingLevel::H2,
                ..
            }) if inputs.sections.is_some() && !inputs.source.written() => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                section = Some(String::new());
            }
            Event::End(TagEnd::Heading(_)) if section.is_some() => {
                let title = section.take().unwrap_or_default();
                let Sections { look, at_top } = inputs.sections.expect("a section look");
                let alone = blocks.prepared.blocks.is_empty();
                let first = at_top && alone;
                let note = !tile && look == SectionLook::Note;
                // In a tile the heading itself supplies the whole blank line above it.
                if tile && let Some(Block::Paragraph(previous)) = blocks.prepared.blocks.last_mut()
                {
                    previous.after = Pixels::ZERO;
                }
                // A typed jump lands at the row's top: the gap above the heading is in its view.
                blocks.push_at(Block::Heading(title.clone()), Some(range.clone()));
                if note && !alone {
                    blocks.push_at(Block::Gap(S), Some(range.clone()));
                }
                blocks.push_at(
                    Block::Section {
                        title,
                        look,
                        first,
                        fold: None,
                    },
                    Some(range.clone()),
                );
                sections.headed(blocks.prepared.blocks.len() - 1);
                if note {
                    blocks.push_at(Block::Gap(S), Some(range));
                }
            }
            Event::Start(Tag::Heading { level, .. }) => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                let gap = if dense {
                    S
                } else {
                    match level {
                        HeadingLevel::H1 => S,
                        HeadingLevel::H2 => L,
                        _ => M,
                    }
                };
                if !inputs.source.written() {
                    blocks.push_at(Block::Gap(gap), Some(range.clone()));
                }
                target.span = Some(range);
                heading = Some(level);
                let role = heading_type(level, dense);
                target.heading = inputs
                    .source
                    .written()
                    .then(|| (role, section_rule(level, dense)));
                size = role.size_px();
            }
            Event::End(TagEnd::Heading(level)) => {
                // A linked section opens with its heading at the column's top.
                blocks.push_at(Block::Heading(words.text.clone()), Some(range.clone()));
                figures_block(&mut blocks, &mut figures, &words, target.span.clone());
                let before = blocks.prepared.blocks.len();
                paragraph(&mut blocks, &mut words, &mut target, size);
                if blocks.prepared.blocks.len() > before {
                    sections.headed(blocks.prepared.blocks.len() - 1);
                }
                if !inputs.source.written() && section_rule(level, dense) {
                    blocks.push_at(Block::Rule { heading: true }, Some(range.clone()));
                    blocks.push_at(Block::Gap(XS), Some(range));
                }
                heading = None;
                size = prose.size_px();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                if inputs.source.written()
                    && matches!(kind, pulldown_cmark::CodeBlockKind::Fenced(_))
                {
                    let end = parsed[range.clone()]
                        .find('\n')
                        .map_or(range.end, |at| range.start + at + 1);
                    words.append_event(
                        "\n",
                        Look::plain(Type::Mono, text_color),
                        line,
                        parsed,
                        range.start..end,
                        blocks.offsets.as_ref(),
                    );
                }
                target.span = Some(range);
                target.code_block = !dense && inputs.source == Source::Visual;
                code = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                if inputs.source.written() {
                    if let Some((_, lines)) = blocks.mapped_lines(range.clone()) {
                        let breaks = words.text.matches('\n').count();
                        if breaks + 1 < lines {
                            let end = range.end;
                            words.append_event(
                                &"\n".repeat(lines - breaks - 1),
                                Look::plain(Type::Mono, text_color),
                                line,
                                parsed,
                                end..end,
                                blocks.offsets.as_ref(),
                            );
                        } else if breaks >= lines
                            && let Some((at, _)) = words.text.match_indices('\n').nth(lines - 1)
                        {
                            shorten(&mut words, &mut target.links, at);
                        }
                    }
                } else {
                    // The block's last line break would draw an empty line under it.
                    let len = words.text.trim_end_matches('\n').len();
                    shorten(&mut words, &mut target.links, len);
                }
                paragraph(&mut blocks, &mut words, &mut target, Type::Mono.size_px());
                code = false;
            }
            Event::Start(Tag::Strong) => {
                strong_depth += 1;
                if strong_depth == 1 {
                    strong_link = (inputs.mode != Mode::Card
                        && !in_link
                        && heading.is_none()
                        && table.is_none())
                    .then_some((words.text.len(), range.start));
                }
            }
            Event::End(TagEnd::Strong) => {
                strong_depth = strong_depth.saturating_sub(1);
                if strong_depth == 0
                    && let Some((start, from)) = strong_link.take()
                {
                    let named = words.text[start..].trim();
                    let table_caption = words.text[..start].trim().is_empty()
                        && parsed[range.end..].trim_start().starts_with('|');
                    if !(named.is_empty() || named.ends_with(['.', ':']) || table_caption)
                        && inputs.index.is_some_and(|index| {
                            matches!(
                                index.resolve_link(named, inputs.from),
                                crate::world::Go::Item(..) | crate::world::Go::Many(_)
                            )
                        })
                        && let Some(control) = blocks.control(from..range.end)
                    {
                        let named = named.to_owned();
                        for (stretch, look) in &mut words.looks {
                            if stretch.start >= start {
                                look.color = link_color;
                                look.underline = true;
                            }
                        }
                        target.links.push(Link {
                            range: start..words.text.len(),
                            target: LinkTarget::Lookup(named),
                            control,
                        });
                    }
                }
            }
            Event::Start(Tag::Emphasis) => emphasis_depth += 1,
            Event::End(TagEnd::Emphasis) => emphasis_depth = emphasis_depth.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike_depth += 1,
            Event::End(TagEnd::Strikethrough) => strike_depth = strike_depth.saturating_sub(1),
            Event::Start(Tag::BlockQuote(_)) => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                let found = callout::callout(&parsed[range.clone()]);
                blocks.quote(Block::QuoteStart, range.clone());
                quote_depth += 1;
                if let Some(found) = found {
                    let drawn = callout_title(
                        &mut words,
                        &found,
                        range.start,
                        parsed,
                        (prose, line),
                        &blocks,
                        &comments,
                    );
                    let line_end = range.start + found.line_end;
                    // The source editor and the Markdown keys' guard read all the words.
                    // Only a formatted view folds a callout.
                    let foldable = inputs.mode != Mode::Card
                        && found.fold != callout::Fold::None
                        && !inputs.source.source_view()
                        && drawn;
                    let marker = range.start + found.marker.start..range.start + found.marker.end;
                    let state = match fold_key.filter(|_| foldable) {
                        Some(key) => (inputs.folds)(key),
                        None => FoldState::default(),
                    };
                    let by_dm = (found.fold != callout::Fold::Folded) != state.flipped;
                    let folded = foldable && !by_dm && !state.found;
                    if let Some(key) = fold_key.filter(|_| foldable)
                        && let Some(control) = blocks.control(marker)
                    {
                        target.fold = Some(FoldMark {
                            control,
                            key: FoldOf::Callout(key),
                            open: !folded,
                            found: !by_dm && state.found,
                            body: (line_end + 1).min(range.end)..range.end,
                        });
                    }
                    if folded {
                        // A folded callout shows its title only, as Obsidian's Reading view
                        // draws it closed.
                        target.span = Some(range.start..line_end);
                        paragraph(&mut blocks, &mut words, &mut target, size);
                        blocks.quote(Block::QuoteEnd, range.clone());
                        quote_depth = quote_depth.saturating_sub(1);
                        skip_to = range.end;
                    } else {
                        callout_line = Some(line_end);
                    }
                }
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                figures_block(&mut blocks, &mut figures, &words, target.span.clone());
                paragraph(&mut blocks, &mut words, &mut target, size);
                blocks.quote(Block::QuoteEnd, range);
                quote_depth = quote_depth.saturating_sub(1);
            }
            Event::Start(Tag::List(start)) => {
                // An item's own words end before its inner list: they keep their own level.
                paragraph(&mut blocks, &mut words, &mut target, size);
                lists.push(start);
                target.depth = depth(lists.len());
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                target.depth = depth(lists.len());
                if lists.is_empty() && !dense {
                    gap_after_listed(&mut blocks.prepared.blocks, if tile { S } else { M });
                }
            }
            Event::Start(Tag::Item) => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                if tile {
                    gap_after_listed(&mut blocks.prepared.blocks, Pixels::ZERO);
                } else if lists.len() > 1 {
                    gap_after_listed(&mut blocks.prepared.blocks, XS);
                }
                target.span = Some(range.start..range.start);
                let indent = row_indent(lists.len());
                let marker = match lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}. ");
                        *number += 1;
                        marker
                    }
                    _ => "• ".into(),
                };
                words.append_event(
                    &format!("{indent}{marker}"),
                    mark_look,
                    line,
                    parsed,
                    range.start..range.start,
                    blocks.offsets.as_ref(),
                );
                target.lead = (target.depth > 0).then_some(words.text.len());
            }
            Event::TaskListMarker(done) => {
                // The marker follows Item's indentation and bullet, before any prose or links.
                let indent = row_indent(lists.len());
                // A bulleted item trades its bullet for the box; a numbered item keeps its
                // number and the box follows it.
                let bulleted = matches!(lists.last(), Some(None));
                let lead = if bulleted {
                    indent.clone()
                } else {
                    std::mem::take(&mut words.text)
                };
                words = Words::default();
                words.append(&lead, mark_look, line);
                let icon = if done {
                    icons::phosphor::CHECK_SQUARE
                } else {
                    icons::phosphor::SQUARE
                };
                words.append(
                    icon,
                    Look {
                        icon: true,
                        ..mark_look
                    },
                    line,
                );
                words.append(" ", mark_look, line);
                if blocks.offsets.is_some() {
                    // The box's control is its `[` alone: what is inside is its state, and the
                    // box's own write (`[ ]` to `[x]`) keeps it the same control.
                    target.task_source = parsed[range.clone()]
                        .find('[')
                        .map(|at| range.start + at)
                        .and_then(|at| blocks.control(at..at + 1));
                }
                if let Some(offsets) = &blocks.offsets {
                    let mut map = Map::default();
                    map.push(words.text.len(), offsets.range(range), false);
                    words.source = Some(Rc::new(map));
                }
                target.lead = (target.depth > 0).then_some(words.text.len());
                target.task = Some(done);
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) => {
                if matches!(event, Event::End(TagEnd::Paragraph))
                    && let Some(span) = &mut target.span
                {
                    span.end = range.end;
                }
                figures_block(&mut blocks, &mut figures, &words, target.span.clone());
                paragraph(&mut blocks, &mut words, &mut target, size);
            }
            Event::HardBreak if table.is_none() => {
                words.append_event(
                    "\n",
                    Look::plain(prose, text_color),
                    line,
                    parsed,
                    range,
                    blocks.offsets.as_ref(),
                );
            }
            Event::SoftBreak if table.is_none() => {
                words.append_event(
                    if code || inputs.source.is_note() {
                        "\n"
                    } else {
                        " "
                    },
                    Look::plain(if code { Type::Mono } else { prose }, text_color),
                    if code { Type::Mono.line_px() } else { line },
                    parsed,
                    range,
                    blocks.offsets.as_ref(),
                );
            }
            Event::Code(text) if !dense && heading.is_none() => words.append_code(
                &text,
                Look {
                    fill: Some(c.hover),
                    strong,
                    emphasis,
                    ..Look::plain(Type::Mono, text_color)
                },
                // Mono's own line puts code on the baseline of the serif beside it.
                Type::Mono.line_px(),
                parsed,
                range,
                blocks.offsets.as_ref(),
            ),
            event @ (Event::Text(_) | Event::Code(_)) => {
                let italic = emphasis || (quote_depth > 0 && !dense && row.is_none());
                let role = if code {
                    Type::Mono
                } else if let Some(level) = heading {
                    heading_type(level, dense)
                } else if strong {
                    if dense {
                        Type::StatLabel
                    } else if row.is_some() {
                        Type::Strong
                    } else {
                        Type::ProseStrong
                    }
                } else if italic && !dense && row.is_none() {
                    Type::ProseItalic
                } else {
                    prose
                };
                let missing = matches!(link, Some((_, LinkTarget::Missing(_), _)));
                let color = if missing {
                    c.muted
                } else if link.is_some() {
                    link_color
                } else {
                    text_color
                };
                let look = Look {
                    underline: link.is_some() && !missing,
                    struck: strike_depth > 0,
                    slant: italic && heading.is_none() && !code,
                    strong,
                    emphasis,
                    ..Look::plain(role, color)
                };
                let line = if heading.is_some() || code {
                    role.line_px()
                } else {
                    line
                };
                if let Event::Code(text) = event {
                    words.append_code(&text, look, line, parsed, range, blocks.offsets.as_ref());
                } else if let Event::Text(text) = event {
                    words.append_event(&text, look, line, parsed, range, blocks.offsets.as_ref());
                }
            }
            Event::Rule => {
                paragraph(&mut blocks, &mut words, &mut target, size);
                blocks.push_at(Block::Rule { heading: false }, Some(range));
            }
            _ => {}
        }
    }
    figures_block(&mut blocks, &mut figures, &words, target.span.clone());
    paragraph(&mut blocks, &mut words, &mut target, size);
    sections.end(markdown.len(), parsed, &mut blocks);
    let mut spans = Spans(blocks.controls.0);
    let mut prepared = if inputs.source == Source::Literal {
        literal::rows(blocks.prepared, markdown, &blocks.lines, inputs.managed)
    } else if inputs.source.written() {
        fill_source_lines(blocks.prepared, markdown, &blocks.lines, inputs.managed)
            .previews(inputs.previews, &mut spans, markdown)
            .rows()
    } else {
        blocks.prepared.rows()
    };
    prepared.spans = spans;
    prepared.folds = folds;
    prepared
}

/// Blank lines and source-only lines get the space their source takes. Quote markers delimit
/// the runs on each side of the quote without claiming any source lines themselves.
///
/// Which lines are a blank run, and where a run of uncovered lines ends, come from the note
/// editor's segments (`note_editor::segments`): one rule for the editor's seat and the
/// Reader's blocks, so a filler never spans two segments and a blank run is the editor's.
fn fill_source_lines(
    prepared: Parsed,
    text: &str,
    lines: &Lines,
    managed: Option<splat_content_ui::note_editor::Managed>,
) -> Parsed {
    use splat_content_ui::note_editor::{BlockKind, segments_with};
    let mut covered = 0;
    let Some(original) = prepared.source else {
        return prepared;
    };
    let mut filled = Parsed::new(true);
    let segments = segments_with(text, managed);
    // Each line's segment supplies its kind, bounds and any item mark.
    let mut segment_of = Vec::with_capacity(lines.len());
    for segment in &segments {
        let last = lines.line(SourceByte(segment.text.end));
        segment_of.resize(last + 1, segment);
    }
    let fill = |end: usize, covered: &mut usize, filled: &mut Parsed| {
        while *covered < end {
            let start = *covered;
            let segment = segment_of[start];
            *covered += 1;
            while *covered < end && segment_of[*covered].text.start == segment.text.start {
                *covered += 1;
            }
            let block = if segment.kind == BlockKind::Blank {
                Block::Blank
            } else {
                Block::Hidden { comment: false }
            };
            let range = lines.bytes(start..*covered);
            let line = Some(range.start.0);
            let source = BlockSource {
                lines: lines.starts_of(&range, *covered - start),
                range,
                line_count: *covered - start,
                rows: Vec::new(),
            };
            filled.push(block, Some(source), line);
        }
    };
    for ((mut block, source), start) in prepared
        .blocks
        .into_iter()
        .zip(original)
        .zip(prepared.lines)
    {
        if let Some(source) = &source {
            let first = lines.line(source.range.start);
            let segment = segment_of[first];
            if let Block::Paragraph(paragraph) = &mut block
                && paragraph.lead.is_some()
            {
                paragraph.words_at = segment
                    .mark
                    .as_ref()
                    .filter(|_| segment.text.start == source.range.start.0)
                    .map(|mark| mark.end);
            }
            fill(first, &mut covered, &mut filled);
            covered = covered.max(first + source.line_count);
            // The lines of a closed callout belong to its fold, not to blank
            // rows that would otherwise fill the gap before the next block.
            if let Block::Paragraph(paragraph) = &block
                && let Some(fold) = &paragraph.fold
                && matches!(fold.key, FoldOf::Callout(_))
                && !fold.open
                && !fold.body.is_empty()
            {
                covered = covered.max(lines.line(SourceByte(fold.body.end - 1)) + 1);
            }
        }
        filled.push(block, source, start);
    }
    fill(lines.len(), &mut covered, &mut filled);
    filled
}

fn section_rule(level: HeadingLevel, dense: bool) -> bool {
    level == HeadingLevel::H2 || (!dense && level == HeadingLevel::H3)
}

/// A heading's type: in field rows `StatLabel`; else `Title`, `Section`, or `ProseStrong`.
pub(crate) fn heading_type(level: HeadingLevel, dense: bool) -> Type {
    match level {
        _ if dense => Type::StatLabel,
        HeadingLevel::H1 => Type::Title,
        HeadingLevel::H2 | HeadingLevel::H3 => Type::Section,
        _ => Type::ProseStrong,
    }
}

/// A field row's value: a list of words joined, a yes or no in words.
pub(crate) fn display_field_value(value: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(value) {
        Ok(serde_json::Value::Array(values)) if values.iter().all(|v| v.is_string()) => values
            .iter()
            .filter_map(|v| v.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        Ok(serde_json::Value::Bool(value)) => if value { "Yes" } else { "No" }.into(),
        _ => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str, mode: Mode) -> Vec<Block> {
        read_in(source, mode, None, &|_| None)
    }

    fn read_in(
        source: &str,
        mode: Mode,
        index: Option<&crate::lookup::ContentIndex>,
        art: &dyn Fn(&str) -> Option<PathBuf>,
    ) -> Vec<Block> {
        prepare(
            source,
            &Inputs {
                mode,
                index,
                art,
                ..Inputs::reader(Source::Untracked)
            },
        )
        .blocks
    }

    /// The blocks of `source` in the Reader, with their source ranges kept.
    fn tracked(source: &str, written: bool) -> PreparedBlocks {
        tracked_held(source, written, &as_written)
    }

    /// The same, with the callouts held as `folds` says.
    fn tracked_held(
        source: &str,
        written: bool,
        folds: &dyn Fn(FoldKey) -> FoldState,
    ) -> PreparedBlocks {
        prepare(
            source,
            &Inputs {
                folds,
                ..Inputs::reader(if written {
                    Source::Written
                } else {
                    Source::Tracked
                })
            },
        )
    }

    fn paragraphs(blocks: &[Block]) -> impl Iterator<Item = &Paragraph> {
        blocks.iter().filter_map(|block| match block {
            Block::Paragraph(paragraph) => Some(&**paragraph),
            _ => None,
        })
    }

    /// Every paragraph's links, by their words.
    fn links_of(blocks: &[Block]) -> Vec<(String, LinkTarget)> {
        paragraphs(blocks)
            .flat_map(|paragraph| {
                paragraph.links.iter().map(|link| {
                    (
                        paragraph.words.text[link.range.clone()].to_owned(),
                        link.target.clone(),
                    )
                })
            })
            .collect()
    }

    /// The look of the stretch that is exactly `words`.
    fn look_of(blocks: &[Block], words: &str) -> Look {
        paragraphs(blocks)
            .flat_map(|paragraph| {
                paragraph
                    .words
                    .looks
                    .iter()
                    .filter(|(range, _)| &paragraph.words.text[range.clone()] == words)
                    .map(|(_, look)| *look)
            })
            .next()
            .unwrap_or_else(|| panic!("no stretch {words:?}"))
    }

    fn kinds(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| match block {
                Block::Gap(_) => "gap".to_owned(),
                Block::Blank => "blank".to_owned(),
                Block::Hidden { .. } => "hidden".to_owned(),
                Block::Managed(name) => format!("managed {name}"),
                Block::Rule { .. } => "rule".to_owned(),
                Block::Heading(words) => format!("heading {words}"),
                Block::Anchor(id) => format!("block ^{id}"),
                Block::Section { title, .. } => format!("section {title}"),
                Block::Figures(..) => "figures".to_owned(),
                Block::Paragraph(paragraph) => format!(
                    "{}{}",
                    paragraph
                        .lead
                        .as_ref()
                        .map_or(String::new(), |lead| format!("[{}]", lead.text)),
                    paragraph.words.text
                ),
                Block::QuoteStart => "quote".to_owned(),
                Block::QuoteEnd => "end quote".to_owned(),
                Block::Table(_) => "table".to_owned(),
                Block::Fields(_) => "fields".to_owned(),
                Block::Embed(embed) => match &embed.shown {
                    Embedded::Summary(words) => format!("summary {words}"),
                    Embedded::Note { caption, words, .. } => format!("embed {caption}: {words}"),
                    Embedded::Fault(words) => format!("embed fault: {words}"),
                },
            })
            .collect()
    }

    #[test]
    fn blocks_keep_headings_lists_quotes_tables_and_links() {
        // A note keeps Enter within a quote. A book can wrap its source at any word.
        for (source, expected) in [
            (Source::Note, "Fog rose.\nMara left."),
            (Source::Tracked, "Fog rose. Mara left."),
        ] {
            let quote = prepare("> Fog rose.\n> Mara left.", &Inputs::reader(source));
            assert_eq!(kinds(&quote.blocks), ["quote", expected, "end quote"]);
        }
        let source = "# Title\n\nSome **strong** and *soft* words with [a link](https://a.example).\n\n## Part\n\n- one\n- two\n  1. inner\n\n> quoted\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```\ncode\n```\n";
        let PreparedBlocks {
            blocks,
            source: origin,
            ..
        } = tracked(source, false);
        assert_eq!(
            kinds(&blocks),
            [
                "gap",
                "heading Title",
                "Title",
                "Some strong and soft words with a link.",
                "gap",
                "heading Part",
                "Part",
                "rule",
                "gap",
                "[• ]one",
                "[• ]two",
                "[1. ]inner",
                "quote",
                "quoted",
                "end quote",
                "table",
                "code",
            ]
        );
        let Block::Paragraph(prose) = &blocks[3] else {
            unreachable!()
        };
        assert_eq!(
            prose
                .links
                .iter()
                .map(|link| (link.range.clone(), link.target.clone()))
                .collect::<Vec<_>>(),
            [(32..38, LinkTarget::Url("https://a.example".into()))]
        );
        assert!(prose.words.looks.iter().any(|(range, look)| {
            &prose.words.text[range.clone()] == "strong" && look.role == Type::ProseStrong
        }));
        assert_eq!(prose.words.line, XL, "a linked line is a full target tall");
        // An inner list's item follows `XS` after the item before it; a whole list, `M`.
        let Block::Paragraph(two) = &blocks[10] else {
            unreachable!()
        };
        let Block::Paragraph(inner) = &blocks[11] else {
            unreachable!()
        };
        assert_eq!((two.depth, two.after), (1, XS));
        assert_eq!((inner.depth, inner.after), (2, M));
        let origin = origin.unwrap();
        for (at, original) in [
            (9, "- one\n"),
            (10, "- two\n"),
            (11, "  1. inner\n"),
            (13, "> quoted\n"),
            (16, "```\ncode\n```\n"),
        ] {
            let leaf = origin[at].as_ref().unwrap();
            assert_eq!(
                &source[leaf.range.start.0..leaf.range.end.0],
                original,
                "a drawn leaf owns its whole source lines",
            );
            assert_eq!(leaf.line_count, original.lines().count());
        }
        // A callout (`note_editor::callout`) draws its title line in place of its marker; a
        // closed one shows only its title and its fold control until the reader opens it.
        // The source view draws all its words, with the marker as written.
        let callouts = "> [!warning] Bridge out\n> The ford is deep.\n\n> [!tip]-\n> Hidden words.\n\n> > [!NOTE]\n> > Inner.\n";
        let read = tracked(callouts, false);
        assert_eq!(
            kinds(&read.blocks),
            [
                "quote",
                "Warning \u{b7} Bridge out\nThe ford is deep.",
                "end quote",
                "quote",
                "Tip",
                "end quote",
                "quote",
                "quote",
                "Note\nInner.",
                "end quote",
                "end quote",
            ]
        );
        assert_eq!(look_of(&read.blocks, "Bridge out").role, Type::ProseStrong);
        let title = paragraphs(&read.blocks).next().unwrap();
        let shown = title.words.text.find("Bridge out").unwrap();
        assert_eq!(
            title
                .words
                .source
                .as_ref()
                .unwrap()
                .at(ShownByte(shown), false),
            Some(source::SourceByte(callouts.find("Bridge out").unwrap())),
            "a callout's title points at its own words",
        );
        let folds = |blocks: &[Block]| {
            paragraphs(blocks)
                .filter_map(|paragraph| paragraph.fold.clone())
                .collect::<Vec<_>>()
        };
        let tip = callouts.find("[!tip]-").unwrap();
        let [fold] = folds(&read.blocks).try_into().unwrap();
        assert_eq!((fold.control.source().0, fold.open), (tip, false));
        let tip = fold.key.callout();
        assert_eq!((read.folds.as_slice(), tip.at), (&[tip][..], 0));
        assert_eq!(&callouts[fold.body.clone()], "> Hidden words.\n");
        // Held open by the DM (or by a find), the callout draws its body under its title.
        for held in [
            FoldState {
                flipped: true,
                found: false,
            },
            FoldState {
                flipped: false,
                found: true,
            },
        ] {
            let open = tracked_held(callouts, false, &|key| {
                if key == tip {
                    held
                } else {
                    FoldState::default()
                }
            });
            assert!(
                kinds(&open.blocks).contains(&"Tip\nHidden words.".to_owned()),
                "{held:?}: {:?}",
                kinds(&open.blocks)
            );
            let [fold] = folds(&open.blocks).try_into().unwrap();
            assert_eq!((fold.open, fold.found), (true, held.found));
        }
        // `+` opens one as written, and the DM can close it; the state is read at its marker.
        let open = "> [!faq]+ The toll\n> Two silver.\n";
        assert_eq!(
            kinds(&tracked(open, false).blocks)[1],
            "Faq \u{b7} The toll\nTwo silver."
        );
        let closed = tracked_held(open, false, &|key| FoldState {
            flipped: key.at == 0,
            found: false,
        });
        assert_eq!(kinds(&closed.blocks)[1], "Faq \u{b7} The toll");
        // A callout inside a closed one draws nothing and still has its place: the callout
        // after them is the third whether the outer one is open or closed.
        let nested = "> [!note]- Outer\n> Outer words.\n> > [!tip]+ Inner\n> > Inner words.\n\n> [!faq]- Last\n> Last words.\n";
        for outer in [false, true] {
            let read = tracked_held(nested, false, &|key| FoldState {
                flipped: outer && key.at == 0,
                found: false,
            });
            assert_eq!(read.folds.len(), 3, "outer open: {outer}");
            let shown: Vec<usize> = folds(&read.blocks)
                .iter()
                .map(|fold| fold.key.callout().at)
                .collect();
            assert_eq!(
                shown,
                if outer { vec![0, 1, 2] } else { vec![0, 2] },
                "outer open: {outer}"
            );
        }
        let written = tracked(callouts, true);
        assert!(
            kinds(&written.blocks).contains(&"[!tip]-\nHidden words.".to_owned()),
            "Source shows a folded callout whole: {:?}",
            kinds(&written.blocks)
        );
        assert!(
            folds(&written.blocks).is_empty(),
            "Source has no fold control"
        );
        // An editable document keeps its source positions while drawing a closed callout.
        // No blank filler row should stand in for its body.
        let visual = prepare(callouts, &Inputs::reader(Source::Visual));
        let [closed] = folds(&visual.blocks).try_into().unwrap();
        assert_eq!(closed.body, fold.body);
        assert!(kinds(&visual.blocks).contains(&"Tip".to_owned()));
        assert!(visual.rows.iter().all(|row| {
            row.source
                .as_ref()
                .is_none_or(|range| !fold.body.contains(&range.start))
        }));
        let sample = "# Title\n\n## Plan\n\n- one\n- two\n\nKeep **these** words.";
        let plan = sample.find("## Plan").unwrap();
        let keep = sample.find("Keep").unwrap();
        let previews = [
            super::super::Preview {
                range: 0..plan,
                content: super::super::PreviewContent::Hidden,
            },
            super::super::Preview {
                range: plan..keep,
                content: super::super::PreviewContent::Summary("Two scenes".into()),
            },
        ];
        let previews = super::super::Previews::new(
            splat_content_ui::note_editor::history::Versions::new().revision(),
            crate::design::memo::Revised::new(previews.into()),
        );
        let visual = prepare(
            sample,
            &Inputs {
                previews: Some(&previews),
                ..Inputs::reader(Source::Visual)
            },
        );
        assert_eq!(
            kinds(&visual.blocks),
            ["summary Two scenes", "Keep these words."]
        );
        let rest = paragraphs(&visual.blocks).next().unwrap();
        assert_eq!(
            rest.words
                .source
                .as_ref()
                .unwrap()
                .at(ShownByte("Keep ".len()), false),
            Some(source::SourceByte(sample.find("these").unwrap())),
            "a preview leaves the following paragraph at its own bytes",
        );
        // A block id (` ^id`) is a landing for `[[Note#^id]]`. Only source view shows the id.
        let marked = "The ford is deep. ^ford-1\n\n- Bring rope ^rope\n\nNo id^here.\n";
        assert_eq!(
            kinds(&tracked(marked, false).blocks),
            [
                "block ^ford-1",
                "The ford is deep.",
                "block ^rope",
                "[• ]Bring rope",
                "No id^here.",
            ]
        );
        assert!(
            kinds(&tracked(marked, true).blocks).contains(&"The ford is deep. ^ford-1".to_owned())
        );
        // The id is the paragraph's own plain words after its last inline part: an id-like end
        // of a link's words, of emphasis or of code is words, and a link before an id keeps its
        // whole range in the shorter words.
        let inside = "See [the ford ^ford](https://a.example)\n\nIt is *deep ^deep*\n\nCode `x ^code`\n\n\
                      See [the ford](https://a.example) ^after\n";
        let read = tracked(inside, false);
        assert_eq!(
            kinds(&read.blocks),
            [
                "See the ford ^ford",
                "It is deep ^deep",
                "Code x ^code",
                "block ^after",
                "See the ford",
            ]
        );
        assert_eq!(
            links_of(&read.blocks)
                .into_iter()
                .map(|(words, _)| words)
                .collect::<Vec<_>>(),
            ["the ford ^ford", "the ford"],
            "each link keeps its own whole words"
        );
        // The reader hides Obsidian's `%%` comments and the blocks inside them.
        // The editor keeps each line and draws a mark for the comment.
        let commented =
            "Seen %% hidden %% seen.\n\n%%\nA hidden block.\n\n# Hidden head\n%%\n\nAfter.\n";
        let drawn = kinds(&tracked(commented, false).blocks);
        assert_eq!(
            drawn,
            ["Seen  seen.", "After."],
            "The reader hides comments"
        );
        let written = kinds(&tracked(commented, true).blocks).join("|");
        assert!(
            written.contains(&format!("Seen {COMMENT_MARK} seen."))
                && !written.contains("hidden")
                && written.contains("After."),
            "The editor folds comments to their mark: {written:?}"
        );
        // Each drawn paragraph keeps its source lines' count, and the caret after a folded
        // comment maps to the byte after the comment.
        let written = tracked(commented, true);
        let origin = written.source.as_ref().unwrap();
        let mut checked = 0;
        for (block, origin) in written.blocks.iter().zip(origin) {
            if let (Block::Paragraph(drawn), Some(leaf)) = (block, origin) {
                assert_eq!(
                    drawn.words.text.split('\n').count(),
                    leaf.line_count,
                    "{:?} keeps its lines",
                    drawn.words.text
                );
                checked += 1;
            }
        }
        assert!(checked >= 3, "the comment's lines were drawn: {checked}");
        let seen = paragraphs(&written.blocks).next().unwrap();
        let map = seen.words.source.as_ref().unwrap();
        let after = seen.words.text.find(" seen.").unwrap();
        assert_eq!(
            map.at(ShownByte(after), false),
            Some(source::SourceByte(commented.find(" seen.").unwrap())),
            "the caret after the mark is after the comment"
        );
        assert_eq!(
            map.at(
                ShownByte(seen.words.text.find(COMMENT_MARK).unwrap()),
                false
            ),
            Some(source::SourceByte(commented.find("%%").unwrap())),
            "the mark is at the comment's start"
        );
        // A comment in a callout title follows the same rule. Source view draws
        // its mark (the one answer, `comments`, not the title's raw words).
        let titled = "> [!warning] Bridge %% secret %% out\n> The ford is deep.\n";
        assert_eq!(
            kinds(&tracked(titled, false).blocks)[1],
            "Warning \u{b7} Bridge  out\nThe ford is deep."
        );
        assert_eq!(
            kinds(&tracked(titled, true).blocks)[1],
            format!("[!warning] Bridge {COMMENT_MARK} out\nThe ford is deep.")
        );
    }

    #[test]
    fn the_drawn_words_keep_their_source_bytes() {
        let markdown = concat!(
            "# Héading\n\n",
            r"Plain **bold** *slant* ~~struck~~ `code` [link](https://example.test) ",
            r"[[Birch]] [[Alder|alias]] [[Ash|edge[é]]] \*escaped &amp; entity",
            "\nsoft break and `inline\ncode span`.\n\n",
            "- [x] listed\n  - nested\n\n",
            "> quoted `first\n> second`\n\n",
            "```\ncafé [[literal]]\nsecond line\n```\n\n",
            "*caption* ([image](map.png)) beside the figure.\n\n",
            "---\n\n",
            "<!-- splat:inventory -->\n\n",
            "| Link | Attuned |\n| --- | --- |\n| Paddle | true |\n| Rope | false |\n",
        );
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        let mut prepared = prepare(
            markdown,
            &Inputs {
                index: Some(&index),
                art: &|url| (url == "map.png").then(|| PathBuf::from("map.png")),
                ..Inputs::reader(Source::Tracked)
            },
        );
        let sources = prepared.source.unwrap();
        let mut changed = 0;
        for (block, source) in prepared.blocks.iter_mut().zip(&sources) {
            let (Block::Paragraph(paragraph), Some(source)) = (block, source) else {
                continue;
            };
            if paragraph.words.text.starts_with("Plain") {
                // The same insertion used by short_links after it measures a target.
                super::super::insert_space(paragraph, "Plain".len(), 2);
            }
            let map = paragraph
                .words
                .source
                .as_ref()
                .expect("the words have a source map");
            for stretch in &map.stretches {
                let from = stretch.source.start.0;
                let to = stretch.source.end.0;
                if stretch.exact {
                    assert_eq!(
                        &markdown[from..to],
                        &paragraph.words.text[stretch.shown.clone()],
                        "an exact stretch has the original source bytes",
                    );
                } else {
                    changed += 1;
                }
                assert!(
                    stretch.source.start >= source.range.start
                        && stretch.source.end <= source.range.end
                );
                assert!(markdown.is_char_boundary(from) && markdown.is_char_boundary(to));
            }
        }
        assert!(
            changed >= 6,
            "the fixture draws inserted spaces and changed words"
        );
        // A code span over a `\r\n`, in written mode: its words keep their source bytes.
        let text = "On `long\r\nriverwalk`.";
        let result = tracked(text, true);
        let para = result
            .blocks
            .iter()
            .find_map(|b| {
                if let Block::Paragraph(p) = b {
                    Some(p)
                } else {
                    None
                }
            })
            .unwrap();
        let at = para.words.text.find("riverwalk").unwrap() + 3;
        let byte = para.words.source.as_ref().unwrap().at(ShownByte(at), false);
        assert_eq!(
            byte,
            Some(source::SourceByte(text.find("riverwalk").unwrap() + 3))
        );
        for word in [
            "Héading",
            "Plain",
            "bold",
            "slant",
            "struck",
            "code",
            "link",
            "Birch",
            "alias",
            "edge",
            "escaped",
            "entity",
            "soft break",
            "inline",
            "code span",
            "listed",
            "nested",
            "quoted",
            "first",
            "second",
            "café",
            "[[literal]]",
            "second line",
            "caption",
            "beside the figure",
        ] {
            let (words, shown) = paragraphs(&prepared.blocks)
                .find_map(|p| p.words.text.find(word).map(|at| (&p.words, at)))
                .unwrap_or_else(|| panic!("no drawn word {word:?}"));
            let start = markdown.find(word).expect("a word in the source");
            let map = words.source.as_ref().unwrap();
            for (at, _) in word.char_indices() {
                assert_eq!(
                    map.at(ShownByte(shown + at), false),
                    Some(source::SourceByte(start + at)),
                    "the drawing of {word:?} points at its original character",
                );
            }
            assert_eq!(
                map.at(ShownByte(shown + word.len()), true),
                Some(source::SourceByte(start + word.len())),
                "the end of {word:?} points at its original boundary",
            );
        }
        let (table, source) = prepared
            .blocks
            .iter()
            .zip(sources)
            .find_map(|(block, source)| {
                if let Block::Table(table) = block {
                    Some((table, source.unwrap()))
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(
            [table.cell(0, 0), table.cell(1, 1), table.cell(2, 1)],
            ["Item", "Yes", "—"]
        );
        assert_eq!(
            source.rows.iter().map(|row| row.0).collect::<Vec<_>>(),
            ["| Link", "| Paddle", "| Rope"].map(|row| markdown.find(row).unwrap()),
        );
    }

    #[test]
    fn written_blank_runs_own_their_whole_source_lines() {
        let markdown = "\n\t\n# Title\n\nParagraph.\n\n> Quoted.\n\n- Item\n\n";
        let prepared = tracked(markdown, true);
        let blank: Vec<_> = prepared
            .blocks
            .iter()
            .zip(prepared.source.unwrap())
            .filter_map(|(block, span)| {
                if !matches!(block, Block::Blank) {
                    return None;
                }
                let span = span.unwrap();
                Some((span.range.start.0..span.range.end.0, span.line_count))
            })
            .collect();
        assert_eq!(
            blank,
            [
                (0..3, 2),
                (11..12, 1),
                (23..24, 1),
                (34..35, 1),
                (42..43, 2)
            ],
            "written blank runs own their source lines, including the last empty line",
        );
    }

    #[test]
    fn task_boxes_stand_in_the_mark_column() {
        let blocks = read("- [x] Done\n1. [ ] Open\n", Mode::Reader);
        let leads: Vec<_> = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(paragraph) => Some((
                    paragraph.lead.clone()?.text,
                    paragraph.task,
                    paragraph.words.text.clone(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            leads,
            [
                (
                    format!("{} ", icons::phosphor::CHECK_SQUARE),
                    Some(true),
                    "Done".to_owned()
                ),
                (
                    format!("1. {} ", icons::phosphor::SQUARE),
                    Some(false),
                    "Open".to_owned()
                ),
            ]
        );
        // Only a list item's leading `[ ]` or `[x]` is a task: anywhere else it is words.
        let blocks = read(
            "- Keep [ ] and [x] in this line.\n\n[ ] A paragraph, not a task.\n\n`[x] Code stays text.`\n",
            Mode::Reader,
        );
        let words: Vec<_> = paragraphs(&blocks)
            .map(|paragraph| (paragraph.task, paragraph.words.text.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                (None, "Keep [ ] and [x] in this line."),
                (None, "[ ] A paragraph, not a task."),
                (None, "[x] Code stays text."),
            ]
        );
        // A task's words keep their link.
        let blocks = read("- [ ] [Read the note](splat-note:Rook)", Mode::Reader);
        assert_eq!(
            links_of(&blocks),
            [("Read the note".into(), LinkTarget::Note("Rook".into()))]
        );
    }

    #[test]
    fn dense_field_tables_become_field_rows_and_rows_keep_marks_in_line() {
        let blocks = read(
            "| Field | Value |\n|---|---|\n| hit_points | 22 |\n",
            Mode::Dense,
        );
        assert!(matches!(&blocks[..], [Block::Fields(rows)] if rows[0] == ["hit_points", "22"]));
        let blocks = read("- one\n  - inner\n", Mode::Row { muted: false });
        assert_eq!(kinds(&blocks), ["• one", "  • inner"]);
        assert_eq!(display_field_value(r#"["a","b"]"#), "a, b");
        assert_eq!(display_field_value("true"), "Yes");
        // An inventory shows each item by its name, never by its storage key or id.
        let blocks = read(
            "<!-- splat:inventory -->\n\n| Key | Item | Quantity | Equipment | Attuned | Link |\n| --- | --- | --- | --- | --- | --- |\n| item_123 | `3302150c-7356-5633-9215-20d96c893348` | 2 | carried | false | Dagger |\n\n## Abilities\n\n| Ability | Score |\n| --- | --- |\n| Strength | 17 |\n",
            Mode::Reader,
        );
        let tables: Vec<_> = blocks
            .iter()
            .filter_map(|block| match block {
                Block::Table(table) => Some(table),
                _ => None,
            })
            .collect();
        let [inventory, abilities] = tables[..] else {
            panic!("two tables: {blocks:?}");
        };
        let shown = |table: &Table, row: usize| -> Vec<String> {
            (0..table.columns.len())
                .map(|at| table.cell(row, at).to_owned())
                .collect()
        };
        assert_eq!(
            (shown(inventory, 0), shown(inventory, 1)),
            (
                vec![
                    "Item".into(),
                    "Quantity".into(),
                    "Equipment".into(),
                    "Attuned".into()
                ],
                vec!["Dagger".into(), "2".into(), "carried".into(), "—".into()]
            )
        );
        assert_eq!(shown(abilities, 1), ["Strength", "17"]);

        // Styling a cell keeps its words and its neighbours' marks separate.
        let blocks = read(
            "| Post | Signal |\n| --- | --- |\n| North ***gate*** | [Ring](bell.md) \\| wait |",
            Mode::Reader,
        );
        let [Block::Table(table)] = &blocks[..] else {
            panic!("one table: {blocks:?}");
        };
        assert_eq!(shown(table, 1), ["North gate", "Ring | wait"]);
        let runs = super::super::look_runs(table.cell_looks(1, 0));
        let gate = runs.last().expect("gate");
        assert_eq!(gate.len, 4);
        assert_eq!(gate.font.weight, Type::StatLabel.weight());
        assert_eq!(
            gate.font.style,
            gpui::FontStyle::Italic,
            "the table keeps italics"
        );
        let next = table.cell_looks(1, 1);
        assert!(!next.is_empty() && next.iter().all(|(_, look)| !look.strong && !look.emphasis));
    }

    /// A paragraph that is only an embed of a note draws the note's words, or its heading's,
    /// read from the index (`lookup::embed`); an embed that finds none or two notes, the note
    /// itself, or a note already shown around it is a named state; one level past
    /// `embed::DEPTH`, inside a list, among other words, or with no chain, it is a link.
    #[test]
    fn a_paragraph_that_is_only_an_embed_draws_the_note() {
        #![allow(
            clippy::disallowed_methods,
            reason = "a test writes its campaign's notes in a temporary folder"
        )]
        let temp = tempfile::tempdir().unwrap();
        let notes = [
            (
                "Ferry.md",
                "# Ferry\n\nThe ferry crosses at dawn.\n\n## Guards\n\nTwo guards.\n",
            ),
            ("Places/Twin.md", "# Twin\n\nNear.\n"),
            ("NPCs/Twin.md", "# Twin\n\nFar.\n"),
            ("Loop.md", "# Loop\n\n![[Self]]\n"),
            ("Self.md", "# Self\n\n![[Self]]\n"),
        ];
        for (path, words) in notes {
            let file = temp.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, words).unwrap();
        }
        let campaign = crate::persistence::Campaign {
            id: uuid::Uuid::new_v4(),
            name: "Test".into(),
            path: temp.path().into(),
            dndbeyond_campaign_id: None,
            dndbeyond_campaign_name: None,
        };
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let id = |name: &str| crate::world::note_id(name);
        let (me, looped) = (id("Self.md"), id("Loop.md"));
        let embeds = |source: &str, chain: Option<&[uuid::Uuid]>| {
            // The file of the note the embeds are in: the chain's last.
            let from = chain
                .and_then(|chain| index.position(*chain.last()?))
                .map(|at| crate::lookup::NoteFile::of(&index.items[at].entry));
            let blocks = prepare(
                source,
                &Inputs {
                    index: Some(&index),
                    from: from.as_ref(),
                    embeds: chain,
                    ..Inputs::reader(Source::Tracked)
                },
            )
            .blocks;
            kinds(&blocks).join(" | ")
        };
        let top = [looped];
        let prepared = |text: &str, source| {
            prepare(
                text,
                &Inputs {
                    index: Some(&index),
                    embeds: Some(&top),
                    ..Inputs::reader(source)
                },
            )
        };
        let editor = |text: &str, source| kinds(&prepared(text, source).blocks);
        let ferry = "![[Ferry]]";
        assert_eq!(editor(ferry, Source::Visual), [embeds(ferry, Some(&top))]);
        let alias = "A toll.\n\n  ![[ Ferry#Guards |the guards]]\n";
        for source in [Source::Visual, Source::Tracked] {
            let parsed = prepared(alias, source);
            let Some(Block::Embed(embed)) = parsed
                .blocks
                .iter()
                .find(|block| matches!(block, Block::Embed(_)))
            else {
                panic!("the heading is embedded in {source:?}");
            };
            assert_eq!(
                embed.edit.clone().map(|range| &alias[range]),
                (source == Source::Visual).then_some("Ferry#Guards")
            );
        }
        assert!(!editor(ferry, Source::Written)[0].starts_with("embed "));
        let hidden = editor("%%\n\n![[Ferry]]\n\n%%", Source::Visual).join("|");
        assert!(
            !hidden.contains("embed"),
            "a commented embed stays hidden: {hidden}"
        );
        assert_eq!(
            embeds("![[Ferry]]", Some(&top)),
            "embed Ferry: The ferry crosses at dawn.\n\n## Guards\n\nTwo guards."
        );
        assert_eq!(
            embeds("![[Ferry#Guards|the guards]]", Some(&top)),
            "embed Ferry · Guards: Two guards."
        );
        for (source, fault) in [
            ("![[Ferry#Nowhere]]", "Ferry has no heading “Nowhere”"),
            ("![[Nobody]]", "No note is named Nobody"),
            ("![[Twin]]", "2 notes are named Twin"),
        ] {
            let shown = embeds(source, Some(&top));
            assert!(
                shown.starts_with("embed fault: ") && shown.contains(fault),
                "{source}: {shown}"
            );
        }
        let shown = embeds("![[Self]]", Some(&[me]));
        assert!(
            shown.contains("This note embeds itself"),
            "a note that embeds itself: {shown}"
        );
        // Loop shows Self, which embeds itself; Self shown inside Loop that embeds Loop again
        // is a note already shown around it.
        let shown = embeds("![[Loop]]", Some(&[looped, me]));
        assert!(shown.contains("already shown"), "{shown}");
        // One level deeper than `DEPTH`, among other words, in a list, or with no chain: a
        // link, by the one link rule.
        let last = [looped; crate::lookup::embed::DEPTH];
        assert!(
            embeds("![[Ferry]]", Some(&last)).starts_with("embed Ferry: "),
            "the last level still shows"
        );
        let deep = [me; crate::lookup::embed::DEPTH + 1];
        for (source, chain) in [
            ("![[Ferry]]", Some(&deep[..])),
            ("See ![[Ferry]] at dawn.", Some(&top[..])),
            (
                "![[Ferry|the ferry]] remains closed beside ![[Ford]]",
                Some(&top[..]),
            ),
            ("- ![[Ferry]]", Some(&top[..])),
            ("![[Ferry]]", None),
        ] {
            let shown = embeds(source, chain);
            assert!(!shown.contains("embed"), "{source} is a link: {shown}");
        }
    }

    /// Bold words that name one entry link to Lookup; other bold words stay emphasis. A link
    /// written in the note keeps its own target inside bold words, and headings and code never
    /// link. Only a link is in the accent and underlined.
    #[test]
    fn bold_names_link_to_lookup_and_written_links_keep_their_targets() {
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        assert!(matches!(
            index.resolve_link("Fireball", None),
            crate::world::Go::Item(..)
        ));
        let indexed = |source: &str| read_in(source, Mode::Reader, Some(&index), &|_| None);
        // Encounter and group notes can store a creature by ID alone. All readers use
        // this parse, including the Lookup and reference tiles.
        let crate::world::Go::Item(at, _) = index.resolve_link("Aboleth", None) else {
            panic!("the built-in creature resolves");
        };
        let id = index.items[at].entry.id;
        let missing = uuid::Uuid::nil().to_string();
        for heading in ["Roster", "Members"] {
            let source = format!(
                "## {heading}\n\n| Creature | Count |\n| --- | --- |\n\
                 | [[{id}]] | 1 |\n| [[{id}\\|The Keeper]] | 2 |\n| [[{missing}]] | 1 |"
            );
            let blocks = indexed(&source);
            let Some(Block::Table(table)) = blocks.last() else {
                panic!("the {heading} table");
            };
            assert_eq!(
                [table.cell(1, 0), table.cell(2, 0), table.cell(3, 0)],
                ["Aboleth", "The Keeper", missing.as_str()],
                "{heading}"
            );
        }
        // Without an index, as a reader before its index loads: no bold word resolves.
        let plain = |source: &str| read(source, Mode::Reader);
        let c = colors();
        let check_cell = |table: &Table, row, column, label: &str| {
            let runs = super::super::table::cell_runs(table, row, column, Type::Stat);
            let link = &table.links[&(row, column)][0];
            assert_eq!(
                &table.cell(row, column)[link.range.clone()],
                label,
                "the cell keeps its link target"
            );
            let first = runs.first().expect("a visible link label");
            assert_eq!(&table.cell(row, column)[..first.len], label);
            assert_eq!(
                (first.color, first.underline.is_some()),
                (c.accent, true),
                "an inactive cell shows its link like prose"
            );
            for rest in &runs[1..] {
                assert_eq!((rest.color, rest.underline.is_some()), (c.text, false));
            }
        };
        for source in [Source::Note, Source::Written, Source::Visual] {
            let waiting = prepare("Visit [[Verori|the rookery]].", &Inputs::reader(source));
            assert_eq!(
                links_of(&waiting.blocks),
                [("the rookery".into(), LinkTarget::Note("Verori".into()))],
                "a written link can be followed while the campaign loads"
            );
            let sibling = prepare(
                "Visit [the ford](./Ferry%20Landing.md).",
                &Inputs::reader(source),
            );
            assert_eq!(
                links_of(&sibling.blocks),
                [(
                    "the ford".into(),
                    LinkTarget::Relative("./Ferry%20Landing.md".into())
                )],
                "keep the relative link active during startup"
            );
            let waiting = prepare(
                "| Place | Route |\n| --- | --- |\n| [[Verori\\|the rookery]] at dusk | [the ford](./Ferry%20Landing.md) on foot |",
                &Inputs::reader(source),
            );
            let Some(Block::Table(table)) =
                waiting.blocks.iter().find(|b| matches!(b, Block::Table(_)))
            else {
                panic!("the table before indexing");
            };
            check_cell(table, 1, 0, "the rookery");
            check_cell(table, 1, 1, "the ford");
        }
        for (source, words) in [
            ("**Oren** speaks.", "Oren"),
            ("***nobody*** answers.", "nobody"),
            ("__Véldo & Sons__ arrive.", "Véldo & Sons"),
            ("**Docket __the clerk__ arrives**.", " arrives"),
        ] {
            let blocks = indexed(source);
            assert_eq!(links_of(&blocks), [], "{source}");
            let look = look_of(&blocks, words);
            assert_eq!((look.color, look.underline), (c.text, false), "{source}");
        }
        assert_eq!(
            look_of(&plain("**Oren** speaks."), "Oren").role,
            Type::ProseStrong
        );
        for source in ["Cast **Fireball**.", "Cast ***Fireball***."] {
            assert_eq!(links_of(&plain(source)), [], "{source}: no index");
            let blocks = indexed(source);
            assert_eq!(
                links_of(&blocks),
                [("Fireball".into(), LinkTarget::Lookup("Fireball".into()))],
                "{source}"
            );
            let look = look_of(&blocks, "Fireball");
            assert_eq!((look.color, look.underline), (c.accent, true), "{source}");
        }
        assert_eq!(
            links_of(&indexed("Cast [[Fireball]].")),
            [("Fireball".into(), LinkTarget::Note("Fireball".into()))]
        );
        // A relative Markdown link to a note is a note link (`relative_note`), and one to a
        // note no one wrote is marked missing; a picture's file and a web page are not notes.
        assert_eq!(
            links_of(&indexed(
                "Cast [it](Fireball.md), [this](../spells/Fire%20Wall.md#Damage), [map](map.png) \
                 and [web](https://a.example)."
            )),
            [
                ("it".into(), LinkTarget::Note("Fireball".into())),
                (
                    "this".into(),
                    LinkTarget::Missing("../spells/Fire Wall#Damage".into())
                ),
                ("web".into(), LinkTarget::Url("https://a.example".into())),
            ]
        );
        // Issue 994: the Reader draws the one parse of the words (`note_editor::parse`), so the
        // index changes no block, and the note's model reads the same blocks. A link's `|` in a
        // table row is a cell's bar, as Obsidian reads it: the lines are a paragraph. With the
        // `|` escaped they are a table, with the link in its cell.
        let shape = |blocks: &[Block]| {
            blocks
                .iter()
                .map(std::mem::discriminant)
                .collect::<Vec<_>>()
        };
        let example = "| [[Fireball|Blast]] | Cost |\n| --- | --- |\n| Ace | two |";
        let escaped = example.replacen("Fireball|", "Fireball\\|", 1);
        for (source, table) in [(example, false), (escaped.as_str(), true)] {
            let blocks = indexed(source);
            assert_eq!(shape(&blocks), shape(&plain(source)), "{source}");
            let model = splat_content_ui::note_editor::parse(source)
                .any(|(event, _)| matches!(event, Event::Start(Tag::Table(_))));
            for drawn in [
                blocks.iter().any(|block| matches!(block, Block::Table(_))),
                model,
            ] {
                assert_eq!(drawn, table, "{source}");
            }
            if let Some(Block::Table(table)) =
                blocks.iter().find(|block| matches!(block, Block::Table(_)))
            {
                assert_eq!(table.cell(0, 0), "Blast");
                check_cell(table, 0, 0, "Blast");
            }
        }
        // The read views (World, Lookup, a session's Read) draw the words with the links the
        // index wrote (`world::with_links`): the same blocks and cells as the note editor's
        // Reader. A row with a link's `|` unescaped has a cell more than the table's head, and
        // that cell is drawn in a column of its own (no words are hidden); with the `|` escaped
        // the link shows its words in its cell.
        let cells = |blocks: &[Block]| {
            blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Table(table) => Some(table.rows.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let row = "| Place | Cost |\n|---|---|\n| [[Fireball|Bridge]] | 2 gp |\n";
        let row_escaped = row.replacen("Fireball|", "Fireball\\|", 1);
        for source in [row, row_escaped.as_str(), example, escaped.as_str()] {
            let written = crate::world::with_links(source, &crate::world::Images::default());
            let (view, editor) = (indexed(&written), indexed(source));
            assert_eq!(
                shape(&view),
                shape(&editor),
                "the views agree on {source:?}"
            );
            assert_eq!(
                cells(&view),
                cells(&editor),
                "the views agree on {source:?}"
            );
        }
        assert_eq!(
            cells(&indexed(row))[0][1],
            ["[[Fireball", "Bridge]]", "2 gp"]
        );
        assert_eq!(cells(&indexed(&row_escaped))[0][1], ["Bridge", "2 gp"]);
        // Every cell past the head's is drawn: an empty one between bars, one with no bar after
        // it, an escaped `|` as a `|`; the space after the row's last bar is no cell.
        let wide = "| A | B |\n|---|---|\n| 1 | 2 | 3 | | x \\| y\n| 4 | 5 | 6 |\n| 7 |\n";
        let blocks = indexed(wide);
        assert_eq!(
            cells(&blocks)[0][1..],
            [
                vec!["1", "2", "3", "", "x | y"],
                vec!["4", "5", "6"],
                vec!["7", ""]
            ]
        );
        let Some(Block::Table(table)) = blocks.first() else {
            panic!("a table: {blocks:?}");
        };
        assert_eq!(table.columns.len(), 5, "a column for each cell");
        // A comment's words draw nothing in a cell past the head's either, also where the
        // comment takes a whole cell of the head's (its events are left out of the parse).
        let commented = "| A | B |\n|---|---|\n| 8 | 9 | %% ambush at dusk %% |\n| a |%%b%%|\n";
        for (blocks, how) in [
            (indexed(commented), "read"),
            (tracked(commented, false).blocks, "tracked"),
            (tracked(commented, true).blocks, "written"),
        ] {
            let rows = cells(&blocks)[0].clone();
            assert_eq!(rows[1], ["8", "9", ""], "{how}");
            assert_eq!(rows[2][0], "a", "{how}: {rows:?}");
            assert!(!rows[2].concat().contains('b'), "{how}: {rows:?}");
        }
        // A folded table leaves its comment mark in the editor, without empty cell rules.
        let folded = "%%\n| A | B |\n|---|---|\n| 1 | 2 |\n%%\n\n| X | Y |\n|---|---|\n| 3 | 4 |\n";
        for (blocks, how) in [
            (indexed(folded), "read"),
            (tracked(folded, false).blocks, "tracked"),
            (tracked(folded, true).blocks, "written"),
        ] {
            let tables = cells(&blocks);
            assert_eq!(tables.len(), 1, "{how}: {tables:?}");
            assert_eq!(tables[0][1], ["3", "4"], "{how}");
            if how == "written" {
                assert!(kinds(&blocks).join("").contains(COMMENT_MARK));
            }
        }
        let visual = prepare(folded, &Inputs::reader(Source::Visual));
        assert!(matches!(
            visual.blocks.first(),
            Some(Block::Hidden { comment: true })
        ));
        let cover = visual.source.as_ref().unwrap()[0].as_ref().unwrap();
        assert_eq!(
            cover.line_count, 5,
            "one folded row owns the entire hidden table"
        );
        assert_eq!(cells(&visual.blocks)[0][1], ["3", "4"]);
        // A header cell that is only a comment still counts: the row's cells are its own.
        let head_commented = "| A |%%B%%|\n|---|---|\n| 1 | 2 |\n";
        for (blocks, how) in [
            (indexed(head_commented), "read"),
            (tracked(head_commented, true).blocks, "written"),
        ] {
            assert_eq!(cells(&blocks)[0][1], ["1", "2"], "{how}");
        }
        // Space is a space or a tab, as the parse reads it: a no-break space before the row's
        // first bar is a cell's words, so the row's cells past the head's are `2` and `3`.
        let spaced = "| A | B |\n|---|---|\n\u{a0}| 1 | 2 | 3 |\n";
        assert_eq!(cells(&indexed(spaced))[0][1][1..], ["1", "2", "3"]);
        // A table rolls from its columns only, as `roll_table::tables_in` reads it.
        let rolled =
            "| d4 | Result |\n|---|---|\n| 1-2 | Wolves [[Pack|pack]] howl |\n| 3-4 | Rain |\n";
        let blocks = indexed(rolled);
        let Some(Block::Table(table)) = blocks.first() else {
            panic!("a table: {blocks:?}");
        };
        assert_eq!(table.cell(1, 2), "pack]] howl");
        let rolls = table
            .roll()
            .expect("it rolls")
            .expect("its rows cover its dice");
        assert_eq!(rolls.rows[0].1.text, "Wolves [[Pack");
        let linked =
            indexed("[d4](https://example.org/dice) | Result\n---|---\n1-2 | Fog\n3-4 | Rain\n");
        assert!(
            matches!(linked.first(), Some(Block::Table(table))
            if table.control.is_some() && table.links.contains_key(&(0, 0))),
            "a linked header keeps both the roll and the link: {linked:?}"
        );
        // A link over a line break is no link: its source shows, as with no index.
        let split = "Cast [[Fireball|the\nblast]] now.";
        assert_eq!(
            links_of(&indexed(split)),
            [],
            "a link over a line break is no link"
        );
        assert_eq!(shape(&indexed(split)), shape(&plain(split)));
        // The Markdown keys keep every link's target as the Reader reads it (`markdown_keys`):
        // marks inside a link's words are fine; a key that would change a target does nothing.
        {
            use splat_content_ui::note_editor::history::Replacement;
            use splat_content_ui::note_editor::markdown_keys::{MarkdownKey, markdown_key};
            let press = |source: &str, words: &str, key| {
                let at = source.find(words).expect("the words");
                let proposal = markdown_key(key, source, at..at + words.len(), false)?;
                if !super::super::keys::accepts(
                    source,
                    &proposal,
                    Some(&index),
                    None,
                    &|_| None,
                    None,
                ) {
                    return None;
                }
                let Replacement { range, text, .. } = proposal.edit;
                let mut after = source.to_owned();
                after.replace_range(range, &text);
                Some(after)
            };
            let targets = |source: &str| {
                links_of(&indexed(source))
                    .into_iter()
                    .map(|(_, target)| target)
                    .collect::<Vec<_>>()
            };
            for (source, words, key, acts) in [
                (
                    "Cast [[Fireball]] now.",
                    "Fireball",
                    MarkdownKey::Strong,
                    false,
                ),
                (
                    "Cast [[Fireball|the blast]] now.",
                    "blast",
                    MarkdownKey::Strong,
                    true,
                ),
                (
                    "Cast [[Fireball]] now.",
                    "[[Fireball]]",
                    MarkdownKey::Strong,
                    true,
                ),
                (
                    "Cast **Fireball** now.",
                    "Fireball",
                    MarkdownKey::Emphasis,
                    true,
                ),
                (
                    "Read [the rules](https://example.com).",
                    "rules",
                    MarkdownKey::Strong,
                    true,
                ),
                (
                    "Read [the rules](https://example.com).",
                    "rules](https",
                    MarkdownKey::Strong,
                    false,
                ),
                (
                    "Read [the rules][r].\n\n[r]: https://example.com",
                    "rules",
                    MarkdownKey::Strong,
                    true,
                ),
            ] {
                let after = press(source, words, key);
                assert_eq!(after.is_some(), acts, "{key:?} on {words:?} in {source:?}");
                if let Some(after) = after {
                    assert_eq!(targets(&after), targets(source), "{after:?}");
                }
            }
            // Ctrl+B on a name the campaign knows makes it a link to Lookup: the strong marks'.
            let named = press("Cast Fireball now.", "Fireball", MarkdownKey::Strong).expect("acts");
            assert_eq!(targets(&named), [LinkTarget::Lookup("Fireball".into())]);
        }
        for source in [
            "**[the clerk](splat-note:Docket)**",
            "[**the clerk**](splat-note:Docket)",
        ] {
            assert_eq!(
                links_of(&plain(source)),
                [("the clerk".into(), LinkTarget::Note("Docket".into()))],
                "{source}"
            );
        }
        let blocks = indexed("**Fireball** reads [**the rules**](https://example.com).");
        assert_eq!(
            links_of(&blocks)[1..],
            [(
                "the rules".into(),
                LinkTarget::Url("https://example.com".into())
            )]
        );
        assert_eq!(look_of(&blocks, " reads ").color, c.text);
        for source in [
            "## **Fireball**\n",
            "`**Fireball**`",
            "```\n**Fireball**\n```",
            "**`Fireball`**",
        ] {
            assert_eq!(links_of(&indexed(source)), [], "{source}");
        }
        // Code sits on its fill; struck words are struck, and only they.
        let blocks = plain("Roll `1d20` ~~old~~ now\n");
        let code = look_of(&blocks, "1d20");
        assert_eq!((code.role, code.fill.is_some()), (Type::Mono, true));
        assert!(look_of(&blocks, "old").struck);
        assert!(!look_of(&blocks, " now").struck);
        // Closing an inner span keeps the outer style until its own closing mark.
        let nested = plain("*One _two_ three* and ~~old ~~plan~~ gone~~.");
        assert_eq!(look_of(&nested, " three").role, Type::ProseItalic);
        assert!(look_of(&nested, " gone").struck);
        // Resolving the weight must keep the italic face, in either nesting order.
        for source in ["***dusk***", "**_dusk_**", "> **dusk**"] {
            let blocks = plain(source);
            let words = &paragraphs(&blocks).next().unwrap().words;
            let runs = super::super::runs(words);
            assert_eq!(runs.len(), 1, "{source}");
            assert_eq!(runs[0].font.weight, Type::ProseStrong.weight(), "{source}");
            assert_eq!(runs[0].font.style, Type::ProseItalic.style(), "{source}");
        }
    }

    /// A note's `*caption* ([image](url))` shows the image in place, captioned, when the link
    /// has a local copy; without one it stays a link in brackets.
    #[test]
    fn a_linked_image_shows_in_place_only_with_a_local_copy() {
        let art =
            |url: &str| (url == "https://a/map.png").then(|| PathBuf::from("Figures/map.png"));
        // Only the brackets of a figure that shows in place go; a lost one keeps its brackets
        // and stays a link.
        let text =
            "*A map* ([image](https://a/map.png)) and *a lost one* ([image](https://a/lost.png)).";
        let blocks = read_in(text, Mode::Reader, None, &art);
        assert!(
            matches!(&blocks[0], Block::Figures(_, caption)
                if caption == "A map  and a lost one (image)."),
            "{blocks:?}"
        );
        assert!(
            matches!(&read_in(text, Mode::Reader, None, &|_| None)[0], Block::Paragraph(words)
                if words.words.text == "A map (image) and a lost one (image)."),
        );
        let blocks = read_in(
            "*The keep* ([image](https://a/map.png))",
            Mode::Reader,
            None,
            &art,
        );
        assert!(
            matches!(&blocks[0], Block::Figures(figures, caption)
                if figures.iter().map(|figure| &figure.path).eq([&PathBuf::from("Figures/map.png")])
                    && caption.trim() == "The keep"),
            "{blocks:?}"
        );
        // The figure is named by its link's source byte, past the bracket that the art removed.
        let Block::Figures(figures, _) = &blocks[0] else {
            unreachable!()
        };
        assert_eq!(
            figures[0].control.source(),
            SourceByte(
                "*The keep* ([image](https://a/map.png))"
                    .find("[image")
                    .unwrap()
            ),
            "a figure's control is its link's first source byte"
        );
        let blocks = read_in(
            "*The moat* ([image](https://a/moat.png))",
            Mode::Reader,
            None,
            &art,
        );
        assert!(
            !blocks
                .iter()
                .any(|block| matches!(block, Block::Figures(..)))
        );
        assert_eq!(
            links_of(&blocks),
            [("image".into(), LinkTarget::Url("https://a/moat.png".into()))]
        );
        assert_eq!(
            paragraphs(&blocks).next().unwrap().words.text,
            "The moat (image)"
        );
    }

    #[test]
    fn dice_and_missing_links_keep_their_targets() {
        let link = crate::content::dice_text::RollLink::d20(
            crate::content::dice_text::D20::Check,
            6,
            "Strength",
        );
        let source = format!(
            "Roll {} or see [Gone](splat-missing:Gone).",
            link.markdown("+6")
        );
        let blocks = read(&source, Mode::Reader);
        let Block::Paragraph(paragraph) = &blocks[0] else {
            unreachable!()
        };
        let targets: Vec<_> = paragraph
            .links
            .iter()
            .map(|link| {
                (
                    &paragraph.words.text[link.range.clone()],
                    link.target.clone(),
                )
            })
            .collect();
        assert_eq!(
            targets,
            [
                ("+6", LinkTarget::Roll(link)),
                ("Gone", LinkTarget::Missing("Gone".into()))
            ]
        );
        assert!(
            paragraph.words.text.contains(icons::WARN),
            "a missing link warns"
        );
    }
}
