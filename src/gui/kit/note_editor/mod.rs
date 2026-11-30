//! The note editor: one document. Every block is drawn as the Reader draws it, except the block
//! or blocks that the selection is in (the seat), which show as Markdown source in the text
//! area. The caret is one byte of the whole note, and the arrow keys move through the note as
//! through one text.
//!
//! ```ignore
//! kit::NoteEditor::new(("note", id), draft.snapshot())
//!     .window(start)                       // where the shown part starts (default 0)
//!     .handle(&handle)                     // the caller's state (`NoteHandle`)
//!     .fill()
//!     .on_edit(|edit, base, _, cx| /* the draft takes it: */ Some(answer))
//!     .on_step(|back, _, cx| /* the draft's Undo or Redo: */ Some(now))
//! ```
//!
//! The editor's model always holds the whole note, and keeps its selection, seat and kept
//! values in bytes of the whole note (`NoteByte`). A window (`NoteEditor::window`) only says
//! where the shown part starts: the Reader draws from there on, and no selection reaches above
//! it. The one conversion to bytes of what is drawn is `Shown`, where the editor hands words to
//! the Reader (`document`) and reads the Reader's probe (`NoteProbe`).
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
use super::markdown::{DrawnRow, Markdown, SourceProbe};
use super::{button::element_name, target};
use crate::gui::theme::{Type, TypeExt, colors};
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
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

mod moves;
#[cfg(test)]
pub(crate) mod tests;
use moves::NoteState;
#[cfg(test)]
pub(crate) use moves::SET_VALUES;

/// The DM's edit, in bytes of the whole note, from the view at revision `base`: the draft's
/// answer, in the same call (`None`: no draft takes edits).
type OnEdit = Rc<dyn Fn(Edit, BodyRevision, &mut Window, &mut App) -> Option<EditAnswer>>;
/// Ctrl+Z (`true`) or Ctrl+Y: the draft's step, and the note after it (`None`: no step).
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App) -> Option<Snapshot>>;

/// The part of the note the Reader draws: the note's bytes from `start` on (the window's start).
/// The one conversion between a byte of the note and a byte of what is drawn: only `document`
/// (the words, the hole and the Reader's presses) and `NoteProbe` use it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shown {
    start: usize,
}

impl Shown {
    pub(super) fn of(model: &NoteModel) -> Self {
        Self {
            start: model.window().get(),
        }
    }

    /// Byte `at` of what is drawn, as a byte of the note.
    fn note(self, at: usize) -> usize {
        at + self.start
    }

    /// The note's bytes `range` as bytes of what is drawn (nothing above the window is drawn).
    fn drawn(self, range: Range<usize>) -> Range<usize> {
        range.start.saturating_sub(self.start)..range.end.saturating_sub(self.start)
    }

    /// The words the Reader draws: the note's from the window's start on.
    pub(super) fn words(self, note: &SharedString) -> SharedString {
        if self.start == 0 {
            note.clone()
        } else {
            SharedString::from(slice(note, self.start..note.len()).to_owned())
        }
    }
}

/// The Reader's probe (`SourceProbe`) in bytes of the note: it answers for the layout `document`
/// last handed it, with that layout's window.
#[derive(Clone, Default)]
pub(super) struct NoteProbe {
    probe: SourceProbe,
    shown: Rc<Cell<Shown>>,
}

impl NoteProbe {
    /// The drawn row next to `edge`, below it with `down`, of the blocks outside `skip` (the
    /// open block's bytes of the note), its stops in bytes of the note.
    pub(super) fn row_beside(
        &self,
        edge: Pixels,
        down: bool,
        skip: Range<usize>,
    ) -> Option<DrawnRow> {
        let shown = self.shown.get();
        self.probe
            .row_beside(edge, down, shown.drawn(skip))
            .map(|row| Self::of_note(shown, row))
    }

    /// Every drawn row, top to bottom, its stops in bytes of the note.
    pub(super) fn rows(&self) -> Vec<DrawnRow> {
        let shown = self.shown.get();
        self.probe
            .rows()
            .into_iter()
            .map(|row| Self::of_note(shown, row))
            .collect()
    }

    /// Where the caret at byte `at` of the note is drawn.
    #[cfg(test)]
    pub(super) fn point(&self, at: usize) -> Option<Point<Pixels>> {
        let shown = self.shown.get();
        self.probe.point(shown.drawn(at..at).start)
    }

    fn of_note(shown: Shown, mut row: DrawnRow) -> DrawnRow {
        for stop in &mut row.stops {
            stop.0 = shown.note(stop.0);
        }
        row
    }
}

/// The draft's answer to the DM's edit: what it did (`None`: no draft; the editor takes the note
/// whole), and the note now (it may have moved further: an own write after the edit).
pub struct EditAnswer {
    pub applied: Option<Applied>,
    pub now: Snapshot,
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

    /// The caret, with the revision it is of: `None` while an edit waits for the draft.
    pub fn whole_caret(&self) -> Option<(BodyRevision, usize)> {
        Some((self.revision?, self.caret()))
    }
}

/// A note editor's state that the caller keeps (`NoteEditor::handle`): it reads the note and
/// places the caret and writes words, all in bytes of the whole note. Keep one per note.
#[derive(Clone)]
pub struct NoteHandle(Entity<NoteState>);

/// One note as one document: drawn blocks, and the seat as source (see the module).
#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    snapshot: Snapshot,
    window: usize,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    fill: bool,
    links: Links,
    on_edit: Option<OnEdit>,
    on_step: Option<OnStep>,
    document: Option<uuid::Uuid>,
}

impl NoteEditor {
    pub fn new(id: impl Into<ElementId>, snapshot: Snapshot) -> Self {
        Self {
            id: id.into(),
            snapshot,
            window: 0,
            handle: None,
            name: None,
            fill: false,
            links: Links::default(),
            on_edit: None,
            on_step: None,
            document: None,
        }
    }

    /// Show the note from byte `start` of the whole note on (the start of the segment that holds
    /// it): the Notes panel's window. The caret never goes above it: Up on its first row, Left at
    /// its first byte, Ctrl+Home and Ctrl+A act on its start. Every byte the editor takes and
    /// gives is still a byte of the whole note.
    pub fn window(mut self, start: usize) -> Self {
        self.window = start;
        self
    }

    /// Use the caller's state (`NoteHandle`) in place of one kept under the id.
    pub fn handle(mut self, handle: &NoteHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// The accessible name.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// As tall as its parent; the note scrolls inside it.
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// A followed note link (a press on a drawn one, Ctrl+click in the source) goes to the
    /// caller, with the note it names. Other links keep the Reader's own routing.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.on_note = Some(Rc::new(handler));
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

    /// The note these words are, so its links resolve from it.
    pub fn document(mut self, id: impl Into<Option<uuid::Uuid>>) -> Self {
        self.document = id.into();
        self.links.from = self.document;
        self
    }
}

impl RenderOnce for NoteEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                NoteState::new(SharedString::default(), window, cx)
            }),
        };
        let (on_edit, on_step) = (self.on_edit.clone(), self.on_step.clone());
        let links = self.links.clone();
        let (snapshot, start) = (self.snapshot.clone(), self.window);
        let moves::Frame {
            input,
            focused,
            ty,
            hole: seat,
            words,
            shown,
            rules,
            press,
            scroll,
            focus,
            probe,
            reveal,
            watching,
        } = state.update(cx, |state, cx| {
            state.frame((&snapshot, start), links, (on_edit, on_step), window, cx)
        });
        let name = self.name.clone().unwrap_or_default();
        let at_rest = seat.is_none();
        let area = seat.as_ref().map(|_| {
            // The smallest size has no padding above or below its lines; its padding at the
            // sides is taken back by the margins below, so the words start and wrap where
            // the Reader's do.
            let textarea = Textarea::new(&input)
                .appearance(false)
                .aria_label(name.clone())
                .with_size(gpui_component::Size::XSmall)
                .w_full()
                .text_size(ty.size())
                .line_height(ty.line())
                .font_family(ty.family());
            let side = gpui_component::Size::XSmall.input_px();
            let area = div()
                .relative()
                .ml(-side)
                .mr(-(side + LIBRARY_WRAP_MARGIN))
                .ty(ty)
                .text_color(colors().text)
                .child(textarea)
                .child(field::section_rules(
                    input.clone(),
                    rules,
                    super::markdown::SECTION_RULE_GAP + crate::gui::theme::HAIRLINE_WIDTH,
                ));
            // A press with the key that adds a caret or starts a column selection: one caret.
            // A second or third press at the place of a press on a drawn word: the first press's
            // byte, not the character the opened block moved under the pointer.
            let again = state.clone();
            let area = area.capture_any_mouse_down(move |event, window, cx| {
                if again.update(cx, |state, cx| {
                    state.input(moves::Input::PressInArea(event), window, cx)
                }) {
                    cx.stop_propagation();
                }
            });
            // Ctrl+click resolves the link against the whole note (a reference defined in
            // another block, or above the Notes panel's window).
            let whole = state.clone();
            let whole: field::WholeText = Rc::new(move |cx: &App| whole.read(cx).whole_text());
            field::follow_links_in(area, &input, &press, self.links.clone(), Some(whole))
                .into_any_element()
        });
        let empty = words.is_empty() && seat.is_none();
        let column = if empty {
            // An empty note at rest: one muted line; a press opens it.
            let opener = state.clone();
            div()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    opener.update(cx, |state, cx| {
                        state.input(moves::Input::PressEnd(event), window, cx);
                    });
                })
                .child(super::text(
                    Type::Small,
                    colors().muted,
                    "Nothing written yet.",
                ))
                .into_any_element()
        } else {
            document(
                &self.id,
                (words, shown),
                seat,
                area,
                &self.links,
                self.document,
                (&state, &probe, &scroll),
            )
        };
        // The room below the last block: a press puts the caret at the note's end.
        let below = {
            let state = state.clone();
            div().flex_1().min_h(Type::Prose.line()).on_mouse_down(
                gpui::MouseButton::Left,
                move |event, window, cx| {
                    state.update(cx, |state, cx| {
                        state.input(moves::Input::PressEnd(event), window, cx);
                    });
                },
            )
        };
        // At least as tall as the column was last laid out, so the room below the last block
        // takes a press.
        let room = scroll.bounds().size.height;
        let column = div()
            .min_h(room)
            .flex()
            .flex_col()
            .child(column)
            .child(below);
        // While a press is held or recorded, the pointer's moves and the release anywhere in
        // the window.
        let watch = watching.then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moves = state.clone();
                    window.on_mouse_event(
                        move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                moves.update(cx, |state, cx| {
                                    state.input(
                                        moves::Input::PointerMoved(event.position),
                                        window,
                                        cx,
                                    )
                                });
                            }
                        },
                    );
                    let ups = state.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, window, cx| {
                        if phase.capture() {
                            ups.update(cx, |state, cx| {
                                state.input(moves::Input::PointerUp, window, cx)
                            });
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        // After the selection changed, the caret's line comes into view once it is laid out.
        let after = reveal.then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let moved = state.update(cx, |state, cx| state.after_paint(cx));
                    if moved {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                },
            )
            .absolute()
            .size_0()
        });
        let content = div()
            .relative()
            .w_full()
            .cursor_text()
            .child(column)
            .children(after)
            .children(watch);
        // Filling its parent, the note scrolls in the kit's column: its bar has a lane of its
        // own, so no word runs under it.
        let column = if self.fill {
            super::scroll::scroll_column_with(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "column".into()),
                &scroll,
                content,
            )
            .into_any_element()
        } else {
            content.into_any_element()
        };
        // The frame is a Tab stop at rest; once open, Tab goes to the text area and the drawn
        // links in their order, not back through the frame.
        let mut frame = field::frame(focused, Type::Prose.line())
            .key_context("NoteEditor")
            .track_focus(&focus.clone().tab_stop(at_rest))
            .items_start()
            .w_full()
            .ty(Type::Prose)
            .text_color(colors().text)
            .child(column);
        if self.fill {
            frame = frame.h_full();
        }
        // A key ends the record a second press acts on.
        let keyed = state.clone();
        frame = frame.capture_key_down(move |_, window, cx| {
            keyed.update(cx, |state, cx| {
                state.input(moves::Input::KeyDown, window, cx)
            });
        });
        frame = moves::keys(frame, &state);
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// The note drawn as one document from the window's start: the Reader in written spacing, the
/// seat's text area in the hole where its blocks would be. A press on a drawn word opens it
/// there; a press on a task box toggles it; Up and Down ask it where a row's character lies
/// (`NoteProbe`). `words` are the drawn words (`Shown::words`), `seat` bytes of the note: here,
/// and only here, `shown` converts between the two.
fn document(
    id: &ElementId,
    (words, shown): (SharedString, Shown),
    seat: Option<Range<usize>>,
    area: Option<AnyElement>,
    links: &Links,
    from: Option<uuid::Uuid>,
    (state, probe, scroll): (&Entity<NoteState>, &NoteProbe, &ScrollHandle),
) -> AnyElement {
    let id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "document".into());
    let (pressed, ticked) = (state.clone(), state.clone());
    probe.shown.set(shown);
    let mut reader = Markdown::new(id, words)
        .written()
        .full_width()
        .document(from)
        // Its links are Tab stops that come into the note's view.
        .jump_in(scroll)
        .source_probe(&probe.probe)
        .on_press_source(move |at, event, window, cx| {
            pressed.update(cx, |state, cx| {
                state.input(moves::Input::PressDrawn(shown.note(at), event), window, cx)
            });
        })
        .on_task_press(move |at, window, cx| {
            ticked.update(cx, |state, cx| {
                state.input(moves::Input::Task(shown.note(at)), window, cx)
            });
        });
    // A note link goes to the caller by the note it names (the Reader's typed routing); every
    // other link keeps the Reader's own.
    if let Some(on_note) = links.on_note.clone() {
        reader = reader.on_note(move |note, window, cx| on_note(note, window, cx));
    }
    match (seat, area) {
        (Some(seat), Some(area)) => reader.hole(shown.drawn(seat), area),
        _ => reader,
    }
    .into_any_element()
}
