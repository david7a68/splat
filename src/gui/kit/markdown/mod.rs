//! A Markdown document as the Reader and the note editor draw it. Only rows near the view are built.
mod card;
mod draw;
mod follow;
pub(crate) mod found;
mod jump;
mod page;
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
pub(super) use draw::{dots, hash};
pub(crate) use jump::Excerpt;
pub use jump::{Landing, PaneJump};
pub(crate) use page::heading_type;
pub(crate) use parse::{Rules, relative_note};
pub(crate) use previews::{AtEnd, DrawnTask, Preview, PreviewContent, Previews, TaskEnd, Visual};
#[cfg(test)]
pub(crate) use roll::{ROLL_RESULT, TABLE};
#[cfg(test)]
pub(crate) use tests::*;
pub(crate) use tile::{ProseSize, TileProse};
#[cfg(test)]
pub(crate) use viewer::FULL_SIZE;
pub use viewer::{PictureForm, image_preview};
pub(crate) use viewer::{framed_error, framed_image, image_error, picture};

use super::find::{FindHandle, Found, Marks, Query, Replacer};
use super::{child, v_flex};
use crate::design::memo::{Revised, Revision};
use crate::gui::theme::{LINE_GAP, NOTE_MEASURE, READER_MEASURE};
use crate::lookup::card::Destination;
use crate::lookup::{ContentIndex, NoteFile};
pub use crate::markdown_view::LinkTarget;
use crate::roll_table::TableAct;
use crate::state_context::StateContext;
use draw::Draw;
use gpui::{
    AnyElement, App, AppContext, Bounds, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseDownEvent, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString,
    Styled, Window, canvas, prelude::*, px,
};
use parse::{Block, Control, Mode};
use rows::Row;
use splat_content_ui::note_draft::headings::LinkHeading;
use splat_content_ui::note_editor::Managed;
use splat_content_ui::note_editor::folds::{FoldOwner, NoteFolds};
use splat_content_ui::note_editor::history::Snapshot;
use splat_note_editor::table::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

type OnTaskPress = Rc<dyn Fn(TaskAct, &mut Window, &mut App)>;
pub(crate) type OnTable = Rc<dyn Fn(TableAct, &mut Window, &mut App)>;
type OnPressSource = Rc<dyn Fn(Option<usize>, &MouseDownEvent, &mut Window, &mut App)>;
type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnTarget = Rc<dyn Fn(&LinkTarget, &mut Window, &mut App)>;
pub type OnNote = Rc<dyn Fn(&Destination, &mut Window, &mut App)>;
pub(crate) type Resolve = Rc<dyn Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination>>;
pub(crate) type OnHeadingFold = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;
pub(crate) type OnOpenFolds = Rc<dyn Fn(Vec<usize>, &mut Window, &mut App)>;

pub(crate) const FOCUSED: &str = "Focus: ";

/// A press on a task box: the byte of its `[` and the state it was drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAct {
    pub at: usize,
    pub done: bool,
}

pub struct Host(pub StateContext);

impl gpui::Global for Host {}

pub(crate) fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<Host>().map(|host| host.0.clone())
}

pub fn link_index_of(cx: &App) -> Option<Arc<ContentIndex>> {
    host(cx)?.get(crate::requests::LINK_INDEX)
}

#[derive(IntoElement)]
pub struct Markdown {
    id: ElementId,
    source: SharedString,
    with: Options,
}

impl Deref for Markdown {
    type Target = Options;

    fn deref(&self) -> &Options {
        &self.with
    }
}

impl DerefMut for Markdown {
    fn deref_mut(&mut self) -> &mut Options {
        &mut self.with
    }
}

#[derive(Default)]
pub struct Options {
    mode: Mode,
    size: ProseSize,
    entries: bool,
    sections: Option<bool>,
    measure: Option<Pixels>,
    wide_tables: bool,
    fill_tables: bool,
    in_row: bool,
    dragged_by_host: bool,
    ends_flush: bool,
    keeps_ctrl: bool,
    still: bool,
    file: Option<NoteFile>,
    rolls: Option<Uuid>,
    on_target: Option<OnTarget>,
    on_note: Option<OnNote>,
    on_own_note: Option<OnLink>,
    on_named: Option<OnLink>,
    destinations: Option<Resolve>,
    on_press_source: Option<OnPressSource>,
    on_missing_link: Option<super::field::RepairLink>,
    on_task_press: Option<OnTaskPress>,
    task_hint: Option<&'static str>,
    on_table: Option<OnTable>,
    heading_folds: Option<HeadingFolds>,
    table_editor: Option<table::Editor>,
    spelling: Option<super::spelling::Marks>,
    hole: Option<Hole>,
    selection: Vec<(Range<usize>, super::field::SelectionEnds)>,
    start: usize,
    end: Option<usize>,
    writing: Option<usize>,
    fresh: bool,
    view: View,
    probe: Option<SourceProbe>,
    column: Option<ScrollHandle>,
    landing: Option<Landing>,
    entry: Option<SharedString>,
    rules: Option<Rules>,
    roll_source: Option<(Arc<str>, Option<usize>)>,
    roll_occurrence: Option<crate::rolls::Occurrence>,
    managed: Option<Managed>,
    find: Option<FindHandle>,
    find_input: Option<found::Input>,
    passage: Option<Range<usize>>,
    replace: Option<Replacer>,
    /// The notes around this embed's words, the outermost first; this note too once prepared.
    chain: Vec<Uuid>,
    /// An embed's state, which its parent's reader keeps.
    kept_in: Option<Entity<Prepared>>,
    /// An embed's Find marks, which the outermost reader reported.
    given: Option<Rc<HashMap<ElementId, Marks>>>,
    ctx: Option<StateContext>,
}

#[derive(Default)]
pub(super) enum View {
    #[default]
    Reader,
    Note,
    Literal,
    Formatted(Visual),
}

impl View {
    fn source(&self) -> parse::Source {
        match self {
            Self::Reader => parse::Source::Tracked,
            Self::Note => parse::Source::Note,
            Self::Literal => parse::Source::Literal,
            Self::Formatted(_) => parse::Source::Visual,
        }
    }

    fn is_reader(&self) -> bool {
        matches!(self, Self::Reader | Self::Note)
    }
}

struct Hole {
    range: Range<usize>,
    element: AnyElement,
    nested: bool,
}

fn in_hole(range: &Range<usize>, at: usize) -> bool {
    range.contains(&at) || (range.is_empty() && at == range.start)
}

/// What the last layout answers about points and source bytes.
#[derive(Clone, Default)]
pub struct SourceProbe(
    Rc<RefCell<Option<Rc<source::Presses>>>>,
    Rc<RefCell<Option<Drawn>>>,
);

/// The page of the last layout, and the bytes that the text area showed in it.
type Drawn = (gpui::WeakEntity<Prepared>, Option<Range<usize>>);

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

    pub(crate) fn in_cell(
        &self,
        position: gpui::Point<Pixels>,
        open: Option<gpui::Bounds<Pixels>>,
    ) -> Option<gpui::Point<Pixels>> {
        self.ask(|presses| presses.in_cell(position, open))
    }

    pub(crate) fn cell_caret(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<(usize, gpui::Point<Pixels>)> {
        let (_, at, point) = self.ask(|presses| presses.cell_at(position))?;
        Some((at, point))
    }

    pub fn at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        self.ask(|presses| presses.source_at_point(position))
    }

    /// The place for the caret of an editor that opens at a point of a page without one.
    pub(crate) fn caret(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        self.ask(|presses| presses.caret_at(position))
    }

    /// Whether the click that ends now was on a control in the words, such as a link.
    pub(crate) fn took_press(&self) -> bool {
        self.ask(|presses| Some(presses.took_press())) == Some(true)
    }

    pub fn document_extent(&self) -> Option<(Pixels, Pixels)> {
        self.ask(source::Presses::document_extent)
    }

    pub(crate) fn rows_extent(&self) -> Option<(Pixels, Pixels)> {
        self.ask(source::Presses::rows_extent)
    }

    pub(crate) fn open_row(&self) -> Option<Range<Pixels>> {
        self.ask(source::Presses::open_row)
    }

    pub(crate) fn apart(&self, open: &Range<usize>) -> Option<Pixels> {
        self.ask(|presses| presses.apart(open))
    }

    pub fn row_top(&self, at: usize) -> Option<Pixels> {
        self.ask(|presses| presses.row_top(at))
    }

    pub fn point(&self, at: usize) -> Option<gpui::Point<Pixels>> {
        self.ask(|presses| presses.point_at_source(at))
    }

    pub fn row_beside(&self, edge: Pixels, down: bool, skip: Range<usize>) -> Option<DrawnRow> {
        self.ask(|presses| presses.row_beside(edge, down, skip))
    }

    /// Opens each callout that hides words of `range`. `true`: there was one.
    pub(crate) fn open_callouts(&self, range: &Range<usize>, cx: &mut App) -> bool {
        let Some((page, hole)) = self.1.borrow().clone() else {
            return false;
        };
        let opened = page.update(cx, |page, _| {
            let (finding, words) = match &page.key {
                Some(key) => (key.all_open, key.words.clone()),
                None => return false,
            };
            let blocks = page.blocks.iter().zip(page.source.iter());
            let closed = blocks.filter_map(|(block, source)| {
                let Block::Paragraph(line) = block else {
                    return None;
                };
                let (key, end) = line.fold.as_ref()?.closed_callout()?;
                let title = &source.as_ref()?.range;
                let written = hole.as_ref().is_some_and(|hole| in_hole(hole, title.start));
                let hides = title.end < range.end && range.start < end;
                // A callout can have a title and no more words.
                let word = |c: char| c != '>' && !c.is_whitespace();
                let hides = hides && words.get(title.end..end)?.contains(word);
                (hides && !written).then_some((key, (true, finding)))
            });
            let closed: Vec<_> = closed.collect();
            page.pressed.extend(closed.iter().copied());
            !closed.is_empty()
        });
        opened.unwrap_or(false)
    }
}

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
            with: Options {
                measure: Some(READER_MEASURE),
                ..Options::default()
            },
        }
    }

    pub(crate) fn spelling(mut self, marks: Option<super::spelling::Marks>) -> Self {
        self.spelling = marks;
        self
    }

    pub(crate) fn table_editor(mut self, editor: table::Editor) -> Self {
        self.table_editor = Some(editor);
        self
    }

    pub fn compact(mut self) -> Self {
        self.mode = Mode::Compact;
        self
    }

    pub(super) fn in_card(mut self) -> Self {
        self.mode = Mode::Card;
        self
    }

    pub fn fields(mut self) -> Self {
        self.mode = Mode::Dense;
        self
    }

    pub fn skills(mut self) -> Self {
        self.entries = true;
        self.fields()
    }

    pub(super) fn prose_width(mut self, width: Pixels) -> Self {
        self.measure = Some(width);
        self
    }

    /// The headings, their lines and the tables all have this one width.
    pub fn one_width(mut self, width: Pixels) -> Self {
        self.fill_tables = true;
        self.prose_width(width)
    }

    pub fn full_width(mut self) -> Self {
        self.measure = None;
        self
    }

    properties! {
        /// Tables take the parent's whole width while prose keeps its measure.
        wide_tables,
        /// The list reveals the row. Its links take Tab and their own presses.
        in_row,
        /// A drag on the words moves what holds them, so it selects no words.
        dragged_by_host,
        /// The last words end at the foot, with no space below them.
        ends_flush,
        /// Draw from this byte on. The whole source still parses.
        start(usize),
        end(usize),
        /// The host's own handlers read Ctrl, as a pin does to make a new tab.
        keeps_ctrl,
        /// The empty line that the next words go on.
        writing(usize),
        /// The open empty line stands as the line of words that it becomes.
        fresh,
        managed(Managed),
        entry(text),
        rules(Option<Rules>),
        replace(Replacer),
    }

    pub fn document(mut self, file: impl Into<Option<NoteFile>>) -> Self {
        self.file = file.into();
        self
    }

    fn note(&self) -> Option<Uuid> {
        self.file.as_ref().map(NoteFile::id)
    }

    pub fn rolls_of(mut self, id: impl Into<Option<Uuid>>) -> Self {
        self.rolls = id.into();
        self
    }

    event_handler!(on_note(&Destination));
    event_handler!(on_own_note(&str));
    event_handler!(on_named(&str));
    event_handler!(on_target(&LinkTarget));
    event_handler!(on_press_source(Option<usize>, &MouseDownEvent));
    event_handler!(on_task_press(TaskAct));
    event_handler!(on_missing_link(usize));

    pub(crate) fn on_table_rc(mut self, handler: Option<OnTable>) -> Self {
        self.on_table = handler;
        self
    }

    pub fn destinations(
        mut self,
        resolve: impl Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination> + 'static,
    ) -> Self {
        self.destinations = Some(Rc::new(resolve));
        self
    }

    /// Draw `element` in place of the rows that start in `range`. `nested`: draw its list mark one
    /// level deeper than the words have it.
    pub fn hole(mut self, range: Range<usize>, element: impl IntoElement, nested: bool) -> Self {
        self.hole = Some(Hole {
            range,
            element: element.into_any_element(),
            nested,
        });
        self
    }

    pub(super) fn selection(mut self, model: &splat_note_editor::NoteModel) -> Self {
        if let Some(whole) = model.selection() {
            for range in model.drawn_selection() {
                let ends = super::field::SelectionEnds::in_part(&whole.range(), &range);
                self.selection.push((range, ends));
            }
        }
        self
    }

    pub fn source_probe(mut self, probe: &SourceProbe) -> Self {
        self.probe = Some(probe.clone());
        self
    }

    pub(crate) fn read_note(mut self) -> Self {
        self.view = View::Note;
        self.prose_width(NOTE_MEASURE)
    }

    pub(super) fn still(mut self) -> Self {
        self.still = true;
        self
    }

    pub fn written(self) -> Self {
        self.written_with_tasks(None)
    }

    pub(crate) fn written_with_tasks(self, task_end: Option<TaskEnd>) -> Self {
        self.editor(View::Formatted(Visual {
            task_end,
            ..Default::default()
        }))
    }

    pub(super) fn editor(mut self, mut view: View) -> Self {
        if let View::Formatted(visual) = &mut view {
            self.on_note = visual.on_destination.take();
        }
        self.view = view;
        self
    }

    pub fn sections(mut self, at_top: bool) -> Self {
        self.sections = Some(at_top);
        self
    }

    pub(crate) fn heading_folds(mut self, folds: HeadingFolds) -> Self {
        self.heading_folds = Some(folds);
        self
    }

    /// A secondary save in the rule belongs to the action that printed it.
    pub(crate) fn roll_occurrence(mut self, occurrence: Option<crate::rolls::Occurrence>) -> Self {
        self.roll_occurrence = occurrence;
        self
    }

    pub(crate) fn roll_source(mut self, source: Arc<str>, roller: Option<usize>) -> Self {
        self.roll_source = Some((source, roller));
        self
    }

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

    pub fn find(mut self, find: &FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    pub(crate) fn find_input(mut self, input: Option<found::Input>) -> Self {
        self.find_input = input;
        self
    }

    /// Bytes that show the mark of a match for a moment, because the DM came here for them.
    pub(crate) fn passage(mut self, bytes: Option<Range<usize>>) -> Self {
        self.passage = bytes;
        self
    }
}

#[derive(Clone)]
pub(crate) struct HeadingFolds {
    pub owner: FoldOwner,
    pub hidden: HiddenSections,
    pub on_press: OnHeadingFold,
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

#[derive(PartialEq)]
struct Key {
    words: SharedString,
    previews: Option<Previews>,
    mode: Mode,
    size: ProseSize,
    source: parse::Source,
    managed: bool,
    sections: Option<bool>,
    writing: Option<usize>,
    start: usize,
    fold_headings: bool,
    file: Option<NoteFile>,
    rules: Option<(Rules, Option<SharedString>)>,
    chain: Vec<Uuid>,
    index: Option<u64>,
    art: Option<u64>,
    pressed: HashMap<parse::FoldKey, (bool, bool)>,
    /// Find searches closed callouts too.
    all_open: bool,
}

#[derive(Default)]
struct Prepared {
    key: Option<Key>,
    /// A hash of the words.
    version: u64,
    blocks: Rc<Vec<Block>>,
    source: Rc<Vec<Option<source::BlockSource>>>,
    rows: Rc<Vec<Row>>,
    copy: Option<Rc<select::Document>>,
    heights: Rc<RefCell<placed::Heights>>,
    width: Option<Pixels>,
    tables: HashMap<usize, (Pixels, Rc<table::Laid>)>,
    /// The table with the open cell keeps its columns while the DM types.
    editing: Option<(Pixels, Rc<table::Laid>)>,
    focus: HashMap<(Control, &'static str), (u64, FocusHandle)>,
    focused: Option<Control>,
    /// A pressed task box, and the words it was drawn for. It acts when they are drawn again.
    ticked: Option<(SharedString, TaskAct)>,
    viewing: Option<viewer::Viewing>,
    copied_roll: Option<super::Copied<(u64, String)>>,
    /// The callouts that the DM opened or closed, and whether Find had words then.
    pressed: HashMap<parse::FoldKey, (bool, bool)>,
    found: Option<KeptFound>,
    embedded: HashMap<ElementId, Entity<Prepared>>,
}

/// The matches up to an embed, and the embed's block and first byte.
type Stretch = (Found, Option<(usize, usize)>);

struct KeptFound {
    query: Revision,
    within: Range<usize>,
    hole: Option<Range<usize>>,
    found: Found,
    parts: Rc<Vec<Stretch>>,
}

struct FoundPart {
    id: ElementId,
    found: Found,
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
        let index = link_index_of(cx);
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
        let prose = matches!(
            self.mode,
            Mode::Reader | Mode::Compact | Mode::Tile | Mode::TileEditor
        );
        if !prose {
            self.on_press_source = None;
        }
        let source = self.view.source();
        let previews = match &self.view {
            View::Formatted(Visual {
                previews: Some(items),
                ..
            }) => Some(items.clone()),
            _ => None,
        };
        let embeds = prose && !source.source_view() && self.file.is_some();
        let note = self.note();
        self.chain.extend(note);
        let all_open = self.find_words().is_some();
        kept.update(cx, |kept, _| {
            if kept.key.as_ref().is_some_and(|key| key.file != self.file) {
                kept.pressed.clear();
            }
            for (_, finding) in kept.pressed.values_mut() {
                *finding &= all_open;
            }
        });
        let key = Key {
            words: self.source.clone(),
            previews,
            mode: self.mode,
            size: self.size,
            source,
            managed: self.managed.is_some(),
            sections: self.sections,
            writing: self.writing,
            start: self.start,
            fold_headings: self.heading_folds.is_some(),
            file: self.file.clone(),
            rules: self.rules.map(|rules| (rules, self.entry.clone())),
            chain: self.chain.clone(),
            index: index.as_ref().map(|index| index.generation()),
            art: self.ctx.as_ref().and_then(crate::art::generation),
            pressed: kept.read(cx).pressed.clone(),
            all_open,
        };
        if kept.read(cx).key.as_ref() == Some(&key) {
            return kept;
        }
        let art = |url: &str| crate::art::link_art(self.ctx.as_ref()?, url);
        let prepared = parse::prepare(
            &self.source,
            &parse::Inputs {
                mode: self.mode,
                size: self.size,
                index: index.as_deref(),
                from: self.file.as_ref(),
                art: Some(&art),
                managed: self.managed,
                sections: self.sections,
                source,
                start: self.start,
                // Find opens each callout, until the DM presses it.
                pressed: Some(&|fold| {
                    let (open, finding) = key.pressed.get(&fold)?;
                    (*finding == all_open).then_some(*open)
                }),
                all_open,
                fold_headings: key.fold_headings,
                embeds: embeds.then_some(self.chain.as_slice()),
                previews: key.previews.as_ref(),
                writing: self.writing,
                rules: self.rules,
                entry: self.entry.as_deref().unwrap_or_default(),
            },
        );
        let selectable = self.view.is_reader() && self.mode != Mode::Card && !self.dragged_by_host;
        kept.update(cx, |kept, _| {
            let heights = height_keys(&prepared.rows, &prepared.blocks, &prepared.source);
            kept.heights.borrow_mut().carry(heights);
            kept.copy = selectable.then(|| {
                let (blocks, rows) = (&prepared.blocks, &prepared.rows);
                Rc::new(select::Document::new(blocks, rows, self.source.clone()))
            });
            kept.blocks = Rc::new(prepared.blocks);
            kept.source = Rc::new(prepared.source);
            kept.rows = Rc::new(prepared.rows);
            kept.tables.clear();
            kept.found = None;
            if let Some(old) = &kept.key
                && old.words != key.words
            {
                let moved = moved(old.words.as_bytes(), key.words.as_bytes());
                let focus = std::mem::take(&mut kept.focus).into_iter();
                let focus = focus.filter_map(|((at, kind), f)| Some(((moved(at)?, kind), f)));
                kept.focus = focus.collect();
                kept.focused = kept.focused.and_then(moved);
            }
            kept.version = draw::hash(&key.words);
            kept.key = Some(key);
        });
        kept
    }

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
                found.query == query.revision() && found.within == within && found.hole == hole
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
        words.keeps_ctrl = self.keeps_ctrl;
        words.destinations = self.destinations.clone();
        words.column = self.column.clone();
        words.find = self.find.clone();
        words.given = given;
        words.kept_in = Some(kept);
        words.size = self.size;
        let tile = self.mode == Mode::Tile;
        Some(words.when(tile, |words| words.in_tile(self.size)))
    }

    fn hidden_rows(&self, rows: &[Row]) -> placed::Hidden {
        let folds = self.heading_folds.iter();
        let ranges = folds
            .flat_map(|folds| folds.hidden.iter())
            .filter(|(_, body)| !body.is_empty())
            .map(|(_, body)| rows::in_range(rows, body))
            .filter(|rows| !rows.is_empty());
        placed::Hidden(Rc::new(ranges.collect()))
    }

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

fn height_keys(
    rows: &[Row],
    blocks: &[Block],
    sources: &[Option<source::BlockSource>],
) -> Vec<u64> {
    let key = |row: &Row| {
        let mut key = std::hash::DefaultHasher::new();
        (&row.quotes, row.titled, row.blocks.end == blocks.len()).hash(&mut key);
        for at in row.blocks.clone() {
            std::mem::discriminant(&blocks[at]).hash(&mut key);
            let lines = sources[at].as_ref().map(|source| source.lines.len());
            lines.hash(&mut key);
            match &blocks[at] {
                Block::Gap(space) | Block::Blank(space) => space.hash(&mut key),
                Block::Paragraph(p) => {
                    let words = p.lead.iter().chain([&p.words]);
                    words.for_each(|words| words.hash_height(&mut key));
                    (p.depth, p.fold.is_some(), p.code_block).hash(&mut key);
                    (p.before, p.after, p.size).hash(&mut key);
                }
                Block::Section { title, first, .. } => (title, first).hash(&mut key),
                Block::Figures(figures, _) => {
                    figures.iter().for_each(|figure| figure.path.hash(&mut key));
                }
                Block::Table(table) => {
                    let rolls = table.roll();
                    let rolls = rolls.map(|r| r.map(|r| (r.id, r.marker.per.warning())));
                    (table.columns, rolls, table.implied).hash(&mut key);
                    let cells = table.rows.iter().flatten();
                    cells.for_each(|cell| cell.words.hash_height(&mut key));
                }
                Block::Fields(rows) => rows.hash(&mut key),
                Block::Embed(embed) => match &embed.shown {
                    parse::Embedded::Note { words, .. } | parse::Embedded::Fault(words) => {
                        words.hash(&mut key)
                    }
                },
                _ => {}
            }
        }
        key.finish()
    };
    rows.iter().map(key).collect()
}

/// Where a byte is after a change. None in the change, or where the change can be on either side
/// of it: a key must not act on another control.
fn moved(old: &[u8], new: &[u8]) -> impl Fn(usize) -> Option<usize> + use<> {
    let same = |(a, b): &(&u8, &u8)| a == b;
    let before = old.iter().zip(new).take_while(same).count();
    let ends = old.iter().rev().zip(new.iter().rev());
    let after = ends.take_while(same).count();
    let (old, new) = (old.len(), new.len());
    let least = old.min(new);
    move |at| {
        let kept = at < before.min(least - after);
        let from_end = old - at;
        let end = (from_end <= after.min(least - before)).then(|| new - from_end);
        if kept { Some(at) } else { end }
    }
}

impl RenderOnce for Markdown {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reader = super::find::of_reader(window, cx).filter(|_| self.find.is_none());
        let lined = reader.as_ref().is_some_and(|(_, lined)| *lined);
        self.find = self.find.take().or(reader.map(|(find, _)| find));
        if let Some(find) = self.find.as_ref().filter(|_| self.replace.is_some()) {
            find.takes_changes(window, cx);
        }
        let kept = self.prepare(window, cx);
        // One paragraph in a line of labels is a part of the line, which has the matches.
        let blocks = kept.read(cx).blocks.clone();
        let own = blocks
            .iter()
            .enumerate()
            .find_map(|(at, block)| match block {
                Block::Paragraph(p) if lined => Some((at, &p.words.text)),
                _ => None,
            });
        let line = own.and_then(|(at, words)| super::find::label(words, at, window, cx));
        self.find = self.find.take().filter(|_| line.is_none());
        if let Some((words, act)) = kept.update(cx, |kept, _| kept.ticked.take())
            && let Some(on_task_press) = self.on_task_press.clone()
            && words == self.source
        {
            window.defer(cx, move |window, cx| on_task_press(act, window, cx));
        }
        let parts = self.find_parts(&kept, window, cx);
        let now = kept.read(cx);
        let (blocks, rows, width) = (now.blocks.clone(), now.rows.clone(), now.width);
        let (source, version) = (now.source.clone(), now.version);
        let mut marks = None;
        if let (Some(find), Some((found, parts))) = (self.find.clone(), parts) {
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
                let mine = part.embed.is_none();
                if let Some(given) = given.get(&part.id)
                    && let Some(at) = given.current
                {
                    (own.reveal, own.inner) = (given.reveal, part.embed);
                    own.current = mine.then_some(from + at);
                }
                from += if mine { part.found.len() } else { 0 };
            }
            self.given = Some(given);
            marks = Some(own);
        }
        // Find opens the fold that holds its match, for as long as the match is current.
        let drawn = self.start..self.end.unwrap_or(self.source.len());
        if let (Some(folds), Some(marks)) = (&mut self.heading_folds, &marks)
            && let Some(at) = marks
                .inner
                .or(marks.current.map(|at| marks.found[at].anchor))
            && folds.hides(at)
        {
            let owner = &folds.owner;
            folds.hidden = owner.read(|owner| hidden_sections(owner, &drawn, Some(at)));
        }
        let hidden = self.hidden_rows(&rows);
        let presses = (self.on_press_source.is_some()
            || !self.selection.is_empty()
            || self.passage.is_some()
            || marks.is_some()
            || line.is_some()
            || self.spelling.is_some()
            || self.probe.is_some())
        .then(|| Rc::new(source::Presses::default()));
        if let Some(probe) = &self.probe {
            *probe.0.borrow_mut() = presses.clone();
            let hole = self.hole.as_ref().map(|hole| hole.range.clone());
            *probe.1.borrow_mut() = Some((kept.downgrade(), hole));
        }
        let measure = self.measure.filter(|_| !self.wide_tables);
        let table_width = width.map(|width| width.min(measure.unwrap_or(width)));

        // An end at the source's end keeps the empty last line.
        let end_at = self.end.filter(|end| *end < self.source.len());
        let row_from = |at: usize| rows::first_from(&rows, at);
        let first = row_from(self.start);
        let end = end_at.map_or(rows.len(), row_from).max(first);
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
        let on_press_source = self.on_press_source.clone();
        let draw = Rc::new(Draw {
            reveal_cell: marks.as_ref().and_then(|marks| {
                let hit = marks.found.get(marks.current.filter(|_| marks.reveal)?)?;
                match hit.place {
                    found::Place::Cell { row, position } => Some((hit.block, row, position)),
                    _ => None,
                }
            }),
            spacing: line_gap(self.mode),
            prose_measure: self.measure.filter(|_| self.wide_tables),
            table_width,
            reader: crate::state_context::Key::new("gpui_reader")
                .with((format!("{:?}", self.id), self.rolls.or(self.note()))),
            kept: kept.clone(),
            version,
            presses: presses.clone(),
            blocks: blocks.clone(),
            rows: rows.clone(),
            source,
            doc: self,
            grounds: Default::default(),
        });
        let doc = &draw.doc;
        let art = doc.ctx.as_ref().and_then(crate::art::generation);
        let hole_range = hole.as_ref().map(|hole| hole.range.clone());
        let hole = hole.map(|hole| draw.hole(hole, first..end, window, cx));
        let figure = |viewing: &viewer::Viewing| {
            let mut sourced = blocks.iter().zip(draw.source.iter());
            sourced.find_map(|(block, source)| {
                let start = source.as_ref()?.range.start;
                let covered = hole_range.as_ref().is_some_and(|hole| in_hole(hole, start));
                let Block::Figures(figures, _) = block else {
                    return None;
                };
                let figure = figures.iter().find(|figure| figure.path == viewing.path)?;
                (!covered).then_some(figure.control)
            })
        };
        let viewing = kept.read(cx).viewing.clone();
        let viewing = viewing.filter(|viewing| viewing.has_focus(window, cx));
        let opener = viewing.as_ref().and_then(figure);
        let viewing = viewing.filter(|_| opener.is_some());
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
                size: doc.size,
                table_width,
                prose_measure: draw.prose_measure,
                art,
                scale: window.scale_factor(),
                rem: window.rem_size(),
            },
            marks,
            line,
            jump,
            focused: kept.update(cx, |kept, _| kept.focused.take()).or(opener),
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
        if viewing.is_none() {
            kept.update(cx, |kept, _| kept.viewing = None);
        }
        if let Some(viewing) = viewing {
            let focus = viewing.opener.clone();
            let close: super::OnAct = Rc::new(move |window, cx| {
                kept.update(cx, |kept, _| (kept.viewing, kept.focused) = (None, opener));
                window.focus(&focus, cx);
                window.refresh();
            });
            let id = draw.part("viewer");
            document = document.child(viewer::viewer(id, &viewing, close, window, cx));
        }
        document
    }
}

const fn line_gap(mode: Mode) -> Pixels {
    match mode {
        Mode::Dense => px(3.0),
        Mode::Tile => px(0.0),
        Mode::Reader | Mode::Compact | Mode::Card | Mode::TileEditor => LINE_GAP,
    }
}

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

pub fn push_section(words: &mut String, title: &str, body: &str) {
    if !words.is_empty() {
        words.push_str("\n\n");
    }
    if title != "Overview" {
        words.push_str("## ");
        let escape = |c: char| c.is_ascii_punctuation().then_some('\\');
        words.extend(title.chars().flat_map(|c| escape(c).into_iter().chain([c])));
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
    let whole = short.rfind(' ').filter(|_| !words[cut..].starts_with(' '));
    format!("{state}: {}…", &short[..whole.unwrap_or(cut)])
}
