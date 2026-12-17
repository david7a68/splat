//! The note editor draws one document. The Reader draws the blocks outside the selection.
//! A text area draws the selected blocks (the seat) with their styles. The model maps edits
//! back to the original Markdown. Ctrl+E shows Markdown in every row of this editor.
//!
//! ```ignore
//! kit::NoteEditor::new(("note", id), draft.snapshot())
//!     .handle(&handle)                     // the caller's state (`NoteHandle`)
//!     .fill()
//!     .on_edit(|edit, base, _, cx| /* the draft takes it: */ Some(answer))
//!     .on_step(|back, _, cx| /* the draft's Undo or Redo: */ Some(now))
//! ```
//!
//! The editor's model always holds the whole note, and keeps its selection, seat and kept
//! values in bytes of the whole note (`NoteByte`). A window only says where the shown part
//! starts: the Reader parses the whole note and draws from there on (`Markdown::start`), and no
//! selection reaches above it. Only the text area needs offsets in the displayed words.
//!
//! The caller's draft owns the note's words, their revision and their one typing history
//! (`splat_content_ui::note_editor::history`). The editor's model keeps the words only as a cache
//! at a revision: each frame it follows the draft's snapshot by the logged changes (its
//! selection moves through them, or takes the one a write states), and takes the words whole
//! only when the log does not reach back. Each of the DM's edits goes to the draft through one
//! callback (`on_edit`) that answers in the same call with the draft's new revision; Ctrl+Z and
//! Ctrl+Y ask the draft (`on_step`). An edit found while the caller itself is calling the editor
//! (a `NoteHandle` method) waits and goes at the end of the event.
//!
//! The note's bytes as shown are the model (`splat_content_ui::note_editor::NoteModel`). Two paths, one
//! each way, join it to the text area: `NoteState::sync` is the only code that writes the text
//! area's words or selection, and only where they differ from what the model says it must show;
//! `NoteState::take` is the only way the model learns from the text area, and it does nothing
//! when the text area holds what the model holds. So a re-seat is never taken as an edit, and a
//! caret move never changes a word.
//!
//! A key at the seat's edge would stop there or do the wrong thing: the edge keys (`edges`) are
//! taken before the text area sees them, only while the note's own input has the keyboard. When
//! a segment lies beyond the edge, a character or word key widens the seat by it, the text area
//! takes the wider text, the key acts natively, and the seat settles back to the segments the
//! selection touches. Up and Down cross at once: the drawn block beside answers where the goal x
//! lies on its row (`Markdown::source_probe`). Undo and Redo are the model's. Every move of the
//! DM's goes through one entry (`NoteState::dm`), which ends a composition first.
//!
//! A new note is at rest: the whole note is drawn and no text area is shown. A press, a placed
//! caret, `focus` or Tab opens it; it never goes back to rest, so the seat stays open while
//! the keyboard is elsewhere.
use super::field::{self, LinkPress, Links};
use super::markdown::{Markdown, Previews, SourceProbe, View, Visual};
use super::{button::element_name, target};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, S, Type, TypeExt, XS, colors};
use gpui::{
    Action, AnyElement, App, AppContext as _, Context, Div, ElementId, Entity,
    EntityInputHandler as _, FocusHandle, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, point, prelude::*, px,
};
use gpui_component::Sizable as _;
use gpui_component::input::{self as library, InputEvent, Textarea, TextareaState};
use splat_content_ui::note_editor::history::{Applied, BodyRevision, Edit, Snapshot};
use splat_content_ui::note_editor::{
    BlockKind, NoteByte, NoteModel, Seat, SeatByte, Stamped, Toward, floor_boundary, slice,
};
use std::ops::Range;
use std::rc::Rc;

mod anchor;
mod link_source;
mod moves;
#[cfg(test)]
pub(crate) mod tests;
pub use link_source::{
    Attached, BEST, EntryName, LinkSource, Made, MadeFile, MadeKind, NamePlace, NewImage, NewNote,
    NoteKey, NoteLink, NoteLinks, NpcAction, NpcCard,
};
use moves::NoteState;
#[cfg(test)]
pub(crate) use moves::{FRAMES_ASKED, POINTED, ROWS_ASKED, SET_VALUES};

/// Distance from a framed editor's side to its scroll column.
pub(crate) fn frame_inset() -> Pixels {
    XS + FOCUS_WIDTH
}

/// The DM's edit, in bytes of the whole note, from the view at revision `base`: the draft's
/// answer, in the same call (`None`: no draft takes edits).
type OnEdit = Rc<dyn Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer>>;
/// Ctrl+Z (`true`) or Ctrl+Y: the draft's step, and the note after it (`None`: no step).
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App) -> Option<Snapshot>>;
/// The DM moved the caret (`NoteEditor::on_move`).
type OnMove = Rc<dyn Fn(&mut Window, &mut App)>;

/// The draft's answer to the DM's edit: what it did (`None`: no draft; the editor takes the note
/// whole), and the note now (it may have moved further: an own write after the edit).
pub struct EditAnswer {
    pub applied: Option<Applied>,
    pub now: Snapshot,
}

/// A press the editor took in the open block is its own: the default is prevented, so the text
/// area's own press (and so its own drag) and the elements under it leave it alone, and the
/// window's own text selection (the root's layer) does not start at it, as the text area's
/// press kept it from starting. Every handler that takes such a press calls this.
fn claim_press(window: &mut Window, cx: &mut App) {
    window.prevent_default();
    gpui_component::GlobalState::init(cx);
    gpui_component::GlobalState::suppress_text_selection(cx);
}

/// The room gpui-base's text area keeps at the right of its text: it wraps at its text bounds less
/// this (`RIGHT_MARGIN` in its `element.rs`, private). The open block's text area is that much
/// wider, so it wraps at the Reader's width (`wrap_sweep` proves it).
const LIBRARY_WRAP_MARGIN: Pixels = px(10.0);

/// A caller's read of the note: the whole note's words and the selection (bytes of the whole
/// note, the caret at the range's start when `reversed`), from one revision of the model. At
/// rest, the caret at the window's start. `revision` is the draft's revision the words are a copy
/// of (`None` while an edit waits for the draft).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRead {
    pub words: SharedString,
    pub selection: Range<usize>,
    pub reversed: bool,
    pub revision: Option<BodyRevision>,
}

impl NoteRead {
    /// The caret's byte.
    pub fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }
}

/// A note editor's state that the caller keeps (`NoteEditor::handle`): it reads the note and
/// places the caret and writes words, all in bytes of the whole note. Keep one per note.
/// Two handles are equal when they are one editor.
#[derive(Clone, PartialEq)]
pub struct NoteHandle(Entity<NoteState>);

#[derive(Clone, Copy, PartialEq)]
enum Height {
    Content,
    Fill,
    Rows(usize),
}

type ResumeTask = Rc<dyn Fn(&str, usize, &mut App) -> bool>;

/// One document with an active input and its surrounding Markdown blocks.
#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    snapshot: Snapshot,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    height: Height,
    links: Links,
    visual: Visual,
    on_edit: Option<OnEdit>,
    resume_task: Option<ResumeTask>,
    on_step: Option<OnStep>,
    on_move: Option<OnMove>,
    document: Option<crate::lookup::NoteFile>,
    /// The note whose roll tables these are, when links do not resolve from it (`rolls_of`).
    rolls: Option<uuid::Uuid>,
    /// The column the note is in, when it does not `fill` its own (`scroll_in`).
    scroll: Option<ScrollHandle>,
    /// The entry whose rolls the drawn blocks name (`entry`).
    entry: Option<SharedString>,
    /// The blocks the caller manages (`managed`).
    managed: Option<splat_content_ui::note_editor::Managed>,
    /// The caller marks the keyboard, not the editor's ring (`marked_by_caller`).
    marked_by_caller: bool,
    local_bar: SearchBar,
    separate_results: bool,
    /// Words typed on the page come here (`typed_here`): the ring shows.
    typed_here: bool,
    /// A section tile provides its own title rule and a whole scroll column.
    in_tile: bool,
    prose_measure: Option<Pixels>,
    /// The pane's side of its typed jump to a heading (`lands`).
    landing: Option<super::markdown::Landing>,
    /// The find whose matches the drawn blocks mark (`find`).
    find: Option<super::find::FindHandle>,
    /// The campaign's notes, for the link picker (`[[`, `/`, Ctrl+K).
    note_links: NoteLinks,
    /// The note's file, for a pasted or dropped image (`file`).
    file: Option<Rc<std::path::Path>>,
}

/// What the caller gives the editor's state each frame besides its words.
pub(super) struct Given {
    pub links: Links,
    pub on_edit: Option<OnEdit>,
    pub on_step: Option<OnStep>,
    pub on_move: Option<OnMove>,
    pub scroll: Option<ScrollHandle>,
    pub managed: Option<splat_content_ui::note_editor::Managed>,
    pub note_links: NoteLinks,
    pub file: Option<Rc<std::path::Path>>,
}

impl NoteHandle {
    pub(crate) fn result_lines(
        &self,
        id: &ElementId,
        window: &Window,
        cx: &App,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        (
            moves::made_lines(&self.0, id, cx),
            moves::spell_result(&self.0, id, window, cx),
        )
    }
}

impl NoteEditor {
    /// An editor of campaign text: `links` is the campaign's notes, which its link picker reads
    /// (`[[`, `/`, Ctrl+K on selected words). Every editor has the picker.
    pub fn new(id: impl Into<ElementId>, snapshot: Snapshot, links: NoteLinks) -> Self {
        Self {
            id: id.into(),
            snapshot,
            handle: None,
            name: None,
            height: Height::Content,
            links: Links::default(),
            visual: Visual::default(),
            on_edit: None,
            resume_task: None,
            on_step: None,
            on_move: None,
            document: None,
            rolls: None,
            scroll: None,
            entry: None,
            managed: None,
            marked_by_caller: false,
            local_bar: SearchBar::Adaptive,
            separate_results: false,
            typed_here: false,
            in_tile: false,
            prose_measure: None,
            landing: None,
            find: None,
            note_links: links,
            file: None,
        }
    }

    /// Use the caller's state (`NoteHandle`) in place of one kept under the id.
    pub fn handle(mut self, handle: &NoteHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    properties! {
        /// The accessible name.
        name(text),
        /// Words typed while the keyboard is with the page (no control holds it) come to this note
        /// (the Notes panel's). It shows the focus ring as if it had the keyboard, so the DM sees
        /// where the words go.
        typed_here(bool),
    }

    /// The caller draws the same editor's results in a separate footer.
    pub(crate) fn separate_results(mut self) -> Self {
        self.separate_results = true;
        self
    }

    /// The editor fills its parent and scrolls inside it.
    pub fn fill(mut self) -> Self {
        self.height = Height::Fill;
        self
    }

    /// Scroll the text in this many lines. Results take their own space below the field.
    pub fn rows(mut self, rows: usize) -> Self {
        self.height = Height::Rows(rows);
        self
    }

    /// A pending answer can consume an open task press before it toggles.
    pub(crate) fn resume_task(
        mut self,
        resume: impl Fn(&str, usize, &mut App) -> bool + 'static,
    ) -> Self {
        self.resume_task = Some(Rc::new(resume));
        self
    }

    /// A followed note link (a press on a drawn one, Ctrl+click in the input) goes to the
    /// caller, with the note it names. Other links keep the Reader's own routing.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.on_note = Some(Rc::new(handler));
        self
    }

    /// Show the page's summaries and embedded notes at their source ranges.
    pub(crate) fn previews(mut self, previews: Previews) -> Self {
        self.visual.previews = Some(previews);
        self
    }

    /// A preview's From link opens the note whose words it shows.
    pub(crate) fn on_embed(
        mut self,
        handler: impl Fn(&crate::lookup::NoteFile, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.visual.on_embed = Some(Rc::new(handler));
        self
    }

    /// Follow a link relative to the file where the reader found it.
    pub(crate) fn on_destination(
        mut self,
        handler: impl Fn(&crate::lookup::card::Destination, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.visual.on_destination = Some(Rc::new(handler));
        self
    }

    /// A press under a roll table in the drawn words (`Markdown::on_table`): with one, a table
    /// that rolls with no marker offers `Add to roll tables`, and a result offers `Add to Log`.
    pub fn on_table(
        mut self,
        handler: impl Fn(crate::roll_table::TableAct, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.links.on_table = Some(Rc::new(handler));
        self
    }

    /// The DM's edit goes to the draft here, in bytes of the whole note, with the revision the
    /// editor's words are a copy of; the draft answers in the same call. The handler must not
    /// call the editor's handle (the editor is in the middle of its own update).
    pub fn on_edit(
        mut self,
        handler: impl Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer> + 'static,
    ) -> Self {
        self.on_edit = Some(Rc::new(handler));
        self
    }

    /// Ctrl+Z (`true`) and Ctrl+Y step the draft's one typing history here; the handler gives
    /// the note after the step. The same rule as `on_edit`.
    pub fn on_step(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) -> Option<Snapshot> + 'static,
    ) -> Self {
        self.on_step = Some(Rc::new(handler));
        self
    }

    event_handler!(
        /// The DM moved the caret: a key that moves it, or a press on the note (a drawn block, the
        /// open block, below the note). Not typing, not a selection the draft's answer states, not a
        /// program's caret. Told once per move, from the editor's one input path (`Note::dm`). The
        /// same rule as `on_edit`.
        on_move()
    );

    /// The file of the note these words are, so its links resolve from it.
    pub fn document(mut self, file: impl Into<Option<crate::lookup::NoteFile>>) -> Self {
        self.document = file.into();
        self.links.from = self.document.clone();
        self
    }

    /// The note whose roll tables these are, when it is not the `document` links resolve from
    /// (`Markdown::rolls_of`).
    pub fn rolls_of(mut self, id: impl Into<Option<uuid::Uuid>>) -> Self {
        self.rolls = id.into();
        self
    }

    /// The note sits in the caller's scroll column (a reader's pane) instead of filling its
    /// own: the caret comes into that column's view, PageUp and PageDown scroll it, and a
    /// typed jump to a heading scrolls it.
    pub fn scroll_in(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// The pane the note is drawn in, by its side of the pane's typed jump to a heading
    /// (`markdown::PaneJump`): only that pane's jump lands on the note's headings.
    pub fn lands(mut self, landing: &super::markdown::Landing) -> Self {
        self.landing = Some(landing.clone());
        self
    }

    /// In the caller's column (`scroll_in`), the caller marks that the note has the keyboard (a
    /// DM screen tile's title rule), and the editor draws no focus ring of its own: one mark,
    /// and none cut by a column that ends at the words' edge.
    pub fn marked_by_caller(mut self) -> Self {
        self.marked_by_caller = true;
        self
    }

    /// Constrain prose, open fields and rules while letting a wide table use the whole pane.
    pub(crate) fn prose_width(mut self, measure: Pixels) -> Self {
        self.prose_measure = Some(measure);
        self
    }

    /// A tile fills its column and keeps only the title rule, even in Source.
    pub(super) fn in_tile(mut self, measure: Pixels) -> Self {
        self.in_tile = true;
        self.prose_width(measure)
    }

    /// The host's find (`kit::find`): the drawn blocks and open input mark its matches while
    /// its bar is open, and its current match comes into view.
    /// The find's replace (Ctrl+H, with `FindHandle::on_replace` on the host)
    /// changes the note through its one edit path: each replace is one Undo step.
    pub fn find(mut self, find: &super::find::FindHandle) -> Self {
        self.find = Some(find.clone());
        self.local_bar = SearchBar::External;
        self
    }

    /// Keep the search with this editor while its host owns the query and scope.
    pub(crate) fn search_in(
        mut self,
        find: &super::find::FindHandle,
        stack_if_narrow: bool,
    ) -> Self {
        self.find = Some(find.clone());
        self.local_bar = if stack_if_narrow {
            SearchBar::Adaptive
        } else {
            SearchBar::Inline
        };
        self
    }

    /// The entry the note is: a pressed dice number's roll names it.
    pub fn entry(mut self, name: impl Into<SharedString>) -> Self {
        self.entry = Some(name.into());
        self
    }

    /// The note's file: an image pasted (Ctrl+V) or dropped on the note is saved for it
    /// (`LinkSource::attach`: where Obsidian puts the vault's attachments, else beside it) and
    /// embedded at the caret, with Undo. Without one, an image goes in as nothing, and the line
    /// under the note says why.
    pub fn file(mut self, path: impl Into<Rc<std::path::Path>>) -> Self {
        self.file = Some(path.into());
        self
    }

    /// The blocks the caller manages (`Markdown::managed`): each is one segment, which the
    /// caret opens whole, and one muted line while it is drawn.
    pub fn managed(mut self, managed: splat_content_ui::note_editor::Managed) -> Self {
        self.managed = Some(managed);
        self
    }
}

enum SearchBar {
    /// The caller owns the bar (World, Lookup, a tile).
    External,
    /// Keep fields and controls together when the host guarantees panel width.
    Inline,
    /// Stack controls in a narrow editor.
    Adaptive,
}

impl RenderOnce for NoteEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                NoteState::new(SharedString::default(), NoteModel::new(""), window, cx)
            }),
        };
        let find = self
            .find
            .clone()
            .unwrap_or_else(|| state.read(cx).search.clone());
        let given = Given {
            links: self.links.clone(),
            on_edit: self.on_edit.clone(),
            on_step: self.on_step.clone(),
            on_move: self.on_move.clone(),
            scroll: self.scroll.clone(),
            managed: self.managed,
            note_links: self.note_links.clone(),
            file: self.file.clone(),
        };
        let snapshot = self.snapshot.clone();
        let moves::Frame {
            input,
            focused,
            ty,
            line,
            hole: seat,
            fresh_line,
            selection,
            words,
            start: window_start,
            end: window_end,
            rules,
            press,
            scroll,
            focus,
            probe,
            reveal,
            drawn,
            tables,
            headings,
        } = state.update(cx, |state, cx| state.frame(&snapshot, given, window, cx));
        let menu = moves::context_layer(&state, &tables, window, cx);
        let name = self.name.clone().unwrap_or_default();
        let at_rest = seat.is_none();
        let scrolls = self.height != Height::Content;
        let anchor = match reveal {
            Some(moves::Reveal::Keep(top)) if scrolls => Some(anchor::Input::track(&state, top)),
            _ => None,
        };
        // The text area and the surrounding document must agree when the caret crosses
        // a heading. Formatted notes use their type and the DM's own line breaks.
        let heading_rules = !self.in_tile && state.read(cx).is_source();
        let area = seat.as_ref().map(|_| {
            // The smallest size has no padding above or below its lines; its padding at the
            // sides is taken back by the margins below, so the words start and wrap where
            // the Reader's do.
            let textarea = Textarea::new(&input)
                .appearance(false)
                .aria_label(name.clone())
                .with_size(gpui_component::Size::XSmall)
                .w_full()
                .font(ty.font())
                .text_size(ty.size_px())
                .line_height(line);
            let side = gpui_component::Size::XSmall.input_px();
            let checking = state.clone();
            let area = div()
                .relative()
                .ml(-side)
                .mr(-(side + LIBRARY_WRAP_MARGIN))
                .when_some(self.prose_measure, |area, measure| {
                    area.max_w(measure + side * 2.0 + LIBRARY_WRAP_MARGIN)
                })
                .ty(ty)
                .line_height(line)
                .text_color(colors().text)
                .children(anchor.as_ref().map(|(input, _)| input.clone()))
                .child(textarea)
                .child(super::on_paint(move |_, window, cx| {
                    checking.update(cx, |state, cx| state.paint_spelling(window, cx));
                }))
                .when(heading_rules, |area| {
                    area.child(field::section_rules(
                        input.clone(),
                        rules,
                        super::markdown::SECTION_RULE_GAP + crate::gui::theme::HAIRLINE_WIDTH,
                    ))
                })
                .child(field::caret_mark(field::area_caret(input.clone())));
            // Every left press here is the note's, before the text area acts on it: the editor owns
            // every drag (the text area's own drag starts only from its own press). A press with
            // the key that adds a caret or starts a column selection: one caret. A second or
            // third press at the place of a press on a drawn word: the first press's byte, not
            // the character the opened block moved under the pointer.
            // Ctrl+click resolves the link against the whole note (a reference defined in
            // another block, or above the Notes panel's window).
            let whole = state.clone();
            let whole: field::LinkAt = Rc::new(move |at, cx| whole.read(cx).link_at(at, cx));
            let (again, linked, link_whole) = (state.clone(), input.clone(), whole.clone());
            let area = area.capture_any_mouse_down(move |event, window, cx| {
                // A Ctrl+press on a link is held as the link's: within the click's allowance
                // its release follows the link (`field::link_press`, the link handler's own
                // test).
                let link = field::link_press(&linked, &link_whole, event, window, cx).is_some();
                // Taken: the default is prevented, which the text area's own press (and so its
                // own drag) and the focus transfer of the elements under it respect; Ctrl+click
                // on a link in the source still sees the press (`follow_links_in`).
                if again.update(cx, |state, cx| {
                    state.input(moves::Input::PressInArea(event, link), window, cx)
                }) {
                    claim_press(window, cx);
                }
            });
            let repair = state.clone();
            let repair: field::RepairLink = Rc::new(move |byte, window, cx| {
                repair.update(cx, |state, cx| {
                    if let Some(at) = state.source_byte(byte) {
                        state.change_link(at, window, cx);
                    }
                });
            });
            field::follow_links_in(
                area,
                &input,
                &press,
                self.links.clone(),
                whole,
                Some(repair),
            )
            .when_some(fresh_line, |area, fresh| {
                // The input already occupies one row, even when it follows
                // an unterminated line. Reserve the blank above it and,
                // before a heading, the blank below it, outside the input.
                let blank = Type::Prose.line_px();
                div()
                    .w_full()
                    .when(fresh.at > 0, |frame| frame.pt(blank))
                    .when(!fresh.then.is_empty(), |frame| frame.pb(blank))
                    .child(area)
            })
            .into_any_element()
        });
        let empty = words.is_empty() && seat.is_none();
        let column = if empty {
            // An empty note at rest: one muted line; a press opens it.
            let opener = state.clone();
            div()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    opener.update(cx, |state, cx| {
                        state.input(moves::Input::Press(moves::Press::End, event), window, cx);
                    });
                })
                .child(super::secondary_text(EMPTY_HINT))
                .into_any_element()
        } else {
            // A repeated heading and date are page metadata in both modes.
            // Entering or selecting those bytes exposes them for editing.
            let mut visual = self.visual.clone().at(state.read(cx).read().revision);
            let window_start = visual
                .previews
                .as_ref()
                .map(|items| items.body_start)
                .filter(|start| {
                    seat.as_ref().is_none_or(|range| range.start >= *start)
                        && selection.iter().all(|range| range.start >= *start)
                })
                .map_or(window_start, |start| start.max(window_start));
            let view = state.read(cx).view(|| {
                let editing = state.clone();
                visual.edit_embed = Some(Rc::new(move |range, window, cx| {
                    editing.update(cx, |state, cx| {
                        state.input(moves::Input::EditEmbed(drawn.map(|()| range)), window, cx);
                    });
                }));
                visual
            });
            document(
                &self,
                view,
                heading_rules,
                (words, window_start..window_end),
                (
                    // A fresh line before the first block replaces no row.
                    // An existing empty line still needs its own hole.
                    seat.filter(|_| {
                        !fresh_line.is_some_and(|line| {
                            line.at == window_start && window_start < window_end
                        })
                    }),
                    selection,
                    headings,
                    tables,
                    state.read(cx).spelling_marks(),
                ),
                area,
                (
                    &state,
                    &probe,
                    &scroll,
                    self.landing.as_ref(),
                    Some((&find, drawn, state.read(cx).find_input())),
                ),
            )
        };
        // In the caller's page (`scroll_in`) the note is part of the page: no box, no fill, its
        // words at the page's text edge, and no room below its last block.
        let in_page = self.scroll.is_some() && !scrolls;
        // The room below the last block: a press puts the caret at the note's end.
        let below = {
            let state = state.clone();
            let room = if in_page {
                px(0.0)
            } else {
                Type::Prose.line_px()
            };
            div().flex_1().min_h(room).on_mouse_down(
                gpui::MouseButton::Left,
                move |event, window, cx| {
                    state.update(cx, |state, cx| {
                        state.input(moves::Input::Press(moves::Press::End, event), window, cx);
                    });
                },
            )
        };
        // Filling its column, at least as tall as the column was last laid out, so the room
        // below the last block takes a press. In the caller's column (`scroll_in`) the column
        // holds more than the note: the note is as tall as its words and one line below them.
        // A section tile gives its whole scroll column to this editor. A press below
        // the final paragraph uses the same end-of-note input as the full document.
        let room = if scrolls || self.in_tile {
            scroll.bounds().size.height
        } else {
            px(0.0)
        };
        let column = crate::gui::kit::v_flex()
            .min_h(room)
            .child(column)
            .child(below);
        // In every paint of the editor: the pointer's moves and the release anywhere in the
        // window (at rest a move is one match), so a press, its moves and its release all come
        // here, also before the next paint. The release that ends a drag stops there: no control
        // under the pointer acts on it (its click fires only in the release's later phase). And
        // one step of the pointer's state for the paint itself (a drag's scroll and its head).
        // It covers the document, so its bounds are where this paint put it (`moves::Place`).
        let watch = {
            let state = state.clone();
            crate::gui::kit::on_paint(move |bounds, window, cx| {
                state.update(cx, |state, cx| state.painted_frame(bounds, window, cx));
                let moves = state.clone();
                // A drag of something (files from another program, a row) is not the note's
                // own: its moves and its release go on to the place it drops on.
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase.capture() && !cx.has_active_drag() {
                        let held = event.pressed_button == Some(gpui::MouseButton::Left);
                        moves.update(cx, |state, cx| {
                            state.input(
                                moves::Input::PointerMoved(event.position, held),
                                window,
                                cx,
                            )
                        });
                    }
                });
                let ups = state.clone();
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase.capture()
                        && event.button == gpui::MouseButton::Right
                        && ups.update(cx, |state, cx| state.release_menu(window, cx))
                    {
                        cx.stop_propagation();
                        return;
                    }
                    // Files held in the window land on the note the release is inside, wherever
                    // the last move was (a drop's release comes with no move).
                    if phase.capture()
                        && event.button == gpui::MouseButton::Left
                        && cx.has_active_drag()
                        && ups.read(cx).drops_at(event.position)
                    {
                        cx.stop_active_drag(window);
                        moves::drop_held(&ups, event.position, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if phase.capture()
                        && event.button == gpui::MouseButton::Left
                        && !cx.has_active_drag()
                        && ups.update(cx, |state, cx| {
                            state.input(moves::Input::PointerUp(event.position), window, cx)
                        })
                    {
                        cx.stop_propagation();
                    }
                });
            })
        };
        // A warning or a comparison can take space without a selection
        // change. Follow the line only if it was in view before this layout.
        let previous = scroll.bounds().size;
        let follow = !at_rest && state.read(cx).visible_caret(cx).is_some();
        let after = (reveal.is_some() || follow).then(|| {
            let state = state.clone();
            let scroll = scroll.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let now = scroll.bounds().size;
                    if reveal.is_none()
                        && now.height >= previous.height
                        && now.width >= previous.width
                    {
                        return;
                    }
                    let moved = state.update(cx, |state, cx| state.after_paint(cx));
                    if moved {
                        crate::gui::kit::refresh_next_frame(window);
                    }
                },
            )
            .absolute()
            .size_0()
        });
        // Files from another program held in the window, and dropped on the note: they go in
        // as images at the pointer; an entry dragged from a list (Library, Lookup) goes in as its
        // link at the same place (`moves::drop_held`). GPUI's own drop asks for the pointer's
        // hover, which it gives no element after a key until the mouse moves, and a drag from
        // another program sends no mouse move. Each note keeps what is held
        // (`hold_drop`). The note under the release takes the drop (`watch`).
        let held = state.clone();
        let held_entry = state.clone();
        let passage = state.clone();
        let caret_hint = (focused && menu.is_none())
            .then(|| state.read(cx).caret_hint(cx))
            .flatten()
            .map(|(label, at)| {
                let width = super::measure::width(window, Type::Small, label) + S;
                let left = at.x.min(scroll.bounds().size.width - width).max(px(0.));
                div()
                    .absolute()
                    .left(left)
                    .top(at.y)
                    .px(XS)
                    .bg(colors().selected)
                    .child(super::text(Type::Small, colors().text, label))
            });
        let content = div()
            .id(ElementId::NamedChild(
                std::sync::Arc::new(self.id.clone()),
                "drop".into(),
            ))
            .relative()
            .w_full()
            .cursor_text()
            .on_drag_move(
                move |event: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                    let drop = moves::HeldDrop {
                        what: moves::Dropped::Files(event.drag(cx).clone()),
                        at: event.event.position,
                    };
                    held.update(cx, |state, cx| state.hold_drop(drop, cx));
                },
            )
            .on_drag_move(
                move |event: &gpui::DragMoveEvent<super::drag::Entry>, _, cx| {
                    let drop = moves::HeldDrop {
                        what: moves::Dropped::Entry(event.drag(cx).clone()),
                        at: event.event.position,
                    };
                    held_entry.update(cx, |state, cx| state.hold_drop(drop, cx));
                },
            )
            .child(super::on_paint(move |_, window, cx| {
                passage.read(cx).paint_passage(window, cx);
            }))
            .child(column)
            .when(menu.is_none(), |area| {
                area.children(state.read(cx).link_hints(cx))
            })
            .children(after)
            .children(caret_hint)
            .children(menu)
            .child(watch);
        // Filling its parent, the note scrolls in the kit's column: its bar has a lane of its
        // own, so no word runs under it.
        let column = if scrolls {
            super::scroll::scroll_column_with(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "column".into()),
                &scroll,
                content,
            )
            .into_any_element()
        } else {
            content.into_any_element()
        };
        // A filling editor owns a stable frame. Keep results at its foot.
        // The results can scroll independently, so expanding earlier Undo
        // actions cannot push the caret or the tools out of the frame.
        let mut results = if self.separate_results {
            None
        } else {
            let (lines, spelling) = NoteHandle(state.clone()).result_lines(&self.id, window, cx);
            // A separate pane footer already supplies the first action’s inset.
            let lines = lines.map(|lines| div().pt(S).child(lines));
            (lines.is_some() || spelling.is_some())
                .then(|| super::v_flex().w_full().children(lines).children(spelling))
        };
        let column = if self.height == Height::Fill
            && let Some(lines) = results.take()
        {
            let key = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "results".into());
            super::v_flex()
                .size_full()
                .child(div().flex_1().min_h_0().child(column))
                .child(
                    super::v_flex()
                        .max_h(gpui::relative(0.4))
                        .min_h_0()
                        .child(super::scroll_column(key, lines).fit()),
                )
                .into_any_element()
        } else {
            column
        };
        // The frame is a Tab stop at rest; once open, Tab goes to the text area and the drawn
        // links in their order, not back through the frame.
        // Files held over the note show where they land: the note's ring.
        let marked = focused || self.typed_here || state.read(cx).holds_drop();
        let mut frame = if in_page {
            page_frame(marked && !self.marked_by_caller)
        } else {
            // The open block's text area stays clear of the focus edge drawn over the frame's.
            field::frame(marked, Type::Prose.line_px(), self.height == Height::Fill)
                .px(frame_inset() - HAIRLINE_WIDTH)
                .py(FOCUS_WIDTH - HAIRLINE_WIDTH)
        }
        .key_context(if moves::link_open(&state, cx) {
            "NoteEditor LinkPicker"
        } else if state.read(cx).escape_armed {
            "NoteEditor NoteEscaped"
        } else {
            NOTE_EDITOR
        })
        .track_focus(&focus.clone().tab_stop(at_rest))
        .items_start()
        .w_full()
        .ty(Type::Prose)
        .text_color(colors().text)
        .children(anchor.map(|(_, before)| before))
        .child(column);
        frame = match self.height {
            Height::Content => frame,
            Height::Fill => frame.h_full(),
            Height::Rows(rows) => frame.h(Type::Prose.line_px() * rows as f32 + S).flex_none(),
        };
        // A left press in the open block's text area where the column clips it (the room the
        // text area keeps right of its rows before it wraps): the text area's press, as on its
        // rows. Around it (the frame's padding, the bar's lane) a press is the host's.
        let clipped = state.clone();
        frame = frame.on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            if !window.default_prevented()
                && clipped.read(cx).in_open_area(event.position, cx)
                && clipped.update(cx, |state, cx| {
                    state.input(moves::Input::PressInArea(event, false), window, cx)
                })
            {
                claim_press(window, cx);
            }
        });
        let right = state.clone();
        frame = frame.capture_any_mouse_down(move |event, window, cx| {
            if event.button == gpui::MouseButton::Right
                && right.update(cx, |state, cx| {
                    state.context_menu(Some(event.position), window, cx)
                })
            {
                claim_press(window, cx);
                cx.stop_propagation();
            }
        });
        let (search, replace) = (find.clone(), find.clone());
        let (reading, editing) = (NoteHandle(state.clone()), NoteHandle(state.clone()));
        frame = moves::keys(frame, &state)
            .on_action(move |_: &super::find::Find, window, cx| {
                search.in_editor(&reading, false, window, cx)
            })
            .on_action(move |_: &super::find::FindReplace, window, cx| {
                replace.in_editor(&editing, true, window, cx)
            });
        // The link picker, while it is open, under the place it opened at.
        frame = frame.children(moves::link_layer(
            &state,
            &self.id,
            matches!(self.height, Height::Rows(_)),
            window,
            cx,
        ));
        // Reserve space at the foot of this editor only. The scroll viewport
        // still reveals each match, including the first and last lines.
        let frame = if !matches!(self.local_bar, SearchBar::External) {
            let fill = self.height == Height::Fill;
            let column = super::v_flex()
                .w_full()
                .when(fill, |col| col.h_full())
                .child(if fill {
                    frame.flex_1().min_h_0()
                } else {
                    frame
                });
            column.when(find.is_open(), |column| {
                let key =
                    ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "find".into());
                let bar = super::FindBar::new(key, &find)
                    .editable()
                    .placeholder("Find in note")
                    .stacked(
                        matches!(self.local_bar, SearchBar::Adaptive)
                            && scroll.bounds().size.width < crate::gui::theme::PANEL_MIN_WIDTH,
                    );
                column
                    .relative()
                    .when(scrolls, |column| {
                        column.child(super::layer::scroll_room_start(frame_inset()))
                    })
                    .child(div().w_full().pt(S).child(bar))
                    .when(scrolls, |column| column.child(super::layer::room_end()))
            })
        } else {
            frame
        };
        let frame = target(frame, name);
        let frame = target(frame, element_name(&self.id));
        match results {
            None => frame.into_any_element(),
            Some(lines) => super::v_flex()
                .w_full()
                .child(frame)
                .child(lines)
                .into_any_element(),
        }
    }
}

gpui::actions!(
    note_editor,
    [
        /// Ctrl+E changes only the editor on the keyboard's path.
        ToggleNoteSource,
        /// Ctrl+Shift+[ in a note: the section the caret is in folds under its heading.
        FoldSection,
        /// Ctrl+Shift+] in a note: the folded section of the heading at the caret opens.
        OpenSection,
        TableMenu,
    ]
);

/// What a key of a note's words does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKeyAct {
    Bold,
    Italic,
    Link,
    Follow,
    Source,
    Fold,
    Open,
    Nest,
    Unnest,
    TableMenu,
    Insert,
    Typed,
}

/// The key context of a note editor, its words and its text area.
const NOTE_EDITOR: &str = "NoteEditor";

/// A note's own keys (the context `NoteEditor`), as the Keys panel lists them.
/// On Linux GPUI gives a shifted symbol as the symbol alone: Shift+[ on a US
/// keyboard arrives as { without Shift. Plain Ctrl+[ and Ctrl+] still indent lists.
pub const KEYS: &[super::KeyRow<NoteKeyAct>] = &[
    super::KeyRow {
        action: NoteKeyAct::Bold,
        chords: &[super::Chord::Ctrl("b")],
        words: "Toggle bold",
    },
    super::KeyRow {
        action: NoteKeyAct::Italic,
        chords: &[super::Chord::Ctrl("i")],
        words: "Toggle italic",
    },
    super::KeyRow {
        action: NoteKeyAct::Link,
        chords: &[super::Chord::Ctrl("k")],
        words: "Link selected words or change the link at the caret",
    },
    super::KeyRow {
        action: NoteKeyAct::Follow,
        chords: &[super::Chord::Ctrl("enter")],
        words: "Follow the link at the caret",
    },
    super::KeyRow {
        action: NoteKeyAct::Source,
        chords: &[super::Chord::Ctrl("e")],
        words: "Switch between Source and Formatted throughout this editor",
    },
    super::KeyRow {
        action: NoteKeyAct::Insert,
        chords: &[super::Chord::CtrlAltArrows],
        words: "Insert a table row or column in that direction",
    },
    super::KeyRow {
        action: NoteKeyAct::TableMenu,
        chords: &[super::Chord::Shift("f10")],
        words: "Format a selection, edit a link label, check spelling or open the cell menu",
    },
    super::KeyRow {
        action: NoteKeyAct::Fold,
        chords: &[
            super::Chord::CtrlShift("["),
            #[cfg(target_os = "linux")]
            super::Chord::Ctrl("{"),
        ],
        words: "Fold the section the caret is in under its heading",
    },
    super::KeyRow {
        action: NoteKeyAct::Open,
        chords: &[
            super::Chord::CtrlShift("]"),
            #[cfg(target_os = "linux")]
            super::Chord::Ctrl("}"),
        ],
        words: "Open the folded section of the heading at the caret",
    },
    super::KeyRow {
        action: NoteKeyAct::Nest,
        chords: &[super::Chord::Plain("tab"), super::Chord::Ctrl("]")],
        words: "Move a list item one level in",
    },
    super::KeyRow {
        action: NoteKeyAct::Unnest,
        chords: &[super::Chord::Shift("tab"), super::Chord::Ctrl("[")],
        words: "Move a list item one level out",
    },
    super::KeyRow {
        action: NoteKeyAct::Typed,
        chords: &[super::Chord::Plain("escape")],
        words: "Clear the selection. Press Tab next to leave the note",
    },
    super::KeyRow {
        action: NoteKeyAct::Typed,
        chords: &[super::Chord::Plain("/")],
        words: "Link a note, generate an NPC or insert an image or table",
    },
    super::KeyRow {
        action: NoteKeyAct::Typed,
        chords: &[super::Chord::Plain("[[")],
        words: "Find a note to link",
    },
    super::KeyRow {
        action: NoteKeyAct::Typed,
        chords: &[super::Chord::CtrlShift("v")],
        words: "Paste as plain text",
    },
    super::KeyRow {
        action: NoteKeyAct::Typed,
        chords: &[super::Chord::CtrlShift("z")],
        words: "Redo the last edit",
    },
];

/// GPUI's bindings of a note's own keys (`KEYS`), in its key context. Tab, Shift+Tab, Ctrl+]
/// and Ctrl+[ are the text area's own indent actions, which the note takes (`moves::keys`).
pub fn bindings(cx: &App) -> Vec<gpui::KeyBinding> {
    super::key_table::bindings(
        KEYS,
        |key| {
            let action: Box<dyn Action> = match key {
                // The note reads the arrow to choose the insertion direction.
                NoteKeyAct::Insert | NoteKeyAct::Typed => return Vec::new(),
                NoteKeyAct::Source => Box::new(ToggleNoteSource),
                NoteKeyAct::TableMenu => Box::new(TableMenu),
                NoteKeyAct::Fold => Box::new(FoldSection),
                NoteKeyAct::Open => Box::new(OpenSection),
                // The input and app already bind these. The editor takes their actions.
                NoteKeyAct::Bold
                | NoteKeyAct::Italic
                | NoteKeyAct::Link
                | NoteKeyAct::Follow
                | NoteKeyAct::Nest
                | NoteKeyAct::Unnest => return Vec::new(),
            };
            vec![(action, Some(NOTE_EDITOR))]
        },
        cx,
    )
}

/// Whether the keyboard is in a note editor whose link picker is open, as last drawn: its
/// Escape closes the picker, so the root's Escape steps aside.
pub fn link_picker_has_keyboard(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(LINK_PICKER))
}

/// The key context of an editor whose link picker is open.
const LINK_PICKER: &str = "LinkPicker";

/// An empty note at rest: what it holds, and the two marks that link (`moves::links`).
pub const EMPTY_HINT: &str = "Nothing written yet. Type [[ to link a note, or / for commands.";

/// The frame of a note that is part of the caller's page: nothing at rest, so its words keep the
/// page's text edge; with the keyboard, a focus ring around the words that takes no room.
fn page_frame(focused: bool) -> Div {
    use crate::gui::theme::RADIUS_CONTROL;
    div()
        .child(super::markdown::select::field())
        .relative()
        .flex()
        .items_center()
        .min_h(Type::Prose.line_px())
        .when(focused, |frame| {
            frame.child(
                div()
                    .absolute()
                    .top(-XS)
                    .bottom(-XS)
                    .left(-XS)
                    .right(-XS)
                    .rounded(RADIUS_CONTROL)
                    .border(FOCUS_WIDTH)
                    .border_color(colors().focus),
            )
        })
}

/// The host's find, with the words this frame draws, stamped: the replace of the matches drawn
/// on them carries the stamp (`NoteState::replace`).
type DrawnFind<'a> = (
    &'a super::find::FindHandle,
    splat_content_ui::note_editor::Stamped<()>,
    Option<super::markdown::found::Input>,
);

/// The note drawn as one document over the window (`window`, `NoteModel::window`): the
/// Reader in written spacing, the seat's text area in the hole where its blocks would be. The Reader parses the
/// whole note, so every byte here is a byte of the note. A press on a drawn word opens it there;
/// a press on a task box toggles it; Up and Down ask it where a row's character lies
/// (`SourceProbe`).
fn document(
    editor: &NoteEditor,
    view: View,
    heading_rules: bool,
    (words, window): (SharedString, Range<usize>),
    (seat, selection, headings, tables, marks): (
        Option<Range<usize>>,
        Vec<Range<usize>>,
        super::markdown::HeadingFolds,
        super::markdown::table::Editor,
        super::spelling::Marks,
    ),
    area: Option<AnyElement>,
    (state, probe, scroll, landing, find): (
        &Entity<NoteState>,
        &SourceProbe,
        &ScrollHandle,
        Option<&super::markdown::Landing>,
        Option<DrawnFind<'_>>,
    ),
) -> AnyElement {
    let id = ElementId::NamedChild(std::sync::Arc::new(editor.id.clone()), "document".into());
    let (pressed, ticked, repair) = (state.clone(), state.clone(), state.clone());
    let resume = editor
        .resume_task
        .clone()
        .map(|resume| (resume, words.clone()));
    let mut reader = Markdown::new(id, words)
        .start(window.start)
        .end(window.end)
        .editor(view)
        .on_missing_link(move |at, window, cx| {
            repair.update(cx, |state, cx| {
                state.change_link(at, window, cx);
            });
        })
        .map(|reader| match editor.prose_measure {
            Some(measure) => reader.prose_width(measure).wide_tables(),
            None => reader.full_width(),
        })
        .document(editor.document.clone())
        .rolls_of(editor.rolls)
        // Its links are Tab stops that come into the note's view.
        .jump_in(scroll)
        .when_some(landing, |reader, landing| reader.lands(landing))
        .when_some(find, |reader, (find, drawn, input)| {
            let replacing = state.downgrade();
            let editing = state.downgrade();
            // The matches this frame reports are of these words: their replace carries them.
            reader
                .find(find)
                .find_input(input)
                .replace(super::find::Replacer {
                    editor: state.entity_id(),
                    edit: Rc::new(move |at, window, cx| {
                        editing
                            .update(cx, |state, cx| state.edit_match(&drawn, at, window, cx))
                            .unwrap_or(false)
                    }),
                    apply: Rc::new(move |query, ranges, with, window, cx| {
                        replacing
                            .update(cx, |state, cx| {
                                state.replace(&drawn, query, ranges, with, window, cx)
                            })
                            .unwrap_or(super::find::Replaced::Changed)
                    }),
                })
        })
        .source_probe(probe)
        .spelling(marks)
        .table_editor(tables)
        .heading_folds(headings)
        // The Reader says only what the press is on; the byte comes from the editor's one
        // answer for a point (`moves::byte_at`), as for a press in the open block and a drag.
        .on_press_source(move |at, event, window, cx| {
            let press = match at {
                Some(_) => moves::Press::At,
                None => moves::Press::Control,
            };
            pressed.update(cx, |state, cx| {
                state.input(moves::Input::Press(press, event), window, cx)
            });
        })
        .on_task_press(move |act, window, cx| {
            if !act.done()
                && resume
                    .as_ref()
                    .is_some_and(|(resume, words)| resume(words, act.at(), cx))
            {
                return;
            }
            ticked.update(cx, |state, cx| {
                state.input(moves::Input::Task(act), window, cx)
            });
        });
    if let Some(entry) = editor.entry.clone() {
        reader = reader.entry(entry);
    }
    if let Some(managed) = editor.managed {
        reader = reader.managed(managed);
    }
    if !heading_rules {
        reader = reader.unruled_headings();
    }
    let links = &editor.links;
    // A note link goes to the caller by the note it names (the Reader's typed routing); every
    // other link keeps the Reader's own.
    if let Some(on_note) = links.on_note.clone() {
        reader = reader.on_own_note(move |note, window, cx| on_note(note, window, cx));
    }
    let reader = reader.on_table_rc(links.on_table.clone());
    // During a hold, the selection's part outside the open block, on the drawn rows (the text
    // area shows the part in it). Tests may show another range there (`SHOWN_SELECTION`).
    #[cfg(test)]
    let selection = SHOWN_SELECTION
        .with(|shown| shown.borrow().clone())
        .map_or(selection, |shown| vec![shown]);
    let reader = reader.selections(selection);
    match (seat, area) {
        (None, Some(area)) => {
            return super::v_flex()
                .w_full()
                .child(area)
                .child(reader)
                .into_any_element();
        }
        (Some(seat), Some(area)) => reader.hole(seat, area),
        _ => reader,
    }
    .into_any_element()
}

#[cfg(test)]
thread_local! {
    /// Source bytes the note's Reader shows selected (`Markdown::selection`) in place of the
    /// hold's, for the tests of the tint's rules.
    pub(crate) static SHOWN_SELECTION: std::cell::RefCell<Option<Range<usize>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// How many hits the Reader's tint visited (`source::tint`): one per hit of the rows built,
    /// on each paint that tints.
    pub(crate) static TINT_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
