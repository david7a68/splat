//! Markdown made into the reader's blocks: links resolved, figures found, words styled.
mod events;
mod literal;

use super::rows::{self, Row};
use super::source::{BlockSource, Lines, Map};
use crate::gui::icons;
use crate::gui::theme::{L, M, S, Type, TypeFace, XL, XS, colors};
use crate::lookup::embed;
use crate::markdown_view::{FILE_LINK, LinkTarget};
use crate::roll_table::{self, Marker, RollRow};
pub(crate) use events::relative_note;
use events::{commented, outside};
use gpui::{Hsla, Pixels, SharedString};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Tag, TagEnd};
use splat_content_ui::note_draft::headings::block_id_start;
use splat_content_ui::note_editor::{BlockKind, Managed, callout, excess_cells, segments_with};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

/// The text shown in place of a folded comment.
pub(super) const COMMENT_MARK: &str = "\u{22ef}";

/// A control of a document, by the source byte it starts at.
pub(crate) type Control = usize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub role: Type,
    pub color: Hsla,
    pub underline: bool,
    pub struck: bool,
    pub fill: Option<Hsla>,
    pub slant: bool,
    /// Set in the icon font.
    pub icon: bool,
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
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    pub text: String,
    /// The look of each stretch, in order.
    pub looks: Vec<(Range<usize>, Look)>,
    pub(super) source: Rc<Map>,
    pub line: Pixels,
}

impl Words {
    fn style(&mut self, text: &str, look: Look, line: Pixels) {
        if !text.is_empty() {
            let start = self.text.len();
            self.text.push_str(text);
            self.looks.push((start..self.text.len(), look));
            self.line = self.line.max(line);
        }
    }

    /// Add words drawn for `source`. `exact`: they are those bytes.
    fn push(&mut self, text: &str, look: Look, line: Pixels, source: Range<usize>, exact: bool) {
        self.style(text, look, line);
        Rc::make_mut(&mut self.source).push(text.len(), source, exact);
    }

    fn truncate(&mut self, len: usize) {
        self.text.truncate(len);
        self.looks.retain(|(range, _)| range.start < len);
        if let Some((range, _)) = self.looks.last_mut() {
            range.end = range.end.min(len);
        }
        Rc::make_mut(&mut self.source).truncate(len);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    /// Its bytes in the words.
    pub range: Range<usize>,
    pub target: LinkTarget,
    pub control: Control,
}

/// Words and their links: a table's cell, or a paragraph's own.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cell {
    pub words: Words,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug)]
pub(crate) struct Figure {
    pub path: PathBuf,
    pub control: Control,
}

/// A list item's words, a heading, a code block or prose.
#[derive(Clone, Debug)]
pub(crate) struct Paragraph {
    pub words: Words,
    pub links: Vec<Link>,
    /// The mark in its own column: a bullet, a number, a task's box.
    pub lead: Option<Words>,
    /// Whether a task is done.
    pub task: Option<bool>,
    /// The `[` of a task's box.
    pub task_source: Option<Control>,
    /// Where the words of a list item start, when the note editor can open them.
    pub words_at: Option<usize>,
    /// How many lists it is in.
    pub depth: usize,
    pub after: Pixels,
    pub size: Pixels,
    pub section_rule: bool,
    pub code_block: bool,
    pub fold: Option<FoldMark>,
}

#[derive(Clone, Debug)]
pub(crate) struct FoldMark {
    pub control: Control,
    pub key: FoldOf,
    pub open: bool,
    /// The end of what it folds.
    end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FoldOf {
    Callout(FoldKey),
    /// By the start of the heading's line.
    Heading(usize),
}

/// A foldable callout: its place among the note's foldable callouts, and its first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FoldKey {
    at: usize,
    title: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub rows: Vec<Vec<Cell>>,
    /// The cells of its longest row.
    pub columns: usize,
    /// An inventory: its item, quantity, equipment and attunement.
    pub compact: bool,
    /// How it rolls, or the warning drawn in place of the Roll button.
    pub rolls: Option<Result<Rolls, String>>,
    /// Its marker is read from its rows. `Add to roll tables` can write one.
    pub implied: bool,
    pub control: Option<Control>,
}

#[derive(Clone, Debug)]
pub(crate) struct Rolls {
    pub marker: Marker,
    pub rows: Rc<[(usize, RollRow)]>,
}

impl Rolls {
    fn of(marker: Result<Marker, String>, rows: &[Vec<String>]) -> Result<Self, String> {
        let marker = marker?;
        let rows = roll_table::table_rows_at(&marker.dice, rows)?.into();
        Ok(Self { marker, rows })
    }
}

impl Table {
    pub(crate) fn roll(&self) -> Option<Result<&Rolls, &str>> {
        Some(self.rolls.as_ref()?.as_ref().map_err(String::as_str))
    }

    pub(crate) fn cell(&self, row: usize, position: usize) -> Option<&Cell> {
        self.rows[row].get(position)
    }

    pub(crate) fn text(&self, row: usize, position: usize) -> &str {
        self.cell(row, position).map_or("", |cell| &cell.words.text)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Block {
    Gap(Pixels),
    /// Source lines with no ink.
    Blank,
    Hidden {
        comment: bool,
    },
    Managed(String),
    Rule {
        heading: bool,
    },
    /// A typed jump to these words lands at the next block.
    Heading(String),
    /// A jump to this block id lands at the next block.
    Anchor(String),
    Section {
        title: String,
        look: SectionLook,
        first: bool,
        fold: Option<FoldMark>,
    },
    /// Images, before the words that are their caption.
    Figures(Vec<Figure>, String),
    Paragraph(Box<Paragraph>),
    QuoteStart,
    QuoteEnd,
    Table(Box<Table>),
    /// A `Field`/`Value` table.
    Fields(Vec<Vec<String>>),
    Embed(Box<Embed>),
}

#[derive(Clone, Debug)]
pub(crate) struct Embed {
    pub control: Control,
    /// The reference the DM can edit.
    pub edit: Option<Range<usize>>,
    pub shown: Embedded,
}

impl Embed {
    pub(super) fn interactive(&self) -> bool {
        self.edit.is_some() || matches!(self.shown, Embedded::Note { .. })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Embedded {
    Summary(SharedString),
    Note {
        file: crate::lookup::NoteFile,
        /// The note's own name; the caption also names its heading.
        label: SharedString,
        caption: SharedString,
        words: SharedString,
    },
    Fault(SharedString),
}

impl Embedded {
    fn note(
        file: crate::lookup::NoteFile,
        label: SharedString,
        heading: Option<&str>,
        words: SharedString,
    ) -> Self {
        let caption = heading.map(|heading| format!("{label} · {heading}").into());
        let caption = caption.unwrap_or_else(|| label.clone());
        Self::Note {
            file,
            label,
            caption,
            words,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    #[default]
    Reader,
    /// DM screen prose: the note editor's type and spacing at every width.
    Tile,
    Compact,
    /// Compact prose with no links, rolls or folds.
    Card,
    /// Compact field rows.
    Dense,
    /// The words of a list row; `muted` when it is done.
    Row {
        muted: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Tracked,
    /// A read-only note keeps the line breaks within a paragraph.
    Note,
    /// The editor shows the Markdown itself.
    Literal,
    /// The editor's formatted view. Every source line keeps its line.
    Visual,
}

impl Source {
    fn written(self) -> bool {
        matches!(self, Self::Literal | Self::Visual)
    }

    pub(super) fn source_view(self) -> bool {
        self == Self::Literal
    }
}

/// What the preparation reads besides the Markdown.
#[derive(Clone, Copy)]
pub(crate) struct Inputs<'a> {
    pub mode: Mode,
    pub index: Option<&'a crate::lookup::ContentIndex>,
    /// The file of the words, for its links.
    pub from: Option<&'a crate::lookup::NoteFile>,
    pub source: Source,
    /// The local copy of an image a link names.
    pub art: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// The blocks the caller manages.
    pub managed: Option<Managed>,
    pub sections: Option<Sections>,
    /// Whether the DM holds a callout another way than written.
    pub flipped: &'a dyn Fn(FoldKey) -> bool,
    pub all_open: bool,
    pub fold_headings: bool,
    /// The notes around this document's embeds and this one, or none when embeds are links.
    pub embeds: Option<&'a [uuid::Uuid]>,
    pub previews: Option<&'a super::Previews>,
}

impl Inputs<'_> {
    pub(super) fn reader(source: Source) -> Self {
        Self {
            mode: Mode::Reader,
            index: None,
            from: None,
            source,
            art: &|_| None,
            managed: None,
            sections: None,
            flipped: &|_| false,
            all_open: false,
            fold_headings: false,
            embeds: None,
            previews: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sections {
    pub look: SectionLook,
    /// A first heading takes no room above it.
    pub at_top: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionLook {
    /// A plain note's title.
    Note,
    /// An entry's title over a rule.
    Entry,
}

#[derive(Default)]
struct Blocks {
    blocks: Vec<Block>,
    sources: Vec<Option<BlockSource>>,
}

impl Blocks {
    fn push(&mut self, block: Block, source: Option<BlockSource>) {
        self.blocks.push(block);
        self.sources.push(source);
    }
}

pub(super) struct PreparedBlocks {
    pub blocks: Vec<Block>,
    pub source: Vec<Option<BlockSource>>,
    pub rows: Vec<Row>,
}

/// The paragraph being read.
#[derive(Default)]
struct Pending {
    body: Cell,
    figures: Vec<Figure>,
    lead: Option<Words>,
    task: Option<bool>,
    task_source: Option<Control>,
    fold: Option<FoldMark>,
    span: Option<Range<usize>>,
    heading: Option<HeadingLevel>,
    code: bool,
    /// Its last words are plain: they can hold a block id.
    plain: bool,
}

struct OpenTable {
    rows: Vec<Vec<Cell>>,
    starts: Vec<usize>,
    /// The columns of its header.
    head: usize,
}

struct Reader<'a> {
    note: &'a str,
    inputs: Inputs<'a>,
    lines: Lines,
    comments: Vec<Range<usize>>,
    /// Words that are link destinations: no spelling there.
    destinations: Vec<Range<usize>>,
    folds: HashMap<usize, FoldMark>,
    prose: Type,
    line: Pixels,
    text_color: Hsla,
    link_color: Hsla,
    out: Blocks,
    next: Pending,
    lists: Vec<Option<u64>>,
    quotes: usize,
    strong: usize,
    emphasis: usize,
    strike: usize,
    link: Option<(usize, LinkTarget, Control)>,
    /// Inside a link whose image shows in place.
    in_figure: bool,
    /// Bold words that can name an entry: their first shown byte and their source.
    strong_link: Option<(usize, usize)>,
    table: Option<OpenTable>,
    inventory: bool,
    rolls: Option<Result<Marker, String>>,
    /// The words of a section's heading.
    section: Option<String>,
    callouts: usize,
    /// The end of a callout's first line, which is drawn as its title.
    callout_line: Option<usize>,
    /// The events before this byte draw nothing.
    skip_to: usize,
}

pub(super) fn prepare(note: &str, inputs: &Inputs<'_>) -> PreparedBlocks {
    let c = colors();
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
    let comments = splat_content_ui::note_editor::comments::comments(note);
    let (events, destinations) = events::events(note, inputs, &comments);
    let folds = match inputs.fold_headings {
        true => events::heading_folds(&events, note, &comments),
        false => HashMap::new(),
    };
    let mut reader = Reader {
        note,
        inputs: *inputs,
        lines: Lines::new(note),
        comments,
        destinations,
        folds,
        prose,
        line: if row.is_some() { XL } else { prose.line_px() },
        text_color: if row == Some(true) { c.muted } else { c.text },
        link_color: if row == Some(true) { c.muted } else { c.accent },
        out: Blocks::default(),
        next: Pending::default(),
        lists: Vec::new(),
        quotes: 0,
        strong: 0,
        emphasis: 0,
        strike: 0,
        link: None,
        in_figure: false,
        strong_link: None,
        table: None,
        inventory: false,
        rolls: None,
        section: None,
        callouts: 0,
        callout_line: None,
        skip_to: 0,
    };
    for (event, range) in events {
        reader.event(event, range);
    }
    reader.flush();
    let (out, lines) = (reader.out, &reader.lines);
    let Blocks { blocks, sources } = match inputs.source {
        Source::Literal => literal::blocks(out, note, lines, inputs.managed),
        Source::Visual => {
            let filled = fill_source_lines(out, note, lines, inputs.managed);
            with_previews(filled, note, inputs.previews)
        }
        Source::Tracked | Source::Note => out,
    };
    let rows = rows::rows(&blocks, &sources);
    PreparedBlocks {
        blocks,
        source: sources,
        rows,
    }
}

fn inline(event: &Event<'_>) -> bool {
    match event {
        Event::End(end) => matches!(
            end,
            TagEnd::Link
                | TagEnd::Image
                | TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
        ),
        Event::Start(_) | Event::Html(_) | Event::Rule => false,
        _ => true,
    }
}

impl Reader<'_> {
    fn dense(&self) -> bool {
        self.inputs.mode == Mode::Dense
    }

    fn tile(&self) -> bool {
        self.inputs.mode == Mode::Tile
    }

    fn in_row(&self) -> bool {
        matches!(self.inputs.mode, Mode::Row { .. })
    }

    fn written(&self) -> bool {
        self.inputs.source.written()
    }

    fn push(&mut self, block: Block, at: Option<Range<usize>>) {
        let source = at.map(|at| self.lines.whole(at));
        self.out.push(block, source);
    }

    /// The words the next event adds to.
    fn sink(&mut self) -> &mut Cell {
        let cell = self
            .table
            .as_mut()
            .and_then(|table| table.rows.last_mut()?.last_mut());
        cell.unwrap_or(&mut self.next.body)
    }

    fn add(&mut self, text: &str, look: Look, line: Pixels, source: Range<usize>) {
        let exact = self.note.get(source.clone()) == Some(text);
        let next = self
            .destinations
            .partition_point(|url| url.end <= source.start);
        let skip = self
            .destinations
            .get(next)
            .is_some_and(|url| url.start < source.end);
        let words = &mut self.sink().words;
        if skip {
            Rc::make_mut(&mut words.source).skip(text.len());
        }
        words.push(text, look, line, source, exact);
    }

    fn look(&self, code: bool) -> (Look, Pixels) {
        let (dense, in_row) = (self.dense(), self.in_row());
        let (strong, emphasis) = (self.strong > 0, self.emphasis > 0);
        let missing = matches!(self.link, Some((_, LinkTarget::Missing(_), _)));
        let linked = self.link.is_some() && !missing;
        let color = match linked {
            _ if missing => colors().muted,
            true => self.link_color,
            false => self.text_color,
        };
        let marked = Look {
            underline: linked,
            struck: self.strike > 0,
            slant: emphasis,
            ..Look::plain(Type::Stat, color)
        };
        if let Some(table) = &self.table {
            let strong = strong || table.rows.len() == 1;
            let role = if strong { Type::StatLabel } else { Type::Stat };
            return (Look { role, ..marked }, role.line_px());
        }
        let heading = self.next.heading;
        if code && !dense && heading.is_none() {
            let look = Look::plain(Type::Mono, self.text_color);
            return (
                Look {
                    fill: Some(colors().hover),
                    ..look
                },
                Type::Mono.line_px(),
            );
        }
        let prose = !dense && !in_row;
        let italic = emphasis || (self.quotes > 0 && prose);
        let role = match heading {
            _ if self.next.code => Type::Mono,
            Some(level) => heading_type(level, dense),
            None if strong && dense => Type::StatLabel,
            None if strong && in_row => Type::Strong,
            None if strong => Type::ProseStrong,
            None if italic && prose => Type::ProseItalic,
            None => self.prose,
        };
        let own_line = heading.is_some() || self.next.code;
        let slant = italic && !own_line;
        let line = if own_line { role.line_px() } else { self.line };
        (
            Look {
                role,
                slant,
                ..marked
            },
            line,
        )
    }

    /// End the paragraph being read. True when it has something to draw.
    fn flush(&mut self) -> bool {
        let next = std::mem::take(&mut self.next);
        let Pending {
            body: Cell {
                mut words,
                mut links,
            },
            mut lead,
            span,
            ..
        } = next;
        let (written, dense) = (self.written(), self.dense());
        if !next.figures.is_empty() {
            self.push(
                Block::Figures(next.figures, words.text.clone()),
                span.clone(),
            );
        }
        if words.text.is_empty() && lead.is_none() && !(written && span.is_some()) {
            return false;
        }
        let role = next.heading.map(|level| heading_type(level, dense));
        let line = if written {
            Some(role.unwrap_or(Type::Prose).line_px())
        } else {
            // A line with a link is a full target tall.
            (!links.is_empty()).then(|| words.line.max(XL))
        };
        if let Some(line) = line {
            words.line = line;
            if let Some(lead) = &mut lead {
                lead.line = line;
            }
        }
        let last = words.looks.last().map_or(0, |(range, _)| range.start);
        if next.plain
            && let Some(caret) = block_id_start(&words.text)
            && caret >= last
        {
            let id = words.text[caret + 1..].trim_end().to_owned();
            self.push(Block::Anchor(id), span.clone());
            let len = words.text[..caret].trim_end().len();
            words.truncate(len);
            links
                .iter_mut()
                .for_each(|link| link.range.end = link.range.end.min(len));
        }
        let paragraph = Paragraph {
            words,
            links,
            lead,
            task: next.task,
            task_source: next.task_source,
            words_at: None,
            depth: if self.in_row() { 0 } else { self.lists.len() },
            after: S,
            size: if next.code {
                Type::Mono
            } else {
                role.unwrap_or(self.prose)
            }
            .size_px(),
            section_rule: written && next.heading.is_some_and(|level| section_rule(level, dense)),
            code_block: next.code && !dense && self.inputs.source == Source::Visual,
            fold: next.fold,
        };
        self.push(Block::Paragraph(Box::new(paragraph)), span);
        true
    }

    /// The space after a list's words, when they are the last block.
    fn gap_after_listed(&mut self, gap: Pixels) {
        if let Some(Block::Paragraph(paragraph)) = self.out.blocks.last_mut()
            && paragraph.depth > 0
        {
            paragraph.after = gap;
        }
    }

    /// One block for all of `range`, whose events draw nothing.
    fn whole(&mut self, block: Block, range: Range<usize>) {
        self.flush();
        self.skip_to = range.end;
        self.push(block, Some(range));
    }

    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        let note = self.note;
        let callout = match event {
            Event::Start(Tag::BlockQuote(_)) => self.callout(&range),
            _ => None,
        };
        if range.start < self.skip_to {
            return;
        }
        if let Some(line_end) = self.callout_line {
            let breaks = matches!(event, Event::SoftBreak | Event::HardBreak);
            let paragraph = matches!(
                event,
                Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph)
            );
            if range.start < line_end && !breaks && !paragraph {
                if let Some(span) = &mut self.next.span {
                    span.end = span.end.max(range.end);
                }
                return;
            }
            if range.start >= line_end || matches!(event, Event::End(_)) {
                self.callout_line = None;
                if breaks {
                    return self.add(
                        "\n",
                        Look::plain(self.prose, self.text_color),
                        self.line,
                        range,
                    );
                }
            }
        }
        let own = self.quotes == 0 && self.lists.is_empty();
        match &event {
            // A comment between paragraphs is one row, whatever it covers.
            Event::Start(Tag::Paragraph) if own && self.inputs.source == Source::Visual => {
                let next = self
                    .comments
                    .partition_point(|comment| comment.start < range.start);
                if let Some(comment) = self.comments.get(next).cloned()
                    && comment.start == range.start
                    && note[comment.clone()].contains('\n')
                    && (matches!(&note[comment.end..], "" | "\n")
                        || note[comment.end..].starts_with("\n\n"))
                {
                    return self.whole(Block::Hidden { comment: true }, comment);
                }
            }
            Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock)
                if self.written() && self.quotes == 0 =>
            {
                let name = self
                    .inputs
                    .managed
                    .and_then(|managed| managed(&note[range.clone()]));
                if let Some(name) = name {
                    self.rolls = roll_table::rolls_marker(&note[range.clone()]);
                    return self.whole(Block::Managed(name), range);
                }
            }
            _ => {}
        }
        if let Some(title) = &mut self.section {
            match event {
                Event::Text(text) | Event::Code(text) => title.push_str(&text),
                Event::End(TagEnd::Heading(_)) => self.end_section(range),
                _ => {}
            }
            return;
        }
        if inline(&event) {
            if let Some(span) = &mut self.next.span {
                span.end = span.end.max(range.end);
            }
            let text = matches!(event, Event::Text(_));
            let marked = self.strong + self.emphasis + self.strike > 0 || self.link.is_some();
            self.next.plain = text && !marked;
        }
        match event {
            Event::Start(tag) => self.start(tag, range, callout),
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) if self.in_figure && &*text == "image" => {}
            Event::Text(text) => {
                let (look, line) = self.look(false);
                self.add(&text, look, line, range);
            }
            Event::Code(text) => {
                self.strong_link = None;
                let (look, line) = self.look(true);
                let words = &mut self.sink().words;
                words.style(&text, look, line);
                Rc::make_mut(&mut words.source).code(&text, note, range);
            }
            Event::Html(text) if text.trim().starts_with("<!-- splat:inventory") => {
                self.inventory = true;
            }
            Event::Html(text) if self.inputs.mode != Mode::Card => {
                let marker = roll_table::rolls_marker(&text);
                self.rolls = marker.or(self.rolls.take());
            }
            Event::InlineHtml(text)
                if self.written() && self.table.is_none() && text.starts_with("<!--") =>
            {
                let look = Look::plain(Type::Small, colors().muted);
                self.add(COMMENT_MARK, look, self.line, range.start..range.start);
                let mut start = range.start;
                for (at, _) in note[range.clone()].match_indices('\n') {
                    let end = range.start + at + 1;
                    self.add("\n", look, self.line, start..end);
                    start = end;
                }
            }
            Event::SoftBreak | Event::HardBreak if self.table.is_none() => {
                let soft = event == Event::SoftBreak && self.inputs.source == Source::Tracked;
                let text = if soft && !self.next.code { " " } else { "\n" };
                let (look, line) = match self.next.code {
                    true => (
                        Look::plain(Type::Mono, self.text_color),
                        Type::Mono.line_px(),
                    ),
                    false => (Look::plain(self.prose, self.text_color), self.line),
                };
                self.add(text, look, line, range);
            }
            Event::TaskListMarker(done) => self.task(done, range),
            Event::Rule => {
                self.flush();
                self.push(Block::Rule { heading: false }, Some(range));
            }
            _ => {}
        }
    }

    fn row_indent(&self) -> String {
        let depth = if self.in_row() {
            self.lists.len().saturating_sub(1)
        } else {
            0
        };
        "  ".repeat(depth)
    }

    /// The box stands in place of a bullet, and after a number.
    fn task(&mut self, done: bool, range: Range<usize>) {
        use icons::phosphor::{CHECK_SQUARE, SQUARE};
        let (indent, in_row) = (self.row_indent(), self.in_row());
        let numbered = matches!(self.lists.last(), Some(Some(_)));
        let mark = match in_row {
            true => &mut self.next.body.words,
            false => self.next.lead.get_or_insert_default(),
        };
        let before = if numbered {
            std::mem::take(&mut mark.text)
        } else {
            indent
        };
        *mark = Words::default();
        let look = Look::plain(self.prose, colors().muted);
        let icon = if done { CHECK_SQUARE } else { SQUARE };
        for (text, icon) in [(before.as_str(), false), (icon, true), (" ", false)] {
            let at = range.start..range.start;
            mark.push(text, Look { icon, ..look }, self.line, at, false);
        }
        let at = self.note[range.clone()].find('[');
        self.next.task_source = at.map(|at| range.start + at);
        self.next.task = Some(done);
    }

    fn start(
        &mut self,
        tag: Tag<'_>,
        range: Range<usize>,
        callout: Option<(callout::Callout, Option<FoldKey>)>,
    ) {
        let note = self.note;
        // A roll marker belongs to the table right after it.
        if matches!(
            tag,
            Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::List(_)
                | Tag::CodeBlock(_)
                | Tag::BlockQuote(_)
        ) {
            self.rolls = None;
        }
        match tag {
            Tag::Paragraph => {
                if let Some(shown) = self.embedded(&range) {
                    let edit = (self.inputs.source == Source::Visual)
                        .then(|| embed::reference(note, range.clone()));
                    let (control, edit) = (range.start, edit.flatten());
                    let embed = Embed {
                        control,
                        edit,
                        shown,
                    };
                    return self.whole(Block::Embed(Box::new(embed)), range);
                }
                let start = self
                    .next
                    .span
                    .as_ref()
                    .map_or(range.start, |span| span.start);
                self.next.span = Some(start..range.end);
            }
            Tag::HtmlBlock if self.written() => {
                self.flush();
                let comment = note[range.clone()].trim_start().starts_with("<!--");
                self.push(Block::Hidden { comment }, Some(range));
            }
            Tag::Link { dest_url, .. } if self.inputs.mode != Mode::Card => {
                self.start_link(&dest_url, range);
            }
            Tag::Image { .. } => self.strong_link = None,
            Tag::Strong => {
                self.strong += 1;
                if self.strong == 1 {
                    let own = self.inputs.mode != Mode::Card
                        && self.link.is_none()
                        && !self.in_figure
                        && self.next.heading.is_none()
                        && self.table.is_none();
                    let at = self.next.body.words.text.len();
                    self.strong_link = own.then_some((at, range.start));
                }
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Heading { level, .. } => self.start_heading(level, range),
            Tag::CodeBlock(kind) => {
                self.flush();
                self.next.code = true;
                if self.written() && matches!(kind, CodeBlockKind::Fenced(_)) {
                    let end = note[range.clone()].find('\n');
                    let end = end.map_or(range.end, |at| range.start + at + 1);
                    let look = Look::plain(Type::Mono, self.text_color);
                    self.add("\n", look, self.line, range.start..end);
                }
                self.next.span = Some(range);
            }
            Tag::BlockQuote(_) => self.start_quote(range, callout),
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                if self.tile() {
                    self.gap_after_listed(Pixels::ZERO);
                } else if self.lists.len() > 1 {
                    self.gap_after_listed(XS);
                }
                let at = range.start..range.start;
                self.next.span = Some(at.clone());
                let mut mark = self.row_indent();
                match self.lists.last_mut() {
                    Some(Some(number)) => {
                        mark.push_str(&format!("{number}. "));
                        *number += 1;
                    }
                    _ => mark.push_str("• "),
                }
                let words = match self.in_row() {
                    true => &mut self.next.body.words,
                    false => self.next.lead.insert(Words::default()),
                };
                words.push(
                    &mark,
                    Look::plain(self.prose, colors().muted),
                    self.line,
                    at,
                    false,
                );
            }
            Tag::Table(alignments) => {
                self.flush();
                let hidden = |part: Range<usize>| note[part].trim().is_empty();
                if !self.comments.is_empty()
                    && outside(&range, &self.comments).into_iter().all(hidden)
                {
                    self.skip_to = range.end;
                    self.rolls = None;
                    return;
                }
                let (rows, starts) = (Vec::new(), Vec::new());
                self.table = Some(OpenTable {
                    rows,
                    starts,
                    head: alignments.len(),
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.rows.push(Vec::new());
                    table.starts.push(self.lines.start_at(range.start));
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table.as_mut().and_then(|table| table.rows.last_mut()) {
                    row.push(Cell::default());
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph => {
                if let Some(span) = &mut self.next.span {
                    span.end = range.end;
                }
                self.flush();
            }
            TagEnd::Item => {
                self.flush();
            }
            TagEnd::Link => {
                self.in_figure = false;
                if let Some((start, target, control)) = self.link.take() {
                    let cell = self.sink();
                    let range = start..cell.words.text.len();
                    cell.links.push(Link {
                        range,
                        target,
                        control,
                    });
                }
            }
            TagEnd::Strong => {
                self.strong = self.strong.saturating_sub(1);
                if self.strong == 0 {
                    self.bold_name(range);
                }
            }
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Heading(level) => {
                let words = self.next.body.words.text.clone();
                self.push(Block::Heading(words), Some(range.clone()));
                self.next.fold = self.folds.remove(&range.start);
                self.flush();
                if !self.written() && section_rule(level, self.dense()) {
                    self.push(Block::Rule { heading: true }, Some(range.clone()));
                    self.push(Block::Gap(XS), Some(range));
                }
            }
            TagEnd::CodeBlock => {
                let text = &self.next.body.words.text;
                let mut len = text.trim_end_matches('\n').len();
                if self.written() {
                    // It takes the lines its source takes, with its fences.
                    let lines = self.lines.whole(range.clone()).lines.len();
                    let breaks = text.matches('\n').count();
                    len = text
                        .match_indices('\n')
                        .nth(lines - 1)
                        .map_or(text.len(), |(at, _)| at);
                    let rest = "\n".repeat((lines - 1).saturating_sub(breaks));
                    let look = Look::plain(Type::Mono, self.text_color);
                    self.add(&rest, look, self.line, range.end..range.end);
                    len += rest.len();
                }
                self.next.body.words.truncate(len);
                self.flush();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.end_quote(range);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() && !self.dense() {
                    self.gap_after_listed(if self.tile() { S } else { M });
                }
            }
            // The parse drops a row's cells past its table's columns.
            TagEnd::TableRow => {
                let Some(head) = self.table.as_ref().map(|table| table.head) else {
                    return;
                };
                for cell in excess_cells(&self.note[range.clone()], range.start, head) {
                    if let Some(row) = self.table.as_mut().and_then(|table| table.rows.last_mut()) {
                        row.push(Cell::default());
                    }
                    let (look, line) = self.look(false);
                    for piece in outside(&cell, &self.comments) {
                        let words = self.note[piece.clone()].replace("\\|", "|");
                        self.add(&words, look, line, piece);
                    }
                }
            }
            TagEnd::Table => self.end_table(range),
            _ => {}
        }
    }

    /// What a paragraph that is only an embed of a note shows. Another embed is a link.
    fn embedded(&self, range: &Range<usize>) -> Option<Embedded> {
        let (chain, index) = self.inputs.embeds.zip(self.inputs.index)?;
        if !self.lists.is_empty() || self.quotes > 0 || commented(&self.comments, range.start) {
            return None;
        }
        let (name, heading) = embed::target(&self.note[range.clone()])?;
        match embed::shown(index, (name, heading), self.inputs.from, chain) {
            embed::Shown::Note { file, label, words } => {
                Some(Embedded::note(file, label.into(), heading, words.into()))
            }
            embed::Shown::Fault(fault) => {
                let words = crate::design::outcome::fault_words(&fault);
                Some(Embedded::Fault(words.as_str().to_owned().into()))
            }
            embed::Shown::Link => None,
        }
    }

    fn start_link(&mut self, url: &str, range: Range<usize>) {
        // An explicit destination wins over the bold words around it.
        self.strong_link = None;
        let loading = self.inputs.index.is_none() && self.inputs.source != Source::Tracked;
        let relative = || LinkTarget::relative(url).filter(|_| loading);
        let mut target = LinkTarget::from_destination(url).or_else(relative);
        if self.table.is_none() {
            let local =
                (self.inputs.art)(url).or_else(|| Some(url.strip_prefix(FILE_LINK)?.into()));
            if let Some(path) = local {
                self.next.figures.push(Figure {
                    path,
                    control: range.start,
                });
                self.in_figure = true;
                return;
            }
            if let Some(name) = url.strip_prefix(crate::lookup::MISSING_LINK) {
                target = Some(LinkTarget::Missing(name.to_owned()));
                let look = Look::plain(self.prose, colors().result.warning);
                let first = self.in_row() && self.next.body.words.text.is_empty();
                let words = match first {
                    true => self.next.lead.insert(Words::default()),
                    false => &mut self.next.body.words,
                };
                let at = range.start..range.start;
                let icon = Look { icon: true, ..look };
                words.push(icons::WARN, icon, self.line, at.clone(), false);
                words.push(" ", look, self.line, at, false);
            }
        }
        let start = self.sink().words.text.len();
        self.link = target.map(|target| (start, target, range.start));
    }

    /// Bold words that name an entry link to it.
    fn bold_name(&mut self, range: Range<usize>) {
        let Some((start, control)) = self.strong_link.take() else {
            return;
        };
        let words = &mut self.next.body.words;
        let name = words.text[start..].trim().to_owned();
        let caption = words.text[..start].trim().is_empty()
            && self.note[range.end..].trim_start().starts_with('|');
        if name.is_empty() || name.ends_with(['.', ':']) || caption {
            return;
        }
        let index = self.inputs.index;
        if index.is_some_and(|index| {
            let go = index.resolve_link(&name, self.inputs.from);
            matches!(go, crate::world::Go::Item(..) | crate::world::Go::Many(..))
        }) {
            for (_, look) in words
                .looks
                .iter_mut()
                .filter(|(range, _)| range.start >= start)
            {
                look.color = self.link_color;
                look.underline = true;
            }
            let range = start..words.text.len();
            let target = LinkTarget::Lookup(name);
            self.next.body.links.push(Link {
                range,
                target,
                control,
            });
        }
    }

    fn start_heading(&mut self, level: HeadingLevel, range: Range<usize>) {
        self.flush();
        if !self.written() {
            if level == HeadingLevel::H2 && self.inputs.sections.is_some() {
                self.section = Some(String::new());
                return;
            }
            let gap = match level {
                _ if self.dense() => S,
                HeadingLevel::H1 => S,
                HeadingLevel::H2 => L,
                _ => M,
            };
            self.push(Block::Gap(gap), Some(range.clone()));
        }
        self.next.span = Some(range);
        self.next.heading = Some(level);
    }

    fn end_section(&mut self, range: Range<usize>) {
        let Some((title, Sections { look, at_top })) =
            self.section.take().zip(self.inputs.sections)
        else {
            return;
        };
        let alone = self.out.blocks.is_empty();
        let note = !self.tile() && look == SectionLook::Note;
        if self.tile()
            && let Some(Block::Paragraph(previous)) = self.out.blocks.last_mut()
        {
            previous.after = Pixels::ZERO;
        }
        self.push(Block::Heading(title.clone()), Some(range.clone()));
        if note && !alone {
            self.push(Block::Gap(S), Some(range.clone()));
        }
        let (first, fold) = (at_top && alone, self.folds.remove(&range.start));
        self.push(
            Block::Section {
                title,
                look,
                first,
                fold,
            },
            Some(range.clone()),
        );
        if note {
            self.push(Block::Gap(S), Some(range));
        }
    }

    /// The callout a quote is, and its key when it folds.
    fn callout(&mut self, range: &Range<usize>) -> Option<(callout::Callout, Option<FoldKey>)> {
        let quote = &self.note[range.clone()];
        let found = callout::callout(quote)?;
        if found.fold == callout::Fold::None {
            return Some((found, None));
        }
        let mut title = DefaultHasher::new();
        quote[..found.line_end].hash(&mut title);
        let key = FoldKey {
            at: self.callouts,
            title: title.finish(),
        };
        self.callouts += 1;
        Some((found, Some(key)))
    }

    fn start_quote(
        &mut self,
        range: Range<usize>,
        callout: Option<(callout::Callout, Option<FoldKey>)>,
    ) {
        self.flush();
        let line = self.lines.line(range.start);
        self.out
            .push(Block::QuoteStart, Some(self.lines.block(line..line)));
        self.quotes += 1;
        let Some((found, key)) = callout else { return };
        let marker = range.start + found.marker.start..range.start + found.marker.end;
        let line_end = range.start + found.line_end;
        if outside(&marker, &self.comments) != [marker.clone()] {
            return;
        }
        self.callout_title(&found, range.start, marker.clone());
        self.callout_line = Some(line_end);
        let folds = self.inputs.mode != Mode::Card && !self.inputs.source.source_view();
        if let Some(key) = key.filter(|_| folds) {
            let written = found.fold != callout::Fold::Folded;
            let open = written != (self.inputs.flipped)(key) || self.inputs.all_open;
            let (control, key) = (marker.start, FoldOf::Callout(key));
            self.next.fold = Some(FoldMark {
                control,
                key,
                open,
                end: range.end,
            });
            if !open {
                self.callout_line = None;
                self.next.span = Some(range.start..line_end);
                self.flush();
                self.skip_to = range.end;
                self.end_quote(range);
            }
        }
    }

    fn end_quote(&mut self, range: Range<usize>) {
        let line = self
            .lines
            .line(range.start.max(range.end.saturating_sub(1)))
            + 1;
        self.out
            .push(Block::QuoteEnd, Some(self.lines.block(line..line)));
        self.quotes = self.quotes.saturating_sub(1);
    }

    /// The title in strong words, after the kind when the title says something else.
    fn callout_title(&mut self, found: &callout::Callout, start: usize, marker: Range<usize>) {
        let title = found.title.clone().unwrap_or(0..0);
        let pieces = outside(&(start + title.start..start + title.end), &self.comments);
        let words: String = pieces
            .iter()
            .map(|piece| &self.note[piece.clone()])
            .collect();
        let kind = found.kind_words(&self.note[start..]);
        let strong = Look::plain(Type::ProseStrong, colors().text);
        if words.trim().is_empty() {
            return self.add(&kind, strong, self.line, marker);
        }
        if !kind.eq_ignore_ascii_case(words.trim()) {
            let muted = Look::plain(self.prose, colors().muted);
            self.add(&format!("{kind} \u{b7} "), muted, self.line, marker);
        }
        for piece in pieces {
            self.add(&self.note[piece.clone()], strong, self.line, piece);
        }
    }

    fn end_table(&mut self, range: Range<usize>) {
        let Some(OpenTable {
            mut rows,
            starts,
            head,
        }) = self.table.take()
        else {
            return;
        };
        let inventory = std::mem::take(&mut self.inventory);
        let marker = self.rolls.take();
        let text = |cell: &Cell| cell.words.text.clone();
        let mut texts: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(text).collect())
            .collect();
        let header = texts.first().cloned().unwrap_or_default();
        if self.dense()
            && header == ["Field", "Value"]
            && rows.iter().flatten().all(|cell| cell.links.is_empty())
        {
            texts.remove(0);
            return self.push(Block::Fields(texts), Some(range));
        }
        let column = |name: &str| header.iter().position(|cell| cell == name);
        let named = |at: usize| {
            texts
                .iter()
                .all(|row| row.get(at).is_some_and(|name| !name.is_empty()))
        };
        let compact = inventory && column("Link").is_some_and(named);
        if compact {
            let shown = ["Link", "Quantity", "Equipment", "Attuned"];
            let columns: Vec<usize> = shown.iter().filter_map(|name| column(name)).collect();
            let cell = |cell: &Cell| {
                let text = match cell.words.text.as_str() {
                    "Link" => "Item",
                    "true" => "Yes",
                    "false" => "—",
                    _ => return cell.clone(),
                };
                let words = Words {
                    text: text.to_owned(),
                    ..Words::default()
                };
                Cell {
                    words,
                    links: Vec::new(),
                }
            };
            for row in &mut rows {
                *row = columns
                    .iter()
                    .map(|at| row.get(*at).map(cell).unwrap_or_default())
                    .collect();
            }
        }
        let implied = (self.inputs.mode != Mode::Card && marker.is_none() && !compact)
            .then(|| roll_table::implied_marker(&texts))
            .flatten();
        let written = marker.is_some();
        let marker = marker.or(implied.clone().map(Ok));
        let first = rows.first_mut().and_then(|row| row.first_mut());
        // A table can start with a link, whose control has the first byte.
        let linked = first.as_ref().is_some_and(|cell| !cell.links.is_empty());
        if written
            && let Some(Ok(Marker { dice, .. })) = &marker
            && let Some(header) = first.filter(|cell| cell.words.text.trim().is_empty())
        {
            let die = dice.strip_prefix('1').filter(|die| die.starts_with('d'));
            let text = die.unwrap_or(dice).to_owned();
            header.words = Words {
                text,
                ..Words::default()
            };
        }
        let rule = self.note[range.clone()]
            .find('\n')
            .filter(|_| linked)
            .unwrap_or(0);
        let control = marker.is_some().then_some(range.start + rule);
        texts.iter_mut().for_each(|row| row.truncate(head));
        let table = Table {
            columns: rows.iter().map(Vec::len).max().unwrap_or(0),
            rows,
            compact,
            rolls: marker.map(|marker| Rolls::of(marker, &texts)),
            implied: implied.is_some(),
            control,
        };
        let source = BlockSource {
            rows: starts,
            ..self.lines.whole(range)
        };
        self.out.push(Block::Table(Box::new(table)), Some(source));
    }
}

/// Give every source line a block, by the note editor's segments.
fn fill_source_lines(
    prepared: Blocks,
    note: &str,
    lines: &Lines,
    managed: Option<Managed>,
) -> Blocks {
    let segments = segments_with(note, managed);
    let mut segment_of = Vec::with_capacity(lines.len());
    for segment in &segments {
        segment_of.resize(lines.line(segment.text.end) + 1, segment);
    }
    let mut covered = 0;
    let mut out = Blocks::default();
    let fill = |out: &mut Blocks, covered: &mut usize, end: usize| {
        while *covered < end {
            let first = *covered;
            let segment = segment_of[first];
            let same = |line: &usize| segment_of[*line].text.start == segment.text.start;
            *covered += (first..end).take_while(same).count();
            let block = match segment.kind {
                BlockKind::Blank => Block::Blank,
                _ => Block::Hidden { comment: false },
            };
            out.push(block, Some(lines.block(first..*covered)));
        }
    };
    for (mut block, source) in prepared.blocks.into_iter().zip(prepared.sources) {
        if let Some(source) = &source {
            let first = lines.line(source.range.start);
            fill(&mut out, &mut covered, first);
            covered = covered.max(first + source.lines.len());
            if let Block::Paragraph(paragraph) = &mut block {
                let segment = segment_of[first];
                if paragraph.lead.is_some() && segment.text.start == source.range.start {
                    paragraph.words_at = segment.mark.as_ref().map(|mark| mark.end);
                }
                if let Some(FoldMark {
                    key: FoldOf::Callout(_),
                    open: false,
                    end,
                    ..
                }) = paragraph.fold
                {
                    covered = covered.max(lines.line(end.saturating_sub(1)) + 1);
                }
            }
        }
        out.push(block, source);
    }
    fill(&mut out, &mut covered, lines.len());
    out
}

/// Put the page's previews in place of the blocks they cover.
fn with_previews(prepared: Blocks, note: &str, previews: Option<&super::Previews>) -> Blocks {
    use super::PreviewContent;
    let Some(previews) = previews else {
        return prepared;
    };
    let mut pending = previews.items().peekable();
    let mut out = Blocks::default();
    let mut covered = 0;
    for (block, source) in prepared.blocks.into_iter().zip(prepared.sources) {
        // The quote marks stay balanced.
        let quote = matches!(block, Block::QuoteStart | Block::QuoteEnd);
        let Some(start) = source
            .as_ref()
            .filter(|_| !quote)
            .map(|source| source.range.start)
        else {
            out.push(block, source);
            continue;
        };
        if start < covered {
            continue;
        }
        while pending.next_if(|item| item.range.end <= start).is_some() {}
        let Some(item) = pending.next_if(|item| item.range.contains(&start)) else {
            out.push(block, source);
            continue;
        };
        covered = item.range.end;
        let mut edit = embed::reference(note, start..covered);
        let shown = match &item.content {
            PreviewContent::Hidden | PreviewContent::EmptySection => continue,
            PreviewContent::Warning(words) => Embedded::Fault(words.clone()),
            PreviewContent::Summary(words) => {
                edit = None;
                Embedded::Summary(words.clone())
            }
            PreviewContent::Embed { file, label, words } => {
                let written = edit.clone().and_then(|at| note[at].split_once('#'));
                let heading = written.map(|(_, heading)| heading.trim());
                Embedded::note(file.clone(), label.clone(), heading, words.clone())
            }
        };
        let source = BlockSource {
            range: start..covered,
            lines: vec![start],
            rows: Vec::new(),
        };
        let embed = Embed {
            control: start,
            edit,
            shown,
        };
        out.push(Block::Embed(Box::new(embed)), Some(source));
    }
    out
}

fn section_rule(level: HeadingLevel, dense: bool) -> bool {
    level == HeadingLevel::H2 || (!dense && level == HeadingLevel::H3)
}

pub(crate) fn heading_type(level: HeadingLevel, dense: bool) -> Type {
    match level {
        _ if dense => Type::StatLabel,
        HeadingLevel::H1 => Type::Title,
        HeadingLevel::H2 | HeadingLevel::H3 => Type::Section,
        _ => Type::ProseStrong,
    }
}

/// A field's value: a list of words joined, a yes or no in words.
pub(super) fn display_field_value(value: &str) -> String {
    if let Ok(words) = serde_json::from_str::<Vec<String>>(value) {
        return words.join(", ");
    }
    match value {
        "true" => "Yes",
        "false" => "No",
        value => value,
    }
    .to_owned()
}

#[cfg(test)]
mod tests;
