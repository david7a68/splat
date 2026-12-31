//! Markdown made into the reader's blocks: links resolved, figures found, words styled.
mod events;
mod literal;

use super::draw::hash;
use super::page::{self, Quote};
use super::rows::{self, Row};
use super::select;
use super::source::{BlockSource, Lines, Map};
use super::tile::ProseSize;
use crate::gui::icons;
use crate::gui::theme::{L, M, S, Type, TypeFace, XL, XS, colors};
use crate::lookup::embed;
use crate::markdown_view::{FILE_LINK, LinkTarget};
use crate::roll_table::{self, Marker, RollRow};
pub(crate) use events::relative_note;
use events::{commented, outside};
use gpui::{Hsla, Pixels, SharedString};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Tag, TagEnd};
use splat::content::dice_text;
use splat_content_ui::markdown_source::highlights;
use splat_content_ui::note_draft::headings::block_id_start;
use splat_content_ui::note_editor::{BlockKind, Managed, callout, excess_cells, segments_with};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

pub(super) const COMMENT_MARK: &str = "\u{22ef}";

pub(crate) type Control = usize;

/// The text of an entry is rules: its dice roll. A campaign note keeps its words as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rules {
    /// The DM wrote it.
    Own,
    /// A book printed it. The names of conditions, and those after `See also`, are links.
    Printed,
    /// As `Printed`, for words whose dice roll elsewhere.
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub role: Type,
    pub color: Hsla,
    pub underline: Option<Hsla>,
    pub struck: bool,
    pub fill: Option<Hsla>,
    pub slant: bool,
    pub icon: bool,
    /// The dots below a roll, or below a link to a note that is not there.
    pub dots: Option<Hsla>,
    /// Code among words. Its look can be that of the words around it, as in a table.
    code: bool,
}

impl Look {
    fn plain(role: Type, color: Hsla) -> Self {
        Self {
            role,
            color,
            underline: None,
            struck: false,
            fill: None,
            slant: false,
            icon: false,
            dots: None,
            code: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    pub text: String,
    pub looks: Vec<(Range<usize>, Look)>,
    pub(super) source: Rc<Map>,
    pub line: Pixels,
}

impl Words {
    pub(super) fn dots(&self) -> select::Dots {
        let looks = self.looks.iter();
        looks
            .filter_map(|(range, look)| Some((range.clone(), look.dots?)))
            .collect()
    }

    /// Everything that can change their height.
    pub fn hash_height(&self, key: &mut impl Hasher) {
        (&self.text, self.line).hash(key);
        for (range, look) in &self.looks {
            (range, look.role, look.slant, look.icon).hash(key);
        }
    }
}

impl Words {
    /// The words that the note holds. Spaces take the place of each mark that Splat drew, such
    /// as an icon, so each link keeps its place.
    pub fn written(&self) -> String {
        let mut words = self.text.clone();
        for mark in self.source.additions() {
            words.replace_range(mark.clone(), &" ".repeat(mark.len()));
        }
        words
    }

    fn style(&mut self, text: &str, look: Look, line: Pixels) {
        if !text.is_empty() {
            let start = self.text.len();
            self.text.push_str(text);
            self.looks.push((start..self.text.len(), look));
            self.line = self.line.max(line);
        }
    }

    fn push(&mut self, text: &str, look: Look, line: Pixels, source: Range<usize>, exact: bool) {
        self.style(text, look, line);
        Rc::make_mut(&mut self.source).push(text.len(), source, exact);
    }

    /// Puts the mark colour behind the words between two `==`. The signs stay, and are faint.
    fn highlight(&mut self) {
        let c = colors();
        let code = |at| {
            let mut looks = self.looks.iter();
            looks.any(|(range, look)| range.contains(&at) && look.code)
        };
        for part in highlights(&self.text, |at| !code(at)) {
            let (first, last) = (part.start + 2, part.end - 2);
            for (range, look) in std::mem::take(&mut self.looks) {
                let ends = [range.start, part.start, first, last, part.end, range.end];
                let ends = ends.map(|at| at.clamp(range.start, range.end));
                for own in ends.windows(2).map(|ends| ends[0]..ends[1]) {
                    let mut look = look;
                    if part.contains(&own.start) {
                        look.fill = look.fill.or(Some(c.highlight));
                        if own.start < first || own.start >= last {
                            look.color = c.faint;
                        }
                    }
                    if !own.is_empty() {
                        self.looks.push((own, look));
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub range: Range<usize>,
    pub target: LinkTarget,
    pub control: Control,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Cell {
    pub words: Words,
    /// The place in the source for a caret when no word shows it. `None`: the row has no such cell.
    pub caret: Option<usize>,
    pub links: Vec<Link>,
}

impl Cell {
    fn plain(text: &str) -> Self {
        let mut cell = Self::default();
        cell.words.text = text.to_owned();
        cell
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Figure {
    pub path: PathBuf,
    pub control: Control,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Paragraph {
    pub words: Words,
    pub links: Vec<Link>,
    pub lead: Option<Words>,
    pub task: Option<bool>,
    pub task_source: Option<Control>,
    /// Where the words of a list item start, when the note editor can open them.
    pub words_at: Option<usize>,
    pub depth: usize,
    pub heading: Option<HeadingLevel>,
    pub before: Pixels,
    pub after: Pixels,
    pub size: Pixels,
    pub code_block: bool,
    pub fold: Option<FoldMark>,
}

impl Paragraph {
    fn truncate(&mut self, len: usize) {
        let cut = |range: &mut Range<usize>| {
            range.end = range.end.min(len);
            range.start < range.end
        };
        self.words.text.truncate(len);
        self.words.looks.retain_mut(|(range, _)| cut(range));
        self.links.retain_mut(|link| cut(&mut link.range));
        let source = Rc::make_mut(&mut self.words.source);
        source.skip_spelling.retain_mut(cut);
        source.truncate(len);
    }

    /// Draws a list item as the first one of a list one level deeper.
    pub fn nest(&mut self) {
        self.depth += 1;
        if let Some(lead) = &mut self.lead
            && lead.text.starts_with(|first: char| first.is_ascii_digit())
            && let [(range, _)] = &mut lead.looks[..]
        {
            lead.text = "1. ".to_owned();
            *range = 0..lead.text.len();
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FoldMark {
    pub control: Control,
    pub key: FoldOf,
    pub open: bool,
    /// The end of the callout or of the heading's own line.
    end: usize,
}

impl FoldMark {
    /// A callout that hides its words, and where they end.
    pub fn closed_callout(&self) -> Option<(FoldKey, usize)> {
        match self.key {
            FoldOf::Callout(key) if !self.open => Some((key, self.end)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FoldOf {
    Callout(FoldKey),
    Heading(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FoldKey {
    at: usize,
    title: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub rows: Vec<Vec<Cell>>,
    /// The place in the source after the last bar or word of each row.
    pub ends: Vec<usize>,
    pub columns: usize,
    pub compact: bool,
    pub rolls: Option<Result<Rolls, String>>,
    pub implied: bool,
    pub control: Option<Control>,
}

#[derive(Clone, Debug)]
pub(crate) struct Rolls {
    pub marker: Marker,
    pub rows: Rc<[(usize, RollRow)]>,
    /// Tells it from the note's other tables, also from an equal one.
    pub id: u64,
}

impl Rolls {
    fn of(
        marker: Result<Marker, String>,
        rows: &[Vec<String>],
        seen: &mut HashMap<u64, usize>,
    ) -> Result<Self, String> {
        let marker = marker?;
        let words = hash((&marker.key, &marker.dice, rows));
        let nth = seen.entry(words).or_default();
        *nth += 1;
        let id = hash((words, *nth));
        let rows = roll_table::table_rows_at(&marker.dice, rows)?.into();
        Ok(Self { marker, rows, id })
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
    /// Empty lines, with their height.
    Blank(Pixels),
    Hidden {
        comment: bool,
    },
    Managed(String),
    Rule {
        heading: bool,
    },
    /// A typed jump to these words lands at the next block.
    Heading(String),
    Anchor(String),
    Section {
        title: String,
        first: bool,
    },
    Figures(Vec<Figure>, String),
    Paragraph(Box<Paragraph>),
    QuoteStart(Quote),
    QuoteEnd,
    Table(Box<Table>),
    Fields(Vec<Vec<String>>),
    Embed(Box<Embed>),
}

#[derive(Clone, Debug)]
pub(crate) struct Embed {
    pub control: Control,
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
    Note {
        file: crate::lookup::NoteFile,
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
    Tile,
    /// A section editor keeps the editor's line spacing and the tile's top edge.
    TileEditor,
    Compact,
    Card,
    Dense,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Source {
    #[default]
    Tracked,
    /// A read-only note keeps the line breaks within a paragraph.
    Note,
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

type Art<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

#[derive(Clone, Copy, Default)]
pub(crate) struct Inputs<'a> {
    pub mode: Mode,
    pub size: ProseSize,
    pub index: Option<&'a crate::lookup::ContentIndex>,
    pub from: Option<&'a crate::lookup::NoteFile>,
    pub source: Source,
    /// The words before it do not show.
    pub start: usize,
    pub art: Option<Art<'a>>,
    pub managed: Option<Managed>,
    /// Draw each `##` heading as a section's. `true`: the first one stands at the page's top.
    pub sections: Option<bool>,
    /// Whether the DM opened or closed a callout.
    pub pressed: Option<&'a dyn Fn(FoldKey) -> Option<bool>>,
    pub all_open: bool,
    pub fold_headings: bool,
    /// The notes around this document's embeds and this one, or none when embeds are links.
    pub embeds: Option<&'a [uuid::Uuid]>,
    pub previews: Option<&'a super::Previews>,
    /// The empty line that the next words go on.
    pub writing: Option<usize>,
    pub rules: Option<Rules>,
    /// The name of the entry, which its dice roll for.
    pub entry: &'a str,
}

impl Inputs<'_> {
    fn prose(&self) -> Type {
        match self.mode {
            Mode::Dense => Type::Stat,
            Mode::Compact | Mode::Card => Type::ProseCompact,
            Mode::Reader | Mode::Tile | Mode::TileEditor => Type::Prose,
        }
    }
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
    to: Paragraph,
    figures: Vec<Figure>,
    span: Option<Range<usize>>,
    /// Its last words are plain: they can hold a block id.
    plain: bool,
}

#[derive(Default)]
struct OpenTable {
    rows: Vec<Vec<Cell>>,
    starts: Vec<usize>,
    ends: Vec<usize>,
    head: usize,
}

fn touches(parts: &[Range<usize>], range: &Range<usize>) -> bool {
    let next = parts.partition_point(|part| part.end <= range.start);
    parts.get(next).is_some_and(|part| part.start < range.end)
}

#[derive(Default)]
struct Reader<'a> {
    note: &'a str,
    inputs: Inputs<'a>,
    lines: Lines,
    comments: Vec<Range<usize>>,
    written_links: events::WrittenLinks,
    folds: HashMap<usize, FoldMark>,
    out: Blocks,
    next: Pending,
    lists: Vec<Option<u64>>,
    quotes: Vec<Quote>,
    strong: usize,
    emphasis: usize,
    strike: usize,
    link: Option<(usize, LinkTarget, Control)>,
    in_figure: bool,
    /// The link is a name in printed rules: it keeps the colour of the text.
    quiet: bool,
    /// Bold words that can name an entry: their first shown byte and their source.
    strong_link: Option<(usize, usize)>,
    table: Option<OpenTable>,
    inventory: bool,
    rolls: Option<Result<Marker, String>>,
    rolled: HashMap<u64, usize>,
    section: Option<String>,
    callouts: usize,
    /// The end of a callout's first line, which is drawn as its title.
    callout_line: Option<usize>,
    /// The events before this byte draw nothing.
    skip_to: usize,
}

pub(super) fn prepare(note: &str, inputs: &Inputs<'_>) -> PreparedBlocks {
    let comments = splat_content_ui::note_editor::comments::comments(note);
    let (events, written_links) = events::events(note, inputs, &comments);
    let folds = match inputs.fold_headings {
        true => events::heading_folds(&events, note, &comments),
        false => HashMap::new(),
    };
    let mut reader = Reader {
        note,
        inputs: *inputs,
        lines: Lines::new(note),
        comments,
        written_links,
        folds,
        ..Reader::default()
    };
    for (event, range) in events {
        reader.event(event, range);
    }
    reader.flush();
    let (out, lines) = (reader.out, &reader.lines);
    let Blocks {
        mut blocks,
        sources,
    } = match inputs.source {
        Source::Literal => literal::blocks(out, note, lines, (inputs.managed, inputs.size)),
        Source::Visual => {
            let filled = fill_source_lines(out, note, lines, inputs);
            let mut out = with_previews(filled, note, inputs.previews);
            page::space(&mut out.blocks, &out.sources, inputs.writing);
            out
        }
        Source::Tracked | Source::Note => out,
    };
    let rows = rows::rows(&blocks, &sources);
    // A section tile hides the parent heading. Its first visible heading has no
    // paragraph above it to separate, just like a heading at the top of a note.
    if matches!(inputs.mode, Mode::Tile | Mode::TileEditor)
        && matches!(inputs.source, Source::Note | Source::Visual)
        && inputs.start > 0
        && let Some(first) = rows.get(rows::first_from(&rows, inputs.start))
    {
        // A reader has a gap block. In an editor the heading owns its space,
        // including when the caret opens that row. A real blank keeps its row.
        for block in &mut blocks[first.blocks.clone()] {
            match block {
                Block::Gap(space) => *space = Pixels::ZERO,
                Block::Paragraph(p) if p.heading.is_some() => p.before = Pixels::ZERO,
                _ => {}
            }
        }
    }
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

    fn written(&self) -> bool {
        self.inputs.source.written()
    }

    fn line(&self) -> Pixels {
        self.inputs.size.line(self.inputs.prose())
    }

    fn plain(&self, role: Type) -> Look {
        Look::plain(role, colors().text)
    }

    fn muted(&self) -> Look {
        Look::plain(self.inputs.prose(), colors().muted)
    }

    fn push(&mut self, block: Block, at: Option<Range<usize>>) {
        let source = at.map(|at| self.lines.whole(at));
        self.out.push(block, source);
    }

    fn reach(&mut self, end: usize) {
        if let Some(span) = &mut self.next.span {
            span.end = span.end.max(end);
        }
    }

    fn sink(&mut self) -> (&mut Words, &mut Vec<Link>) {
        let table = self.table.as_mut();
        match table.and_then(|table| table.rows.last_mut()?.last_mut()) {
            Some(cell) => (&mut cell.words, &mut cell.links),
            None => (&mut self.next.to.words, &mut self.next.to.links),
        }
    }

    fn add(&mut self, text: &str, look: Look, line: Pixels, source: Range<usize>) {
        let exact = self.note.get(source.clone()) == Some(text);
        let skip = touches(&self.written_links.destinations, &source);
        let words = self.sink().0;
        if skip {
            Rc::make_mut(&mut words.source).skip(text.len());
        }
        words.push(text, look, line, source, exact);
    }

    fn look(&self, code: bool) -> (Look, Pixels) {
        let dense = self.dense();
        let (strong, emphasis) = (self.strong > 0, self.emphasis > 0);
        let missing = matches!(self.link, Some((_, LinkTarget::Missing(_), _)));
        let roll = matches!(self.link, Some((_, LinkTarget::Roll(_), _)));
        let linked = self.link.is_some() && !missing && !roll;
        // A name in a table is plain. Its line shows on hover and focus (`Draw::linked_words`).
        let lined = linked && self.table.is_none();
        let color = match lined && !self.quiet {
            _ if missing => colors().muted,
            true => colors().accent,
            false => self.plain(Type::Stat).color,
        };
        let line = if self.quiet { colors().faint } else { color };
        let marked = Look {
            underline: lined.then_some(line),
            struck: self.strike > 0,
            slant: emphasis,
            dots: match roll {
                true => Some(colors().rule),
                false => missing.then_some(colors().result.warning),
            },
            ..Look::plain(Type::Stat, color)
        };
        if let Some(table) = &self.table {
            let strong = strong || table.rows.len() == 1;
            let role = if strong { Type::StatLabel } else { Type::Stat };
            return (Look { role, ..marked }, role.line_px());
        }
        let heading = self.next.to.heading;
        if code && !dense && heading.is_none() {
            let mut look = self.plain(Type::Mono);
            look.fill = Some(colors().hover);
            return (look, self.inputs.size.line(Type::Mono));
        }
        let prose = !dense;
        let italic = emphasis || (self.quotes.last() == Some(&Quote::Plain) && prose);
        let role = match heading {
            _ if self.next.to.code_block => Type::Mono,
            Some(level) => self.heading_type(level),
            None if strong && dense => Type::StatLabel,
            None if strong => Type::ProseStrong,
            None if italic && prose => Type::ProseItalic,
            None => self.inputs.prose(),
        };
        let own_line = heading.is_some() || self.next.to.code_block;
        let slant = italic && !own_line;
        let line = if own_line {
            self.inputs.size.line(role)
        } else {
            self.line()
        };
        let look = Look {
            role,
            slant,
            ..marked
        };
        (look, line)
    }

    fn flush(&mut self) {
        let Pending {
            mut to,
            figures,
            span,
            plain,
        } = std::mem::take(&mut self.next);
        let heading = to.heading;
        let (written, dense) = (self.written(), self.dense());
        if !figures.is_empty() {
            let caption = to.words.text.clone();
            self.push(Block::Figures(figures, caption), span.clone());
        }
        if to.words.text.is_empty() && to.lead.is_none() && !(written && span.is_some()) {
            return;
        }
        let role = heading.map(|level| self.heading_type(level));
        // A line with a link is a full target tall.
        let line = match written {
            true => Some(self.inputs.size.line(role.unwrap_or(Type::Prose))),
            false => (!to.links.is_empty()).then(|| to.words.line.max(XL)),
        };
        if let Some(line) = line {
            to.words.line = line;
            to.lead.iter_mut().for_each(|lead| lead.line = line);
        }
        let words = &to.words;
        let last = words.looks.last().map_or(0, |(range, _)| range.start);
        if plain
            && let Some(caret) = block_id_start(&words.text)
            && caret >= last
        {
            let id = words.text[caret + 1..].trim_end().to_owned();
            let len = words.text[..caret].trim_end().len();
            to.truncate(len);
            self.push(Block::Anchor(id), span.clone());
        }
        let role = role.unwrap_or(self.inputs.prose());
        let role = if to.code_block { Type::Mono } else { role };
        to.size = self.inputs.size.text(role);
        to.depth = self.lists.len();
        to.after = match heading {
            _ if written => Pixels::ZERO,
            Some(_) if self.page() => page::BELOW - self.line_gap(),
            _ => S,
        };
        if !to.code_block {
            to.words.highlight();
        }
        to.code_block &= !dense;
        self.push(Block::Paragraph(Box::new(to)), span);
    }

    fn line_above_is_empty(&self, at: usize) -> bool {
        let line = self.note[..at]
            .rfind('\n')
            .map_or("", |end| &self.note[..end]);
        line.rsplit('\n')
            .next()
            // In a quote it is `>`.
            .is_some_and(|line| line.replace('>', "").trim().is_empty())
    }

    fn gap_after_listed(&mut self, gap: Pixels) {
        if !self.written()
            && let Some(Block::Paragraph(paragraph)) = self.out.blocks.last_mut()
            && paragraph.depth > 0
        {
            paragraph.after = gap;
        }
    }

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
                return self.reach(range.end);
            }
            if range.start >= line_end || matches!(event, Event::End(_)) {
                self.callout_line = None;
                if breaks {
                    let look = self.plain(self.inputs.prose());
                    return self.add("\n", look, self.line(), range);
                }
            }
        }
        let own = self.quotes.is_empty() && self.lists.is_empty();
        match &event {
            // A comment between paragraphs is one row, whatever it covers.
            Event::Start(Tag::Paragraph) if own && self.inputs.source == Source::Visual => {
                let at = self
                    .comments
                    .binary_search_by_key(&range.start, |at| at.start);
                if let Ok(at) = at
                    && let comment = self.comments[at].clone()
                    && note[comment.clone()].contains('\n')
                    && (matches!(&note[comment.end..], "" | "\n")
                        || note[comment.end..].starts_with("\n\n"))
                {
                    return self.whole(Block::Hidden { comment: true }, comment);
                }
            }
            Event::Start(Tag::BlockQuote(_) | Tag::HtmlBlock)
                if self.written() && self.quotes.is_empty() =>
            {
                let managed = self.inputs.managed;
                if let Some(name) = managed.and_then(|managed| managed(&note[range.clone()])) {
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
            self.reach(range.end);
            let text = matches!(event, Event::Text(_));
            let marked = self.strong + self.emphasis + self.strike > 0 || self.link.is_some();
            self.next.plain = text && !marked;
        }
        match event {
            Event::Start(tag) => self.start(tag, range, callout),
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) if self.in_figure && &*text == "image" => {}
            Event::Text(text) => self.text(&text, range),
            Event::Code(text) => {
                self.strong_link = None;
                let (mut look, line) = self.look(true);
                look.code = true;
                let words = self.sink().0;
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
                self.add(COMMENT_MARK, look, self.line(), range.start..range.start);
                let mut start = range.start;
                for (at, _) in note[range.clone()].match_indices('\n') {
                    let end = range.start + at + 1;
                    self.add("\n", look, self.line(), start..end);
                    start = end;
                }
            }
            // Splat's words for a picture that it cannot show: no HTML starts with a bracket.
            Event::InlineHtml(words) if words.starts_with('(') => {
                let (look, line) = self.look(false);
                let color = colors().muted;
                self.add(&words, Look { color, ..look }, line, range);
            }
            Event::SoftBreak | Event::HardBreak if self.table.is_none() => {
                let soft = event == Event::SoftBreak && self.inputs.source == Source::Tracked;
                let text = if soft && !self.next.to.code_block {
                    " "
                } else {
                    "\n"
                };
                let (look, line) = match self.next.to.code_block {
                    true => (self.plain(Type::Mono), self.inputs.size.line(Type::Mono)),
                    false => (self.plain(self.inputs.prose()), self.line()),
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

    fn task(&mut self, done: bool, range: Range<usize>) {
        use icons::phosphor::{CHECK_SQUARE, SQUARE};
        let (look, line) = (self.muted(), self.line());
        let numbered = matches!(self.lists.last(), Some(Some(_)));
        let mark = self.next.to.lead.get_or_insert_default();
        let before = if numbered {
            std::mem::take(&mut mark.text)
        } else {
            String::new()
        };
        *mark = Words::default();
        let icon = if done { CHECK_SQUARE } else { SQUARE };
        for (text, icon) in [(before.as_str(), false), (icon, true), (" ", false)] {
            let at = range.start..range.start;
            mark.push(text, Look { icon, ..look }, line, at, false);
        }
        let at = self.note[range.clone()].find('[');
        self.next.to.task_source = at.map(|at| range.start + at);
        self.next.to.task = Some(done);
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
                let before = self.next.span.take();
                let start = before.map_or(range.start, |span| span.start);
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
                        && self.can_link(&range)
                        && !self.in_figure
                        && self.next.to.heading.is_none()
                        && self.table.is_none();
                    let at = self.next.to.words.text.len();
                    self.strong_link = own.then_some((at, range.start));
                }
            }
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Heading { level, .. } => self.start_heading(level, range),
            Tag::CodeBlock(kind) => {
                self.flush();
                self.next.to.code_block = true;
                if self.written() && matches!(kind, CodeBlockKind::Fenced(_)) {
                    let end = note[range.clone()].find('\n');
                    let end = end.map_or(range.end, |at| range.start + at + 1);
                    let look = self.plain(Type::Mono);
                    self.add("\n", look, self.line(), range.start..end);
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
                // In a note, the items on lines next to each other stand as in the editor.
                if self.tile() || self.page() && !self.line_above_is_empty(range.start) {
                    self.gap_after_listed(-self.line_gap());
                } else if self.lists.len() > 1 {
                    self.gap_after_listed(XS);
                }
                let at = range.start..range.start;
                let (look, line) = (self.muted(), self.line());
                self.next.span = Some(at.clone());
                let mark = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}. ", *number - 1)
                    }
                    _ => "• ".to_owned(),
                };
                let words = self.next.to.lead.insert(Words::default());
                words.push(&mark, look, line, at, false);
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
                self.table = Some(OpenTable {
                    head: alignments.len(),
                    ..OpenTable::default()
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    let start = self.lines.start_at(range.start);
                    let line = self.note[start..].lines().next().unwrap_or_default();
                    table.rows.push(Vec::new());
                    table.starts.push(start);
                    table.ends.push(start + line.trim_end().len());
                }
            }
            Tag::TableCell => self.cell(range),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph => {
                self.reach(range.end);
                self.flush();
            }
            TagEnd::Item => {
                self.flush();
            }
            TagEnd::Link => {
                self.in_figure = false;
                self.end_link();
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
                let words = self.next.to.words.text.clone();
                self.push(Block::Heading(words), Some(range.clone()));
                self.next.to.fold = self.folds.remove(&range.start);
                self.flush();
                if self.ruled(level) {
                    self.push(Block::Rule { heading: true }, Some(range.clone()));
                    self.push(Block::Gap(XS), Some(range));
                }
            }
            TagEnd::CodeBlock => {
                let text = &self.next.to.words.text;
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
                    let look = self.plain(Type::Mono);
                    self.add(&rest, look, self.line(), range.end..range.end);
                    len += rest.len();
                }
                self.next.to.truncate(len);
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
                    self.cell(cell.clone());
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

    fn end_link(&mut self) {
        if let Some((start, target, control)) = self.link.take() {
            let (words, links) = self.sink();
            let range = start..words.text.len();
            links.push(Link {
                range,
                target,
                control,
            });
        }
    }

    /// Words of a line. In rules, the dice and the names of rules in them are controls.
    fn text(&mut self, text: &str, range: Range<usize>) {
        let mut from = 0;
        for (at, target) in self.rules_in(text, &range) {
            let byte = |at: usize| range.start + at;
            if from < at.start {
                let (look, line) = self.look(false);
                self.add(
                    &text[from..at.start],
                    look,
                    line,
                    byte(from)..byte(at.start),
                );
            }
            from = at.end;
            self.quiet = !matches!(target, LinkTarget::Roll(_));
            // A bold name with a control in it is not one link.
            self.strong_link = None;
            self.link = Some((self.sink().0.text.len(), target, byte(at.start)));
            let (look, line) = self.look(false);
            self.add(&text[at.clone()], look, line, byte(at.start)..byte(at.end));
            self.end_link();
            self.quiet = false;
        }
        if from == 0 || from < text.len() {
            let (look, line) = self.look(false);
            self.add(&text[from..], look, line, range.start + from..range.end);
        }
    }

    fn can_link(&self, range: &Range<usize>) -> bool {
        self.link.is_none() && !touches(&self.written_links.labels, range)
    }

    fn rules_in(&self, text: &str, range: &Range<usize>) -> Vec<(Range<usize>, LinkTarget)> {
        let head = self.table.as_ref().is_some_and(|t| t.rows.len() == 1);
        let own_line = self.next.to.heading.is_some() || self.next.to.code_block;
        let Some(rules) = self.inputs.rules else {
            return Vec::new();
        };
        if head || own_line || self.note.get(range.clone()) != Some(text) || !self.can_link(range) {
            return Vec::new();
        }
        let dice = (rules != Rules::Names).then(|| dice_text::loose(text, self.inputs.entry));
        let dice = dice
            .into_iter()
            .flatten()
            .map(|(at, link)| (at, LinkTarget::Roll(link)));
        let mut found: Vec<_> = dice.collect();
        // The bold words that start a paragraph are its title.
        let printed = rules != Rules::Own && self.strong == 0;
        if let Some(index) = self.inputs.index.filter(|_| printed) {
            let names = index.rule_links(text, self.inputs.from).into_iter();
            found.extend(names.map(|(at, target)| (at, LinkTarget::Note(target))));
            found.sort_by_key(|(at, _)| at.start);
        }
        found
    }

    fn cell(&mut self, range: Range<usize>) {
        let Some(table) = &mut self.table else { return };
        let (Some(row), Some(&end)) = (table.rows.last_mut(), table.ends.last()) else {
            return;
        };
        let words = self.note[range.clone()].trim_end();
        let caret = match words.is_empty() {
            true => range.start + range.len() / 2,
            false => range.start + words.len(),
        };
        row.push(Cell {
            // The parser puts a cell that the row does not have after the row.
            caret: (range.start < end).then_some(caret),
            ..Cell::default()
        });
    }

    fn embedded(&self, range: &Range<usize>) -> Option<Embedded> {
        let (chain, index) = self.inputs.embeds.zip(self.inputs.index)?;
        if !self.lists.is_empty()
            || !self.quotes.is_empty()
            || commented(&self.comments, range.start)
        {
            return None;
        }
        let (name, heading) = embed::target(&self.note[range.clone()])?;
        match embed::shown(index, (name, heading), self.inputs.from, chain) {
            embed::Shown::Note { file, label, words } => {
                Some(Embedded::note(file, label.into(), heading, words.into()))
            }
            embed::Shown::Fault(words) => Some(Embedded::Fault(words.into())),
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
            let art = self.inputs.art.and_then(|art| art(url));
            if let Some(path) = art.or_else(|| Some(url.strip_prefix(FILE_LINK)?.into())) {
                let control = range.start;
                self.next.figures.push(Figure { path, control });
                self.in_figure = true;
                return;
            }
        }
        if let Some(name) = url.strip_prefix(crate::lookup::MISSING_LINK) {
            target = Some(LinkTarget::Missing(name.to_owned()));
        }
        let start = self.sink().0.text.len();
        self.link = target.map(|target| (start, target, range.start));
    }

    fn bold_name(&mut self, range: Range<usize>) {
        let Some((start, control)) = self.strong_link.take() else {
            return;
        };
        let color = colors().accent;
        let words = &mut self.next.to.words;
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
            for (_, look) in words.looks.iter_mut().filter(|(at, _)| at.start >= start) {
                (look.color, look.underline) = (color, Some(color));
            }
            let range = start..words.text.len();
            let target = LinkTarget::Lookup(name);
            self.next.to.links.push(Link {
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
                _ if self.page() && self.out.blocks.is_empty() => Pixels::ZERO,
                // The words above end with the space of a paragraph.
                _ if self.page() => page::above(level) - S - self.line_gap(),
                HeadingLevel::H1 => S,
                HeadingLevel::H2 => L,
                _ => M,
            };
            self.push(Block::Gap(gap), Some(range.clone()));
        }
        self.next.span = Some(range);
        self.next.to.heading = Some(level);
    }

    fn end_section(&mut self, range: Range<usize>) {
        let Some((title, at_top)) = self.section.take().zip(self.inputs.sections) else {
            return;
        };
        let first = at_top && self.out.blocks.is_empty();
        if self.tile()
            && let Some(Block::Paragraph(previous)) = self.out.blocks.last_mut()
        {
            previous.after = Pixels::ZERO;
        }
        self.push(Block::Heading(title.clone()), Some(range.clone()));
        self.push(Block::Section { title, first }, Some(range));
    }

    fn heading_type(&self, level: HeadingLevel) -> Type {
        match self.inputs.source {
            _ if self.dense() => Type::StatLabel,
            Source::Tracked => page::entry_heading_type(level),
            _ => page::heading_type(level),
        }
    }

    /// The space that each paragraph has below it, besides its own.
    fn line_gap(&self) -> Pixels {
        super::line_gap(self.inputs.mode)
    }

    /// Whether this is a DM's note to read, with the spaces of `page`.
    fn page(&self) -> bool {
        self.inputs.source == Source::Note && !self.dense()
    }

    /// A rule stands under the parts of an entry. A DM's note has none.
    fn ruled(&self, level: HeadingLevel) -> bool {
        let part = level == HeadingLevel::H2 || (!self.dense() && level == HeadingLevel::H3);
        part && self.inputs.source == Source::Tracked && !self.tile()
    }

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
        let marker = |found: &callout::Callout| {
            range.start + found.marker.start..range.start + found.marker.end
        };
        let seen = |at: Range<usize>| outside(&at, &self.comments) == [at.clone()];
        let callout = callout.filter(|(found, _)| seen(marker(found)));
        let kind = |found: &callout::Callout| &self.note[range.clone()][found.kind.clone()];
        let quote = callout.as_ref();
        let quote = quote.map_or(Quote::Plain, |(found, _)| Quote::of(kind(found)));
        let line = self.lines.line(range.start);
        self.out
            .push(Block::QuoteStart(quote), Some(self.lines.block(line..line)));
        self.quotes.push(quote);
        let Some((found, key)) = callout else { return };
        let marker = marker(&found);
        let line_end = range.start + found.line_end;
        self.callout_title(&found, range.start, marker.clone());
        self.callout_line = Some(line_end);
        let folds = self.inputs.mode != Mode::Card && !self.inputs.source.source_view();
        if let Some(key) = key.filter(|_| folds) {
            let written = found.fold != callout::Fold::Folded;
            let pressed = self.inputs.pressed.and_then(|pressed| pressed(key));
            let open = pressed.unwrap_or(written || self.inputs.all_open);
            let (control, key) = (marker.start, FoldOf::Callout(key));
            self.next.to.fold = Some(FoldMark {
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
        let last = range.start.max(range.end.saturating_sub(1));
        let line = self.lines.line(last) + 1;
        let source = self.lines.block(line..line);
        // The space after its last words stands outside it.
        let spaced = !self.written() && !self.dense() && !self.tile();
        let after = match self.out.blocks.last_mut() {
            Some(Block::Paragraph(last)) if spaced => std::mem::take(&mut last.after),
            Some(Block::Gap(gap)) if spaced => std::mem::take(gap),
            _ => Pixels::ZERO,
        };
        self.out.push(Block::QuoteEnd, Some(source));
        self.quotes.pop();
        if after > Pixels::ZERO {
            self.push(Block::Gap(after), None);
        }
    }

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
            return self.add(&kind, strong, self.line(), marker);
        }
        if !kind.eq_ignore_ascii_case(words.trim()) {
            let muted = self.muted();
            self.add(&format!("{kind} \u{b7} "), muted, self.line(), marker);
        }
        for piece in pieces {
            self.add(&self.note[piece.clone()], strong, self.line(), piece);
        }
    }

    fn end_table(&mut self, range: Range<usize>) {
        let Some(OpenTable {
            mut rows,
            starts,
            ends,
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
                Cell::plain(text)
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
            header.words = Cell::plain(die.unwrap_or(dice)).words;
        }
        let rule = self.note[range.clone()].find('\n').filter(|_| linked);
        let control = marker.is_some().then_some(range.start + rule.unwrap_or(0));
        texts.iter_mut().for_each(|row| row.truncate(head));
        let cells = rows.iter_mut().flatten();
        cells.for_each(|cell| cell.words.highlight());
        let table = Table {
            columns: rows.iter().map(Vec::len).max().unwrap_or(0),
            rows,
            ends,
            compact,
            rolls: marker.map(|marker| Rolls::of(marker, &texts, &mut self.rolled)),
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

/// Give every source line a block, by the note editor's segments. The empty lines from the first line
/// that shows are a block of their own, as in the editor.
fn fill_source_lines(prepared: Blocks, note: &str, lines: &Lines, inputs: &Inputs) -> Blocks {
    let segments = segments_with(note, inputs.managed);
    let top = lines.line(inputs.start);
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
            let same = |line: &usize| {
                let own = segment_of[*line].text.start == segment.text.start;
                own && (*line == first || *line != top)
            };
            *covered += (first..end).take_while(same).count();
            let block = match segment.kind {
                BlockKind::Blank => {
                    let line = inputs.size.line(Type::Prose);
                    Block::Blank(line * (*covered - first) as f32)
                }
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
                let closed = paragraph.fold.as_ref().and_then(FoldMark::closed_callout);
                if let Some((_, end)) = closed {
                    covered = covered.max(lines.line(end.saturating_sub(1)) + 1);
                }
            }
        }
        out.push(block, source);
    }
    fill(&mut out, &mut covered, lines.len());
    out
}

fn with_previews(prepared: Blocks, note: &str, previews: Option<&super::Previews>) -> Blocks {
    use super::PreviewContent;
    let Some(previews) = previews else {
        return prepared;
    };
    let mut pending = previews.items().iter().peekable();
    let mut out = Blocks::default();
    let mut covered = 0;
    for (block, source) in prepared.blocks.into_iter().zip(prepared.sources) {
        // The quote marks stay balanced.
        let quote = matches!(block, Block::QuoteStart(_) | Block::QuoteEnd);
        let place = source.as_ref().filter(|_| !quote);
        let Some(start) = place.map(|source| source.range.start) else {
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
        let edit = embed::reference(note, start..covered);
        let shown = match &item.content {
            PreviewContent::Warning(words) => Embedded::Fault(words.clone()),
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
