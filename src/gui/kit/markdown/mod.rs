//! A Markdown document as the Reader and the note editor draw it. Only rows near the view are built.
mod card;
mod draw;
mod follow;
pub(crate) mod found;
mod jump;
mod keys;
mod parse;
mod placed;
mod previews;
mod roll;
mod rows;
pub(crate) mod select;
mod source;
pub(crate) mod table;
#[cfg(test)]
mod tests;
mod tile;
mod viewer;
mod words;

pub(crate) use card::{CardHits, card};
pub(crate) use found::Match;
pub(crate) use jump::Excerpt;
pub use jump::{Landing, PaneJump};
pub(crate) use keys::KeyReader;
pub use parse::SectionLook;
pub(crate) use parse::{heading_type, relative_note};
pub(crate) use previews::{Preview, PreviewContent, Previews, Visual};
pub(crate) use roll::{ADD_TO_ROLL_TABLES, ROLL_RESULT, TABLE, YOUR_ROLL};
#[cfg(test)]
pub(crate) use tests::*;
pub(crate) use tile::TileProse;
#[cfg(test)]
pub(crate) use viewer::FULL_SIZE;
pub use viewer::image_preview;

use super::find::{FindHandle, Found, Marks, Query, Replacer};
use super::v_flex;
use crate::design::memo::{Revised, Revision};
use crate::gui::theme::{LINE_GAP, READER_MEASURE};
use crate::lookup::card::Destination;
use crate::lookup::{ContentIndex, NoteFile};
pub use crate::markdown_view::LinkTarget;
use crate::roll_table::TableAct;
use crate::rolls::RollSource;
use crate::state_context::StateContext;
use draw::Draw;
use gpui::{
    AnyElement, App, AppContext, Bounds, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseDownEvent, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString,
    Styled, Window, canvas, div, prelude::*, px,
};
use parse::{Block, Control, Mode};
use rows::Row;
use splat_content_ui::note_draft::headings::LinkHeading;
use splat_content_ui::note_editor::Managed;
use splat_content_ui::note_editor::folds::{FoldOwner, NoteFolds};
use splat_content_ui::note_editor::history::Snapshot;
use splat_content_ui::note_editor::table::Cell;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

type OnTaskPress = Rc<dyn Fn(TaskAct, &mut Window, &mut App)>;
pub(crate) type OnTable = Rc<dyn Fn(TableAct, &mut Window, &mut App)>;
type OnPressSource = Rc<dyn Fn(Option<usize>, &MouseDownEvent, &mut Window, &mut App)>;
type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnTarget = Rc<dyn Fn(&LinkTarget, &mut Window, &mut App)>;
pub type OnNote = Rc<dyn Fn(&Destination, &mut Window, &mut App)>;
type Resolve = Rc<dyn Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination>>;
pub(crate) type OnHeadingFold = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;
pub(crate) type OnOpenFolds = Rc<dyn Fn(Vec<usize>, &mut Window, &mut App)>;

/// The harness's name for a link or a fold control that shows the focus ring.
pub(crate) const FOCUSED: &str = "Focus: ";
pub(crate) const SECTION_RULE_GAP: Pixels = px(3.0);

/// A press on a task box: the byte of its `[` and the state it was drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAct {
    at: usize,
    done: bool,
}

impl TaskAct {
    pub fn at(self) -> usize {
        self.at
    }

    pub fn done(self) -> bool {
        self.done
    }
}

/// Where a reader finds its link index and art, and leaves a pressed link.
pub struct Host(pub StateContext);

impl gpui::Global for Host {}

fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<Host>().map(|host| host.0.clone())
}

pub fn link_index_of(cx: &App) -> Option<Arc<ContentIndex>> {
    link_index(&host(cx)?)
}

fn link_index(ctx: &StateContext) -> Option<Arc<ContentIndex>> {
    ctx.get(crate::requests::LINK_INDEX)
}

#[derive(IntoElement)]
pub struct Markdown {
    id: ElementId,
    source: SharedString,
    mode: Mode,
    /// A Skills row: a link's target covers its whole entry.
    entries: bool,
    sections: Option<parse::Sections>,
    measure: Option<Pixels>,
    wide_tables: bool,
    heading_rules: bool,
    file: Option<NoteFile>,
    rolls: Option<Uuid>,
    on_link: Option<OnLink>,
    on_target: Option<OnTarget>,
    on_note: Option<OnNote>,
    on_own_note: Option<OnLink>,
    on_named: Option<OnLink>,
    destinations: Option<Resolve>,
    on_press_source: Option<OnPressSource>,
    on_missing_link: Option<super::field::RepairLink>,
    on_task_press: Option<OnTaskPress>,
    on_table: Option<OnTable>,
    heading_folds: Option<HeadingFolds>,
    table_editor: Option<table::Editor>,
    spelling: Option<super::spelling::Marks>,
    hole: Option<Hole>,
    selection: Vec<Range<usize>>,
    start: usize,
    end: Option<usize>,
    view: View,
    probe: Option<SourceProbe>,
    column: Option<ScrollHandle>,
    landing: Option<Landing>,
    entry: Option<SharedString>,
    roll_source: Option<(RollSource, Option<usize>)>,
    managed: Option<Managed>,
    find: Option<FindHandle>,
    find_input: Option<found::Input>,
    replace: Option<Replacer>,
    /// The notes around this embed's words, the outermost first; this note too once prepared.
    chain: Vec<Uuid>,
    /// An embed's state, which its parent's reader keeps.
    kept_in: Option<Entity<Prepared>>,
    /// An embed's Find marks, which the outermost reader reported.
    given: Option<Rc<HashMap<ElementId, Marks>>>,
    ctx: Option<StateContext>,
}

pub(super) enum View {
    Reader,
    Note,
    Literal,
    Formatted(Visual),
}

impl View {
    fn is_reader(&self) -> bool {
        matches!(self, Self::Reader | Self::Note)
    }
}

struct Hole {
    range: Range<usize>,
    element: AnyElement,
}

fn in_hole(range: &Range<usize>, at: usize) -> bool {
    range.contains(&at) || (range.is_empty() && at == range.start)
}

/// What the last layout answers about points and source bytes.
#[derive(Clone, Default)]
pub struct SourceProbe(Rc<RefCell<Option<Rc<source::Presses>>>>);

impl SourceProbe {
    fn ask<T>(&self, ask: impl FnOnce(&source::Presses) -> Option<T>) -> Option<T> {
        let presses = self.0.borrow().clone()?;
        ask(&presses)
    }

    pub(crate) fn context_link(
        &self,
        point: Option<gpui::Point<Pixels>>,
        window: &Window,
    ) -> Option<(usize, Bounds<Pixels>)> {
        self.ask(|presses| presses.context_link(point, window))
    }

    pub(crate) fn cell(&self, position: gpui::Point<Pixels>) -> Option<(Cell, usize)> {
        let (cell, at, _) = self.ask(|presses| presses.cell_at(position))?;
        Some((cell, at))
    }

    pub(crate) fn on_cell_row(&self, position: gpui::Point<Pixels>) -> bool {
        self.ask(|presses| Some(presses.on_cell_row(position))) == Some(true)
    }

    pub(crate) fn cell_caret(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<(usize, gpui::Point<Pixels>)> {
        let (_, at, point) = self.ask(|presses| presses.cell_at(position))?;
        Some((at, point))
    }

    /// The source byte a press at `position` gives.
    pub fn at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        self.ask(|presses| presses.source_at_point(position))
    }

    /// Whether the next frame puts the rows where the last one did.
    pub fn settled(&self) -> bool {
        self.ask(|presses| Some(presses.settled())) != Some(false)
    }

    pub fn document_extent(&self) -> Option<(Pixels, Pixels)> {
        self.ask(source::Presses::document_extent)
    }

    /// Nothing is held. The note editor still calls it.
    pub(crate) fn let_go(&self, _: &mut App) {}

    pub fn point(&self, at: usize) -> Option<gpui::Point<Pixels>> {
        self.ask(|presses| presses.point_at_source(at))
    }

    /// The drawn row next to `edge`, outside the open block's bytes `skip`.
    pub fn row_beside(&self, edge: Pixels, down: bool, skip: Range<usize>) -> Option<DrawnRow> {
        self.ask(|presses| presses.row_beside(edge, down, skip))
    }

    pub(crate) fn tint(
        &self,
        source: &str,
        range: Range<usize>,
        window: &Window,
    ) -> Vec<Bounds<Pixels>> {
        self.ask(|presses| Some(presses.tint(source, &range, window)))
            .unwrap_or_default()
    }
}

/// One visual line: its caret stops, each a source byte and its x, from left to right.
#[derive(Clone, Debug)]
pub struct DrawnRow {
    pub top: Pixels,
    pub bottom: Pixels,
    pub stops: Vec<(usize, Pixels)>,
}

pub fn markdown(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Markdown {
    Markdown::new(id, source)
}

impl Markdown {
    pub fn new(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            mode: Mode::Reader,
            entries: false,
            sections: None,
            measure: Some(READER_MEASURE),
            wide_tables: false,
            heading_rules: true,
            file: None,
            rolls: None,
            on_link: None,
            on_target: None,
            on_note: None,
            on_own_note: None,
            on_named: None,
            destinations: None,
            on_press_source: None,
            on_missing_link: None,
            on_task_press: None,
            on_table: None,
            heading_folds: None,
            table_editor: None,
            spelling: None,
            hole: None,
            selection: Vec::new(),
            start: 0,
            end: None,
            view: View::Reader,
            probe: None,
            column: None,
            landing: None,
            entry: None,
            roll_source: None,
            managed: None,
            find: None,
            find_input: None,
            replace: None,
            chain: Vec::new(),
            kept_in: None,
            given: None,
            ctx: None,
        }
    }

    pub(crate) fn spelling(mut self, marks: super::spelling::Marks) -> Self {
        self.spelling = Some(marks);
        self
    }

    pub(crate) fn table_editor(mut self, editor: table::Editor) -> Self {
        self.table_editor = Some(editor);
        self
    }

    /// Small prose at any width, for a side panel.
    pub fn compact(mut self) -> Self {
        self.mode = Mode::Compact;
        self
    }

    pub(super) fn in_card(mut self) -> Self {
        self.mode = Mode::Card;
        self
    }

    /// Dense rows of a field and its value.
    pub fn fields(mut self) -> Self {
        self.mode = Mode::Dense;
        self
    }

    pub fn skills(mut self) -> Self {
        self.entries = true;
        self.fields()
    }

    /// The words of a list row, on one block with no space after it.
    pub fn row_words(mut self, muted: bool) -> Self {
        self.mode = Mode::Row { muted };
        self.full_width()
    }

    pub(super) fn prose_width(mut self, width: Pixels) -> Self {
        self.measure = Some(width);
        self
    }

    pub fn full_width(mut self) -> Self {
        self.measure = None;
        self
    }

    /// Tables take the parent's whole width while prose keeps its measure.
    pub fn wide_tables(mut self) -> Self {
        self.wide_tables = true;
        self
    }

    pub(super) fn unruled_headings(mut self) -> Self {
        self.heading_rules = false;
        self
    }

    /// The file the words are from: links resolve from it.
    pub fn document(mut self, file: impl Into<Option<NoteFile>>) -> Self {
        self.file = file.into();
        self
    }

    fn note(&self) -> Option<Uuid> {
        self.file.as_ref().map(NoteFile::id)
    }

    /// The note that owns the roll tables, when it is not the `document`.
    pub fn rolls_of(mut self, id: impl Into<Option<Uuid>>) -> Self {
        self.rolls = id.into();
        self
    }

    event_handler!(
        /// Takes note, web and Lookup links as words; a dice link still rolls.
        on_link(&str)
    );
    event_handler!(
        /// Takes note links as the place they resolved to.
        on_note(&Destination)
    );
    event_handler!(
        /// Takes note links as written between the brackets.
        on_own_note(&str)
    );
    event_handler!(
        /// Takes a bold name that matches an entry.
        on_named(&str)
    );
    event_handler!(
        /// Takes every link.
        on_target(&LinkTarget)
    );
    event_handler!(
        /// A left press: the nearest source byte, or `None` on a control.
        on_press_source(Option<usize>, &MouseDownEvent)
    );
    event_handler!(on_task_press(TaskAct));
    event_handler!(
        /// Repair the link at this source byte.
        on_missing_link(usize)
    );

    /// `Add to roll tables` and `Add to Log`.
    pub fn on_table(self, handler: impl Fn(TableAct, &mut Window, &mut App) + 'static) -> Self {
        self.on_table_rc(Some(Rc::new(handler)))
    }

    pub(crate) fn on_table_rc(mut self, handler: Option<OnTable>) -> Self {
        self.on_table = handler;
        self
    }

    /// Where the host's own rule sends note links and bold names.
    pub fn destinations(
        mut self,
        resolve: impl Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination> + 'static,
    ) -> Self {
        self.destinations = Some(Rc::new(resolve));
        self
    }

    /// Draw `element` in place of the rows that start in `range`.
    pub fn hole(mut self, range: Range<usize>, element: impl IntoElement) -> Self {
        let element = element.into_any_element();
        self.hole = Some(Hole { range, element });
        self
    }

    pub fn selection(self, range: Option<Range<usize>>) -> Self {
        self.selections(range)
    }

    pub fn selections(mut self, ranges: impl IntoIterator<Item = Range<usize>>) -> Self {
        self.selection = ranges.into_iter().filter(|r| !r.is_empty()).collect();
        self
    }

    /// Draw from this byte on. The whole source still parses.
    pub fn start(mut self, at: usize) -> Self {
        self.start = at;
        self
    }

    pub fn end(mut self, at: usize) -> Self {
        self.end = Some(at);
        self
    }

    pub fn source_probe(mut self, probe: &SourceProbe) -> Self {
        self.probe = Some(probe.clone());
        self
    }

    /// A note as the formatted editor shows it.
    pub(crate) fn read_note(mut self) -> Self {
        self.view = View::Note;
        self.unruled_headings()
    }

    pub fn written(self) -> Self {
        self.editor(View::Formatted(Visual::default()))
    }

    pub(super) fn editor(mut self, mut view: View) -> Self {
        if let View::Formatted(visual) = &mut view {
            self.on_note = visual.on_destination.take();
        }
        self.view = view;
        self
    }

    /// Blocks the caller manages, each drawn as one muted line.
    pub fn managed(mut self, managed: Managed) -> Self {
        self.managed = Some(managed);
        self
    }

    /// The words are sections under H2 headings (`push_section`).
    pub fn sections(mut self, look: SectionLook, at_top: bool) -> Self {
        self.sections = Some(parse::Sections { look, at_top });
        self
    }

    pub(crate) fn heading_folds(mut self, folds: HeadingFolds) -> Self {
        self.heading_folds = Some(folds);
        self
    }

    /// The name a dice link shows with its roll.
    pub fn entry(mut self, name: impl Into<SharedString>) -> Self {
        self.entry = Some(name.into());
        self
    }

    pub(crate) fn roll_source(mut self, source: RollSource, roller: Option<usize>) -> Self {
        self.roll_source = Some((source, roller));
        self
    }

    /// The scroll column around the document; its links become Tab stops.
    pub fn jump_in(mut self, handle: &ScrollHandle) -> Self {
        self.column = Some(handle.clone());
        self
    }

    pub(crate) fn excerpt(self, excerpt: Option<&Excerpt>) -> Self {
        match excerpt {
            Some(excerpt) => excerpt.show(self),
            None => self,
        }
    }

    pub fn lands(mut self, landing: &Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    pub fn replace(mut self, replace: Replacer) -> Self {
        self.replace = Some(replace);
        self
    }

    pub fn find(mut self, find: &FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    pub(crate) fn find_input(mut self, input: Option<found::Input>) -> Self {
        self.find_input = input;
        self
    }
}

/// The heading sections that fold, and what a press on a fold control does.
#[derive(Clone)]
pub(crate) struct HeadingFolds {
    pub owner: FoldOwner,
    pub hidden: HiddenSections,
    pub on_press: OnHeadingFold,
    /// Open the folds that hold these bytes.
    pub on_open: OnOpenFolds,
}

impl HeadingFolds {
    fn hides(&self, at: usize) -> bool {
        let after = self.hidden.partition_point(|(_, body)| body.start <= at);
        after > 0 && at < self.hidden[after - 1].1.end
    }

    pub(crate) fn reader(snapshot: Snapshot, hidden: HiddenSections) -> Self {
        let press = snapshot.clone();
        Self {
            owner: snapshot.folds.clone(),
            hidden,
            on_press: Rc::new(move |line, open, _, _| {
                press.folds.update(|folds| {
                    if folds.at() != Some(press.revision) {
                    } else if open {
                        folds.fold(&press, line);
                    } else {
                        folds.open(line);
                    }
                });
            }),
            on_open: Rc::new(move |bytes, window, cx| {
                let snapshot = snapshot.clone();
                window.defer(cx, move |window, _| {
                    let len = snapshot.words.len();
                    if snapshot.folds.update(|folds| {
                        folds.at() == Some(snapshot.revision)
                            && folds.open_points(bytes, len, &(0..len))
                    }) {
                        window.refresh();
                    }
                });
            }),
        }
    }
}

/// Each hidden section: its heading line's start and its body, in order and apart.
pub(crate) type HiddenSections = Rc<Revised<Vec<(usize, Range<usize>)>>>;

pub(crate) fn hidden_sections(
    folds: &NoteFolds,
    drawn: &Range<usize>,
    reveal: Option<usize>,
) -> HiddenSections {
    let hidden = folds.hidden_except(drawn, reveal).into_iter();
    let ranges = hidden.map(|fold| (fold.line.start, fold.body.clone()));
    Rc::new(Revised::new(ranges.collect()))
}

/// What the blocks were made from.
#[derive(PartialEq)]
struct Key {
    words: SharedString,
    previews: Option<Previews>,
    mode: Mode,
    source: parse::Source,
    managed: bool,
    sections: Option<parse::Sections>,
    fold_headings: bool,
    file: Option<NoteFile>,
    chain: Vec<Uuid>,
    index: Option<u64>,
    art: Option<u64>,
    flipped: HashSet<parse::FoldKey>,
    /// Find searches closed callouts too.
    all_open: bool,
}

/// What a document keeps between frames.
#[derive(Default)]
struct Prepared {
    key: Option<Key>,
    blocks: Rc<Vec<Block>>,
    source: Rc<Vec<Option<source::BlockSource>>>,
    rows: Rc<Vec<Row>>,
    copy: Option<Rc<select::Document>>,
    heights: Rc<RefCell<placed::Heights>>,
    width: Option<Pixels>,
    tables: HashMap<usize, (Pixels, Rc<table::Laid>)>,
    /// The table with the open cell keeps its columns while the DM types.
    editing: Option<(Pixels, Rc<table::Laid>)>,
    focus: HashMap<Control, FocusHandle>,
    /// The block whose control has the keyboard.
    focused: Option<usize>,
    viewing: Option<viewer::Viewing>,
    copied_roll: Option<super::Copied<(Control, String)>>,
    /// The callouts the DM holds another way than written.
    flipped: HashSet<parse::FoldKey>,
    found: Option<KeptFound>,
    embedded: HashMap<ElementId, Entity<Prepared>>,
}

struct KeptFound {
    blocks: Rc<Vec<Block>>,
    query: Revision,
    within: Range<usize>,
    hole: Option<Range<usize>>,
    found: Found,
    /// The matches up to each embed, with the embed's block and byte; the last has none.
    parts: Rc<Vec<(Found, Option<(usize, usize)>)>>,
}

/// The matches of one stretch, in the order Find steps through them.
struct FoundPart {
    id: ElementId,
    found: Found,
    /// The byte of the embed that holds them.
    embed: Option<usize>,
}

impl Markdown {
    fn find_words(&self) -> Option<Query> {
        self.find.as_ref()?.query()
    }

    fn within(&self) -> Range<usize> {
        let end = self.end.unwrap_or(self.source.len()).min(self.source.len());
        self.start.min(end)..end
    }

    fn prepare(&mut self, window: &mut Window, cx: &mut App) -> Entity<Prepared> {
        self.ctx = host(cx);
        let index = self.ctx.as_ref().and_then(link_index);
        let kept = match &self.kept_in {
            Some(kept) => kept.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |_, _| Prepared::default()),
        };
        let width = kept.read(cx).width;
        let narrow =
            |width: Pixels| width.min(self.measure.unwrap_or(width)) < READER_MEASURE - px(60.0);
        if self.mode == Mode::Reader && self.view.is_reader() && width.is_some_and(narrow) {
            self.mode = Mode::Compact;
        }
        let prose = matches!(self.mode, Mode::Reader | Mode::Compact | Mode::Tile);
        if !prose {
            self.on_press_source = None;
        }
        let (source, previews) = match &self.view {
            View::Formatted(visual) => {
                let open = self.hole.as_ref().map(|hole| hole.range.start);
                let previews = visual.previews.clone();
                (
                    parse::Source::Visual,
                    previews.map(|items| items.with_input(open, self.source.len())),
                )
            }
            View::Literal => (parse::Source::Literal, None),
            View::Note => (parse::Source::Note, None),
            View::Reader => (parse::Source::Tracked, None),
        };
        let embeds = prose && !source.source_view() && self.file.is_some();
        self.chain.extend(self.note());
        kept.update(cx, |kept, _| {
            if kept.key.as_ref().is_some_and(|key| key.file != self.file) {
                kept.flipped.clear();
            }
        });
        let key = Key {
            words: self.source.clone(),
            previews,
            mode: self.mode,
            source,
            managed: self.managed.is_some(),
            sections: self.sections,
            fold_headings: self.heading_folds.is_some(),
            file: self.file.clone(),
            chain: self.chain.clone(),
            index: index.as_ref().map(|index| index.generation()),
            art: self.ctx.as_ref().and_then(crate::art::generation),
            flipped: kept.read(cx).flipped.clone(),
            all_open: self.find_words().is_some(),
        };
        if kept.read(cx).key.as_ref() == Some(&key) {
            return kept;
        }
        let art = |url: &str| crate::art::link_art(self.ctx.as_ref()?, url);
        let prepared = parse::prepare(
            &self.source,
            &parse::Inputs {
                mode: self.mode,
                index: index.as_deref(),
                from: self.file.as_ref(),
                art: &art,
                managed: self.managed,
                sections: self.sections,
                source,
                flipped: &|fold| key.flipped.contains(&fold),
                all_open: key.all_open,
                fold_headings: key.fold_headings,
                embeds: embeds.then_some(self.chain.as_slice()),
                previews: key.previews.as_ref(),
            },
        );
        let selectable =
            self.view.is_reader() && !matches!(self.mode, Mode::Row { .. } | Mode::Card);
        kept.update(cx, |kept, _| {
            kept.heights.borrow_mut().carry(height_keys(
                &prepared.rows,
                &prepared.blocks,
                &prepared.source,
            ));
            kept.copy = selectable.then(|| {
                let (blocks, rows) = (&prepared.blocks, &prepared.rows);
                Rc::new(select::Document::new(blocks, rows, self.source.clone()))
            });
            kept.blocks = Rc::new(prepared.blocks);
            kept.source = Rc::new(prepared.source);
            kept.rows = Rc::new(prepared.rows);
            kept.tables.clear();
            kept.focused = None;
            kept.key = Some(key);
        });
        kept
    }

    /// The document's matches, and the parts Find counts: its own and its embeds'.
    fn find_parts(
        &self,
        kept: &Entity<Prepared>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(Found, Vec<FoundPart>)> {
        let Some(query) = self.find_words() else {
            kept.update(cx, |kept, _| kept.found = None);
            return None;
        };
        let within = self.within();
        let input = self.find_input.as_ref().map(|input| &input.range);
        let hole = input
            .or(self.hole.as_ref().map(|hole| &hole.range))
            .cloned();
        let (blocks, found, stretches) = kept.update(cx, |kept, _| {
            let same = kept.found.as_ref().is_some_and(|found| {
                Rc::ptr_eq(&found.blocks, &kept.blocks)
                    && found.query == query.revision()
                    && found.within == within
                    && found.hole == hole
            });
            if !same {
                let shown = found::Shown {
                    blocks: &kept.blocks,
                    sources: &kept.source,
                    source: &self.source,
                    hole: hole.clone(),
                    input: self.find_input.as_ref(),
                };
                let matches = found::matches(&shown, within.clone(), &query);
                let mut parts = Vec::new();
                let mut rest = matches.as_slice();
                for (at, block) in kept.blocks.iter().enumerate() {
                    let Block::Embed(embed) = block else { continue };
                    let Some(start) = kept.source[at].as_ref().map(|s| s.range.start) else {
                        continue;
                    };
                    if !matches!(embed.shown, parse::Embedded::Note { .. })
                        || !(within.contains(&start) || start == within.start)
                        || hole.as_ref().is_some_and(|hole| in_hole(hole, start))
                    {
                        continue;
                    }
                    let (before, after) = rest.split_at(rest.partition_point(|m| m.block < at));
                    parts.push((Rc::new(Revised::new(before.to_vec())), Some((at, start))));
                    rest = after;
                }
                parts.push((Rc::new(Revised::new(rest.to_vec())), None));
                kept.found = Some(KeptFound {
                    blocks: kept.blocks.clone(),
                    query: query.revision(),
                    within,
                    hole,
                    found: Rc::new(Revised::new(matches)),
                    parts: Rc::new(parts),
                });
            }
            let found = kept.found.as_ref()?;
            Some((
                kept.blocks.clone(),
                found.found.clone(),
                found.parts.clone(),
            ))
        })?;
        let mut parts = Vec::new();
        for (at, (own, embed)) in stretches.iter().enumerate() {
            parts.push(FoundPart {
                id: child(&self.id, format!("found-{at}")),
                found: own.clone(),
                embed: None,
            });
            if let Some((block, anchor)) = *embed
                && let Block::Embed(embed) = &blocks[block]
                && let Some(mut reader) = self.embed_reader(kept, embed, None, cx)
            {
                let kept = reader.prepare(window, cx);
                let inner = reader.find_parts(&kept, window, cx);
                parts.extend(inner.into_iter().flat_map(|(_, parts)| parts).map(|part| {
                    let embed = Some(anchor);
                    FoundPart { embed, ..part }
                }));
            }
        }
        Some((found, parts))
    }

    /// The reader of an embed's words. It takes the host's acts on places, not on written words.
    fn embed_reader(
        &self,
        kept: &Entity<Prepared>,
        embed: &parse::Embed,
        given: Option<Rc<HashMap<ElementId, Marks>>>,
        cx: &mut App,
    ) -> Option<Self> {
        let parse::Embedded::Note {
            file, label, words, ..
        } = &embed.shown
        else {
            return None;
        };
        let id = child(&self.id, format!("embed-{}-{}", embed.control, file.id()));
        let kept = kept.update(cx, |kept, cx| {
            let kept = kept.embedded.entry(id.clone());
            kept.or_insert_with(|| cx.new(|_| Prepared::default()))
                .clone()
        });
        let mut words = Markdown::new(id, words.clone())
            .read_note()
            .document(file.clone())
            .entry(label.to_owned())
            .full_width();
        words.chain = self.chain.clone();
        words.on_note = self.on_note.clone();
        words.on_named = self.on_named.clone();
        words.destinations = self.destinations.clone();
        words.column = self.column.clone();
        words.find = self.find.clone();
        words.given = given;
        words.kept_in = Some(kept);
        words.spelling = self.spelling.is_some().then(Default::default);
        Some(words.when(self.mode == Mode::Tile, Markdown::in_tile))
    }

    /// The rows inside folded sections.
    fn hidden_rows(&self, rows: &[Row]) -> placed::Hidden {
        let hidden = self
            .heading_folds
            .iter()
            .flat_map(|folds| folds.hidden.iter());
        let ranges = hidden
            .filter(|(_, body)| !body.is_empty())
            .map(|(_, body)| rows::in_range(rows, body))
            .filter(|rows| !rows.is_empty());
        placed::Hidden(Rc::new(ranges.collect()))
    }

    /// The row and the inset where a jump lands.
    fn jump_target(
        &self,
        (rows, blocks): (&[Row], &[Block]),
        drawn: Range<usize>,
    ) -> Option<placed::Jump> {
        let want = self.landing.as_ref()?.wanted(self.note())?;
        let (row, below) = match &want {
            jump::Target::Excerpt(bytes) => {
                let row = rows.partition_point(|row| row.source.end <= bytes.start);
                if !drawn.contains(&row) || rows[row].source.start >= bytes.end {
                    return None;
                }
                (row, px(0.0))
            }
            jump::Target::Heading(heading) => drawn.clone().find_map(|at| {
                let mut below = px(0.0);
                for block in &blocks[rows[at].blocks.clone()] {
                    let key = match block {
                        Block::Gap(gap) => {
                            below += *gap;
                            continue;
                        }
                        Block::Heading(words) => LinkHeading::heading(words),
                        Block::Anchor(id) => LinkHeading::block(id),
                        _ => continue,
                    };
                    if key == *heading {
                        return Some((at, below));
                    }
                }
                None
            })?,
        };
        Some(placed::Jump {
            row,
            below,
            want,
            opening: false,
        })
    }
}

/// What each row's height depends on, besides the width and the type.
fn height_keys(
    rows: &[Row],
    blocks: &[Block],
    sources: &[Option<source::BlockSource>],
) -> Vec<u64> {
    let key = |row: &Row| {
        let mut key = std::hash::DefaultHasher::new();
        (row.quotes, row.blocks.end == blocks.len()).hash(&mut key);
        for at in row.blocks.clone() {
            std::mem::discriminant(&blocks[at]).hash(&mut key);
            sources[at]
                .as_ref()
                .map(|source| source.lines.len())
                .hash(&mut key);
            match &blocks[at] {
                Block::Gap(gap) => f32::from(*gap).to_bits().hash(&mut key),
                Block::Paragraph(p) => {
                    (&p.words.text, p.depth, p.fold.is_some()).hash(&mut key);
                    [p.after, p.size, p.words.line]
                        .map(|size| f32::from(size).to_bits())
                        .hash(&mut key);
                }
                Block::Section { title, first, .. } => (title, first).hash(&mut key),
                Block::Figures(figures, _) => {
                    figures.iter().for_each(|figure| figure.path.hash(&mut key));
                }
                Block::Table(table) => {
                    (table.columns, table.rolls.is_some(), table.implied).hash(&mut key);
                    let cells = table.rows.iter().flatten();
                    cells.for_each(|cell| cell.words.text.hash(&mut key));
                }
                Block::Fields(rows) => rows.hash(&mut key),
                Block::Embed(embed) => match &embed.shown {
                    parse::Embedded::Note { words, .. }
                    | parse::Embedded::Fault(words)
                    | parse::Embedded::Summary(words) => words.hash(&mut key),
                },
                _ => {}
            }
        }
        key.finish()
    };
    rows.iter().map(key).collect()
}

fn child(id: &ElementId, name: String) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), name.into())
}

impl RenderOnce for Markdown {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kept = self.prepare(window, cx);
        let parts = self.find_parts(&kept, window, cx);
        let (blocks, rows, source, width) = {
            let kept = kept.read(cx);
            let (blocks, rows) = (kept.blocks.clone(), kept.rows.clone());
            (blocks, rows, kept.source.clone(), kept.width)
        };
        let mut marks = None;
        if let (Some(find), Some((found, parts))) = (&self.find, parts) {
            let given = self.given.take().unwrap_or_else(|| {
                let reports = parts.iter().map(|part| {
                    let replace = self.replace.clone().filter(|_| part.embed.is_none());
                    let marks = find.report(&part.id, part.found.clone(), replace, window, cx);
                    (part.id.clone(), marks)
                });
                Rc::new(reports.collect())
            });
            let mut own = Marks {
                found,
                current: None,
                reveal: false,
                inner: None,
            };
            let mut from = 0;
            for part in &parts {
                if let Some(given) = given.get(&part.id)
                    && let Some(at) = given.current
                {
                    own.reveal = given.reveal;
                    own.inner = part.embed;
                    own.current = part.embed.is_none().then_some(from + at);
                }
                from += if part.embed.is_none() {
                    part.found.len()
                } else {
                    0
                };
            }
            self.given = Some(given);
            marks = Some(own);
        }
        // Find opens the fold that holds its match, for as long as the match is current.
        if let (Some(folds), Some(marks)) = (&mut self.heading_folds, &marks)
            && let Some(at) = marks
                .inner
                .or(marks.current.map(|at| marks.found[at].anchor))
            && folds.hides(at)
        {
            let drawn = self.start..self.end.unwrap_or(self.source.len());
            folds.hidden = folds
                .owner
                .read(|owner| hidden_sections(owner, &drawn, Some(at)));
        }
        let hidden = self.hidden_rows(&rows);
        let presses = (self.on_press_source.is_some()
            || !self.selection.is_empty()
            || marks.is_some()
            || self.spelling.is_some()
            || self.probe.is_some())
        .then(|| Rc::new(source::Presses::default()));
        if let Some(probe) = &self.probe {
            *probe.0.borrow_mut() = presses.clone();
        }
        let measure = self.measure.filter(|_| !self.wide_tables);
        let table_width = width.map(|width| width.min(measure.unwrap_or(width)));

        // An end at the source's end keeps the empty last line.
        let end_at = self.end.filter(|end| *end < self.source.len());
        let first = if self.start == 0 {
            0
        } else {
            rows::first_from(&rows, self.start)
        };
        let end = end_at
            .map_or(rows.len(), |end| rows::first_from(&rows, end))
            .max(first);
        let (start, hole) = (self.start, self.hole.take());
        let hole = hole.filter(|Hole { range, .. }| {
            let above = range.end < start || (!range.is_empty() && range.end <= start);
            let below = |end| range.start > end || (!range.is_empty() && range.start == end);
            !above && !end_at.is_some_and(below)
        });
        let mut jump = self.jump_target((&rows, &blocks), first..end);
        if let (Some(jump), Some(folds)) = (&mut jump, &self.heading_folds)
            && hidden.holds(jump.row)
        {
            (folds.on_open)(vec![rows[jump.row].source.start], window, cx);
            jump.opening = true;
        }
        let (on_press_source, selection) = (
            self.on_press_source.clone(),
            std::mem::take(&mut self.selection),
        );
        let draw = Rc::new(Draw {
            reveal_cell: marks
                .as_ref()
                .filter(|marks| marks.reveal)
                .and_then(|marks| {
                    let hit = marks.found.get(marks.current?)?;
                    match hit.place {
                        found::Place::Cell { row, position } => Some((hit.block, row, position)),
                        _ => None,
                    }
                }),
            spacing: match self.mode {
                Mode::Dense => px(3.0),
                Mode::Row { .. } | Mode::Tile => px(0.0),
                Mode::Reader | Mode::Compact | Mode::Card => LINE_GAP,
            },
            prose_measure: self.measure.filter(|_| self.wide_tables),
            table_width,
            reader: crate::roll_table::Reader::new(
                crate::state_context::Key::new("gpui_reader").with(format!("{:?}", self.id)),
                self.rolls.or(self.note()).map_or(
                    crate::roll_table::Document::HostWords,
                    crate::roll_table::Document::Note,
                ),
            ),
            kept: kept.clone(),
            presses: presses.clone(),
            blocks: blocks.clone(),
            rows: rows.clone(),
            source,
            doc: self,
        });
        let doc = &draw.doc;
        let hole_range = hole.as_ref().map(|hole| hole.range.clone());
        let hole = hole.map(|hole| draw.hole(hole, first..end, window, cx));
        let viewing = kept.read(cx).viewing.clone().filter(|viewing| {
            let shows = |(at, block): (usize, &Block)| {
                let covered = hole_range.as_ref().zip(draw.source[at].as_ref());
                matches!(block, Block::Figures(figures, _)
                    if figures.iter().any(|figure| figure.path == viewing.path))
                    && !covered.is_some_and(|(hole, block)| in_hole(hole, block.range.start))
            };
            viewing.has_focus(window, cx) && blocks.iter().enumerate().any(shows)
        });
        let width_kept = kept.clone();
        let placed = placed::PlacedRows {
            id: draw.part("rows"),
            draw: draw.clone(),
            heights: kept.read(cx).heights.clone(),
            drawn: first..end,
            hidden: hidden.clone(),
            hole,
            key: placed::MeasureKey {
                width,
                mode: doc.mode,
                table_width,
                prose_measure: draw.prose_measure,
                art: doc.ctx.as_ref().and_then(crate::art::generation),
                scale: window.scale_factor(),
                rem: window.rem_size(),
            },
            selection,
            marks,
            jump,
            focused: kept.update(cx, |kept, _| kept.focused.take()),
            on_width: Rc::new(move |width, window, cx| {
                let old = width_kept.read(cx).width;
                if old.is_none_or(|old| (old - width).abs() > px(0.5)) {
                    width_kept.update(cx, |kept, _| kept.width = Some(width));
                    super::refresh_next_frame(window);
                }
            }),
        };
        let block_at = |row: usize| rows.get(row).map_or(blocks.len(), |row| row.blocks.start);
        let mut document = v_flex()
            .child(select::document(
                kept.entity_id(),
                doc.file.clone(),
                doc.entry.clone(),
                kept.read(cx).copy.clone(),
                block_at(first)..block_at(end),
                hidden,
            ))
            .relative()
            .w_full()
            .when_some(measure, |document, measure| document.max_w(measure))
            .child(placed)
            .child(select::end());
        if let (Some(presses), Some(handler), None) = (presses, on_press_source, &viewing) {
            let reset = presses.clone();
            document = document
                .capture_any_mouse_down(move |_, _, _| reset.reset_control())
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    move |event, window, cx| match presses.source_at(event.position) {
                        source::Pressed::Words(at) => handler(Some(at), event, window, cx),
                        source::Pressed::Control => handler(None, event, window, cx),
                        source::Pressed::Field => {}
                    },
                );
        }
        if viewing.is_none() && kept.read(cx).viewing.is_some() {
            kept.update(cx, |kept, _| kept.viewing = None);
        }
        if let Some(viewing) = viewing {
            let opener = viewing.opener.clone();
            let close: super::OnAct = Rc::new(move |window, cx| {
                kept.update(cx, |kept, _| kept.viewing = None);
                window.focus(&opener, cx);
                window.refresh();
            });
            let id = draw.part("viewer");
            document = document.child(viewer::viewer(id, &viewing, close, window, cx));
        }
        document
    }
}

/// Where a jump to `heading` lands in a reader that draws the heading itself.
pub fn jump_here(
    landing: Landing,
    document: Option<Uuid>,
    heading: SharedString,
) -> impl IntoElement {
    let want = jump::Target::Heading(LinkHeading::heading(&heading));
    canvas(
        move |bounds: Bounds<Pixels>, window, cx| {
            let settled = landing.settled_so_far();
            landing.found(document, &want, bounds.top(), settled, window, cx);
        },
        |_, _, _, _| {},
    )
    .w_full()
    .h(px(0.0))
}

/// Add a section to the words of a document of sections. An overview has no heading.
pub fn push_section(words: &mut String, title: &str, body: &str) {
    if !words.is_empty() {
        words.push_str("\n\n");
    }
    if title != "Overview" {
        words.push_str("## ");
        for c in title.chars() {
            if c.is_ascii_punctuation() {
                words.push('\\');
            }
            words.push(c);
        }
        words.push_str("\n\n");
    }
    words.push_str(body);
}

pub(crate) fn task_name(done: bool, words: &str) -> String {
    short_name(if done { "Done task" } else { "Open task" }, words)
}

pub(crate) fn fold_name(words: &str) -> String {
    short_name("Callout", words.lines().next().unwrap_or_default())
}

pub(crate) fn section_fold_name(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default();
    short_name("Section", line.trim_start_matches('#'))
}

/// `state: words`, cut after a whole word.
fn short_name(state: &str, words: &str) -> String {
    const LONGEST: usize = 48;
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return state.to_owned();
    }
    let Some((cut, _)) = words.char_indices().nth(LONGEST) else {
        return format!("{state}: {words}");
    };
    let short = &words[..cut];
    let whole = if words[cut..].starts_with(' ') {
        None
    } else {
        short.rfind(' ')
    };
    format!("{state}: {}…", &short[..whole.unwrap_or(cut)])
}
