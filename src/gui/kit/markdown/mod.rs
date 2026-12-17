//! The Reader's Markdown view: headings, paragraphs, emphasis, lists with each mark in its own
//! column, task boxes, block quotes, code, rules, tables (wide ones scroll sideways under a fixed
//! first column), roll tables, field rows, figures, and links: a note link to Lookup, a bold name
//! to Lookup, a web link to the browser, a dice link to whoever rolls.
//!
//! ```ignore
//! kit::Markdown::new(("entry", id), &entry.body)
//!     .document(NoteFile::of(&entry))  // its links resolve from this file
//!     .compact()                       // a side panel: `ProseCompact`
//!     .jump_in(&state.scroll)          // a typed jump to a heading scrolls this column
//! ```
//!
//! A pressed link with no handler of the caller's is left in the app's state context for the
//! frame logic: `markdown_view::take_note_link` (routed by `Splat::route`),
//! `markdown_view::take_lookup_link`, `rolls::take_ask`, `roll_table::take_roll`. The context is
//! the [`Host`] global, which `pages::reader::init` installs.
//!
//! What a document prepares (its parsed blocks and their rows, its tables' columns) is kept under
//! its element id and made again only when its words, its mode, its document, the link index, the
//! art or its width change: a quiet frame parses and measures nothing. The document places its
//! rows itself (`rows::Row`: the blocks of one segment of the note): it knows each row's height,
//! and builds only the rows near the visible part (`placed`).
use crate::gui::theme::TypeFace;
mod jump;
mod keys;
pub(crate) use keys::KeyReader;
mod parse;
#[cfg(test)]
pub(crate) use parse::ROLLS_MADE;
mod placed;
mod previews;
pub(crate) use previews::{Preview, PreviewContent, Previews, Visual};
mod rows;
#[cfg(test)]
pub(crate) use parse::PREPARES;
pub(crate) use parse::{heading_type, relative_note};
#[cfg(test)]
pub(crate) use placed::{
    CHECK_EVERY_ROW, FOUND, LAST_PLACED, PlacedReport, ROWS_MEASURED, ROWS_SUMMED, TINTED, VISITED,
};
mod card;
mod controls;
pub(crate) use card::{CardHits, card};
pub(crate) mod found;
pub(crate) use found::Match;
pub(crate) mod select;
mod words;
#[cfg(test)]
pub(crate) use words::{GLYPHS, LAYOUTS, MEASURES, ROOTS};
mod source;
pub(crate) mod table;
mod tile;
pub(crate) use tile::TileProse;
mod viewer;
#[cfg(test)]
pub(crate) use viewer::FULL_SIZE;
pub use viewer::image_preview;

use crate::gui::icons;
use crate::gui::kit::{flex_row, measure, v_flex, wrapping_row};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, L, LINE_GAP, M, MIN_TARGET, RADIUS_CONTROL,
    READER_MEASURE, S, Type, TypeExt, XL, XS, colors,
};
pub use crate::markdown_view::LinkTarget;
use crate::rolls::RollSource;
use crate::state_context::{Key, StateContext};
use controls::{Change, ControlId};
use gpui::{
    AnyElement, App, AppContext, Bounds, ElementId, Entity, FontStyle, FontWeight,
    InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, RenderOnce, ScrollHandle,
    SharedString, StatefulInteractiveElement, StrikethroughStyle, Styled, StyledImage, StyledText,
    TextRun, UnderlineStyle, Window, canvas, div, img, point, prelude::*, px,
};
pub(crate) use jump::Excerpt;
#[cfg(test)]
pub(crate) use jump::{Ended, State as JumpState};
pub use jump::{Landing, PaneJump};
pub use parse::SectionLook;
use parse::{Block, Control, Look, Mode, Paragraph, Words};
use rows::Row;
use splat_content_ui::note_editor::history::Snapshot;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

type OnTaskPress = Rc<dyn Fn(TaskAct, &mut Window, &mut App)>;
pub(crate) type OnTable = Rc<dyn Fn(crate::roll_table::TableAct, &mut Window, &mut App)>;

/// What a press on a task box does: the source byte of the box's `[` in the words the document
/// shows now, and the state the DM saw it in (so it acts to the other one). Made only by
/// `controls::Controls::task`, at the first preparation after the press, and only while the
/// box is the same item (`Controls::control`) in the same state it was painted in: a box whose
/// item is gone, or whose state changed after its paint, does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskAct {
    at: usize,
    done: bool,
}

impl TaskAct {
    /// The source byte of the box's `[`, in the words the document shows now.
    pub fn at(self) -> usize {
        self.at
    }

    /// The box was shown done when the DM pressed it.
    pub fn done(self) -> bool {
        self.done
    }
}
type OnPressSource = Rc<dyn Fn(Option<usize>, &gpui::MouseDownEvent, &mut Window, &mut App)>;
type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnTarget = Rc<dyn Fn(&LinkTarget, &mut Window, &mut App)>;
/// A host's act on a note link (`Markdown::on_note`): where the link goes, as the reader that
/// shows the link found it from its own note.
pub type OnNote = Rc<dyn Fn(&Destination, &mut Window, &mut App)>;

/// Where a press on a link goes: the host's handlers and the app's state context.
#[derive(Clone, Default)]
struct Follow {
    roll_source: Option<(RollSource, Option<usize>)>,
    on_link: Option<OnLink>,
    on_target: Option<OnTarget>,
    on_note: Option<OnNote>,
    on_own_note: Option<OnLink>,
    on_named: Option<OnLink>,
    ctx: Option<StateContext>,
}
/// Where a link goes, as its host finds it (`Markdown::destinations`): a link's card and its
/// press take that one value.
type Resolve = Rc<dyn Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination>>;
use crate::lookup::NoteFile;
use crate::lookup::card::Destination;

/// The app's state context (`SplatRoot::ctx`): where a reader finds its link index and the art,
/// and leaves a pressed link for the frame logic.
pub struct Host(pub StateContext);

impl gpui::Global for Host {}

/// The host's context, when the app installed one (a kit test may not).
fn host(cx: &App) -> Option<StateContext> {
    cx.try_global::<Host>().map(|host| host.0.clone())
}

/// The link index the app keeps for readers, from the app's context: where a page finds an
/// object link's destination (`lookup::card`) as it draws.
pub fn link_index_of(cx: &App) -> Option<Arc<crate::lookup::ContentIndex>> {
    link_index(&host(cx)?)
}

/// The link index the app keeps for readers (`requests::LINK_INDEX`), when a campaign is open.
fn link_index(ctx: &StateContext) -> Option<Arc<crate::lookup::ContentIndex>> {
    ctx.get(crate::requests::LINK_INDEX)
}

/// A Markdown document in the reader's voice.
#[derive(IntoElement)]
pub struct Markdown {
    id: ElementId,
    source: SharedString,
    mode: Mode,
    /// A Skills row: each link ends an entry and its target covers that entry.
    entries: bool,
    /// The document holds a note's or an entry's sections (`sections`).
    sections: Option<parse::Sections>,
    measure: Option<Pixels>,
    wide_tables: bool,
    /// A heading draws its rule (`unruled_headings` leaves it out).
    heading_rules: bool,
    /// The file the document is (`document`): its links resolve from it, and its note's id
    /// keeps its folds, its rolls and its headings' jump (`note`).
    file: Option<NoteFile>,
    /// The note whose roll tables these are, when links do not resolve from it (`rolls_of`).
    rolls: Option<uuid::Uuid>,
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
    /// The headings that fold, and where a press on a fold control goes (`heading_folds`).
    heading_folds: Option<HeadingFolds>,
    table_editor: Option<table::Editor>,
    spelling: Option<super::spelling::Marks>,
    hole: Option<Hole>,
    /// The source bytes shown selected on the drawn rows (`selection`), none empty.
    selection: Vec<Range<usize>>,
    /// Blocks whose source starts before this byte are not drawn (`start`).
    start: usize,
    /// Blocks whose source starts at or after this byte are not drawn (`end`).
    end: Option<usize>,
    view: View,
    probe: Option<SourceProbe>,
    jump: Option<ScrollHandle>,
    /// The pane's side of its typed jump to a heading (`lands`).
    landing: Option<Landing>,
    entry: Option<SharedString>,
    roll_source: Option<(RollSource, Option<usize>)>,
    /// The blocks the caller manages (`managed`).
    managed: Option<splat_content_ui::note_editor::Managed>,
    /// The find whose matches the document marks (`find`).
    find: Option<super::find::FindHandle>,
    /// The note editor's active input replaces the corresponding drawn words.
    find_input: Option<found::Input>,
    /// How the find's replace changes the document's words (`replace`).
    replace: Option<super::find::Replacer>,
    /// The notes shown around this document, the outermost first, when it is an embed's words
    /// (`Draw::embed`): its own embeds are found inside them (`lookup::embed::shown`).
    embedded_in: Rc<[uuid::Uuid]>,
    /// An embed's reader: its state, kept in its parent reader's (`Prepared::embedded`).
    kept_in: Option<Entity<Prepared>>,
    /// An embed's reader: its find marks, as its parent reported its matches (`FindParts`).
    given: Option<Rc<HashMap<ElementId, super::find::Marks>>>,
}

/// Both editor views keep source positions. Only the formatted view can
/// replace blocks with page previews.
pub(super) enum View {
    Reader,
    Note,
    Source,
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

/// What a drawn document answers outside a mouse event: the source byte at a point, as a press
/// there would give it (`Markdown::source_probe`). The document fills it each time it is laid out
/// with press handling; nothing more is done per frame than a press handler already costs.
#[derive(Clone, Default)]
pub struct SourceProbe(
    Rc<std::cell::RefCell<Option<Rc<source::Presses>>>>,
    /// The document's kept state, whose held control `let_go` lets go of.
    Rc<std::cell::RefCell<Option<gpui::WeakEntity<Prepared>>>>,
);

impl SourceProbe {
    pub(crate) fn context_link(
        &self,
        point: Option<gpui::Point<Pixels>>,
        window: &Window,
    ) -> Option<(usize, Bounds<Pixels>)> {
        self.0.borrow().as_ref()?.context_link(point, window)
    }

    pub(crate) fn cell(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<(splat_content_ui::note_editor::table::Cell, usize)> {
        let (cell, at, _) = self.0.borrow().as_ref()?.cell_at(position)?;
        Some((cell, at))
    }

    /// A divider hits the row even though it misses the cells on either side.
    pub(crate) fn on_cell_row(&self, position: gpui::Point<Pixels>) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|presses| presses.on_cell_row(position))
    }

    /// The same cell hit as a click, with the text position for a drop.
    pub(crate) fn cell_caret(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<(usize, gpui::Point<Pixels>)> {
        let (_, at, point) = self.0.borrow().as_ref()?.cell_at(position)?;
        Some((at, point))
    }
    /// The caller's press ended without its release (a load, the window stopped being the active
    /// one, the keyboard left during a drag): the control held under it lets go, so the release
    /// that may still come does nothing (`release`).
    pub fn let_go(&self, cx: &mut App) {
        let kept = self.1.borrow().as_ref().and_then(gpui::WeakEntity::upgrade);
        if let Some(kept) = kept
            && kept.read(cx).held.is_some()
        {
            kept.update(cx, |kept, _| kept.held = None);
        }
    }

    /// The source byte at `position` in window coordinates, from the last layout, as a press
    /// there gives it (a control under the point does not stop it). A point in a row the layout
    /// did not build (one far from the view) gives `None`.
    pub fn at(&self, position: gpui::Point<Pixels>) -> Option<usize> {
        let presses = self.0.borrow().clone()?;
        presses.source_at_point(position, false).map(|at| at.0)
    }

    /// Whether the last layout placed the rows where the next one will: their heights were
    /// complete for its width and none of the rows it built came out at another height. A frame
    /// that is not settled asks for the next one.
    pub fn settled(&self) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_none_or(|presses| presses.settled())
    }

    /// The document's top and bottom in window coordinates, from the last layout: all its rows'
    /// heights and the hole's, the rows it did not build too.
    pub fn document_extent(&self) -> Option<(Pixels, Pixels)> {
        let presses = self.0.borrow().clone()?;
        presses.document_extent()
    }

    /// Where the caret at source byte `at` of drawn words is, from the last layout (window
    /// coordinates, the top of its line).
    pub fn point(&self, at: usize) -> Option<gpui::Point<Pixels>> {
        let presses = self.0.borrow().clone()?;
        presses.point_at_source(source::SourceByte(at))
    }

    /// The drawn row next to `edge` (a y in window coordinates), below it with `down`, else
    /// above it, of the blocks outside `skip` (the open block's source bytes), from the last
    /// layout.
    pub fn row_beside(&self, edge: Pixels, down: bool, skip: Range<usize>) -> Option<DrawnRow> {
        let presses = self.0.borrow().clone()?;
        let skip = source::SourceByte(skip.start)..source::SourceByte(skip.end);
        presses.row_beside(edge, down, skip).map(DrawnRow::from)
    }

    /// The boxes the last layout's paint gives `range` of `source` (the document's words)
    /// selected (`Markdown::selection`), also used to mark a jump in drawn text.
    pub(crate) fn tint(
        &self,
        source: &str,
        range: Range<usize>,
        window: &Window,
    ) -> Vec<gpui::Bounds<Pixels>> {
        let Some(presses) = self.0.borrow().clone() else {
            return Vec::new();
        };
        presses.tint(source, &range, &placed::space_width(window))
    }

    /// Every caret place of the drawn words in the last layout (`source::CaretRow`), for tests.
    #[cfg(test)]
    pub(crate) fn carets(&self) -> Vec<source::CaretRow> {
        self.0
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |presses| presses.carets())
    }

    /// Every list item's drawn mark in the last layout, with its line's start, for tests.
    #[cfg(test)]
    pub(crate) fn marks(&self) -> Vec<(gpui::Bounds<Pixels>, usize)> {
        self.0.borrow().as_ref().map_or_else(Vec::new, |presses| {
            presses
                .marks()
                .into_iter()
                .map(|(bounds, at)| (bounds, at.0))
                .collect()
        })
    }

    /// A cross-block selection covers whole table rows. Vertical navigation also
    /// needs the individual caret positions inside those rows.
    pub fn rows(&self, stops: RowStops) -> Vec<DrawnRow> {
        let Some(presses) = self.0.borrow().clone() else {
            return Vec::new();
        };
        presses
            .rows(stops)
            .into_iter()
            .map(DrawnRow::from)
            .collect()
    }
}

#[derive(Clone, Copy)]
pub enum RowStops {
    Selection,
    Navigation,
}

/// One row of the drawn document (rule V: a vertical move goes to the next row of the one
/// sequence of rows): its top and bottom in window coordinates, and its caret stops left to
/// right, each a source byte and the x its caret is drawn at. A byte on a soft wrap is a stop of
/// the row it starts (a row that goes on after a wrap ends before it); a row with no words has
/// one stop, its source start; a byte the Reader
/// does not draw (a line's hidden blanks, a list item's mark) is no stop.
#[derive(Clone, Debug)]
pub struct DrawnRow {
    pub top: Pixels,
    pub bottom: Pixels,
    pub stops: Vec<(usize, Pixels)>,
}

impl std::convert::From<source::DrawnRow> for DrawnRow {
    fn from(row: source::DrawnRow) -> Self {
        Self {
            top: row.top,
            bottom: row.bottom,
            stops: row.stops.into_iter().map(|(at, x)| (at.0, x)).collect(),
        }
    }
}

/// What rows a drawn block gives to the document's one sequence of rows (rule V: a vertical
/// move goes to the next row of it). Total over the block kinds: a new kind does not compile
/// until it says.
enum BlockRows {
    /// The rows of its words' layout (`Presses::words`).
    Words,
    /// One row per source line, at the line's start, drawn as the look says (`Presses::lines`).
    SourceLines(source::Look),
    /// One row with ink, at the block's source start.
    OneRow,
    /// One row per table row (`Presses::row`).
    TableRows,
    /// No row of its own (spacing, a quote's frame, a heading's jump mark).
    None,
}

fn block_rows(block: &Block) -> BlockRows {
    match block {
        Block::Gap(_)
        | Block::QuoteStart
        | Block::QuoteEnd
        | Block::Heading(_)
        | Block::Anchor(_) => BlockRows::None,
        Block::Section { .. } => BlockRows::OneRow,
        Block::Hidden { comment: true } => BlockRows::OneRow,
        Block::Blank | Block::Hidden { comment: false } => {
            BlockRows::SourceLines(source::Look::Blank)
        }
        Block::Rule { .. } => BlockRows::SourceLines(source::Look::Whole),
        // A managed block is drawn as one line, however many lines its source has.
        Block::Figures(..) | Block::Managed(_) | Block::Embed(_) => BlockRows::OneRow,
        Block::Paragraph(_) => BlockRows::Words,
        Block::Table(_) | Block::Fields(_) => BlockRows::TableRows,
    }
}

/// `markdown(id, source)`: a Markdown document (see [`Markdown`]).
pub fn markdown(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Markdown {
    Markdown::new(id, source)
}

impl Markdown {
    /// Mark prose in a campaign note. Other Markdown, such as a rule book, stays unmarked.
    pub(crate) fn spelling(mut self, marks: super::spelling::Marks) -> Self {
        self.spelling = Some(marks);
        self
    }

    /// Enable table editing only in the note that owns the input.
    pub(crate) fn table_editor(mut self, editor: table::Editor) -> Self {
        self.table_editor = Some(editor);
        self
    }

    /// The Reader's prose at `READER_MEASURE`. Its type is `Prose`, or `ProseCompact` in a column
    /// narrower than `READER_MEASURE - 60`.
    ///
    /// Give it words the caller keeps: a `SharedString` (or an `Arc<str>`) made once per change
    /// of what they are made from, the same string on each frame until then. The document knows
    /// those for the same words by their address alone. Words made again on each frame cost a
    /// comparison of the whole text on each frame (`WORDS_COMPARED` counts them in tests).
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
            heading_folds: None,
            on_table: None,
            table_editor: None,
            spelling: None,
            hole: None,
            selection: Vec::new(),
            start: 0,
            end: None,
            view: View::Reader,
            managed: None,
            probe: None,
            jump: None,
            landing: None,
            entry: None,
            roll_source: None,
            find: None,
            find_input: None,
            replace: None,
            embedded_in: Rc::from([]),
            kept_in: None,
            given: None,
        }
    }

    /// `ProseCompact` type at any width, for a side panel.
    pub fn compact(mut self) -> Self {
        self.mode = Mode::Compact;
        self
    }

    /// A link card shows the complete text. Keep focus and all actions on the original link.
    pub(super) fn in_card(mut self) -> Self {
        self.mode = Mode::Card;
        self
    }

    /// Compact field rows in `Stat` type: a `Field`/`Value` table becomes
    /// field rows, headings are `StatLabel`, and code is not set apart.
    pub fn fields(mut self) -> Self {
        self.mode = Mode::Dense;
        self
    }

    /// A stat block's Skills row: field rows whose links are each one
    /// skill's bonus, their target covering the skill's name before them.
    pub fn skills(mut self) -> Self {
        self = self.fields();
        self.entries = true;
        self
    }

    /// A plan row's words: `Body` type on `XL` lines, marks kept in the
    /// line, no space after; `muted` for a done scene (its links keep their underline).
    pub fn row_words(mut self, muted: bool) -> Self {
        self.mode = Mode::Row { muted };
        self.measure = None;
        self
    }

    pub(super) fn prose_width(mut self, width: Pixels) -> Self {
        self.measure = Some(width);
        self
    }

    /// Fill the parent's width instead of keeping `READER_MEASURE`.
    pub fn full_width(mut self) -> Self {
        self.measure = None;
        self
    }

    /// Let tables take the parent's whole width while prose keeps its measure: a table wider than the measure scrolls only when the pane is too
    /// narrow for it.
    pub fn wide_tables(mut self) -> Self {
        self.wide_tables = true;
        self
    }

    /// Notes and tiles separate headings by type and space. A thematic break keeps its
    /// rule, and the heading keeps its room.
    pub(super) fn unruled_headings(mut self) -> Self {
        self.heading_rules = false;
        self
    }

    /// The file of the note or entry this document is, so its links resolve from it (a heading
    /// link stays in this file, a relative name starts at its folder) and a followed note link
    /// says where it came from.
    pub fn document(mut self, file: impl Into<Option<NoteFile>>) -> Self {
        self.file = file.into();
        self
    }

    /// The id of the note this document is (`document`).
    fn note(&self) -> Option<uuid::Uuid> {
        self.file.as_ref().map(NoteFile::id)
    }

    /// The note whose roll tables these are, when it is not the `document` links resolve from
    /// (this session's note, whose links resolve from no note): its typed rolls and results
    /// are its own, so the next note in the same reader starts with none.
    pub fn rolls_of(mut self, id: impl Into<Option<uuid::Uuid>>) -> Self {
        self.rolls = id.into();
        self
    }

    event_handler!(
        /// A press on a note, web or Lookup link, with its target: a note link's destination
        /// (`splat-note:…`), a web link's URL, or a bold name's words. It replaces the reader's own
        /// routing of those links; a dice link still asks for its roll.
        on_link(&str)
    );

    event_handler!(
        /// A press on a note link, with where it goes (`Destination`), as this reader found it
        /// from the note its words are (`document`; for an embed's words, the embedded note):
        /// the host opens that, and never resolves the link's words against a note of its own.
        /// Every other link keeps the reader's own routing: a web link opens the browser, a bold
        /// name goes to Lookup, a dice link asks for its roll. For a reader that follows its own
        /// note links (World's, the Library's).
        on_note(&Destination)
    );

    event_handler!(
        /// A press on a note link in the editor's own words, with the words between
        /// `[[` and `]]`: the host reads them from the note being written. An
        /// embed's reader never takes it (`Draw::embed`): there `on_note` decides, else the
        /// reader's own routing.
        on_own_note(&str)
    );

    /// A press under a table that the host acts on (`roll_table::TableAct`): `Add to roll
    /// tables` under a table that rolls with no marker, and `Add to Log` beside a roll's result.
    /// For a reader of a note the DM can change (World's and Lookup's of a World note).
    pub fn on_table(
        mut self,
        handler: impl Fn(crate::roll_table::TableAct, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_table = Some(Rc::new(handler));
        self
    }

    /// `on_table`, with a handler already shared (`NoteEditor::on_table`).
    pub(crate) fn on_table_rc(mut self, handler: Option<OnTable>) -> Self {
        self.on_table = handler;
        self
    }

    /// Where this reader's note links and bold names go, for a host that follows them by its
    /// own rule (the Library's, which tells two files of one id apart): the link's card shows
    /// that value. The default is the link index's (`ContentIndex::note_link`, `bold_name`),
    /// the value a press sends to Lookup.
    pub fn destinations(
        mut self,
        resolve: impl Fn(&LinkTarget, Option<&NoteFile>, &App) -> Option<Destination> + 'static,
    ) -> Self {
        self.destinations = Some(Rc::new(resolve));
        self
    }

    event_handler!(
        /// A press on a bold name, with its words. Like `on_note`, every other link keeps the
        /// reader's own routing. For a reader that acts on a named entry itself (the DM screen's
        /// entry tile pins it on Ctrl).
        on_named(&str)
    );

    event_handler!(
        /// A left press on this document reports the byte of the source (the string given to
        /// `Markdown::new`) nearest the pointer, on a character boundary; a press on one of its
        /// controls (a link, a task box, a Roll button, the hole) reports `None`, and a press in a
        /// field that keeps its own pointer (a typed roll) reports nothing.
        on_press_source(Option<usize>, &gpui::MouseDownEvent)
    );

    /// The rows whose source starts inside `range` are not drawn. `element` is drawn once in their
    /// place, as one row as wide as the document's column, at its left edge (inside a block
    /// quote: inside the quote).
    pub fn hole(mut self, range: Range<usize>, element: impl IntoElement) -> Self {
        self.hole = Some(Hole {
            range,
            element: element.into_any_element(),
        });
        self
    }

    /// Show source bytes `range` selected on the drawn rows, behind their words: each drawn
    /// character whose source is in it, a one-space cell at the end of each drawn line whose line
    /// break is in it (as the text area shows a selected line break), a list item's mark when it
    /// holds the line's start, and a figure, a managed block, a rule or a table row whole when it
    /// holds any of its bytes (a table by whole rows, not cells). A quote's bar is never tinted.
    /// The hole shows its own; only the rows built for the view are tinted, so a frame costs
    /// O(rows built), and nothing with none.
    pub fn selection(self, range: Option<Range<usize>>) -> Self {
        self.selections(range)
    }

    /// Show each of `ranges` selected, by the rule of `selection` (a selection the hole cuts in
    /// two: the parts on its two sides).
    pub fn selections(mut self, ranges: impl IntoIterator<Item = Range<usize>>) -> Self {
        self.selection = ranges
            .into_iter()
            .filter(|range| !range.is_empty())
            .collect();
        self
    }

    /// Draw the document from source byte `at` on: the blocks whose source starts before it are
    /// not drawn (a quote that holds drawn blocks still draws its bar). The parse, the link
    /// definitions and every source byte the Reader gives or takes stay the whole source's, and
    /// a moved start prepares nothing again (the note editor's window).
    pub fn start(mut self, at: usize) -> Self {
        self.start = at;
        self
    }

    /// Draw the document up to source byte `at`: the blocks whose source starts at or after it
    /// are not drawn, unless `at` is the source's end. As with `start`, the parse and every source byte stay the whole source's (a
    /// section tile's window, which ends before the next heading).
    pub fn end(mut self, at: usize) -> Self {
        self.end = Some(at);
        self
    }

    /// Fill `probe` at each layout, so the source byte at a point can be asked outside a mouse
    /// event (a note's vertical move). The document tracks its source
    /// bytes and the geometry of the rows it builds.
    pub fn source_probe(mut self, probe: &SourceProbe) -> Self {
        self.probe = Some(probe.clone());
        self
    }

    /// Read a note with the line breaks the DM typed, the Reader's paragraph spacing,
    /// and the same unruled headings as the formatted editor.
    pub(crate) fn read_note(mut self) -> Self {
        self.view = View::Note;
        self.unruled_headings()
    }

    /// The note as it is written: each source line keeps its line.
    pub fn written(self) -> Self {
        self.editor(View::Source)
    }

    pub(super) fn editor(mut self, mut view: View) -> Self {
        if let View::Formatted(visual) = &mut view {
            self.on_note = visual.on_destination.take();
        }
        self.view = view;
        self
    }

    /// The blocks the caller manages (a world entry's Splat data): in written spacing each is
    /// one muted `Small` line, `⋯` and its name, whatever its length. Opening it in the note
    /// editor shows its source, so it is the one block whose opening moves the blocks below.
    pub fn managed(mut self, managed: splat_content_ui::note_editor::Managed) -> Self {
        self.managed = Some(managed);
        self
    }

    /// The words are a note's or an entry's sections, each under its H2 heading
    /// ([`push_section`]): each such heading draws as its readers' section headings do
    /// (`look`), and a typed jump to it lands at it. One document for all of them has one
    /// placement and one Tab order, so a note of many sections builds only the rows near the
    /// view. `at_top`: the document starts at its reader's top, so a first heading takes no room
    /// above it.
    pub fn sections(mut self, look: SectionLook, at_top: bool) -> Self {
        self.sections = Some(parse::Sections { look, at_top });
        self
    }

    /// The headings that fold in a note (`HeadingFolds`): each heading of the note's own words
    /// with words under it draws a fold control before its title, and the rows of a section
    /// the caller hides take no room. The blocks, the controls, the find and the jumps keep the
    /// whole note: a fold only hides rows. The hidden sections are compared by their revision.
    pub(crate) fn heading_folds(mut self, folds: HeadingFolds) -> Self {
        self.heading_folds = Some(folds);
        self
    }

    event_handler!(
        /// A press and release on a list item's task box (or Enter or Space on it) reports what it
        /// does (`TaskAct`), and does nothing else. It is reported at the next draw, against the
        /// words the document shows then: a box that is gone or changed reports nothing.
        on_task_press(TaskAct)
    );

    event_handler!(
        /// Open the editor's note picker over the link at this source byte.
        on_missing_link(usize)
    );

    event_handler!(
        /// A press on any link, with where it goes. It replaces the reader's own routing.
        on_target(&LinkTarget)
    );

    /// The name a dice link shows in the rail.
    pub fn entry(mut self, name: impl Into<SharedString>) -> Self {
        self.entry = Some(name.into());
        self
    }

    /// An entry's Markdown, numbers and tiles share one preview.
    pub(crate) fn roll_source(mut self, source: RollSource, roller: Option<usize>) -> Self {
        self.roll_source = Some((source, roller));
        self
    }

    /// The scroll column this document is in: a control that takes the keyboard by Tab comes
    /// into its view, and its links and figures are Tab stops.
    pub fn jump_in(mut self, handle: &ScrollHandle) -> Self {
        self.jump = Some(handle.clone());
        self
    }

    /// Show a passage in a read-only document. A heading jump still belongs
    /// to the pane when there is no passage for this visit.
    pub(crate) fn excerpt(self, excerpt: Option<&Excerpt>) -> Self {
        match excerpt {
            Some(excerpt) => excerpt.show(self),
            None => self,
        }
    }

    /// The pane this document is drawn in, by its side of the pane's typed jump to a heading
    /// (`jump::PaneJump`): only that pane's jump lands on this document's headings.
    pub fn lands(mut self, landing: &Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    /// How the find's replace (Ctrl+H) changes the words: the owner of the words makes each
    /// replace an edit of its own. Without it, the find bar shows no
    /// replace row for this document.
    pub fn replace(mut self, replace: super::find::Replacer) -> Self {
        self.replace = Some(replace);
        self
    }

    /// While `find`'s bar is open, mark the matches of its words in the drawn part of the words
    /// (`found::matches`: the words it shows), behind them as a selection is shown, the current one stronger; and
    /// bring the current one into the view of the column the document is in (`jump_in`). The
    /// documents of one text share one handle: the matches count over them in draw order.
    pub fn find(mut self, find: &super::find::FindHandle) -> Self {
        self.find = Some(find.clone());
        self
    }

    pub(crate) fn find_input(mut self, input: Option<found::Input>) -> Self {
        self.find_input = input;
        self
    }
}

/// A document's matches of the find's words (`Markdown::find`): made from its words of one
/// generation, for those find words and the part of the words drawn. They are made again when
/// any of the three changes, and dropped when the find's bar closes.
struct KeptFound {
    /// The version of the blocks the matches were found in: they are made again with the words
    /// or their context.
    blocks: Option<crate::design::memo::Revision>,
    /// The version of the find's words (`find::Query`).
    query: crate::design::memo::Revision,
    within: Range<usize>,
    /// The note editor's open block or cell (`found::Shown::hole`).
    hole: Option<Range<usize>>,
    found: super::find::Found,
    /// The document's own matches between its embeds (`FindParts`): one more than `embeds`.
    segments: Rc<Vec<super::find::Found>>,
    /// Each embed of a note drawn in the part searched: its block and its first source byte.
    embeds: Rc<Vec<(usize, usize)>>,
}

/// The words a document's blocks were made from, and how they were read: a change starts a new
/// generation of the words (`KeptWords`). A quiet frame compares it in O(1) while the caller keeps
/// its words in one string (the note editor does), else with one pass over the bytes: nothing is
/// hashed.
#[derive(PartialEq)]
struct WordsKey {
    words: PreparedWords,
    previews: Option<Previews>,
    mode: Mode,
    /// What the blocks keep of their source.
    source: parse::Source,
    repair: bool,
    managed: Option<usize>,
    entries: bool,
    sections: Option<parse::Sections>,
    /// Headings draw fold controls (`Markdown::heading_folds`).
    fold_headings: bool,
    /// The file the document's links resolve from.
    file: Option<NoteFile>,
    /// The notes shown around the document's embeds (`parse::Inputs::embeds`).
    embeds: Option<Rc<[uuid::Uuid]>>,
}

/// What a document's words are resolved against. A change makes the blocks again from the same
/// words, in the same generation (`WordsGeneration`): a press held on a link stays held.
#[derive(Clone, Copy, PartialEq)]
struct ContextKey {
    /// The link index's generation.
    index: Option<u64>,
    /// The art index's generation.
    art: Option<u64>,
}

mod generation {
    use super::{Change, WordsKey};

    /// Which preparation of a document's words its blocks are. Only `KeptWords::keep` makes
    /// one, and it makes a new one exactly when the words change: a new link index or art keeps
    /// it, so a press held across a reload still belongs to its release (`Held`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct WordsGeneration(u64);

    /// The words a document was prepared from, and their generation: one owner for both.
    pub(super) struct KeptWords {
        key: Option<WordsKey>,
        generation: WordsGeneration,
    }

    impl Default for KeptWords {
        fn default() -> Self {
            Self {
                key: None,
                generation: WordsGeneration(0),
            }
        }
    }

    impl KeptWords {
        pub fn generation(&self) -> WordsGeneration {
            self.generation
        }

        /// Keep `key`, comparing it with the kept one once (by address, else byte by byte),
        /// and say what changed: none when nothing did; else the change of the words, which is
        /// none when they are other words altogether (another document). Other words start a
        /// new generation. The string given is kept, so the next frame that gives the same
        /// string compares its address only.
        pub fn keep(&mut self, key: WordsKey) -> Option<Option<Change>> {
            if self.key.as_ref() == Some(&key) {
                self.key = Some(key);
                return None;
            }
            self.generation.0 += 1;
            let change = self
                .key
                .as_ref()
                .filter(|old| old.file == key.file && old.managed == key.managed)
                .map(|old| Change::between(&old.words.0, &key.words.0));
            self.key = Some(key);
            Some(change)
        }
    }
}
use generation::{KeptWords, WordsGeneration};

/// The words a document was prepared from, kept with its blocks. While they are kept no other
/// string can take their address, and a `SharedString` never changes: words at the same address
/// and of the same length are the same words. A `SharedString` holds short words in itself
/// (`SHORT_WORDS` bytes or fewer), so each clone of them has its own address: those are the same
/// words when their bytes are, at a cost that does not grow with any note. Other words elsewhere
/// are compared byte for byte, so a change is never missed.
struct PreparedWords(SharedString);

/// The longest words a `SharedString` holds in itself (its `SmolStr`'s inline size).
const SHORT_WORDS: usize = 23;

impl PreparedWords {
    /// They are the very string `other` is, or the same short words.
    fn identical(&self, other: &Self) -> bool {
        std::ptr::eq(self.0.as_ref(), other.0.as_ref())
            || (self.0.len() <= SHORT_WORDS && self.0.as_ref() == other.0.as_ref())
    }
}

impl PartialEq for PreparedWords {
    fn eq(&self, other: &Self) -> bool {
        if self.identical(other) {
            return true;
        }
        #[cfg(test)]
        WORDS_COMPARED.with(|count| count.set(count.get() + 1));
        self.0.as_ref() == other.0.as_ref()
    }
}

#[cfg(test)]
thread_local! {
    /// How many times a document compared its words byte for byte: words that are not the very
    /// string it kept (`PreparedWords`). A quiet frame of a caller that keeps its words compares
    /// none.
    pub(crate) static WORDS_COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The one held press on a control: the control (by its source byte, `parse::Control`), the
/// generation of the words it was pressed in, and where. Made only by `hold`, taken only by
/// `release`. The release is a mouse up on the control under the pointer, which keeps no state
/// of its own from the press: it acts when that control is the held one, so when a new index or
/// new art adds or takes away other controls (and their element ids move), the held one still
/// acts and no other does; when the held one is gone, nothing acts.
#[derive(Clone, Copy, Debug)]
struct Held {
    control: Control,
    generation: generation::WordsGeneration,
    origin: gpui::Point<Pixels>,
}

/// How far a press may move and still be a click on a control (a drag past it selects).
fn within_click(start: gpui::Point<Pixels>, end: gpui::Point<Pixels>) -> bool {
    let delta = end - start;
    delta.x.abs().max(delta.y.abs()) <= px(3.0)
}

/// A left press on `control`: the document holds it, with the words it was pressed in.
fn hold(kept: &Entity<Prepared>, control: Control, event: &gpui::MouseDownEvent, cx: &mut App) {
    kept.update(cx, |kept, _| {
        kept.held = Some(Held {
            control,
            generation: kept.words_from.generation(),
            origin: event.position,
        });
    });
}

/// Whether a left release over `control` acts: only when it ends the press held on this control
/// in this same generation of the words (a new link index between them does not count), within
/// the click distance of the press. The held press is gone after any release over a control.
fn release(
    kept: &Entity<Prepared>,
    control: Control,
    event: &gpui::MouseUpEvent,
    cx: &mut App,
) -> bool {
    kept.update(cx, |kept, _| {
        let held = kept.held.take();
        held.is_some_and(|held| {
            held.control == control
                && held.generation == kept.words_from.generation()
                && within_click(held.origin, event.position)
        })
    })
}

/// `element` holds a left press on `control` and acts by `act` at the left release that ends it
/// (`release`). The release is the element's mouse up, not its click: a click needs the press
/// kept under the element's id, and a new index or new art can give the control another id
/// between the press and the release.
fn holds_press<E: gpui::InteractiveElement>(
    element: E,
    kept: &Entity<Prepared>,
    control: Control,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let (down, up) = (kept.clone(), kept.clone());
    element
        .on_mouse_down(gpui::MouseButton::Left, move |event, _, cx| {
            hold(&down, control, event, cx);
        })
        .on_mouse_up(gpui::MouseButton::Left, move |event, window, cx| {
            if release(&up, control, event, cx) {
                act(window, cx);
            }
        })
}

/// Whether a click is not the mouse's (Enter or Space on a control that has the keyboard, or a
/// touch): a mouse click acts only through `holds_press`.
fn not_by_mouse(event: &gpui::ClickEvent) -> bool {
    !matches!(event, gpui::ClickEvent::Mouse(_))
}

/// `element` acts by `act` at the left release that ends its own held press (`holds_press`), or
/// at Enter or Space (`not_by_mouse`).
fn acts_at_release<E: gpui::StatefulInteractiveElement>(
    element: E,
    kept: &Entity<Prepared>,
    control: Control,
    act: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let act = Rc::new(act);
    let key = act.clone();
    holds_press(element, kept, control, move |window, cx| act(window, cx)).on_click(
        move |event, window, cx| {
            if not_by_mouse(event) {
                key(window, cx);
            }
        },
    )
}

/// The drawn rows that hold a Tab stop, kept with the stops they were found for: links and
/// figures (`jump_in`), task boxes (`on_task_press`).
type KeptTabRows = ((bool, bool), Rc<Vec<usize>>);

/// A link's hover words (a web or dice link's), its accessible name, and where it goes (a note
/// link's or a bold name's), made once with the blocks.
#[derive(Clone)]
struct KeptLink {
    tip: Option<SharedString>,
    name: SharedString,
    to: Option<Destination>,
}

/// The headings that fold in a note (`Markdown::heading_folds`): the sections this
/// view hides, a press of a fold control, and the bytes whose folds must open.
#[derive(Clone)]
pub(crate) struct HeadingFolds {
    pub owner: splat_content_ui::note_editor::folds::FoldOwner,
    /// The sections this view hides, in order, by their heading line's start and their words
    /// (bytes of the source; outermost only, apart).
    pub hidden: HiddenSections,
    pub on_press: OnHeadingFold,
    /// A jump's target in hidden rows: the folds that hold these bytes
    /// open after the frame.
    pub on_open: OnOpenFolds,
}

impl HeadingFolds {
    /// A Find reveal lasts only as long as this match is current. Keep the
    /// owner's folds intact and recompute the outermost hidden rows once.
    fn show_match(
        &mut self,
        at: usize,
        drawn: Range<usize>,
        kept: &Entity<Prepared>,
        cx: &mut App,
    ) {
        if !self.hides(at) {
            return;
        }
        let key = self.hidden.revision();
        if let Some((revision, anchor, hidden)) = &kept.read(cx).found_hidden
            && (*revision, *anchor) == (key, at)
        {
            self.hidden = hidden.clone();
            return;
        }
        self.hidden = self
            .owner
            .read(|folds| hidden_sections(folds, &drawn, Some(at)));
        kept.update(cx, |kept, _| {
            kept.found_hidden = Some((key, at, self.hidden.clone()))
        });
    }

    fn hides(&self, at: usize) -> bool {
        let after = self.hidden.partition_point(|(_, body)| body.start <= at);
        self.hidden[..after]
            .last()
            .is_some_and(|(_, body)| at < body.end)
    }

    /// A read-only note has one whole-document snapshot. Presses and matches
    /// already use the same bytes as its headings.
    pub(crate) fn reader(snapshot: Snapshot, hidden: HiddenSections) -> Self {
        let press = snapshot.clone();
        Self {
            owner: snapshot.folds.clone(),
            hidden,
            on_press: Rc::new(move |line, open, _, _| {
                press.folds.update(|folds| {
                    if folds.at() == Some(press.revision) {
                        if open {
                            folds.fold(&press, line);
                        } else {
                            folds.open(line);
                        }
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

/// The sections a view hides (`HeadingFolds::hidden`): each by its heading line's start
/// and its words, in order and apart.
pub(crate) type HiddenSections = Rc<crate::design::memo::Revised<Vec<(usize, Range<usize>)>>>;

/// The rows hidden in this view, leaving the path to a Find match open.
pub(crate) fn hidden_sections(
    folds: &splat_content_ui::note_editor::folds::NoteFolds,
    drawn: &Range<usize>,
    reveal: Option<usize>,
) -> HiddenSections {
    let ranges = folds
        .hidden_except(drawn, reveal)
        .into_iter()
        .map(|fold| (fold.line.start, fold.body.clone()))
        .collect();
    Rc::new(crate::design::memo::Revised::new(ranges))
}

/// A press on a heading's fold control: the start of the heading's line, and whether its
/// section was drawn open.
pub(crate) type OnHeadingFold = Rc<dyn Fn(usize, bool, &mut Window, &mut App)>;

/// Bytes of the words whose folds open (`HeadingFolds::on_open`).
pub(crate) type OnOpenFolds = Rc<dyn Fn(Vec<usize>, &mut Window, &mut App)>;

/// What a document keeps between frames.
#[derive(Default)]
struct Prepared {
    /// Hold GPUI's shaped lines from this reader's last whole-document check.
    #[cfg(test)]
    checked_text: std::cell::Cell<Vec<gpui::TextLayout>>,
    copy: Option<Rc<select::Document>>,
    copied_roll: Option<super::Copied<(ControlId, String)>>,
    /// The words the blocks were made from, and their generation.
    words_from: KeptWords,
    /// What the words were resolved against.
    context: Option<ContextKey>,
    blocks: Rc<Vec<Block>>,
    /// The version of `blocks`: a new one each time they are made (a find's kept matches are
    /// keyed by it, `KeptFound`).
    blocks_made: Option<crate::design::memo::Revision>,
    /// The version of the blocks made for a change of the words or their context, not for a
    /// callout's fold alone: the find's callouts are found again for a new one (`Folds::find`).
    words_made: Option<crate::design::memo::Revision>,
    source: Option<Rc<Vec<Option<source::BlockSource>>>>,
    /// The blocks by segment (`rows::Row`): the document places them (`placed`).
    rows: Rc<Vec<Row>>,
    /// Each row's height, for one measure key (`placed::Heights`).
    heights: Rc<std::cell::RefCell<placed::Heights>>,
    /// Each heading's row and how far below the row's top a typed jump to it lands, by its
    /// words in lower case: every one of equal ones, in order.
    headings:
        Rc<HashMap<splat_content_ui::note_draft::headings::LinkHeading, Vec<(usize, Pixels)>>>,
    /// The drawn rows that hold a Tab stop, for the stops the document has (its links and
    /// figures, its task boxes): made again with the rows.
    tab_rows: Option<KeptTabRows>,
    /// The control whose Tab stop has the keyboard, as the rows built in this frame found it:
    /// the next frame places its row and the stops beside it (`placed::TabRows::reach`).
    focused: Option<ControlId>,
    /// The controls of the blocks and what each keeps (its focus, its typed roll), carried
    /// through each new preparation (`controls::Controls::carry`).
    controls: controls::Controls,
    /// The document's width in the last layout: it chooses the prose type and the tables'
    /// columns.
    width: Option<Pixels>,
    /// Each table's columns and rows, for the width they were laid out at.
    tables: HashMap<usize, (Pixels, Rc<table::Laid>)>,
    /// Keep the active table's column widths across edits in the same space.
    editing: Option<(usize, Pixels, Rc<table::Laid>)>,
    /// Where each linked paragraph's links were laid out, for their targets.
    links: HashMap<Control, words::LinkBoxes>,
    /// The figure the DM opened full size, if any.
    viewing: Option<viewer::Viewing>,
    /// The control a held left press is on (`hold`, `release`).
    held: Option<Held>,
    /// A task box the DM pressed, as it was painted: the next draw acts on it, or drops it
    /// (`controls::Controls::task`).
    pressed: Option<controls::TaskPress>,
    /// Each link's hover words, accessible name and destination, by its paragraph and its
    /// place: a note link's are found in the link index, so they are kept with the blocks (made
    /// again with them, when the words, the document or the index change), not found on each
    /// frame.
    words: HashMap<Control, KeptLink>,
    /// Each linked paragraph's pressable links (their places and ranges) and their words, kept
    /// with the blocks: an unchanged redraw builds none of it again.
    targets: HashMap<Control, Rc<Targets>>,
    /// The matches of the find's words, while its bar is open (`KeptFound`).
    found: Option<KeptFound>,
    /// The foldable callouts held another way than written (`Folds`).
    folds: Folds,
    /// The rows the hidden sections take (`Markdown::heading_folds`), for the blocks and the
    /// hidden sections they were found for.
    hidden_rows: Option<(
        (
            Option<crate::design::memo::Revision>,
            crate::design::memo::Revision,
        ),
        placed::Hidden,
    )>,
    /// The current match's temporary opening, for this revision of hidden sections.
    found_hidden: Option<(crate::design::memo::Revision, usize, HiddenSections)>,
    /// The state of each embed's reader, by its element id (`Part::Embed`): owned here, so the
    /// embed's matches are found while it is not drawn, and dropped with the embed.
    embedded: HashMap<ElementId, Entity<Prepared>>,
}

/// The foldable callouts this reader holds another way than written, by their key
/// (`parse::FoldKey`: the callout's place among every foldable callout of the words, and its
/// title). The owner is this reader of this document (its keyed state, so the window's, never
/// the process's; `of` names the document, and other notes around it): another document starts
/// as written. The DM's press flips one (`flipped`); a find opens one the DM keeps closed while
/// the words it shows open match the find (`found`). An entry ends when its key is no longer in
/// the words, when the reader shows another document, or when the reader closes; a find's when
/// its bar closes or its words no longer match there. Nothing is written to the note.
#[derive(Default)]
struct Folds {
    /// The document and the notes shown around it (`Markdown::document`, the embed chain).
    of: Option<Rc<[uuid::Uuid]>>,
    flipped: HashSet<parse::FoldKey>,
    found: HashSet<parse::FoldKey>,
    /// Opened by the find, then closed by the DM: the find leaves it closed until its bar
    /// closes.
    shut: HashSet<parse::FoldKey>,
    /// The find's words and the words (and context) `found` was made for.
    found_for: Option<(
        crate::design::memo::Revision,
        Option<crate::design::memo::Revision>,
    )>,
    /// A press or the find changed a callout: the blocks are made again.
    changed: bool,
}

impl Folds {
    /// The reader shows `of`: a reader that showed another document forgets its callouts.
    fn of(&mut self, of: Option<Rc<[uuid::Uuid]>>) {
        if self.of != of {
            *self = Folds {
                of,
                ..Folds::default()
            };
        }
    }

    /// How the callout `key` is held: the one input of the parse (`parse::Inputs::folds`).
    fn held(&self, key: parse::FoldKey) -> parse::FoldState {
        parse::FoldState {
            flipped: self.flipped.contains(&key),
            found: self.found.contains(&key),
        }
    }

    /// After a new preparation: only the callouts the words still hold keep their state
    /// (`all`: every foldable callout of the words, also one a closed callout hides).
    fn kept(&mut self, all: &[parse::FoldKey]) {
        let all: HashSet<&parse::FoldKey> = all.iter().collect();
        self.flipped.retain(|key| all.contains(key));
        self.found.retain(|key| all.contains(key));
        self.shut.retain(|key| all.contains(key));
        self.changed = false;
    }

    /// The DM pressed the fold control of `key`, drawn open or closed (`open`): it shows the
    /// other way.
    fn press(&mut self, key: parse::FoldKey, open: bool) {
        if open && self.found.remove(&key) {
            // Opened by the find: closed again, and the find leaves it closed.
            self.shut.insert(key);
        } else if !self.flipped.remove(&key) {
            self.flipped.insert(key);
        }
        self.changed = true;
    }

    /// The callouts the find opens: each one the DM keeps closed whose body holds a match of
    /// `query` in the words a reader shows (`found::matches`: no comment, no link target, a
    /// match across a mark). `open` prepares the words with every callout open; it runs once
    /// for each change of the find's words or of the words (`made`), none while the bar is
    /// closed. True when that changed which are open.
    fn find(
        &mut self,
        query: Option<&super::find::Query>,
        made: Option<crate::design::memo::Revision>,
        within: Range<usize>,
        (source, open): (&str, impl FnOnce(&Folds) -> parse::PreparedBlocks),
    ) -> bool {
        let Some(query) = query else {
            self.found_for = None;
            self.shut.clear();
            let had = !self.found.is_empty();
            self.found.clear();
            self.changed |= had;
            return had;
        };
        let key = (query.revision(), made);
        if self.found_for == Some(key) {
            return false;
        }
        self.found_for = Some(key);
        let all = open(self);
        let shown = found::Shown {
            blocks: &all.blocks,
            sources: all.source.as_deref(),
            source,
            hole: None,
            input: None,
        };
        let anchors: Vec<usize> = found::matches(&shown, within, query)
            .into_iter()
            .map(|found| found.anchor)
            .collect();
        let found: HashSet<parse::FoldKey> = all
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(paragraph) => paragraph.fold.as_ref(),
                _ => None,
            })
            // Open here only because every callout is: the DM keeps it closed.
            .filter(|fold| fold.found)
            .filter(|fold| anchors.iter().any(|at| fold.body.contains(at)))
            .filter_map(|fold| match fold.key {
                parse::FoldOf::Callout(key) => Some(key),
                parse::FoldOf::Heading(_) => None,
            })
            .filter(|key| !self.shut.contains(key))
            .collect();
        if found == self.found {
            return false;
        }
        self.found = found;
        self.changed = true;
        true
    }
}

/// A linked paragraph's pressable links, as kept with its blocks.
struct Targets {
    /// Each pressable link's place among the paragraph's links.
    places: Vec<usize>,
    /// Their byte ranges, for the words to measure their boxes.
    ranges: Rc<Vec<std::ops::Range<usize>>>,
    /// Their words, trimmed: the harness's names and the ring's.
    words: Vec<SharedString>,
}

#[cfg(test)]
thread_local! {
    /// How many times a linked paragraph's link targets were built (a test reads it: an unchanged
    /// redraw builds none).
    pub(crate) static TARGET_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What `Markdown::prepare` made ready for a frame: the words' blocks are in `kept`.
struct Ready {
    ctx: Option<StateContext>,
    index: Option<Arc<crate::lookup::ContentIndex>>,
    kept: Entity<Prepared>,
    width: Option<Pixels>,
    mode: Mode,
    on_press_source: Option<OnPressSource>,
    find_words: Option<super::find::Query>,
    embeds: Option<Rc<[uuid::Uuid]>>,
    reader: crate::roll_table::Reader,
    /// The art's version (`art::generation`): a row's height depends on it.
    art: Option<u64>,
}

impl Markdown {
    fn kept(&self, window: &mut Window, cx: &mut App) -> Entity<Prepared> {
        // An embedded reader keeps its state in its parent so Find can
        // search it even when it is outside the viewport.
        match &self.kept_in {
            Some(kept) => kept.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |_, _| Prepared::default()),
        }
    }

    /// The words' blocks for this frame, made again only when the words, their context or a
    /// callout's fold changed, with the callouts the find opens: everything a draw reads, and
    /// all that a find of the document needs (`flat_found`), drawn or not.
    fn prepare(&self, window: &mut Window, cx: &mut App) -> Ready {
        let ctx = host(cx);
        let index = ctx.as_ref().and_then(link_index);
        let kept = self.kept(window, cx);
        let width = kept.read(cx).width;
        // The prose type follows the column's width unless the caller chose it.
        let mode = match self.mode {
            Mode::Reader
                if self.view.is_reader()
                    && width.is_some_and(|width| {
                        width.min(self.measure.unwrap_or(width)) < READER_MEASURE - px(60.0)
                    }) =>
            {
                Mode::Compact
            }
            mode => mode,
        };
        let prose = matches!(mode, Mode::Reader | Mode::Compact | Mode::Tile);
        let on_press_source = self.on_press_source.clone().filter(|_| prose);
        // The find's words, while its bar is open: the document marks their matches.
        let find_words = self.find.as_ref().and_then(super::find::FindHandle::query);
        let selectable = self.view.is_reader() && !matches!(mode, Mode::Row { .. } | Mode::Card);
        let track_source = selectable || on_press_source.is_some()
            || !self.selection.is_empty()
            || find_words.is_some()
            || self.on_task_press.is_some()
            || self.hole.is_some()
            // A probe answers source bytes at points (`source_probe`).
            || self.probe.is_some()
            // The start and the end are found by source ranges.
            || self.start > 0
            || self.end.is_some();
        let art = ctx.as_ref().and_then(crate::art::generation);
        let (parsed_source, previews) = match &self.view {
            View::Formatted(visual) => (
                parse::Source::Visual,
                visual.previews.clone().map(|items| {
                    items.with_input(
                        self.hole.as_ref().map(|hole| hole.range.start),
                        self.source.len(),
                    )
                }),
            ),
            View::Source => (parse::Source::Written, None),
            View::Literal => (parse::Source::Literal, None),
            View::Note => (parse::Source::Note, None),
            View::Reader if track_source => (parse::Source::Tracked, None),
            View::Reader => (parse::Source::Untracked, None),
        };
        // A note's reader draws the notes its paragraphs embed (`lookup::embed`), inside the
        // notes shown around it. A source view and compact rows leave embeds as links.
        let embeds: Option<Rc<[uuid::Uuid]>> = self
            .note()
            .filter(|_| prose && !parsed_source.source_view())
            .map(|document| self.embedded_in.iter().copied().chain([document]).collect());
        let fold_headings = self.heading_folds.is_some();
        let key = WordsKey {
            words: PreparedWords(self.source.clone()),
            previews: previews.clone(),
            mode,
            source: parsed_source,
            repair: self.on_missing_link.is_some(),
            managed: self.managed.map(|managed| managed as *const () as usize),
            entries: self.entries,
            sections: self.sections,
            fold_headings,
            file: self.file.clone(),
            embeds: embeds.clone(),
        };
        let context = ContextKey {
            index: index.as_ref().map(|index| index.generation()),
            art,
        };
        // The words are compared once, by `KeptWords::keep`, which keeps the string given.
        let words_changed = kept.update(cx, |kept, _| kept.words_from.keep(key));
        // The reader's roll tables keep their state in the state context.
        let reader = crate::roll_table::Reader::new(
            Key::new("gpui_reader").with(format!("{:?}", self.id)),
            self.rolls
                .or(self.note())
                .map_or(crate::roll_table::Document::HostWords, |id| {
                    crate::roll_table::Document::Note(id)
                }),
        );
        // The blocks made from the words: when the words, their context or a callout's fold
        // changed (`change`: what happened to the words, none for other words altogether).
        // The callouts' state is this document's, inside the notes shown around it.
        let fold_owner: Option<Rc<[uuid::Uuid]>> = embeds
            .clone()
            .or_else(|| self.note().map(|document| Rc::from([document])));
        kept.update(cx, |kept, _| kept.folds.of(fold_owner));
        // The words' blocks with each callout held as `folds` says: the drawn ones, or the
        // ones the find searches (`Folds::find`).
        let prepare_with = |folds: &dyn Fn(parse::FoldKey) -> parse::FoldState| {
            let art = |url: &str| ctx.as_ref().and_then(|ctx| crate::art::link_art(ctx, url));
            parse::prepare(
                &self.source,
                &parse::Inputs {
                    mode,
                    index: index.as_deref(),
                    from: self.file.as_ref(),
                    art: &art,
                    managed: self.managed,
                    sections: self.sections,
                    source: parsed_source,
                    folds,
                    fold_headings,
                    embeds: embeds.as_deref(),
                    previews: previews.as_ref(),
                },
            )
        };
        // `words`: the words or their context changed, not only a callout's fold.
        let make = |change: Option<Change>, words: bool, window: &mut Window, cx: &mut App| {
            let held = {
                let folds = &kept.read(cx).folds;
                (folds.flipped.clone(), folds.found.clone())
            };
            let mut prepared = prepare_with(&|key| parse::FoldState {
                flipped: held.0.contains(&key),
                found: held.1.contains(&key),
            });
            let all_folds = std::mem::take(&mut prepared.folds);
            if parsed_source != parse::Source::Literal {
                let repair = self.on_missing_link.is_some();
                short_links(&mut prepared.blocks, self.entries, repair, window);
                if repair {
                    for row in &mut prepared.rows {
                        row.stops.links |= prepared.blocks[row.blocks.clone()].iter().any(
                            |block| matches!(block, Block::Paragraph(p) if !p.links.is_empty()),
                        );
                    }
                }
            }
            let headings = headings(&prepared.rows, &prepared.blocks);
            kept.update(cx, |kept, _| {
                kept.controls.carry(
                    change.as_ref(),
                    &prepared.blocks,
                    &prepared.spans,
                    |moves| {
                        if let Some(ctx) = &ctx {
                            let table =
                                |(at, act): (usize, controls::Act)| reader.table(at, act.number());
                            crate::roll_table::carry_in(
                                ctx,
                                moves
                                    .into_iter()
                                    .map(|(from, to)| (table(from), to.map(table))),
                            );
                        }
                    },
                );
                let old = rows::Document {
                    rows: &kept.rows,
                    blocks: &kept.blocks,
                    sources: kept.source.as_deref().map(Vec::as_slice),
                };
                let new = rows::Document {
                    rows: &prepared.rows,
                    blocks: &prepared.blocks,
                    sources: prepared.source.as_deref(),
                };
                kept.heights
                    .borrow_mut()
                    .carry(prepared.rows.len(), |a, b| rows::same(old, a, new, b));
                kept.headings = Rc::new(headings);
                kept.tab_rows = None;
                kept.context = Some(context);
                kept.copy = selectable.then(|| {
                    Rc::new(select::Document::new(
                        &prepared.blocks,
                        &prepared.rows,
                        self.source.clone(),
                    ))
                });
                kept.blocks = Rc::new(prepared.blocks);
                kept.blocks_made = Some(crate::design::memo::Revised::new(()).revision());
                kept.source = prepared.source.map(Rc::new);
                kept.rows = Rc::new(prepared.rows);
                kept.tables.clear();
                kept.links.clear();
                kept.words.clear();
                kept.targets.clear();
                kept.folds.kept(&all_folds);
                if words || kept.words_made.is_none() {
                    kept.words_made = kept.blocks_made;
                }
                // An embed's reader's state goes with its embed (`Part::Embed`).
                let view = Arc::new(self.id.clone());
                let known = kept.controls.known();
                let live: HashSet<ElementId> = kept
                    .blocks
                    .iter()
                    .filter_map(|block| match block {
                        Block::Embed(embed) => match &embed.shown {
                            parse::Embedded::Note { file, .. } => {
                                let id = file.id();
                                let control = known.get(&embed.control)?.id;
                                Some(part_id(&view, Part::Embed(control, id)))
                            }
                            parse::Embedded::Fault(_) | parse::Embedded::Summary(_) => None,
                        },
                        _ => None,
                    })
                    .collect();
                kept.embedded.retain(|id, _| live.contains(id));
            });
        };
        let words_or_context = words_changed.is_some() || kept.read(cx).context != Some(context);
        if words_or_context || kept.read(cx).folds.changed {
            // A new context or a fold keeps the words: every control stays.
            make(
                words_changed.unwrap_or_else(|| Some(Change::none())),
                words_or_context,
                window,
                cx,
            );
        }
        // The find opens the callouts the DM keeps closed whose words it matches: once for its
        // words and these words, and then the blocks are made again with them open.
        // The part of the words drawn, which the find searches.
        let within = {
            let end = self.end.unwrap_or(self.source.len()).min(self.source.len());
            self.start.min(end)..end
        };
        let refold = kept.update(cx, |kept, _| {
            let made = kept.words_made;
            kept.folds.find(
                find_words.as_ref(),
                made,
                within.clone(),
                (&self.source, |folds: &Folds| {
                    prepare_with(&|key| parse::FoldState {
                        flipped: folds.flipped.contains(&key),
                        found: true,
                    })
                }),
            )
        });
        if refold {
            make(Some(Change::none()), false, window, cx);
        }
        Ready {
            ctx,
            index,
            kept,
            width,
            mode,
            on_press_source,
            find_words,
            embeds,
            reader,
            art,
        }
    }
}

/// The document's own matches, kept with its blocks (`KeptFound`): all of them, the ones
/// between its embeds, and the embeds (their blocks and first source bytes).
type OwnFound = (
    super::find::Found,
    Rc<Vec<super::find::Found>>,
    Rc<Vec<(usize, usize)>>,
);

/// One part of a document's find, in document order (`Markdown::find_parts`): its own matches
/// between two embeds, or an embed's (its reader's own parts, flattened). The find counts each
/// part as one document (`FindHandle::report`), so a match in an embed counts in its place,
/// drawn or not.
enum FindPart {
    Own {
        id: ElementId,
        found: super::find::Found,
        /// The number of the document's own matches before these.
        from: usize,
    },
    Embed {
        /// The embed's first source byte, which comes into view for a match in it.
        anchor: usize,
        segments: Vec<(ElementId, super::find::Found)>,
    },
}

impl Markdown {
    /// The rows the sections this view hides take (`HeadingFolds::hidden`), given to the
    /// heights: found again only for other blocks or other hidden sections, by two searches
    /// per section.
    fn hidden_rows(
        &self,
        kept: &Entity<Prepared>,
        rows: &Rc<Vec<Row>>,
        cx: &mut App,
    ) -> placed::Hidden {
        let Some(folds) = &self.heading_folds else {
            kept.read(cx)
                .heights
                .borrow_mut()
                .hide(placed::Hidden::default());
            return placed::Hidden::default();
        };
        let hidden = kept.update(cx, |kept, _| {
            let made = (kept.blocks_made, folds.hidden.revision());
            match &kept.hidden_rows {
                Some((key, hidden)) if *key == made => hidden.clone(),
                _ => {
                    let hidden = placed::Hidden {
                        ranges: Rc::new(
                            folds
                                .hidden
                                .iter()
                                .filter(|(_, body)| !body.is_empty())
                                .map(|(_, body)| rows::in_range(rows, body))
                                .filter(|rows| !rows.is_empty())
                                .collect(),
                        ),
                        end: rows::first_from(rows, self.end.unwrap_or(self.source.len())),
                    };
                    kept.hidden_rows = Some((made, hidden.clone()));
                    hidden
                }
            }
        });
        kept.read(cx).heights.borrow_mut().hide(hidden.clone());
        hidden
    }

    /// The document's own matches while the find's bar is open, made again only when its
    /// blocks, the find's words or the part drawn change (`KeptFound`).
    fn own_found(&self, ready: &Ready, cx: &mut App) -> Option<OwnFound> {
        let (Some(_), Some(words)) = (&self.find, &ready.find_words) else {
            if ready.kept.read(cx).found.is_some() {
                ready.kept.update(cx, |kept, _| kept.found = None);
            }
            return None;
        };
        let end = self.end.unwrap_or(self.source.len()).min(self.source.len());
        let within = self.start.min(end)..end;
        // The hole covers a whole table, or sometimes a trailing blank line,
        // while the text input holds just the open cell or the active block.
        let hole = self
            .find_input
            .as_ref()
            .map(|input| input.range.clone())
            .or_else(|| self.hole.as_ref().map(|hole| hole.range.clone()));
        Some(ready.kept.update(cx, |kept, _| match &kept.found {
            Some(found)
                if found.blocks == kept.blocks_made
                    && found.query == words.revision()
                    && found.within == within
                    && found.hole == hole =>
            {
                (
                    found.found.clone(),
                    found.segments.clone(),
                    found.embeds.clone(),
                )
            }
            _ => {
                let shown = found::Shown {
                    blocks: &kept.blocks,
                    sources: kept.source.as_deref().map(Vec::as_slice),
                    source: &self.source,
                    hole: hole.clone(),
                    input: self.find_input.as_ref(),
                };
                let matches = found::matches(&shown, within.clone(), words);
                let inside =
                    |at: usize| within.start <= at && at < within.end.max(within.start + 1);
                let embeds: Vec<(usize, usize)> = kept
                    .blocks
                    .iter()
                    .enumerate()
                    .filter_map(|(at, block)| match block {
                        Block::Embed(embed)
                            if matches!(embed.shown, parse::Embedded::Note { .. }) =>
                        {
                            let start = kept.source.as_ref()?.get(at)?.as_ref()?.range.start.0;
                            (inside(start)
                                && hole.as_ref().is_none_or(|hole| !in_hole(hole, start)))
                            .then_some((at, start))
                        }
                        _ => None,
                    })
                    .collect();
                let mut segments = Vec::with_capacity(embeds.len() + 1);
                let mut rest = matches.as_slice();
                for &(block, _) in &embeds {
                    let cut = rest.partition_point(|found| found.block < block);
                    segments.push(Rc::new(crate::design::memo::Revised::new(
                        rest[..cut].to_vec(),
                    )));
                    rest = &rest[cut..];
                }
                segments.push(Rc::new(crate::design::memo::Revised::new(rest.to_vec())));
                let found = Rc::new(crate::design::memo::Revised::new(matches.clone()));
                let (segments, embeds) = (Rc::new(segments), Rc::new(embeds));
                kept.found = Some(KeptFound {
                    blocks: kept.blocks_made,
                    query: words.revision(),
                    within,
                    hole,
                    found: found.clone(),
                    segments: segments.clone(),
                    embeds: embeds.clone(),
                });
                (found, segments, embeds)
            }
        }))
    }

    /// The parts of the document's find, in document order: its own matches between its
    /// embeds, and each embed's reader's parts, found whether the embed is drawn or not.
    fn find_parts(
        &self,
        ready: &Ready,
        (_, segments, embeds): &OwnFound,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<FindPart> {
        let view = Arc::new(self.id.clone());
        let blocks = ready.kept.read(cx).blocks.clone();
        let known = ready.kept.read(cx).controls.known();
        let mut parts = Vec::with_capacity(segments.len() + embeds.len());
        let mut from = 0;
        for (at, segment) in segments.iter().enumerate() {
            parts.push(FindPart::Own {
                id: ElementId::NamedChild(view.clone(), format!("found-{at}").into()),
                found: segment.clone(),
                from,
            });
            from += segment.len();
            let Some(&(block, anchor)) = embeds.get(at) else {
                continue;
            };
            let Some(Block::Embed(embed)) = blocks.get(block) else {
                continue;
            };
            let parse::Embedded::Note {
                file, label, words, ..
            } = &embed.shown
            else {
                continue;
            };
            let control = known
                .get(&embed.control)
                .map_or(ControlId::UNKNOWN, |known| known.id);
            let reader = embed_reader(
                (&view, &ready.kept),
                (control, file, label, words),
                ready.embeds.clone(),
                EmbedHost {
                    mode: ready.mode,
                    on_note: self.on_note.clone(),
                    on_named: self.on_named.clone(),
                    destinations: self.destinations.clone(),
                    column: self.jump.clone(),
                    find: self.find.clone(),
                    given: None,
                },
                cx,
            );
            parts.push(FindPart::Embed {
                anchor,
                segments: reader.flat_found(window, cx),
            });
        }
        parts
    }

    /// The document's find parts, flattened: what its parent reports for it.
    fn flat_found(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(ElementId, super::find::Found)> {
        let ready = self.prepare(window, cx);
        let Some(own) = self.own_found(&ready, cx) else {
            return Vec::new();
        };
        self.find_parts(&ready, &own, window, cx)
            .into_iter()
            .flat_map(|part| match part {
                FindPart::Own { id, found, .. } => vec![(id, found)],
                FindPart::Embed { segments, .. } => segments,
            })
            .collect()
    }
}

/// What an embed's reader takes from the reader around it.
struct EmbedHost {
    mode: Mode,
    on_note: Option<OnNote>,
    on_named: Option<OnLink>,
    destinations: Option<Resolve>,
    column: Option<gpui::ScrollHandle>,
    find: Option<super::find::FindHandle>,
    given: Option<Rc<HashMap<ElementId, super::find::Marks>>>,
}

/// The reader of an embed's words, the one maker for its draw (`Draw::embed`) and its find
/// (`Markdown::find_parts`): keyed by the embed and the note (`Part::Embed`), its state kept in
/// the parent's (`Prepared::embedded`), its links found from the embedded note, inside the
/// notes shown around it (`chain`). It takes the host's acts that take where a link goes, never
/// one that takes a link's words (`on_link`, `on_target`, `on_own_note`), which the host would
/// read from its own note.
fn embed_reader(
    (view, parent): (&Arc<ElementId>, &Entity<Prepared>),
    (control, file, label, words): (ControlId, &NoteFile, &str, &SharedString),
    chain: Option<Rc<[uuid::Uuid]>>,
    host: EmbedHost,
    cx: &mut App,
) -> Markdown {
    let element = part_id(view, Part::Embed(control, file.id()));
    let kept = parent.update(cx, |kept, cx| {
        kept.embedded
            .entry(element.clone())
            .or_insert_with(|| cx.new(|_| Prepared::default()))
            .clone()
    });
    // A roll in it is named by the embedded note.
    let mut words = Markdown::new(element, words.clone())
        .read_note()
        .document(file.clone())
        .entry(label.to_owned())
        .full_width();
    words.embedded_in = chain.unwrap_or_else(|| Rc::from([]));
    words.on_note = host.on_note;
    words.on_named = host.on_named;
    words.destinations = host.destinations;
    words.jump = host.column;
    words.find = host.find;
    words.given = host.given;
    words.kept_in = Some(kept);
    words.when(host.mode == Mode::Tile, Markdown::in_tile)
}

impl RenderOnce for Markdown {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ready = self.prepare(window, cx);
        // The note's id, for its headings' jump.
        let note = self.note();
        let own = self.own_found(&ready, cx);
        let parts = own
            .as_ref()
            .map(|own| self.find_parts(&ready, own, window, cx));
        let Ready {
            ctx,
            index: _,
            kept,
            width,
            mode,
            on_press_source,
            find_words: _,
            embeds,
            reader,
            art,
        } = ready;
        // A pressed task box acts against the words prepared now, after the frame it was
        // painted in: only while it is the same item, in the state it was painted in.
        if let Some(press) = kept.update(cx, |kept, _| kept.pressed.take()) {
            let act = kept.read(cx).controls.task(press, &kept.read(cx).blocks);
            if let (Some(act), Some(handler)) = (act, self.on_task_press.clone()) {
                window.defer(cx, move |window, cx| handler(act, window, cx));
            }
        }
        let editing = self.table_editor.as_ref().and_then(|editor| editor.active);
        if let Some((at, _, laid)) = &kept.read(cx).editing
            && editing.is_none_or(|cell| {
                laid.grid
                    .as_ref()
                    .is_none_or(|g| g.range.start != cell.table)
            })
        {
            let at = *at;
            kept.update(cx, |kept, _| {
                kept.editing = None;
                kept.tables.remove(&at);
            });
        }
        let blocks = kept.read(cx).blocks.clone();
        let rows = kept.read(cx).rows.clone();
        // The find's marks: each part reported in document order (the parent reported an
        // embed's reader's parts, `given`), the document's own merged, and where its current
        // match is when that is in an embed (`Marks::inner`).
        let (marks, given) = match (&self.find, own, parts) {
            (Some(find), Some((found, _, _)), Some(parts)) => {
                let given = match &self.given {
                    Some(given) => given.clone(),
                    None => {
                        let mut reported = HashMap::new();
                        for part in &parts {
                            // Only the document's own words take its replace: an embed's words
                            // are another note's.
                            let (segments, replace): (Vec<(&ElementId, &super::find::Found)>, _) =
                                match part {
                                    FindPart::Own { id, found, .. } => {
                                        (vec![(id, found)], self.replace.clone())
                                    }
                                    FindPart::Embed { segments, .. } => (
                                        segments.iter().map(|(id, found)| (id, found)).collect(),
                                        None,
                                    ),
                                };
                            for (id, found) in segments {
                                let marks =
                                    find.report(id, found.clone(), replace.clone(), window, cx);
                                reported.insert(id.clone(), marks);
                            }
                        }
                        Rc::new(reported)
                    }
                };
                let mut marks = super::find::Marks {
                    found,
                    current: None,
                    reveal: false,
                    inner: None,
                };
                for part in &parts {
                    match part {
                        FindPart::Own { id, from, .. } => {
                            if let Some(own) = given.get(id)
                                && let Some(current) = own.current
                            {
                                marks.current = Some(from + current);
                                marks.reveal = own.reveal;
                            }
                        }
                        FindPart::Embed { anchor, segments } => {
                            if let Some(inner) = segments.iter().find_map(|(id, _)| {
                                given.get(id).filter(|marks| marks.current.is_some())
                            }) {
                                marks.inner = Some(*anchor);
                                marks.reveal = inner.reveal;
                            }
                        }
                    }
                }
                (Some(marks), Some(given))
            }
            _ => (None, None),
        };
        if let Some(folds) = &mut self.heading_folds
            && let Some(marks) = &marks
            && let Some(anchor) = marks
                .inner
                .or_else(|| marks.current.map(|at| marks.found[at].anchor))
        {
            folds.show_match(
                anchor,
                self.start..self.end.unwrap_or(self.source.len()),
                &kept,
                cx,
            );
        }
        let hidden = self.hidden_rows(&kept, &rows, cx);
        // The drawn rows' geometry: for presses, and for a selection or matches to show on them.
        let presses = (on_press_source.is_some()
            || !self.selection.is_empty()
            || marks.is_some()
            || self.spelling.is_some()
            || self.probe.is_some())
        .then(|| Rc::new(source::Presses::default()));
        if let Some(probe) = &self.probe {
            *probe.0.borrow_mut() = presses.clone();
            *probe.1.borrow_mut() = Some(kept.downgrade());
        }
        // The width tables share: the whole document's in a wide reader, else the measure's.
        let table_width = width.map(|width| {
            if self.wide_tables {
                width
            } else {
                width.min(self.measure.unwrap_or(width))
            }
        });
        let written = !self.view.is_reader();
        let (on_embed, edit_embed) = match self.view {
            View::Formatted(visual) => (visual.on_embed, visual.edit_embed),
            _ => (None, None),
        };
        let draw = Rc::new(Draw {
            #[cfg(test)]
            checking_text: Default::default(),
            reveal_cell: marks.as_ref().and_then(|marks| {
                let hit = marks.found.get(marks.current?)?;
                match hit.place {
                    found::Place::Cell { row, position } if marks.reveal => {
                        Some((hit.block, row, position))
                    }
                    _ => None,
                }
            }),
            table_editor: self.table_editor,
            spelling: self.spelling,
            id: self.id.clone(),
            mode,
            written,
            on_embed,
            edit_embed,
            spacing: match mode {
                Mode::Dense => px(3.0),
                Mode::Row { .. } | Mode::Tile => px(0.0),
                Mode::Reader | Mode::Compact | Mode::Card => LINE_GAP,
            },
            prose_measure: if self.wide_tables { self.measure } else { None },
            heading_rules: self.heading_rules,
            table_width,
            file: self.file.clone(),
            follow: Follow {
                roll_source: self.roll_source.clone(),
                on_link: self.on_link.clone(),
                on_target: self.on_target.clone(),
                on_note: self.on_note.clone(),
                on_own_note: self.on_own_note.clone(),
                on_named: self.on_named.clone(),
                ctx: ctx.clone(),
            },
            on_missing_link: self.on_missing_link.clone(),
            on_task_press: self.on_task_press.clone(),
            on_heading_fold: self
                .heading_folds
                .as_ref()
                .map(|folds| (folds.hidden.clone(), folds.on_press.clone())),
            on_table: self.on_table.clone(),
            words: self.source.clone(),
            destinations: self.destinations.clone(),
            ctx: ctx.clone(),
            entry: self.entry.clone(),
            embeds,
            find: self.find.clone(),
            given,
            kept: kept.clone(),
            reader,
            known: kept.read(cx).controls.known(),
            column: self.jump.clone(),
            presses: presses.clone(),
            blocks: blocks.clone(),
            rows: rows.clone(),
            source: kept.read(cx).source.clone(),
        });
        // A hole wholly above the start or below the end is not drawn: nothing of it is shown.
        // An end at the source's end draws to the end: a row there (the empty last line) is the
        // last line of the window, which a caret takes.
        let end_at = self.end.filter(|end| *end < self.source.len());
        let outside = |range: &Range<usize>| {
            range.end < self.start
                || (!range.is_empty() && range.end <= self.start)
                || end_at.is_some_and(|end| {
                    range.start > end || (!range.is_empty() && range.start == end)
                })
        };
        let hole_shown = self.hole.filter(|hole| !outside(&hole.range));
        // The rows before the start and after the end are not drawn. A quote that holds drawn
        // rows still shows its bar: each row draws its own.
        let first = if self.start == 0 {
            0
        } else {
            rows::first_from(&rows, self.start)
        };
        let end = end_at
            .map_or(rows.len(), |end| rows::first_from(&rows, end))
            .max(first);
        // The rows the hole takes the place of, of those drawn.
        let (hole, hole_row) = match hole_shown {
            Some(hole) => {
                let covered = rows::in_range(&rows, &hole.range);
                // A note editor's seat that starts at a list item's words lies inside the item's
                // row, after the mark the row draws: the hole takes that row, and draws the mark.
                let item = covered.start.checked_sub(1).and_then(|row| {
                    draw.words_start_at(&rows[row], hole.range.start)
                        .map(|at| (row, at))
                });
                let active = draw
                    .table_editor
                    .as_ref()
                    .and_then(|editor| editor.active)
                    .and_then(|cell| {
                        let row = rows.get(covered.start)?;
                        row.blocks.clone().find_map(|at| {
                            let Block::Table(table) = &draw.blocks[at] else {
                                return None;
                            };
                            let laid = draw.laid_table(at, table, draw.table_width?, window, cx);
                            if laid.grid.as_ref()?.range.start != cell.table {
                                return None;
                            }
                            if let Some(width) = draw.table_width {
                                kept.update(cx, |kept, _| {
                                    kept.editing = Some((at, width, laid.clone()))
                                });
                            }
                            Some((at, table, laid, row.quotes))
                        })
                    });
                let (covered, element) = match item {
                    Some((row, at)) => (
                        row..covered.end.max(row + 1),
                        draw.open_item(at, hole.element, window, cx),
                    ),
                    None => (covered, hole.element),
                };
                let area = source::control(div().w_full().child(element), presses.as_ref())
                    .into_any_element();
                // A single heading keeps its own disclosure while its words are an
                // input. A selection spanning rows has a single, literal editor.
                let heading = (covered.len() == 1)
                    .then(|| &rows[covered.start])
                    .and_then(|row| {
                        row.blocks.clone().find_map(|at| {
                            let Block::Paragraph(p) = &draw.blocks[at] else {
                                return None;
                            };
                            let fold = p.fold.as_ref()?;
                            (fold.key == parse::FoldOf::Heading(hole.range.start))
                                .then_some((at, p, fold))
                        })
                    });
                let element = if let Some((at, table, laid, quotes)) = active {
                    quoted(draw.table(at, table, &laid, Some(area), window, cx), quotes)
                } else if let Some((at, p, fold)) = heading {
                    let heading =
                        draw.folding(at, (&p.words.text, p.words.line), fold, area, window, cx);
                    div()
                        .w_full()
                        .relative()
                        .when_some(draw.prose_measure, |row, measure| row.max_w(measure))
                        .child(heading)
                        .when(p.section_rule && draw.heading_rules, |row| {
                            row.child(section_rule())
                        })
                        .into_any_element()
                } else {
                    // A keystroke or reload can turn an ordinary table into a roll table.
                    if draw.table_width.is_some()
                        && let Some(editor) = &draw.table_editor
                        && let Some(cell) = editor.active
                    {
                        let act = editor.act.clone();
                        window.defer(cx, move |window, cx| {
                            act(cell, table::Action::Fallback, window, cx)
                        });
                    }
                    // A literal selection has one input. Keep its first line at
                    // the heading's edge when it starts on a heading.
                    if !covered.is_empty() && draw.heading_row(&rows[covered.start]) {
                        super::fold::title(area, None)
                    } else {
                        area
                    }
                };
                (
                    Some(hole.range),
                    Some(placed::HoleRow {
                        covered: covered.start.clamp(first, end)..covered.end.clamp(first, end),
                        element: element.into_any_element(),
                    }),
                )
            }
            None => (None, None),
        };
        // What a row's height depends on besides its blocks.
        let measure = placed::MeasureKey {
            width,
            mode,
            written,
            table_width,
            prose_measure: draw.prose_measure,
            art,
            scale: window.scale_factor(),
            rem: window.rem_size(),
        };
        // A typed jump to one of the drawn headings: its row's top comes from the heights, and
        // it is taken once they are complete (`placed::Jump`).
        let jump = self.landing.as_ref().and_then(|landing| {
            let want = landing.wanted(note)?;
            // The first heading, including a heading that just opened for
            // editing. A duplicate further down must not take its jump.
            let (row, below) = match &want {
                jump::Target::Excerpt(bytes) => {
                    // A list marker or a quote prefix may precede the first
                    // drawn word. Never land on the previous paragraph.
                    let row = rows.partition_point(|row| {
                        row.source.as_ref().is_some_and(|r| r.end <= bytes.start)
                    });
                    let source = rows.get(row)?.source.as_ref()?;
                    if !(first..end).contains(&row) || source.start >= bytes.end {
                        return None;
                    }
                    (row, px(0.))
                }
                jump::Target::Heading(heading) => *kept
                    .read(cx)
                    .headings
                    .get(heading)?
                    .iter()
                    .find(|(row, _)| {
                        #[cfg(test)]
                        HEADING_VISITS.with(|n| n.set(n.get() + 1));
                        *row >= first && *row < end
                    })?,
            };
            Some(placed::Jump {
                row,
                below,
                want,
                document: note,
                landing: landing.clone(),
                opening: false,
            })
        });
        // A jump to a row a fold hides: the folds around its target open, and it lands once
        // they did (until then it is not settled, so it stays asked).
        let jump = jump.map(|mut jump| {
            if hidden.holds(jump.row)
                && let Some(folds) = &self.heading_folds
            {
                let at = rows
                    .get(jump.row)
                    .and_then(|row| row.source.as_ref())
                    .map(|source| source.start);
                (folds.on_open)(at.into_iter().collect(), window, cx);
                jump.opening = true;
            }
            jump
        });
        // The drawn rows that hold a Tab stop, made once for the rows and the stops this
        // document has; and the row whose stop had the keyboard in the last frame.
        let linked = self.jump.is_some();
        let ticked = self.on_task_press.is_some();
        let tab_rows = kept.update(cx, |kept, _| match &kept.tab_rows {
            Some((stops, tab_rows)) if *stops == (linked, ticked) => tab_rows.clone(),
            _ => {
                let tab_rows = Rc::new(
                    rows.iter()
                        .enumerate()
                        .filter(|(_, row)| row.stops.any(linked, ticked))
                        .map(|(at, _)| at)
                        .collect::<Vec<_>>(),
                );
                kept.tab_rows = Some(((linked, ticked), tab_rows.clone()));
                tab_rows
            }
        });
        // The row of the control that had the keyboard, in these rows.
        let focused = kept.update(cx, |kept, _| {
            let control = kept.focused.take()?;
            Some(rows::row_of(&rows, kept.controls.block(control)?).0)
        });
        let measured = kept.clone();
        let placed = placed::PlacedRows {
            id: draw.part(Part::Rows),
            draw: draw.clone(),
            rows: rows.clone(),
            heights: kept.read(cx).heights.clone(),
            first,
            end,
            hole: hole_row,
            key: measure,
            presses: presses.clone(),
            selection: (!self.selection.is_empty())
                .then(|| (self.selection.clone(), self.source.clone())),
            found: marks.map(|marks| placed::Found {
                marks,
                find: self.find.clone().unwrap_or_default(),
                input: self.find_input,
            }),
            jump,
            tab_rows: placed::TabRows(tab_rows),
            focused,
            viewing: kept.read(cx).viewing.as_ref().and_then(|viewing| {
                Some(rows::row_of(&rows, kept.read(cx).controls.block(viewing.control)?).0)
            }),
            // The document's width, for the next frame's prose type, table columns and heights.
            landing: self.landing.clone().map(|landing| (landing, note)),
            width: Rc::new(move |width: Pixels, window: &mut Window, cx: &mut App| {
                let changed = measured
                    .read(cx)
                    .width
                    .is_none_or(|old| (old - width).abs() > px(0.5));
                if changed {
                    measured.update(cx, |kept, _| kept.width = Some(width));
                    crate::gui::kit::refresh_next_frame(window);
                }
            }),
        };
        // A key while a control's press is held lets go of it (Escape, or any other): its release
        // does nothing. So does a new press, before a control under it holds it again.
        let (keyed, pressed) = (kept.clone(), kept.clone());
        let block_at = |row: usize| {
            rows.get(row)
                .map_or(draw.blocks.len(), |row| row.blocks.start)
        };
        let mut document = crate::gui::kit::v_flex()
            .child(select::document(
                kept.entity_id(),
                self.file.clone(),
                self.entry.clone(),
                kept.read(cx).copy.clone(),
                block_at(first)..block_at(end),
                hidden,
            ))
            .relative()
            .w_full()
            .capture_key_down(move |_, _, cx| {
                if keyed.read(cx).held.is_some() {
                    keyed.update(cx, |kept, _| kept.held = None);
                }
            })
            .capture_any_mouse_down(move |_, _, cx| {
                if pressed.read(cx).held.is_some() {
                    pressed.update(cx, |kept, _| kept.held = None);
                }
            })
            .child(placed)
            .child(select::end());
        if !self.wide_tables
            && let Some(measure) = self.measure
        {
            document = document.max_w(measure);
        }
        // The viewer shows a figure the document still has, at its place: after a reload, or
        // with another entry in this reader, a figure that went closes its viewer, and the
        // keyboard goes back to the reader (the window root's fallback when it was in it).
        let gone = kept.read(cx).viewing.as_ref().is_some_and(|viewing| {
            // Another layer can put focus back in a draft. Drop the picture
            // before it covers the draft or claims Escape in this same frame.
            if !viewing.has_focus(window, cx) {
                return true;
            }
            let controls = &kept.read(cx).controls;
            let shown = controls.block(viewing.control).zip(controls.control(viewing.control));
            let Some((at, control)) = shown else {
                return true;
            };
            !matches!(blocks.get(at), Some(Block::Figures(figures, _)) if figures.iter().any(|figure| figure.control == control && figure.path == viewing.path))
                || hole.as_ref().zip(draw.source_of(at))
                    .is_some_and(|(hole, block)| in_hole(hole, block.range.start.0))
        });
        if gone {
            kept.update(cx, |kept, _| kept.viewing = None);
        }
        if let (Some(presses), Some(handler)) = (presses, on_press_source)
            && kept.read(cx).viewing.is_none()
        {
            let reset = presses.clone();
            document = document
                .capture_any_mouse_down(move |_, _, _| reset.reset_control())
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    move |event, window, cx| match presses.source_at(event.position) {
                        source::Pressed::Words(at) => handler(Some(at.0), event, window, cx),
                        source::Pressed::Control => handler(None, event, window, cx),
                        source::Pressed::Field => {}
                    },
                );
        }
        if let Some(viewing) = kept.read(cx).viewing.clone() {
            let kept = kept.clone();
            let opener = viewing.opener.clone();
            let close: super::OnAct = Rc::new(move |window: &mut Window, cx: &mut App| {
                // The keyboard goes back to the figure: its row is the focused one, so the next
                // frame builds it wherever the view is.
                kept.update(cx, |kept, _| {
                    if let Some(viewing) = kept.viewing.take() {
                        kept.focused = Some(viewing.control);
                    }
                });
                // The keyboard goes back to the figure that opened it.
                window.focus(&opener, cx);
                window.refresh();
            });
            let id = draw.part(Part::Viewer);
            document = document.child(viewer::viewer(id, &viewing, close, window, cx));
        }
        document
    }
}

/// The rule ends with the borrowed words. Only the host can edit their reference.
fn embedded(from: impl IntoElement, edit: Option<super::Button>, words: Markdown) -> AnyElement {
    crate::gui::kit::v_flex()
        .relative()
        .border_l(HAIRLINE_WIDTH)
        .border_color(colors().rule)
        .pl(S)
        .child(select::entry(words.id.clone(), words.file.clone()))
        .gap(XS)
        .child(
            wrapping_row()
                .gap_x(M)
                .child(
                    crate::gui::kit::h_flex()
                        .min_w_0()
                        .gap(S)
                        .child(super::text(Type::Small, colors().muted, "From").flex_none())
                        .child(from),
                )
                .child(
                    crate::gui::kit::h_flex()
                        .gap(XS)
                        .child(super::text(Type::Small, colors().muted, "Read only"))
                        .children(edit),
                ),
        )
        .child(words)
        .child(select::end())
        .into_any_element()
}

/// Tests: where each block of a written document starts in its source, and whether it is a
/// blank run (quote marks, which claim no lines, left out); and where each of its rows starts.
#[cfg(test)]
pub(crate) fn written_starts(
    source: &str,
    managed: Option<splat_content_ui::note_editor::Managed>,
) -> (Vec<(usize, bool)>, Vec<usize>) {
    let prepared = parse::prepare(
        source,
        &parse::Inputs {
            managed,
            ..parse::Inputs::reader(parse::Source::Written)
        },
    );
    let rows = prepared
        .rows
        .iter()
        .filter_map(|row| Some(row.source.as_ref()?.start))
        .collect();
    let blocks = prepared
        .blocks
        .iter()
        .zip(prepared.source.unwrap_or_default())
        .filter(|(block, _)| !matches!(block, Block::QuoteStart | Block::QuoteEnd))
        .filter_map(|(block, source)| Some((source?.range.start.0, matches!(block, Block::Blank))))
        .collect();
    (blocks, rows)
}

/// Where a list item's mark is drawn (`Draw::marked`).
#[derive(Clone, Copy)]
enum Marked {
    /// On its row; `hidden`: in a hole, with no task box.
    Row { hidden: bool },
    /// Beside the note editor's open block, which shows the item's words as source: its task
    /// box takes presses, and its rows are the text area's, so it records no stop.
    Open,
}

/// `inner` in `quotes` block quotes: a bar at the left of each, as tall as `inner`. The bars of
/// rows one under the other join, so a quote drawn row by row has one bar.
fn quoted(inner: AnyElement, quotes: usize) -> AnyElement {
    (0..quotes).fold(inner, |inner, _| {
        v_flex()
            .border_l(px(2.0))
            .border_color(colors().rule)
            .pl(L - px(2.0))
            .child(inner)
            .into_any_element()
    })
}

/// The gap between a section heading's last line and the rule under it, in the Reader and in
/// Markdown source.
pub(crate) const SECTION_RULE_GAP: Pixels = px(3.0);

fn section_rule() -> impl IntoElement {
    super::rule()
        .absolute()
        .top_full()
        .left_0()
        .mt(SECTION_RULE_GAP)
}

/// An empty mark where the pane's typed jump to `heading` lands (`jump::Landing::found`): a
/// reader that draws a heading outside a document (an entry's part with a heading of its own)
/// puts one before it when `Landing::wants` says the jump is for that heading. The marks and the
/// documents' own headings (`placed::Jump`) land in their prepaint, in the page's order, so the
/// first drawn heading with the name takes the jump.
pub fn jump_here(
    landing: Landing,
    document: Option<uuid::Uuid>,
    heading: SharedString,
) -> impl IntoElement {
    let want = jump::Target::Heading(
        splat_content_ui::note_draft::headings::LinkHeading::heading(&heading),
    );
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

/// Add one section to the words of a document of sections (`Markdown::sections`): its `body`
/// under an H2 heading of its `title`, escaped so the heading reads as the title. An intro
/// (`Overview`) has no printed heading, so it gets none.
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

/// Each heading's row and how far below the row's top its jump lands (the gaps drawn before it
/// in the row), by its words' key (`headings::LinkHeading`); every one of equal ones, in order.
fn headings(
    rows: &[Row],
    blocks: &[Block],
) -> HashMap<splat_content_ui::note_draft::headings::LinkHeading, Vec<(usize, Pixels)>> {
    let mut headings = HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        let mut below = px(0.0);
        for block in &blocks[row.blocks.clone()] {
            match block {
                Block::Gap(gap) => below += *gap,
                Block::Heading(words) => {
                    headings
                        .entry(splat_content_ui::note_draft::headings::LinkHeading::heading(words))
                        .or_insert_with(Vec::new)
                        .push((at, below));
                }
                Block::Anchor(id) => {
                    headings
                        .entry(splat_content_ui::note_draft::headings::LinkHeading::block(
                            id,
                        ))
                        .or_insert_with(Vec::new)
                        .push((at, below));
                }
                _ => {}
            }
        }
    }
    headings
}

/// Give each short link at least `XL` of width, so its press target
/// covers no other words. In prose the spare width is no-break space around the words (all of it
/// after a link that starts its paragraph or that punctuation follows, the punctuation then part
/// of the target); in a Skills row (`entries`) the target grows left over its own entry instead.
fn short_links(blocks: &mut [Block], entries: bool, repair: bool, window: &Window) {
    for block in blocks {
        let Block::Paragraph(paragraph) = block else {
            continue;
        };
        if paragraph.links.is_empty() {
            continue;
        }
        let size = paragraph.size;
        let width = |words: &Words, range: std::ops::Range<usize>| {
            let part = Words {
                text: words.text[range.clone()].to_owned(),
                looks: words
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
                line: words.line,
                source: None,
            };
            measure::runs_width(window, size, &part.text, &runs(&part))
        };
        if entries {
            for index in 0..paragraph.links.len() {
                let range = paragraph.links[index].range.clone();
                if width(&paragraph.words, range.clone()) >= XL {
                    continue;
                }
                let floor = index
                    .checked_sub(1)
                    .map_or(0, |before| paragraph.links[before].range.end);
                let text = &paragraph.words.text[floor..range.start];
                // The entry starts after the last breaking blank before the link.
                let start = text
                    .char_indices()
                    .rev()
                    .find(|(_, c)| c.is_whitespace() && *c != '\u{a0}')
                    .map_or(floor, |(at, c)| floor + at + c.len_utf8());
                paragraph.links[index].range.start = start;
            }
            continue;
        }
        // From the last link back, so each insertion leaves the earlier ranges as they are.
        let space = {
            let look = paragraph.words.looks.first().map_or_else(
                || Look {
                    role: Type::Prose,
                    color: colors().text,
                    underline: false,
                    struck: false,
                    fill: None,
                    slant: false,
                    icon: false,
                    strong: false,
                    emphasis: false,
                },
                |(_, look)| *look,
            );
            let probe = Words {
                text: "\u{a0}".into(),
                looks: vec![(0..2, look)],
                line: paragraph.words.line,
                source: None,
            };
            measure::runs_width(window, size, &probe.text, &runs(&probe)).max(px(1.0))
        };
        for index in (0..paragraph.links.len()).rev() {
            let range = paragraph.links[index].range.clone();
            if !repair && matches!(paragraph.links[index].target, LinkTarget::Missing(_)) {
                continue;
            }
            let spare = XL - width(&paragraph.words, range.clone());
            if spare <= px(0.0) {
                continue;
            }
            let count = (spare / space).ceil() as usize;
            let text = &paragraph.words.text;
            // Punctuation right after the words stays with them; the space goes after it.
            // Never past the next link's start: its words are its own target's.
            let limit = paragraph
                .links
                .get(index + 1)
                .map_or(text.len(), |next| next.range.start.max(range.end));
            let punctuation = text[range.end..limit]
                .char_indices()
                .take_while(|(_, c)| closes_phrase(*c))
                .last()
                .map_or(0, |(at, c)| at + c.len_utf8());
            let (before, after) = if range.start == 0 || punctuation > 0 {
                (0, count)
            } else {
                (count / 2, count - count / 2)
            };
            let end = range.end + punctuation;
            insert_space(paragraph, end, after);
            insert_space(paragraph, range.start, before);
            paragraph.links[index].range =
                range.start..end + (before + after) * '\u{a0}'.len_utf8();
        }
    }
}

/// Characters that end a phrase and sit right after a link's words.
fn closes_phrase(character: char) -> bool {
    matches!(
        character,
        '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\'' | '"' | '’' | '”' | '…'
    )
}

/// `count` no-break spaces into a paragraph's words at byte `at`, in the look of the words
/// before them without an underline. Ranges at or after `at` move; a range across it grows.
fn insert_space(paragraph: &mut Paragraph, at: usize, count: usize) {
    if count == 0 {
        return;
    }
    let space = "\u{a0}".repeat(count);
    let added = space.len();
    let words = &mut paragraph.words;
    let look = words
        .looks
        .iter()
        .find(|(stretch, _)| stretch.start < at && stretch.end >= at)
        .or_else(|| words.looks.first())
        .map(|(_, look)| Look {
            underline: false,
            struck: false,
            fill: None,
            icon: false,
            ..*look
        });
    words.text.insert_str(at, &space);
    if let Some(source) = &mut words.source {
        Rc::make_mut(source).insert(at, added);
    }
    let mut looks = Vec::with_capacity(words.looks.len() + 2);
    for (stretch, old) in words.looks.drain(..) {
        if stretch.end <= at {
            looks.push((stretch, old));
        } else if stretch.start >= at {
            looks.push((stretch.start + added..stretch.end + added, old));
        } else {
            looks.push((stretch.start..at, old));
            looks.push((at + added..stretch.end + added, old));
        }
    }
    if let Some(look) = look {
        looks.push((at..at + added, look));
    }
    looks.sort_by_key(|(stretch, _)| stretch.start);
    words.looks = looks;
    for parse::Link { range, .. } in &mut paragraph.links {
        if range.start >= at {
            range.start += added;
            range.end += added;
        } else if range.end > at {
            range.end += added;
        }
    }
}

/// The text runs of styled words.
pub(crate) fn runs(words: &Words) -> Vec<TextRun> {
    look_runs(&words.looks)
}

fn look_runs(looks: &[(std::ops::Range<usize>, parse::Look)]) -> Vec<TextRun> {
    looks
        .iter()
        .map(|(range, look)| {
            let font = crate::gui::theme::font(
                if look.icon {
                    icons::FAMILY
                } else {
                    look.role.family_name()
                },
                if look.icon {
                    FontWeight::NORMAL
                } else {
                    look.role.weight()
                },
                if look.slant || look.role.style() == FontStyle::Italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
            );
            TextRun {
                len: range.len(),
                font,
                color: look.color,
                background_color: look.fill,
                underline: look.underline.then_some(UnderlineStyle {
                    thickness: HAIRLINE_WIDTH,
                    color: Some(look.color),
                    wavy: false,
                }),
                strikethrough: look.struck.then_some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(look.color),
                }),
            }
        })
        .collect()
}

/// What drawing a document's blocks needs.
struct Draw {
    reveal_cell: Option<(usize, usize, usize)>,
    /// Present only while laying out the rows for the independent height check.
    #[cfg(test)]
    checking_text: std::cell::RefCell<Option<Vec<gpui::TextLayout>>>,
    table_editor: Option<table::Editor>,
    spelling: Option<super::spelling::Marks>,
    id: ElementId,
    mode: Mode,
    /// The note as it is written (`Markdown::written`).
    written: bool,
    on_embed: Option<previews::OnEmbed>,
    edit_embed: Option<previews::EditEmbed>,
    /// The space after a block that keeps its own.
    spacing: Pixels,
    /// The measure prose keeps while tables take the whole width (`Markdown::wide_tables`).
    prose_measure: Option<Pixels>,
    /// A heading draws its rule (`Markdown::unruled_headings`). A left-out rule keeps its room,
    /// so the rows' heights do not depend on it.
    heading_rules: bool,
    /// The width tables share, once the document has one.
    table_width: Option<Pixels>,
    /// The file the document's links resolve from (`Markdown::document`).
    file: Option<NoteFile>,
    /// Where a press on a link goes (`follow`).
    follow: Follow,
    on_missing_link: Option<super::field::RepairLink>,
    on_task_press: Option<OnTaskPress>,
    /// The sections this view hides, and a press on a heading's fold control
    /// (`Markdown::heading_folds`).
    on_heading_fold: Option<(HiddenSections, OnHeadingFold)>,
    /// The words drawn, as given: the press of `Add to roll tables` names its table by its
    /// bytes in them and their revision (`roll_table::mark_choice`).
    words: SharedString,
    /// The host's acts under a table (`Markdown::on_table`): with one, a table that rolls with
    /// no marker offers `Add to roll tables`, and a roll's result offers `Add to Log`.
    on_table: Option<OnTable>,
    destinations: Option<Resolve>,
    ctx: Option<StateContext>,
    /// The name a dice link shows in the rail (`Markdown::entry`).
    entry: Option<SharedString>,
    /// The notes shown around this document's embeds, this document last
    /// (`parse::Inputs::embeds`).
    embeds: Option<Rc<[uuid::Uuid]>>,
    /// The find an embed's words are searched by too.
    find: Option<super::find::FindHandle>,
    /// The find marks of the embeds' readers, as this reader reported them (`FindParts`).
    given: Option<Rc<HashMap<ElementId, super::find::Marks>>>,
    kept: Entity<Prepared>,
    /// The reader's key in the state context, where a roll table keeps its state: this
    /// Markdown's id and its document.
    reader: crate::roll_table::Reader,
    /// What the view keeps for each control (`controls::Controls`): its identity, under which
    /// its element ids and its state are kept, its act and its name.
    known: Rc<HashMap<Control, controls::Known>>,
    /// The scroll column the document is in (`Markdown::jump_in`).
    column: Option<ScrollHandle>,
    presses: Option<Rc<source::Presses>>,
    blocks: Rc<Vec<Block>>,
    rows: Rc<Vec<Row>>,
    source: Option<Rc<Vec<Option<source::BlockSource>>>>,
}

/// A document's row that built a Tab stop in this frame (`PlacedReport::silent`, `unlisted`).
#[cfg(test)]
struct StopRow(String, usize);

#[cfg(test)]
impl StopRow {
    fn report(&self) {
        placed::STOP_ROWS.with(|rows| {
            rows.borrow_mut()
                .entry(self.0.clone())
                .or_default()
                .insert(self.1);
        });
    }
}

impl Draw {
    /// Row of `at` built a Tab stop in this frame (`PlacedReport::silent`, `unlisted`).
    #[cfg(test)]
    fn report_stop_row(&self, at: usize) {
        self.stop_row(at).report();
    }

    /// Only tests read which rows built a Tab stop.
    #[cfg(not(test))]
    fn report_stop_row(&self, _: usize) {}

    /// The report that row of `at` built a Tab stop, for a part that builds its stop later in
    /// the frame (a link's target, built by its words).
    #[cfg(test)]
    fn stop_row(&self, at: usize) -> StopRow {
        StopRow(format!("{:?}", self.id), rows::row_of(&self.rows, at).0)
    }

    /// The element id of one part of this view (`part_id`).
    fn part(&self, part: Part) -> ElementId {
        part_id(&Arc::new(self.id.clone()), part)
    }

    fn source_of(&self, at: usize) -> Option<&source::BlockSource> {
        self.source.as_ref()?.get(at)?.as_ref()
    }

    /// What the view keeps for a control (`controls::Controls`).
    fn known_of(&self, control: Control) -> Option<&controls::Known> {
        let known = self.known.get(&control);
        debug_assert!(
            known.is_some(),
            "every control of the blocks has an identity"
        );
        known
    }

    /// A control's identity in its document (`controls::Controls`).
    fn id_of(&self, control: Control) -> ControlId {
        self.known_of(control)
            .map_or(ControlId::UNKNOWN, |known| known.id)
    }

    /// The focus handle of a control, kept with its other state (`controls::Controls`). While
    /// it has the keyboard, the control is kept as the focused one, so the next frame places its
    /// row and the stops beside it (`placed::TabRows::reach`).
    fn focus_of(&self, id: ControlId, window: &mut Window, cx: &mut App) -> gpui::FocusHandle {
        let focus = self.kept.update(cx, |kept, cx| kept.controls.focus(id, cx));
        if focus.is_focused(window) {
            self.kept.update(cx, |kept, _| kept.focused = Some(id));
        }
        focus
    }

    /// Whether a link or a figure comes into its column's view in this frame: it took the
    /// keyboard by Tab, in this frame and only then, so a wheel scroll while it keeps the
    /// keyboard is the DM's. A link is cut into lines, so it asks on its first line, not by
    /// `kit::focus::tab_stop`; every other control of the reader is a `tab_stop`.
    fn reveal_on_tab(
        &self,
        id: ControlId,
        focus: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        ring && !self.shown(id, ring, window, cx) && self.column.is_some()
    }

    /// Whether a control's ring was shown in the last frame it was drawn in, keeping whether it
    /// is now. Kept under the control's element while it is drawn: a control that was not
    /// drawn shows its ring anew, and comes into view as it takes the keyboard.
    fn shown(&self, id: ControlId, ring: bool, window: &mut Window, cx: &mut App) -> bool {
        let shown = window.use_keyed_state(self.part(Part::Shown(id)), cx, |_, _| false);
        let was = *shown.read(cx);
        if was != ring {
            shown.update(cx, |shown, _| *shown = ring);
        }
        was
    }

    /// The heading marker is present even before the section has a body to fold.
    fn heading_row(&self, row: &Row) -> bool {
        self.on_heading_fold.is_some()
            && row.quotes == 0
            && self.blocks[row.blocks.clone()]
                .iter()
                .any(|block| matches!(block, Block::Heading(_)))
    }

    /// One row: its blocks, in the block quotes that hold it, or nothing when none of its blocks
    /// draws. A row of one element is that element. A row in a hole (`hidden`) draws no words,
    /// but a linked paragraph keeps its links' boxes and a table its columns, at no height.
    fn row(
        &self,
        row: &Row,
        hidden: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let Row {
            blocks,
            source: _,
            quotes,
            stops: _,
        } = row;
        let mut elements = Vec::with_capacity(blocks.len());
        let heading_row = self.heading_row(row);
        for at in blocks.clone() {
            let block = &self.blocks[at];
            let source = self.source_of(at);
            let element: Option<AnyElement> = match block {
                Block::Gap(gap) if !hidden => Some(super::gap(*gap).into_any_element()),
                // The roll controls already identify a registered table. Its metadata
                // stays in source and does not displace the controls after registration.
                Block::Managed(name)
                    if !hidden
                        && self.on_table.is_some()
                        && name == "Splat rolls"
                        && matches!(self.blocks.get(at + 1), Some(Block::Blank))
                        && matches!(self.blocks.get(at + 2), Some(Block::Table(_))) =>
                {
                    None
                }
                Block::Blank
                    if !hidden
                        && self.on_table.is_some()
                        && at > 0
                        && matches!(&self.blocks[at - 1], Block::Managed(name) if name == "Splat rolls")
                        && matches!(self.blocks.get(at + 1), Some(Block::Table(_))) =>
                {
                    None
                }
                Block::Blank | Block::Hidden { .. } if !hidden => {
                    let comment = matches!(block, Block::Hidden { comment: true });
                    let rows = if comment {
                        1
                    } else {
                        source.map_or(1, |block| block.line_count)
                    };
                    let height = Type::Prose.line_px() * rows as f32;
                    let body = div().w_full().h(height).when(comment, |body| {
                        body.child(super::secondary_text(parse::COMMENT_MARK))
                    });
                    Some(self.source_block(at, block, body.into_any_element()))
                }
                Block::Managed(name) if !hidden => Some(
                    self.source_block(
                        at,
                        block,
                        div()
                            .w_full()
                            .h(Type::Prose.line_px())
                            .flex()
                            .items_center()
                            .child(super::secondary_text(format!(
                                "{} {name}",
                                parse::COMMENT_MARK
                            )))
                            .into_any_element(),
                    ),
                ),
                Block::Rule { .. } if self.written && !hidden => Some(
                    self.source_block(
                        at,
                        block,
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .h(Type::Prose.line_px())
                            .when_some(self.prose_measure, |rule, measure| rule.max_w(measure))
                            .child(super::rule())
                            .into_any_element(),
                    ),
                ),
                Block::Rule { heading } if !hidden => Some(
                    div()
                        .w_full()
                        .when_some(self.prose_measure, |rule, measure| rule.max_w(measure))
                        .pb(if self.mode == Mode::Tile && !heading {
                            S
                        } else {
                            self.spacing
                        })
                        .child(self.source_block(
                            at,
                            block,
                            // A heading's rule that the host leaves out keeps its room, so the
                            // blocks keep their places.
                            if *heading && !self.heading_rules {
                                div().h(HAIRLINE_WIDTH).into_any_element()
                            } else {
                                super::rule().into_any_element()
                            },
                        ))
                        .into_any_element(),
                ),
                // A typed jump to a heading lands by the rows' heights (`placed::Jump`).
                // A stand-alone folded comment occupies one line even when its
                // hidden source spans many. Keep the whole source as its hit target.
                Block::Paragraph(paragraph)
                    if !hidden
                        && source.is_some_and(|block| block.line_count > 1)
                        && paragraph.words.text.trim() == parse::COMMENT_MARK =>
                {
                    Some(
                        self.source_block(
                            at,
                            &Block::Hidden { comment: true },
                            div()
                                .w_full()
                                .h(Type::Prose.line_px())
                                .child(super::secondary_text(parse::COMMENT_MARK))
                                .into_any_element(),
                        ),
                    )
                }
                Block::Paragraph(paragraph) => {
                    if hidden && paragraph.links.is_empty() {
                        continue;
                    }
                    // A plan row's words, and field rows' last line, end with no space: the row
                    // around them owns the space after them.
                    let own_spacing = !self.written
                        && !matches!(self.mode, Mode::Row { .. })
                        && (self.mode != Mode::Dense || at + 1 != self.blocks.len());
                    let body = v_flex()
                        .when_some(self.prose_measure, |block, measure| block.max_w(measure))
                        .when(paragraph.code_block, |body| {
                            // An opaque fill would cover the selection and Find marks beneath.
                            body.rounded(RADIUS_CONTROL)
                                .border_l(HAIRLINE_WIDTH)
                                .border_r(HAIRLINE_WIDTH)
                                .border_color(colors().rule)
                                .px(S)
                        })
                        .child(self.paragraph(at, paragraph, hidden, heading_row, window, cx))
                        .when(own_spacing, |block| {
                            block.pb(self.spacing).child(super::gap(paragraph.after))
                        })
                        .when(self.written, |block| {
                            let lines = source.map_or(1, |block| block.line_count);
                            block.min_h(paragraph.words.line * lines as f32)
                        })
                        .when(paragraph.section_rule && self.heading_rules, |block| {
                            block.relative().child(section_rule())
                        });
                    Some(if hidden {
                        // Link boxes depend on width even when the hole hides their words:
                        // measured at the same width, with no height, paint or press targets, so
                        // a paragraph the hole leaves is not measured again.
                        div()
                            .relative()
                            .w_full()
                            .h(px(0.0))
                            .child(body.absolute().top_0().left_0().w_full().invisible())
                            .into_any_element()
                    } else {
                        body.into_any_element()
                    })
                }
                Block::Section {
                    title,
                    look,
                    first,
                    fold,
                } if !hidden => {
                    let heading = match look {
                        SectionLook::Entry if self.heading_rules => {
                            super::ruled_heading(title.clone(), *first)
                        }
                        SectionLook::Note | SectionLook::Entry => {
                            super::heading(super::Heading::Section(title), *first || fold.is_some())
                        }
                    };
                    let heading = match fold {
                        Some(fold) => self.folding(
                            at,
                            (title, Type::Section.line_px()),
                            fold,
                            heading.into_any_element(),
                            window,
                            cx,
                        ),
                        None if heading_row => super::fold::title(heading.into_any_element(), None),
                        None => heading.into_any_element(),
                    };
                    Some(
                        self.source_block(
                            at,
                            block,
                            div()
                                .w_full()
                                .when_some(self.prose_measure, |block, measure| {
                                    block.max_w(measure)
                                })
                                .relative()
                                .when(fold.is_some() && !first, |row| row.pt(XL))
                                .child(select::labels(at))
                                .child(heading)
                                .into_any_element(),
                        ),
                    )
                }
                Block::Figures(figures, caption) if !hidden => Some(self.source_block(
                    at,
                    block,
                    self.figures(at, figures, caption, window, cx),
                )),
                Block::Table(table) => match self.table_width {
                    Some(width) => {
                        let laid = self.laid_table(at, table, width, window, cx);
                        (!hidden).then(|| self.table(at, table, &laid, None, window, cx))
                    }
                    // The first frame has no width yet: the next one lays the table out.
                    None => (!hidden).then(|| div().h(Type::Stat.line_px()).into_any_element()),
                },
                Block::Fields(rows) if !hidden => Some(self.source_block(
                    at,
                    block,
                    fields(at, rows, self.table_width, self.spacing),
                )),
                Block::Embed(embed) if !hidden => {
                    let element = self.embed(at, embed, cx);
                    // The embedded reader owns its own selection and links. A press in
                    // its words must never place the host note's caret.
                    let outside = self
                        .presses
                        .clone()
                        .filter(|_| self.written && embed.interactive());
                    Some(
                        div()
                            .w_full()
                            .relative()
                            .when_some(outside, |row, presses| {
                                row.child(source::position(move |bounds| {
                                    presses.ignore(bounds);
                                }))
                            })
                            .when_some(self.prose_measure, |block, measure| block.max_w(measure))
                            .pb(self.spacing)
                            .child(self.source_block(at, block, element))
                            .into_any_element(),
                    )
                }
                // A quote's marks lie between rows (`Row::quotes`); a hidden block draws nothing.
                _ => None,
            };
            elements.extend(element);
        }
        let inner = match elements.len() {
            0 => return None,
            1 => elements.pop()?,
            _ => v_flex().children(elements).into_any_element(),
        };
        Some(quoted(inner, *quotes))
    }

    /// Where block `at` leaves its drawn geometry: under its row.
    fn recorder(&self, at: usize) -> Option<source::Recorder> {
        let presses = self.presses.clone()?;
        Some(source::Recorder::new(
            presses,
            rows::row_of(&self.rows, at),
            at,
        ))
    }

    fn source_block(&self, at: usize, kind: &Block, element: AnyElement) -> AnyElement {
        let Some((presses, block)) = self.recorder(at).zip(self.source_of(at)) else {
            return element;
        };
        let range = block.range.clone();
        let (lines, look) = match block_rows(kind) {
            BlockRows::SourceLines(look) => (block.lines.clone(), look),
            BlockRows::OneRow => (
                block.lines.first().copied().into_iter().collect(),
                source::Look::Whole,
            ),
            BlockRows::Words | BlockRows::TableRows | BlockRows::None => {
                (Vec::new(), source::Look::Whole)
            }
        };
        div()
            .child(element)
            .on_children_prepainted(move |bounds, _, _| {
                if lines.is_empty() {
                    presses.block(bounds[0], range.clone());
                } else {
                    presses.lines(bounds[0], range.clone(), &lines, look);
                }
            })
            .into_any_element()
    }

    fn task_box(
        &self,
        at: usize,
        paragraph: &Paragraph,
        line: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement> {
        self.on_task_press.as_ref()?;
        let task = paragraph.task_source?;
        let done = paragraph.task?;
        let id = self.id_of(task);
        let focus = self.focus_of(id, window, cx);
        self.report_stop_row(at);
        // Made once with the preparation (`controls::Controls::carry`).
        let name = self
            .known_of(task)
            .and_then(|known| known.name.clone())
            .unwrap_or_default();
        let control = div()
            .id(self.part(Part::Task(id)))
            .absolute()
            .right_0()
            .top((line - MIN_TARGET) / 2.0)
            .size(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .role(gpui::Role::CheckBox)
            .aria_label(name.clone())
            .aria_toggled(gpui::accesskit::Toggled::from(done))
            .map(|control| source::control(control, self.presses.as_ref()));
        let control = crate::gui::kit::focus::tab_stop(
            control,
            &focus,
            crate::gui::kit::focus::Ring::Border,
            window,
            cx,
        );
        // At the release, as a link acts: a press that becomes a drag over the note selects, and
        // the box does not change. The press is the box as painted (its identity and state);
        // the next draw acts on it only if both still hold (`Controls::task`).
        let (kept, press) = (self.kept.clone(), controls::TaskPress::painted(id, done));
        let control = acts_at_release(control, &self.kept, task, move |window, cx| {
            kept.update(cx, |kept, _| kept.pressed = Some(press));
            window.refresh();
        });
        Some(super::target(control, name))
    }

    /// An embed of a note (`parse::Embed`): the note's words under `From` and a link to the note
    /// (`embedded`), read by a reader of their own inside the notes shown around this one, or a
    /// compact warning that says why it shows nothing. The words' reader is kept under the
    /// embed's identity, so it keeps its state while the embed stays.
    fn embed(&self, at: usize, embed: &parse::Embed, cx: &mut App) -> AnyElement {
        if embed.interactive() {
            self.report_stop_row(at);
        }
        let edit = embed
            .edit
            .clone()
            .zip(self.edit_embed.clone())
            .map(|(range, edit)| {
                super::Button::quiet(
                    self.part(Part::EditEmbed(self.id_of(embed.control))),
                    "Edit link",
                )
                .density(Density::Read)
                .name(format!("Edit link to {}", &self.words[range.clone()]))
                .on_click(move |_, window, cx| edit(range.clone(), window, cx))
            });
        let (file, label, caption, words) = match &embed.shown {
            parse::Embedded::Summary(words) => {
                return super::secondary_text(words.clone()).into_any_element();
            }
            parse::Embedded::Fault(words) => {
                return super::Message::new(super::Tone::Warning, words.clone())
                    .small()
                    .when_some(edit, |message, edit| message.action(edit))
                    .into_any_element();
            }
            parse::Embedded::Note {
                file,
                label,
                caption,
                words,
            } => (file, label, caption, words),
        };
        let id = file.id();
        let control = self.id_of(embed.control);
        // The link opens the note it showed, by its id, even when another note takes its name.
        let to = link_index_of(cx).and_then(|index| index.destination_of(id));
        let target = LinkTarget::Note(id.to_string());
        let handlers = self.follow.clone();
        let (document, entry) = (self.file.clone(), self.entry.clone());
        let opens = to.clone();
        let on_embed = self.on_embed.clone().map(|action| (action, file.clone()));
        let link = super::Link::object(self.part(Part::From(control)), caption.clone(), to)
            .small()
            .wrap()
            .on_click(move |_, window, cx| {
                if let Some((action, file)) = &on_embed {
                    action(file, window, cx);
                    return;
                }
                let from = From {
                    file: document.as_ref(),
                    entry: entry.as_ref(),
                };
                follow(&target, opens.as_ref(), from, &handlers, window, cx);
            });
        // Its links resolve, and a roll in it is named, from the embedded note, not from this one.
        let words = embed_reader(
            (&Arc::new(self.id.clone()), &self.kept),
            (control, file, label, words),
            self.embeds.clone(),
            EmbedHost {
                mode: self.mode,
                on_note: self.follow.on_note.clone(),
                on_named: self.follow.on_named.clone(),
                destinations: self.destinations.clone(),
                column: self.column.clone(),
                find: self.find.clone(),
                given: self.given.clone(),
            },
            cx,
        );
        embedded(
            link,
            edit,
            words.when(self.spelling.is_some(), |words| {
                words.spelling(Default::default())
            }),
        )
    }

    /// A heading or callout keeps its fold control to the left of the first line,
    /// including while the DM edits the title.
    fn folding(
        &self,
        at: usize,
        (title, line): (&str, Pixels),
        fold: &parse::FoldMark,
        words: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = colors();
        let id = self.id_of(fold.control);
        let focus = self.focus_of(id, window, cx);
        self.report_stop_row(at);
        let heading = matches!(fold.key, parse::FoldOf::Heading(_));
        let name = if heading {
            section_fold_name(title)
        } else {
            fold_name(title)
        };
        // A heading's section is open unless this view hides it (`HeadingFolds::hidden`).
        let open = match (fold.key, &self.on_heading_fold) {
            (parse::FoldOf::Heading(line), Some((hidden, _))) => hidden
                .binary_search_by_key(&line, |(start, _)| *start)
                .is_err(),
            _ => fold.open,
        };
        let caret = super::fold::caret(open);
        let control = div()
            .id(self.part(Part::Fold(id)))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(MIN_TARGET)
            .when(!heading, |control| {
                control.mt(((line - MIN_TARGET) / 2.0).max(px(0.0)))
            })
            .rounded(RADIUS_CONTROL)
            .cursor_pointer()
            .text_color(c.muted)
            .hover(|style| style.text_color(c.text))
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(name.clone()))
            .child(
                div()
                    .icon_font(Type::Small)
                    .child(SharedString::new_static(caret)),
            )
            .map(|control| source::control(control, self.presses.as_ref()));
        // A Tab stop as every control is (`kit::focus`): the ring, and into view on Tab.
        let control = crate::gui::kit::focus::tab_stop(
            control,
            &focus,
            crate::gui::kit::focus::Ring::Border,
            window,
            cx,
        );
        let control = super::expanded(control, &name, open);
        let (kept, key) = (self.kept.clone(), fold.key);
        let on_heading = self
            .on_heading_fold
            .as_ref()
            .map(|(_, on_press)| on_press.clone());
        let control = acts_at_release(control, &self.kept, fold.control, move |window, cx| {
            match key {
                parse::FoldOf::Callout(key) => {
                    kept.update(cx, |kept, _| kept.folds.press(key, open));
                }
                parse::FoldOf::Heading(line) => {
                    if let Some(on_heading) = &on_heading {
                        on_heading(line, open, window, cx);
                    }
                }
            }
            window.refresh();
        });
        // The harness sees which fold control has the keyboard (`Focus: <name>`).
        let control = if focus.is_focused(window) {
            super::target(control, format!("{FOCUSED}{name}"))
        } else {
            control
        };
        let control = super::target(control, name);
        if heading {
            return super::fold::title(words, Some((line, control.into_any_element())));
        }
        flex_row()
            .items_start()
            .child(control)
            .child(div().flex_1().min_w_0().child(words))
            .into_any_element()
    }

    /// One paragraph: its words, its links, a list item's mark or a task's box.
    fn paragraph(
        &self,
        at: usize,
        paragraph: &Paragraph,
        hidden: bool,
        heading_row: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let words = self.words(at, paragraph, hidden, window, cx);
        let words = match (&paragraph.fold, hidden) {
            (Some(fold), false) => self.folding(
                at,
                (&paragraph.words.text, paragraph.words.line),
                fold,
                words,
                window,
                cx,
            ),
            _ if heading_row && paragraph.depth == 0 => super::fold::title(words, None),
            _ => words,
        };
        if paragraph.lead.is_none() && paragraph.depth == 0 {
            return words;
        }
        self.marked(at, paragraph, Marked::Row { hidden }, words, window, cx)
    }

    /// The block of `row` that is a list item whose words start at source byte `start`
    /// (`Paragraph::words_at`).
    fn words_start_at(&self, row: &Row, start: usize) -> Option<usize> {
        row.blocks.clone().find(|at| {
            matches!(&self.blocks[*at], Block::Paragraph(paragraph)
                if paragraph.words_at == Some(start))
        })
    }

    /// A note editor's open block (`Markdown::hole`) that starts at the words of the list item
    /// that is block `at`: after the item's mark, which the seat leaves to the Reader.
    fn open_item(
        &self,
        at: usize,
        element: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match &self.blocks[at] {
            Block::Paragraph(paragraph) => {
                self.marked(at, paragraph, Marked::Open, element, window, cx)
            }
            _ => element,
        }
    }

    /// A list item's words after its mark (`Paragraph::lead`), in its own column, ending where
    /// the words start; the words wrap at their own edge. In a plan row (depth 0) the mark
    /// takes its own width. The open block of a note editor draws its item's mark here too, so
    /// its words stay where the Reader draws them (`Marked::Open`).
    fn marked(
        &self,
        at: usize,
        paragraph: &Paragraph,
        marked: Marked,
        words: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let row = matches!(self.mode, Mode::Row { .. });
        let room = XL * paragraph.depth as f32;
        // Rule V: an item that opens at its words (`Paragraph::words_at`) only has stops in
        // the body to the right of its mark, even when that body is empty. Other marks give
        // a stop at the line's start. The open block's rows are the text area's.
        let (hidden, recorded) = match marked {
            Marked::Row { hidden } => (hidden, true),
            Marked::Open => (false, false),
        };
        let mark_row = recorded
            .then(|| {
                self.recorder(at)
                    .zip(self.source_of(at).map(|block| block.range.clone()))
            })
            .flatten();
        let stop = paragraph.words_at.is_none();
        let mark = paragraph.lead.as_ref().map(|lead| {
            let line = lead.line;
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_size(paragraph.size)
                .line_height(lead.line)
                .child(StyledText::new(lead.text.clone()).with_runs(runs(lead)))
                .when_some(mark_row.clone(), |mark, (presses, range)| {
                    mark.relative().child(source::position(move |bounds| {
                        let row =
                            gpui::Bounds::new(bounds.origin, gpui::size(bounds.size.width, line));
                        presses.mark(row, range.clone(), stop);
                    }))
                })
                .when_some(
                    (!hidden)
                        .then(|| self.task_box(at, paragraph, lead.line, window, cx))
                        .flatten(),
                    |mark, task| mark.relative().child(task),
                )
        });
        flex_row()
            .child(
                div()
                    .flex_none()
                    .when(!row, |column| column.min_w(room))
                    .flex()
                    .flex_row()
                    .justify_end()
                    .children(mark),
            )
            .child(div().flex_1().min_w_0().child(words))
            .into_any_element()
    }

    /// A paragraph's styled words (`words`), and a target over each link: at least `MIN_TARGET`
    /// high, pressed by the mouse, or reached with Tab (with the focus ring) and pressed with
    /// Enter or Space. The words place the targets where they lay the links out, in the same
    /// frame (`words::Words`).
    fn words(
        &self,
        at: usize,
        paragraph: &Paragraph,
        hidden: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let words = &paragraph.words;
        let recording = if hidden {
            None
        } else {
            self.recorder(at).zip(self.source_of(at))
        };
        let block = div()
            .relative()
            .w_full()
            .text_size(paragraph.size)
            .line_height(words.line)
            .when(!hidden && self.presses.is_some(), |block| {
                block.cursor_text()
            });
        if words.text.is_empty()
            && let Some(start) = paragraph.words_at
            && let Some((recorder, source_block)) = &recording
        {
            // An empty item has one caret position at the text edge. Record the full line so
            // a click on the marker and a vertical move both reach that position.
            let recorder = recorder.clone();
            let range = source_block.range.clone();
            let line = source::SourceByte(start)..range.end;
            return block
                .h(words.line)
                .child(source::position(move |bounds| {
                    recorder.row(bounds, range.clone(), line.clone(), source::Look::Blank);
                }))
                .into_any_element();
        }
        let text = SharedString::from(words.text.clone());
        let styled = StyledText::new(text.clone()).with_runs(runs(words));
        #[cfg(test)]
        if let Some(checking) = self.checking_text.borrow_mut().as_mut() {
            checking.push(styled.layout().clone());
        }
        let mut words_part = words::Words::new(
            self.part(Part::Words(at)),
            select::cell(text.clone(), styled, at, 0, None),
        );
        if let Some((presses, block)) = recording {
            words_part = words_part.source(presses, block.range.clone(), words.source.clone());
        }
        // The words where they are seen (main's text probe), linked or not.
        #[cfg(test)]
        let block = super::shown_text(block, &words.text);
        if paragraph.links.is_empty() {
            return block.child(words_part).into_any_element();
        }
        let words_part = self.linked_words(
            (at, hidden),
            &paragraph.links,
            &text,
            words_part,
            window,
            cx,
        );
        // The harness finds a linked paragraph by its words.
        super::target(block.child(words_part), text).into_any_element()
    }

    /// A cell and a paragraph both place links over the actual shaped words. The
    /// first control identifies the run of links for this preparation.
    fn linked_words(
        &self,
        (at, hidden): (usize, bool),
        links: &[parse::Link],
        text: &SharedString,
        words_part: words::Words,
        window: &mut Window,
        cx: &mut App,
    ) -> words::Words {
        let key = links[0].control;
        let kept = self.kept.read(cx).targets.get(&key).cloned();
        let targets = match kept {
            Some(targets) => targets,
            None => {
                #[cfg(test)]
                TARGET_BUILDS.with(|count| count.set(count.get() + 1));
                let (places, mut ranges): (Vec<usize>, Vec<_>) = links
                    .iter()
                    .enumerate()
                    .filter(|(_, link)| {
                        self.on_missing_link.is_some()
                            || !matches!(link.target, LinkTarget::Missing(_))
                    })
                    .map(|(index, link)| (index, link.range.clone()))
                    .unzip();
                let words = ranges
                    .iter()
                    .map(|range| {
                        SharedString::from(
                            text[range.clone()]
                                .trim_matches(|c: char| c.is_whitespace())
                                .to_owned(),
                        )
                    })
                    .collect();
                // The warning and the label form a single target. Keep the
                // icon and the short-link padding out of its accessible name.
                for (&index, range) in places.iter().zip(&mut ranges) {
                    if matches!(links[index].target, LinkTarget::Missing(_))
                        && let Some(before) =
                            text[..range.start].trim_end().strip_suffix(icons::WARN)
                    {
                        range.start = before.len();
                    }
                }
                let targets = Rc::new(Targets {
                    places,
                    ranges: Rc::new(ranges),
                    words,
                });
                self.kept.update(cx, |kept, _| {
                    kept.targets.insert(key, targets.clone());
                });
                targets
            }
        };
        let boxes = self
            .kept
            .update(cx, |kept, _| kept.links.entry(key).or_default().clone());
        if hidden {
            // Measured, with no target.
            return words_part.links(targets.ranges.clone(), boxes, None);
        }
        let links = targets
            .places
            .iter()
            .zip(&targets.words)
            .map(|(index, words)| self.link_target(at, &links[*index], words, window, cx))
            .collect::<Vec<_>>();
        // The words place each link's target where they lay the link out (`words::Words`).
        let place: words::PlaceLinks = Rc::new(move |boxes| {
            links
                .iter()
                .zip(boxes.iter())
                .flat_map(|(link, lines)| link(lines))
                .collect()
        });
        words_part.links(targets.ranges.clone(), boxes, Some(place))
    }

    /// The target of a link, built from the boxes its words take in
    /// this frame (`words::Words`): one box over each line. The first box takes the keyboard; the
    /// ring shows on every box while it has it.
    fn link_target(
        &self,
        _at: usize,
        link: &parse::Link,
        words: &SharedString,
        window: &mut Window,
        cx: &mut App,
    ) -> words::PlaceLink {
        let c = colors();
        let (target, control) = (&link.target, link.control);
        let id = self.id_of(control);
        let focus = self.focus_of(id, window, cx);
        let ring = focus.is_focused(window) && window.last_input_was_keyboard();
        let reveal = self.reveal_on_tab(id, &focus, window, cx);
        let view = Arc::new(self.id.clone());
        let kept = self.kept.read(cx).words.get(&control).cloned();
        let KeptLink { tip, name, to } = match kept {
            Some(kept) => kept,
            None => {
                let made = KeptLink {
                    tip: hint(target).map(SharedString::from),
                    name: SharedString::from(accessible_name(
                        words,
                        target,
                        self.ctx.as_ref(),
                        self.file.as_ref(),
                    )),
                    to: match &self.destinations {
                        Some(resolve) => resolve(target, self.file.as_ref(), cx),
                        None => destination(target, self.file.as_ref(), self.ctx.as_ref()),
                    },
                };
                self.kept.update(cx, |kept, _| {
                    kept.words.insert(control, made.clone());
                });
                made
            }
        };
        // A link to a note or an entry has its card (`kit::link_card`): where a press on it
        // goes, the one value its host found.
        // The link as one, over all its boxes: its card's key.
        let link_id = part_id(&view, Part::Card(id));
        let card = to.clone().map(|to| {
            let to = super::link_card::Subject::Link(to);
            let keyboard = super::link_card::keyboard_on(&focus, window);
            let drawn = super::link_card::prepare(&link_id, &to, keyboard, window, cx);
            (to, drawn)
        });
        let answer = self
            .follow
            .ctx
            .clone()
            .filter(|_| matches!(target, LinkTarget::Roll(_)));
        let modes = match target {
            LinkTarget::Roll(link @ splat::content::dice_text::RollLink::D20 { .. })
                if self.follow.on_target.is_none() =>
            {
                let from = From {
                    file: self.file.as_ref(),
                    entry: self.entry.as_ref(),
                };
                let source = self.follow.roll_source(from);
                Some(crate::rolls::Ask {
                    intent: crate::rolls::Intent::Number,
                    roller: self.follow.roll_source.as_ref().and_then(|(_, row)| *row),
                    ..crate::rolls::Ask::action(None, &source, link.clone(), None)
                })
            }
            _ => None,
        };
        let press: super::OnAct = {
            let repair = self.on_missing_link.clone();
            let byte = control.source().0;
            let control = focus.clone();
            let to = to.clone();
            let target = target.clone();
            let handlers = self.follow.clone();
            let file = self.file.clone();
            let entry = self.entry.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if matches!(target, LinkTarget::Missing(_))
                    && let Some(repair) = &repair
                {
                    repair(byte, window, cx);
                    return;
                }
                let from = From {
                    file: file.as_ref(),
                    entry: entry.as_ref(),
                };
                if handlers.on_target.is_none()
                    && matches!(target, LinkTarget::Roll(_))
                    && let Some(ctx) = handlers.ctx.as_ref()
                {
                    super::roll_link::pressed(ctx, &control);
                }
                follow(&target, to.as_ref(), from, &handlers, window, cx);
            })
        };
        // A Tab stop only where the Markdown knows its scroll column, which brings the link into
        // view as it takes the keyboard (`Markdown::jump_in`): a focus the DM cannot see is worse
        // than none.
        let stop = self.column.is_some();
        #[cfg(test)]
        let stop_row = self.stop_row(_at);
        let (presses, prepared) = (self.presses.clone(), self.kept.clone());
        let editable = presses.is_some() && target.editable();
        let words = words.clone();
        Rc::new(move |lines: &[Bounds<Pixels>]| {
            // The card opens from the link's whole box (every line of a wrapped link), so it
            // covers none of it; it is drawn once, beside the link's boxes.
            let layer = card.as_ref().and_then(|(_, drawn)| {
                let whole = lines.iter().copied().reduce(|a, b| a.union(&b))?;
                super::link_card::layer(drawn, Some(whole), editable)
            });
            lines
                .iter()
                .enumerate()
                .map(|(line, bounds)| {
                    let height = bounds.size.height.max(MIN_TARGET);
                    let press = press.clone();
                    // The ring sits `XS / 2` outside the words, so it never covers a letter.
                    // The target is the words' own box (at least `MIN_TARGET` high): two links side
                    // by side never share a press. The ring is drawn apart from it, `XS / 2` outside
                    // the words, and takes no press.
                    let element = div()
                        .id(part_id(&view, Part::Link(id, line)))
                        .absolute()
                        .left(bounds.left())
                        .top(bounds.top() - (height - bounds.size.height) / 2.0)
                        .w(bounds.size.width)
                        .h(height)
                        .cursor_pointer()
                        .when_some(presses.clone().filter(|_| editable), |element, presses| {
                            let focus = focus.clone();
                            element.child(super::on_paint(move |bounds, _, _| {
                                presses.link(bounds, control.source(), focus);
                            }))
                        })
                        .when(ring, |element| {
                            element.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(-XS / 2.0)
                                    .right(-XS / 2.0)
                                    .rounded(RADIUS_CONTROL)
                                    .border(FOCUS_WIDTH)
                                    .border_color(c.focus),
                            )
                        })
                        .map(|element| source::control(element, presses.as_ref()));
                    let mut element =
                        acts_at_release(element, &prepared, control, move |window, cx| {
                            press(window, cx)
                        });
                    if let Some((to, drawn)) = &card {
                        element = super::link_card::hook(
                            element,
                            link_id.clone(),
                            part_id(&view, Part::Link(id, line)),
                            to.clone(),
                            drawn,
                        );
                    } else if let Some(tip) = &tip {
                        element = element.tooltip(super::tooltip::tip(tip.clone()));
                    }
                    if line == 0 {
                        if let Some(ask) = &modes {
                            element = super::roll_link::modes(
                                element,
                                link_id.clone(),
                                ask.clone(),
                                Some(focus.clone()),
                                answer.as_ref().is_some_and(crate::rolls::inspired),
                            );
                        }
                        if reveal {
                            element =
                                element.child(super::reveal::reveal(super::reveal::Align::Least));
                        }
                        if stop {
                            // The row holds a Tab stop where the stop is made.
                            #[cfg(test)]
                            stop_row.report();
                            element = element.track_focus(&focus);
                        }
                        element = element
                            .role(gpui::Role::Link)
                            .aria_label(name.clone())
                            .children(super::roll_link::result(answer.as_ref(), &focus));
                        let element =
                            super::target_as(element, words.clone(), Some(gpui::Role::Link));
                        // The harness sees which link shows the ring (`Focus: <words>`).
                        if ring {
                            super::target(element, format!("{FOCUSED}{words}")).into_any_element()
                        } else {
                            element.into_any_element()
                        }
                    } else {
                        element.into_any_element()
                    }
                })
                .chain(layer)
                .collect()
        })
    }

    /// Images in the flow of a note, as wide as the text and at most 520 px tall. A press, or
    /// Enter with the keyboard on it, opens one full size (`viewer`).
    fn figures(
        &self,
        at: usize,
        figures: &[parse::Figure],
        caption: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let c = colors();
        let name = match caption.trim() {
            "" => "Image".to_owned(),
            caption => caption.to_owned(),
        };
        // An image whose size is not known yet (the cache the image asks has no answer): its
        // row's height is not final, and it stays in the flow until it is (`placed::Heights`).
        let loading = figures.iter().any(|figure| {
            let resource = gpui::Resource::Path(figure.path.as_path().into());
            window
                .use_asset::<gpui::ImgResourceLoader>(&resource, cx)
                .is_none()
        });
        if loading {
            let row = rows::row_of(&self.rows, at).0;
            self.kept.read(cx).heights.borrow_mut().loading(row);
        }
        v_flex()
            .gap(XS)
            .pb(XS)
            .children(figures.iter().map(|figure| {
                let (path, control) = (&figure.path, figure.control);
                let id = self.id_of(control);
                let focus = self.focus_of(id, window, cx);
                let ring = focus.is_focused(window) && window.last_input_was_keyboard();
                let reveal = self
                    .reveal_on_tab(id, &focus, window, cx)
                    .then(|| super::reveal::reveal(super::reveal::Align::Least).into_any_element());
                let open = {
                    let kept = self.kept.clone();
                    let viewing = (path.clone(), name.clone(), focus.clone());
                    move |window: &mut Window, cx: &mut App| {
                        let viewing = viewer::Viewing::open(
                            viewing.0.clone(),
                            viewing.1.clone(),
                            viewing.2.clone(),
                            id,
                            window,
                            cx,
                        );
                        kept.update(cx, |kept, _| kept.viewing = Some(viewing));
                        window.refresh();
                    }
                };
                super::target(
                    div()
                        .id(self.part(Part::Figure(id)))
                        .max_w_full()
                        .rounded(RADIUS_CONTROL)
                        .relative()
                        .cursor_pointer()
                        .when(self.column.is_some(), |figure| {
                            #[cfg(test)]
                            self.report_stop_row(at);
                            figure.track_focus(&focus)
                        })
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(format!("{name}, open full size")))
                        .map(|figure| acts_at_release(figure, &self.kept, control, open))
                        .map(|figure| source::control(figure, self.presses.as_ref()))
                        .child(
                            img(path.clone())
                                .max_w_full()
                                .max_h(px(520.0))
                                .object_fit(ObjectFit::Contain),
                        )
                        // The ring on a layer of its own, as a link's: the keyboard on a
                        // figure changes no height (`placed::Heights`).
                        .when(ring, |figure| {
                            figure.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .right_0()
                                    .rounded(RADIUS_CONTROL)
                                    .border(FOCUS_WIDTH)
                                    .border_color(c.focus),
                            )
                        })
                        .children(reveal),
                    name.clone(),
                )
            }))
            .into_any_element()
    }

    /// A table's columns and rows, kept for the width they were laid out at.
    fn laid_table(
        &self,
        at: usize,
        table: &parse::Table,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<table::Laid> {
        if let Some((kept_width, laid)) = self.kept.read(cx).tables.get(&at)
            && (*kept_width - width).abs() <= px(0.5)
        {
            return laid.clone();
        }
        let grid = self.table_editor.as_ref().and_then(|_| {
            let source = self.source_of(at)?;
            if table.compact || table.rolls.is_some() {
                return None;
            }
            let grid = splat_content_ui::note_editor::table::Table::read(
                &self.words,
                source.range.start.0..source.range.end.0,
            )?;
            (grid.rows() == table.rows.len() && table.columns.iter().copied().eq(0..grid.columns()))
                .then_some(grid)
        });
        let previous = self
            .kept
            .read(cx)
            .editing
            .as_ref()
            .and_then(|(block, room, laid)| {
                (*block == at
                    && *room == width
                    && grid.is_some()
                    && table.columns.len() == laid.widths.len())
                .then_some(laid.widths.as_slice())
            });
        let laid = Rc::new(table::lay_out(table, width, window, grid, previous));
        self.kept.update(cx, |kept, _| {
            kept.tables.insert(at, (width, laid.clone()));
        });
        laid
    }

    fn table(
        &self,
        at: usize,
        table: &parse::Table,
        laid: &table::Laid,
        area: Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // One result supplies the row highlight, displayed words and available actions.
        let result = table
            .roll()
            .and_then(Result::ok)
            .zip(table.control)
            .zip(self.ctx.as_ref())
            .and_then(|((rolls, control), ctx)| {
                crate::roll_table::result_in(ctx, self.roll_reader(control), &rolls.marker.key)
            });
        let recorder = self.recorder(at);
        let mut block = v_flex()
            .w_full()
            .when_some(
                self.prose_measure.filter(|_| {
                    self.mode != Mode::Tile
                        && self.table_editor.is_none()
                        && !laid.scrolls
                        && laid.grid.is_none()
                }),
                |block, measure| block.max_w(measure.max(laid.width)),
            )
            .child(super::target(
                div().child(table::draw(
                    (self, at),
                    table,
                    laid,
                    result.as_ref().and_then(crate::roll_table::RollResult::row),
                    recorder.as_ref().zip(self.source_of(at)),
                    (self.table_editor.as_ref(), area, self.spelling.is_some()),
                    (window, cx),
                )),
                TABLE,
            ));
        // A marked table has its Roll unless the preparation refused its control
        // (`parse::Controls::at`).
        match (table.roll(), table.control) {
            (Some(Ok(rolls)), Some(control)) => {
                block =
                    block.child(self.roll_control(at, table, (rolls, control), result, window, cx));
            }
            (Some(Err(error)), _) => block = block.child(warning(error)),
            _ => {}
        }
        block.child(super::gap(S)).into_any_element()
    }

    /// The key a roll table's state has in the state context: this reader's and the table's
    /// control's (moved with it by `controls::Controls::carry`).
    fn roll_reader(&self, control: Control) -> crate::roll_table::TableKey {
        let act = self.known_of(control).map_or(0, |known| known.act.number());
        self.reader.table(control.source().0, act)
    }

    /// **Roll** and a box for a typed result under a marked table, its result line, and its
    /// warnings.
    fn roll_control(
        &self,
        at: usize,
        table: &parse::Table,
        (rolls, control): (&parse::Rolls, Control),
        result: Option<crate::roll_table::RollResult>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let reader = self.roll_reader(control);
        let id = self.id_of(control);
        let marker = &rolls.marker;
        // The handler shares the rows made when the table was read: a draw copies no cell.
        let ask = {
            let ctx = self.ctx.clone();
            let rolls = rolls.clone();
            move |typed: Option<i64>, window: &mut Window| {
                if let Some(ctx) = &ctx {
                    crate::roll_table::ask_in(ctx, reader, &rolls.marker, &rolls.rows, typed);
                    window.refresh();
                }
            }
        };
        let ask = Rc::new(ask);
        // The typed roll is the table's in its document, with its result (`roll_table`).
        let typed = self
            .ctx
            .as_ref()
            .map(|ctx| crate::roll_table::typed_in(ctx, reader))
            .unwrap_or_default();
        let on_change = {
            let ctx = self.ctx.clone();
            move |words: &str, _: &mut Window, _: &mut App| {
                if let Some(ctx) = &ctx {
                    crate::roll_table::set_typed_in(ctx, reader, words.to_owned());
                }
            }
        };
        let on_enter = {
            let ask = ask.clone();
            let ctx = self.ctx.clone();
            let key = marker.key.clone();
            move |window: &mut Window, _: &mut App| {
                let Some(ctx) = &ctx else { return };
                let typed = crate::roll_table::typed_in(ctx, reader);
                match crate::design::parse_signed(&typed) {
                    Some(value) => {
                        crate::roll_table::set_typed_in(ctx, reader, String::new());
                        ask(Some(value), window);
                    }
                    None if typed.trim().is_empty() => {}
                    None => {
                        crate::roll_table::typed_not_a_number_in(ctx, reader, &key);
                        window.refresh();
                    }
                }
            }
        };
        // Where the keyboard is among its controls: the row that holds it stays drawn.
        self.report_stop_row(at);
        let roll_focus = self.focus_of(id, window, cx);
        let typed_focused = {
            let kept = self.kept.clone();
            move |_: &mut Window, cx: &mut App| {
                kept.update(cx, |kept, _| kept.focused = Some(id));
            }
        };
        let c = colors();
        // The host's acts (`on_table`): `Add to roll tables` under a table that rolls with no
        // marker, which writes its marker; `Add to Log` beside a rolled result.
        let mark = self
            .on_table
            .clone()
            .filter(|_| table.implied)
            .map(|on_table| {
                // Which table it is among the note's tables is worked out at the press, from
                // the words drawn: a frame does nothing that grows with the note.
                let (words, marker) = (self.words.clone(), marker.clone());
                let start = control.source().0;
                super::Button::quiet(self.part(Part::Mark(id)), ADD_TO_ROLL_TABLES)
                    .density(Density::Read)
                    .name(format!(
                        "Add {} to roll tables",
                        crate::design::reader::human_label(&marker.key)
                    ))
                    .hint(ADD_TO_ROLL_TABLES_HINT)
                    .on_click(move |_, window, cx| {
                        let request = crate::roll_table::mark_choice(&words, start, marker.clone());
                        on_table(crate::roll_table::TableAct::Mark(request), window, cx);
                    })
            });
        let result_acts = result
            .as_ref()
            .and_then(crate::roll_table::RollResult::matched)
            .map(|result| {
                let words = result.words().to_owned();
                let copied = self
                    .kept
                    .read(cx)
                    .copied_roll
                    .as_ref()
                    .and_then(super::Copied::owner)
                    .is_some_and(|(owner, copied)| *owner == id && copied == result.words());
                let kept = self.kept.clone();
                let copy = super::Button::quiet(self.part(Part::Copy(id)), "Copy")
                    .copied(copied)
                    .density(Density::Read)
                    .name(format!(
                        "Copy the roll on {}",
                        crate::design::reader::human_label(&marker.key)
                    ))
                    .on_click(move |_, window, cx| {
                        let receipt =
                            super::Copied::write((id, words.clone()), words.clone(), window, cx);
                        kept.update(cx, |kept, _| kept.copied_roll = Some(receipt));
                    });
                let log = self.on_table.clone().map(|on_table| {
                    let roll = result.clone();
                    super::Button::quiet(self.part(Part::Log(id)), "Add to Log")
                        .density(Density::Read)
                        .name(format!(
                            "Add the roll on {} to the Log",
                            crate::design::reader::human_label(&marker.key)
                        ))
                        .on_click(move |_, window, cx| {
                            on_table(crate::roll_table::TableAct::Log(roll.clone()), window, cx);
                        })
                });
                (copy, log)
            });
        // `S` under the table's last rule, so the buttons do not touch it.
        v_flex()
            .pt(S)
            .child(
                wrapping_row()
                    .gap(S)
                    // The typed roll field keeps its own pointer (its own drag selects its
                    // words); the Roll button is a control of the document.
                    .when_some(self.presses.clone(), |row, presses| {
                        row.on_children_prepainted(move |bounds, _, _| {
                            for bounds in bounds.into_iter().skip(1) {
                                presses.ignore(bounds);
                            }
                        })
                    })
                    .child({
                        let pressed = ask.clone();
                        holds_press(div(), &self.kept, control, move |window, _| {
                            pressed(None, window);
                        })
                        .child(
                            super::Button::secondary(
                                self.part(Part::Roll(id)),
                                format!("Roll {}", marker.dice),
                            )
                            .track(&roll_focus)
                            .icon(icons::DICE)
                            .on_click(move |event, window, _| {
                                if not_by_mouse(event) {
                                    ask(None, window);
                                }
                            }),
                        )
                        .map(|button| source::control(button, self.presses.as_ref()))
                    })
                    .child(
                        super::TextField::new(self.part(Part::Typed(id)), typed.clone())
                            .when(!typed.trim().is_empty(), |field| {
                                field.trailing(super::secondary_text("Enter"))
                            })
                            .on_focused(typed_focused)
                            // The DM's own dice: the words say whose roll it is, and the field
                            // shows the row it lands on.
                            .placeholder(YOUR_ROLL)
                            .name(format!(
                                "{YOUR_ROLL} for {}",
                                crate::design::reader::human_label(&marker.key)
                            ))
                            .width(crate::gui::theme::XXL * 3.0)
                            .on_change(on_change)
                            .on_enter(on_enter),
                    )
                    .children(mark),
            )
            // One line under the Roll row, the paragraph gap `S` under it, is kept for the
            // result and its acts, one control high, so a roll moves nothing.
            .child(
                div()
                    .mt(S)
                    .h(Density::Read.control())
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(S)
                    .overflow_hidden()
                    // The result's acts keep their own pointer, as the typed roll does.
                    .when_some(self.presses.clone(), |row, presses| {
                        row.on_children_prepainted(move |bounds, _, _| {
                            for bounds in bounds.into_iter().skip(1) {
                                presses.ignore(bounds);
                            }
                        })
                    })
                    .children(result.map(|result| {
                        let result = result.into_words();
                        let words = format!("{ROLL_RESULT}: {result}");
                        // Shrink long results for the actions, keep Copy next to short ones.
                        super::target(
                            div()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .child(super::target(
                                    super::text::one_line(Type::Body, c.text, result.clone())
                                        .id(self.part(Part::Result(id)))
                                        .tooltip(super::tooltip::tip(result.into())),
                                    words,
                                )),
                            ROLL_RESULT,
                        )
                    }))
                    .children(result_acts.map(|(copy, log)| {
                        crate::gui::kit::flex_row()
                            .flex_none()
                            .gap(S)
                            .child(copy)
                            .children(log)
                    })),
            )
            .children(marker.per.warning().map(|words| warning(&words)))
            .into_any_element()
    }
}

/// A task box's name, for a screen reader and the harness: its state and the words of its own
/// line, cut to a short name, so two boxes of one note have two names.
pub(crate) fn task_name(done: bool, words: &str) -> String {
    short_name(if done { "Done task" } else { "Open task" }, words)
}

/// A callout's fold control's name: `Callout: ` and its title line, cut as a task's name is.
pub(crate) fn fold_name(words: &str) -> String {
    short_name("Callout", words.lines().next().unwrap_or_default())
}

/// A heading's fold control's name: `Section: ` and the heading's words, without its marks.
pub(crate) fn section_fold_name(words: &str) -> String {
    let line = words.lines().next().unwrap_or_default();
    short_name("Section", line.trim_start_matches('#').trim_start())
}

/// `state: words`, the words cut after a whole word to at most `LONGEST` characters.
fn short_name(state: &str, words: &str) -> String {
    /// How many characters of the line's words the name may hold.
    const LONGEST: usize = 48;
    let mut name = String::new();
    let mut length = 0;
    for word in words.split_whitespace() {
        let more = word.chars().count() + usize::from(length > 0);
        if length + more > LONGEST {
            if length == 0 {
                // A first word longer than the cut (a pasted address): its start.
                name.extend(word.chars().take(LONGEST));
            }
            name.push('…');
            break;
        }
        if length > 0 {
            name.push(' ');
        }
        name.push_str(word);
        length += more;
    }
    if name.is_empty() {
        state.to_owned()
    } else {
        format!("{state}: {name}")
    }
}

/// Each element of a Markdown view that has an id, by what it is: a control's elements by its
/// identity (a link's boxes also by their wrapped line), a block's by its block.
#[derive(Clone, Copy, Debug)]
enum Part {
    Rows,
    Viewer,
    Words(usize),
    Table(usize),
    Task(ControlId),
    /// A callout's fold control.
    Fold(ControlId),
    /// An embed's `From` link, and the reader of its words: the reader's state is that note's
    /// (its key holds the note's id), so another note at the embed starts as written.
    From(ControlId),
    EditEmbed(ControlId),
    Embed(ControlId, uuid::Uuid),
    /// A link's target over one wrapped line of its words.
    Link(ControlId, usize),
    /// A link as one, over all its lines: the key of its card (`kit::link_card`).
    Card(ControlId),
    Figure(ControlId),
    Roll(ControlId),
    Result(ControlId),
    Typed(ControlId),
    /// `Add to roll tables` under a table that rolls with no marker.
    Mark(ControlId),
    /// A roll result's `Copy` and `Add to Log`.
    Copy(ControlId),
    Log(ControlId),
    /// A control's "ring shown" state.
    Shown(ControlId),
}

/// The element id of `part` in the view `view`: the one maker of a Markdown view's element ids,
/// so no two elements of one view share an id.
fn part_id(view: &Arc<ElementId>, part: Part) -> ElementId {
    let name = match part {
        Part::Rows => "rows".to_owned(),
        Part::Viewer => "viewer".to_owned(),
        Part::Words(block) => format!("words-{block}"),
        Part::Table(block) => format!("table-{block}"),
        Part::Task(id) => format!("task-{id}"),
        Part::Fold(id) => format!("fold-{id}"),
        Part::From(id) => format!("from-{id}"),
        Part::EditEmbed(id) => format!("edit-embed-{id}"),
        Part::Embed(id, note) => format!("embed-{id}-{note}"),
        Part::Link(id, line) => format!("link-{id}-{line}"),
        Part::Card(id) => format!("card-{id}"),
        Part::Figure(id) => format!("figure-{id}"),
        Part::Roll(id) => format!("roll-{id}"),
        Part::Result(id) => format!("roll-result-{id}"),
        Part::Typed(id) => format!("typed-{id}"),
        Part::Mark(id) => format!("mark-table-{id}"),
        Part::Copy(id) => format!("copy-roll-{id}"),
        Part::Log(id) => format!("log-roll-{id}"),
        Part::Shown(id) => format!("shown-{id}"),
    };
    let id = ElementId::NamedChild(view.clone(), name.into());
    #[cfg(test)]
    PART_IDS.with(|ids| ids.borrow_mut().push(id.clone()));
    id
}

#[cfg(test)]
thread_local! {
    /// Tests only: every element id the Markdown views made (`part_id`), in order.
    pub(crate) static PART_IDS: std::cell::RefCell<Vec<ElementId>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The harness's name before a link's words while it shows the focus ring.
pub(crate) const FOCUSED: &str = "Focus: ";

/// The words of a roll table's field for a roll the DM made with their own dice, and the start
/// of its accessible name (`Your roll for <table>`).
pub(crate) const YOUR_ROLL: &str = "Your roll";

/// The harness's name for a roll table's result line.
pub(crate) const ROLL_RESULT: &str = "Table roll result";

/// The act under a table that rolls with no marker: it writes the marker, so loot, journeys
/// and the NPC generator can roll the table by its key.
pub(crate) const ADD_TO_ROLL_TABLES: &str = "Add to roll tables";

/// Its hover: what the act does.
const ADD_TO_ROLL_TABLES_HINT: &str =
    "Adds a marker line above the table, so loot and journeys can roll it by name.";

/// A table's name in tests: the rows and their rules, without the controls under them.
pub(crate) const TABLE: &str = "Markdown table";

/// A warning under a table, in its parser's words.
fn warning(words: &str) -> AnyElement {
    super::Message::new(super::Tone::Warning, words.to_owned())
        .small()
        .into_any_element()
}

/// The file a link resolves from and the name its dice show in the rail.
#[derive(Clone, Copy)]
struct From<'a> {
    file: Option<&'a NoteFile>,
    entry: Option<&'a SharedString>,
}

impl Follow {
    fn roll_source(&self, from: From<'_>) -> RollSource {
        if let Some((source, _)) = &self.roll_source {
            return source.clone();
        }
        let name = from
            .entry
            .map(|name| name.as_ref())
            .or_else(|| {
                std::path::Path::new(from.file?.path())
                    .file_stem()?
                    .to_str()
            })
            .unwrap_or("Note");
        match from.file {
            Some(file) => RollSource::file(name, crate::lookup::Folder::Campaign, file.clone()),
            None => RollSource::text(name),
        }
    }
}

/// Follow a pressed link: the caller's handler, else the reader's routing. `to` is where its
/// host found it goes (its card's value): a note link or a bold name that names one object
/// sends that to Lookup.
fn follow(
    target: &LinkTarget,
    to: Option<&Destination>,
    from: From<'_>,
    handlers: &Follow,
    window: &mut Window,
    cx: &mut App,
) {
    let (on_link, on_target, ctx) = (
        handlers.on_link.as_ref(),
        handlers.on_target.as_ref(),
        handlers.ctx.as_ref(),
    );
    // The link is followed: its card goes (`kit::link_card`).
    super::link_card::followed(window, cx);
    if let Some(on_target) = on_target {
        on_target(target, window, cx);
        return;
    }
    // A host that opens notes itself takes where the link goes, as this reader found it; a
    // bold name, its words.
    match (target, to, &handlers.on_note, &handlers.on_named) {
        (LinkTarget::Note(words), to, Some(on_note), _) => {
            match to {
                Some(to) => on_note(to, window, cx),
                None => on_note(&Destination::from_note(None, words, from.file), window, cx),
            }
            window.refresh();
            return;
        }
        (LinkTarget::Note(words), _, None, _) if let Some(on_own_note) = &handlers.on_own_note => {
            on_own_note(words, window, cx);
            window.refresh();
            return;
        }
        (LinkTarget::Lookup(words), _, _, Some(on_named)) => {
            on_named(words, window, cx);
            window.refresh();
            return;
        }
        _ => {}
    }
    if let Some(on_link) = on_link {
        let destination = match target {
            LinkTarget::Note(note) => Some(format!("{}{note}", crate::markdown_view::NOTE_LINK)),
            LinkTarget::Url(url) => Some(url.clone()),
            LinkTarget::Lookup(words) => Some(words.clone()),
            LinkTarget::Relative(_) | LinkTarget::Roll(_) | LinkTarget::Missing(_) => None,
        };
        if let Some(destination) = destination {
            on_link(&destination, window, cx);
            return;
        }
    }
    match target {
        LinkTarget::Missing(_) => return,
        LinkTarget::Relative(path) => {
            if let Some(ctx) = ctx {
                crate::markdown_view::send_relative_link(ctx, path.clone(), from.file.cloned());
            }
        }
        LinkTarget::Url(url) => {
            cx.open_url(url);
            return;
        }
        LinkTarget::Note(note) => {
            if let Some(ctx) = ctx {
                match to {
                    Some(to) => crate::markdown_view::send_destination(ctx, to.clone()),
                    None => {
                        crate::markdown_view::send_note_link(ctx, note.clone(), from.file.cloned())
                    }
                }
            }
        }
        LinkTarget::Lookup(words) => {
            if let Some(ctx) = ctx {
                // One note opens; any other bold name is a search in Lookup.
                match to {
                    Some(to @ Destination::Object { .. }) => {
                        crate::markdown_view::send_destination(ctx, to.clone())
                    }
                    _ => crate::markdown_view::send_lookup_link(ctx, words.clone()),
                }
            }
        }
        LinkTarget::Roll(link) => {
            if let Some(ctx) = ctx {
                let source = handlers.roll_source(from);
                let keys = window.modifiers();
                crate::rolls::ask_pressed(
                    ctx,
                    &source,
                    link,
                    keys.shift,
                    keys.control || keys.platform,
                );
            }
        }
    }
    // The next frame's logic routes what the press left (`Splat::route`).
    window.refresh();
}

#[cfg(test)]
thread_local! {
    /// How many times a note link was found in the link index for its words (a test reads it:
    /// an unchanged frame finds none).
    pub(crate) static RESOLVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A note link looked up in the link index, for its words.
fn resolve(
    index: &crate::lookup::ContentIndex,
    note: &str,
    from: Option<&NoteFile>,
) -> crate::world::Go {
    #[cfg(test)]
    RESOLVES.with(|count| count.set(count.get() + 1));
    index.resolve_link(note, from)
}

/// A link's hover words, for a link with no card: where a web link goes, what a dice link rolls.
fn hint(target: &LinkTarget) -> Option<String> {
    match target {
        LinkTarget::Url(url) => Some(url.clone()),
        LinkTarget::Roll(link) => Some(crate::rolls::hint(link)),
        LinkTarget::Missing(_) => Some("Create a note or choose an existing one".to_owned()),
        LinkTarget::Note(_) | LinkTarget::Relative(_) | LinkTarget::Lookup(_) => None,
    }
}

/// Where a link goes in the link index, the reader's own routing: a note link by the Obsidian
/// rule, a bold name by its whole words. Its card shows it and a press sends it (`follow`). A
/// web or dice link goes to no object. An editor handles a missing link at its source byte.
fn destination(
    target: &LinkTarget,
    from: Option<&NoteFile>,
    ctx: Option<&StateContext>,
) -> Option<Destination> {
    let index = || ctx?.get(crate::requests::LINK_INDEX);
    match target {
        LinkTarget::Note(words) => {
            #[cfg(test)]
            RESOLVES.with(|count| count.set(count.get() + 1));
            Some(index()?.note_link(words, from))
        }
        LinkTarget::Lookup(words) => Some(index()?.bold_name(words)),
        LinkTarget::Missing(_)
        | LinkTarget::Relative(_)
        | LinkTarget::Url(_)
        | LinkTarget::Roll(_) => None,
    }
}

/// A link's accessible name: its words, and for a note link the note it opens
/// (`the bell keeper (opens Oskar)`).
fn accessible_name(
    words: &str,
    target: &LinkTarget,
    ctx: Option<&StateContext>,
    from: Option<&NoteFile>,
) -> String {
    let opens = match target {
        LinkTarget::Missing(_) => return format!("Repair link to {words}"),
        LinkTarget::Note(note) => {
            ctx.and_then(link_index)
                .and_then(|index| match resolve(&index, note, from) {
                    crate::world::Go::Item(at, _) => Some(index.items[at].entry.name.clone()),
                    _ => None,
                })
        }
        _ => None,
    };
    match opens {
        Some(name) if name != words => format!("{words} (opens {name})"),
        _ => words.to_owned(),
    }
}

/// A compact reader's `Field`/`Value` rows: the field's name in `StatLabel`, its value in `Stat`.
/// A field row's words as the document draws them: the field's name with blanks for `_`, and
/// its value as a reader reads it (`true` is `Yes`). The one place, for the draw and for a find
/// (`found::matches`).
pub(super) fn field_row(row: &[String]) -> [String; 2] {
    let field = row
        .first()
        .map_or("", String::as_str)
        .trim()
        .replace('_', " ");
    let value = parse::display_field_value(row.get(1).map_or("", String::as_str).trim());
    [field, value]
}

fn fields(at: usize, rows: &[Vec<String>], width: Option<Pixels>, spacing: Pixels) -> AnyElement {
    let c = colors();
    let available = width.unwrap_or(READER_MEASURE);
    let label = (available * 0.25).clamp(px(100.0), px(145.0));
    let value = (available - label - L).max(px(70.0));
    v_flex()
        .relative()
        .child(select::labels(at))
        .gap(spacing)
        .children(rows.iter().map(|row| {
            let [field, shown] = field_row(row);
            flex_row()
                .gap(M)
                .child(div().w(label).flex_none().child(super::text(
                    Type::StatLabel,
                    c.text,
                    field,
                )))
                .child(
                    div()
                        .w(value)
                        .min_w_0()
                        .child(super::text(Type::Stat, c.text, shown)),
                )
        }))
        .into_any_element()
}

/// Tests: what the placed documents built in a settled frame (`rows_built`).
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct RowsBuilt {
    /// The rows built, of every document.
    pub built: usize,
    /// The rows the documents have.
    pub rows: usize,
    /// How many documents were placed.
    pub documents: usize,
}

/// Tests: settle, and count what the placed documents built in the last frame.
#[cfg(test)]
pub(crate) fn rows_built(shell: &mut crate::gui::harness::Shell) -> RowsBuilt {
    use placed::ROWS_BUILT;
    ROWS_BUILT.with(|counts| *counts.borrow_mut() = Some(Default::default()));
    shell.settle();
    let counts = ROWS_BUILT.with(|counts| counts.borrow_mut().take().unwrap_or_default());
    RowsBuilt {
        built: counts.values().map(|(built, _)| *built).sum(),
        rows: counts.values().map(|(_, rows)| *rows).sum(),
        documents: counts.len(),
    }
}

#[cfg(test)]
thread_local! {
    /// How many places of the wanted heading the Readers looked at (`Markdown::render`).
    pub(crate) static HEADING_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many Readers were painted with heights not complete while a request for their note
    /// was waiting (`PlacedRows::prepaint`).
    pub(crate) static INCOMPLETE_PAINTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
