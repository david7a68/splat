//! The note editor: one document. Every block is drawn as the Reader draws it, except the block
//! or blocks that the selection is in (the seat), which show as Markdown source in the text
//! area. The caret is one byte of the whole note, and the arrow keys move through the note as
//! through one text.
//!
//! ```ignore
//! kit::NoteEditor::new(("note", id), words)
//!     .handle(&handle)                     // the caller's state (`NoteHandle`)
//!     .fill()
//!     .on_change(cx.listener(|root, words: &str, _, cx| root.edited(words)))
//! ```
//!
//! The note's bytes are the model (`splat_content_ui::note_editor::NoteModel`). Two paths, one
//! each way, join it to the text area: `NoteState::sync` is the only code that writes the text
//! area's words or selection, and only where they differ from what the model says it must show;
//! `NoteState::take` is the only way the model learns from the text area, and it does nothing
//! when the text area holds what the model holds. So a re-seat is never taken as an edit, and a
//! caret move never changes a word.
//!
//! A key at the seat's edge would stop there or do the wrong thing: the edge keys (`EDGES`)
//! are taken before the text area sees them. When a segment lies beyond the edge, the seat
//! widens by it, the text area takes the wider text, the key acts natively, and the seat
//! settles back to the segments the selection touches. Up and Down need the wider text laid
//! out first: they act once the next frame has laid it out. Undo and Redo are the model's.
//!
//! A new note is at rest: the whole note is drawn and no text area is shown. A press, a placed
//! caret, `focus` or Tab opens it; it never goes back to rest, so the seat stays open while
//! the keyboard is elsewhere.
use super::field::{self, LinkPress, Links};
use super::markdown::Markdown;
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
use splat_content_ui::note_editor::{
    BlockKind, NoteModel, Selection, Taken, Toward, ViewSelection,
};
use std::ops::Range;
use std::rc::Rc;

#[cfg(test)]
pub(crate) mod tests;

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[cfg(test)]
thread_local! {
    /// How many times the text area took new words (`set_value`): a test reads it, and a quiet
    /// frame takes none.
    pub(crate) static SET_VALUES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An Up or Down at the seat's edge, from the moment the seat widened until the key has acted.
enum Crossing {
    Idle,
    /// The wider seat is in the text area; its layout comes with the next frame.
    Laying(Box<dyn Action>),
    /// The key is sent again; the next one the text area acts on is it.
    Replaying,
}

/// The mouse on the note. A press records its byte, so a second and third press act on the
/// pressed character even though opening the block moved the layout under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Idle,
    /// The button is held after a press at byte `at`, made at `origin`: a move selects from `at`.
    Held {
        at: usize,
        origin: Point<Pixels>,
    },
    /// The button is up: a second press near `origin` acts on `at`. A key, an edit or a move
    /// past `CLICK_SLOP` ends it.
    Released {
        at: usize,
        origin: Point<Pixels>,
    },
}

/// The room gpui-base's text area keeps at the right of its text: it wraps at its text bounds less
/// this (`RIGHT_MARGIN` in its `element.rs`, private). The open block's text area is that much
/// wider, so it wraps at the Reader's width (`wrap_sweep` proves it).
const LIBRARY_WRAP_MARGIN: Pixels = px(10.0);

/// How far the pointer may move and still be at the place of the press before.
const CLICK_SLOP: Pixels = px(3.0);

fn near(a: Point<Pixels>, b: Point<Pixels>) -> bool {
    (a.x - b.x).abs().max((a.y - b.y).abs()) <= CLICK_SLOP
}

/// The word of `text` that holds byte `at` (its Unicode word bounds). At a word's end, before
/// a space, that word.
fn word_at(text: &str, at: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation as _;
    let words: Vec<Range<usize>> = text
        .split_word_bound_indices()
        .map(|(start, word)| start..start + word.len())
        .collect();
    let blank = |range: &Range<usize>| text[range.clone()].trim().is_empty();
    let here = words.iter().find(|range| range.contains(&at));
    let before = words.iter().find(|range| range.end == at && !blank(range));
    match (here, before) {
        (Some(here), Some(before)) if blank(here) => before.clone(),
        (Some(here), _) => here.clone(),
        (None, Some(before)) => before.clone(),
        (None, None) => at..at,
    }
}

/// The source line of `text` that holds byte `at`, without its line break.
fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[at..]
        .find('\n')
        .map_or(text.len(), |newline| at + newline);
    let end = if text[start..end].ends_with('\r') {
        end - 1
    } else {
        end
    };
    start..end
}

/// What one note's editor keeps: the model, the one text area it lives in, and the state of
/// the column around it.
pub struct NoteState {
    model: NoteModel,
    /// Faint words in the text area while the whole note is empty (not in an empty blank run
    /// of a note with words).
    placeholder: SharedString,
    placeholder_shown: bool,
    input: Entity<TextareaState>,
    /// The frame's own focus, so Tab reaches a note at rest.
    focus: FocusHandle,
    press: Entity<LinkPress>,
    /// Where each section heading of the seat's text ends.
    rules: Rc<Vec<usize>>,
    /// The whole note, for the Reader: made again only when the words change.
    words: SharedString,
    /// The words the editor and its caller last agreed on (`shown_words`).
    last: SharedString,
    /// The editor has taken the caller's words once.
    shown: bool,
    on_change: Option<OnChange>,
    /// The text area is behind the model: a program move made with no window, or one made
    /// while the input method had marked text. The next draw, or the end of the composition,
    /// writes it.
    behind: bool,
    /// The selection changed: the next layout brings the caret's line into view.
    reveal: bool,
    crossing: Crossing,
    /// The mouse on the note: a held press, or the record a second press acts on.
    pointer: Pointer,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// A note editor's state that the caller keeps (`NoteEditor::handle`): it reads and places the
/// caret and writes words, all in bytes of the whole note. Keep one per note.
#[derive(Clone)]
pub struct NoteHandle(Entity<NoteState>);

impl NoteState {
    fn new(placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, usize::MAX));
        let focus = cx.focus_handle().tab_stop(true);
        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.take(window, cx),
                    InputEvent::Blur => this.press.update(cx, LinkPress::drop),
                    _ => {}
                },
            ),
            // A caret move changes no words and sends no event: the text area's notify says so.
            cx.observe_in(&input, window, |this: &mut Self, _, window, cx| {
                this.take(window, cx);
            }),
            // Tab reached the note: open it and give the keyboard to the text area.
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| {
                this.model.open();
                this.sync(window, cx);
                this.input.update(cx, |input, cx| input.focus(window, cx));
            }),
        ];
        Self {
            model: NoteModel::new(""),
            placeholder,
            placeholder_shown: false,
            input,
            focus,
            press: cx.new(|_| LinkPress::default()),
            rules: Rc::default(),
            words: SharedString::default(),
            last: SharedString::default(),
            shown: false,
            on_change: None,
            behind: false,
            reveal: false,
            crossing: Crossing::Idle,
            pointer: Pointer::Idle,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Whether the input method has marked text in the text area (a composition).
    fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    /// The text area's words and selection.
    fn view_of(&self, cx: &App) -> (SharedString, ViewSelection) {
        let input = self.input.read(cx);
        (
            input.value(),
            ViewSelection::of(input.selected_range(), input.is_selection_reversed()),
        )
    }

    /// The one path that writes the text area: what the model says it must show, written only
    /// where the text area differs. New words always go in with `set_value`, which ends the
    /// text area's own Undo history, so that history never spans two seats. Nothing is written
    /// while the input method has marked text.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_with(Marked::Wait, window, cx);
    }

    /// `sync`, choosing what happens to marked text: the DM's own moves wait for the end of the
    /// composition; a program write (a reload, words put in, a placed caret) goes in at once and
    /// the input method's marked text goes, as in any text field, so the letters it commits
    /// land at the caret the program placed.
    fn sync_with(&mut self, marked: Marked, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.model.view() else {
            self.behind = false;
            return;
        };
        if marked == Marked::Wait && self.composing(window, cx) {
            self.behind = true;
            return;
        }
        self.behind = false;
        let empty = self.model.source().is_empty();
        if empty != self.placeholder_shown {
            self.placeholder_shown = empty;
            let words = if empty {
                self.placeholder.clone()
            } else {
                SharedString::default()
            };
            self.input
                .update(cx, |input, cx| input.set_placeholder(words, window, cx));
        }
        let (text, selection) = self.view_of(cx);
        if text.as_ref() != view.text {
            let words = SharedString::from(view.text.to_owned());
            let style = super::markdown_source::style(view.text);
            self.rules = Rc::new(style.rules);
            self.input.update(cx, |input, cx| {
                input.set_value(words, window, cx);
                input.set_decorations(style.decorations, cx);
            });
            #[cfg(test)]
            SET_VALUES.with(|count| count.set(count.get() + 1));
        }
        if text.as_ref() != view.text || selection != view.selection {
            let (range, reversed) = (view.selection.range(), view.selection.reversed());
            self.input.update(cx, |input, cx| {
                input.set_selected_range_with_direction(range, reversed, cx);
            });
        }
    }

    /// The text area changed (an edit, a caret move): the model takes it, the seat settles and
    /// the text area follows. Nothing while an Up or Down waits for its frame, nor while the
    /// input method has marked text (the composition's end comes back here).
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.crossing, Crossing::Idle) || self.composing(window, cx) {
            return;
        }
        self.take_view(window, cx);
        self.model.settle();
        self.sync(window, cx);
    }

    /// The one path that reads the text area: its words and selection go to the model, which
    /// does nothing when they are what it holds. Nothing is read while the input method has
    /// marked text, nor while the text area is behind the model (it is written instead).
    fn take_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(window, cx) {
            return;
        }
        if self.behind {
            self.sync(window, cx);
            return;
        }
        let (text, selection) = self.view_of(cx);
        match self.model.take_view(&text, selection) {
            Taken::Same => {}
            Taken::Moved => self.reveal = true,
            Taken::Edited => {
                self.reveal = true;
                self.edited(window, cx);
            }
        }
    }

    /// The DM changed the words: the Reader's copy follows and the caller hears of it, after
    /// this update (its handler may read the handle).
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second press acts on the words it was made on.
        self.pointer = Pointer::Idle;
        self.words = SharedString::from(self.model.source().to_owned());
        self.last = self.words.clone();
        cx.notify();
        if let Some(on_change) = self.on_change.clone() {
            let words = self.words.clone();
            window.defer(cx, move |window, cx| on_change(&words, window, cx));
        }
    }

    /// The program set the selection; the text area follows now, or at the next draw.
    fn place(&mut self, selection: Selection, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.model.set_selection(selection);
        self.reveal = true;
        match window {
            Some(window) => self.sync_with(Marked::Write, window, cx),
            None => {
                self.behind = true;
                cx.notify();
            }
        }
    }

    /// The program replaced the words (`own`: the note's own edit, one Undo step).
    fn replace(
        &mut self,
        words: SharedString,
        own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model.replace(&words, own && self.shown);
        self.words = SharedString::from(self.model.source().to_owned());
        self.last = words;
        self.shown = true;
        self.press.update(cx, LinkPress::drop);
        self.sync_with(Marked::Write, window, cx);
        cx.notify();
    }

    /// The caller's value: words the program changed replace the editor's.
    fn follow(
        &mut self,
        value: &SharedString,
        own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *value != self.last || !self.shown {
            self.replace(value.clone(), own, window, cx);
        }
    }

    /// A press at byte `at` of the note (a drawn word, the room below the note): the caret goes
    /// there and its block opens; held, a move selects from there. With Shift, the selection
    /// extends to `at`. A second press at the place of the first selects the word around the
    /// first press's byte, a third that byte's line. The text area takes the keyboard.
    fn pointer_down(
        &mut self,
        at: usize,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.take(window, cx);
        let again = match self.pointer {
            Pointer::Released { at, origin }
                if event.click_count >= 2 && near(origin, event.position) =>
            {
                Some((at, origin))
            }
            _ => None,
        };
        if let Some((first, origin)) = again {
            let source = self.model.source();
            let range = if event.click_count == 2 {
                word_at(source, first)
            } else {
                line_at(source, first)
            };
            self.place(Selection::of(range, false), Some(window), cx);
            self.pointer = Pointer::Released { at: first, origin };
        } else if event.modifiers.shift {
            let anchor = self
                .model
                .selection()
                .map_or(0, |selection| selection.anchor.get());
            self.place(Selection::of(anchor..at, at < anchor), Some(window), cx);
            self.pointer = Pointer::Idle;
        } else {
            self.place(Selection::caret(at), Some(window), cx);
            self.pointer = Pointer::Held {
                at,
                origin: event.position,
            };
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The pointer moved. Held: the selection runs from the pressed byte to the character under
    /// the pointer, inside the block the press opened. Released: a move past the slop ends the
    /// record.
    fn pointer_moved(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.pointer {
            Pointer::Held { at, .. } => {
                let Some(seat) = self.model.seat() else {
                    return;
                };
                let text = self
                    .model
                    .view()
                    .map(|view| view.text.to_owned())
                    .unwrap_or_default();
                let bounds = self.input.read(cx).input_bounds();
                let unit = self.input.update(cx, |input, cx| {
                    input.character_index_for_point(position, window, cx)
                });
                // The UTF-16 unit to a byte of the seat; off the text, the seat's nearer edge.
                let byte = match unit {
                    Some(unit) => {
                        let mut units = 0;
                        text.char_indices()
                            .find_map(|(byte, letter)| {
                                let here = units >= unit;
                                units += letter.len_utf16();
                                here.then_some(byte)
                            })
                            .unwrap_or(text.len())
                    }
                    None if position.y < bounds.top() => 0,
                    None => text.len(),
                };
                let head = seat
                    .note(splat_content_ui::note_editor::SeatByte::new(byte))
                    .get();
                let selection = Selection::of(at.min(head)..at.max(head), head < at);
                if self.model.selection() != Some(selection) {
                    self.place(selection, Some(window), cx);
                }
            }
            Pointer::Released { origin, .. } if !near(origin, position) => {
                self.pointer = Pointer::Idle;
            }
            _ => {}
        }
    }

    /// The button came up: a held press becomes the record a second press acts on.
    fn pointer_up(&mut self) {
        if let Pointer::Held { at, origin } = self.pointer {
            self.pointer = Pointer::Released { at, origin };
        }
    }

    /// PageUp or PageDown: the column scrolls by its height less one line. The caret stays.
    fn page(&mut self, up: bool, cx: &mut Context<Self>) {
        let line = Type::Prose.line();
        let step = (self.scroll.bounds().size.height - line).max(line);
        let offset = self.scroll.offset();
        let lowest = -self.scroll.max_offset().y;
        let y = if up { offset.y + step } else { offset.y - step };
        self.scroll
            .set_offset(point(offset.x, y.min(px(0.0)).max(lowest)));
        cx.notify();
    }

    /// A press on a drawn task box whose `[` is at byte `at`: one byte changes, one Undo step,
    /// and the selection stays.
    fn task(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.take(window, cx);
        if self.model.toggle_task(at) {
            self.edited(window, cx);
            self.sync(window, cx);
        }
    }

    /// Undo or Redo, the model's. The words changed: the caller hears of it.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(window, cx) {
            return;
        }
        self.take(window, cx);
        let stepped = if back {
            self.model.undo()
        } else {
            self.model.redo()
        };
        if stepped {
            self.reveal = true;
            self.edited(window, cx);
            self.sync(window, cx);
        }
    }

    /// A key that acts on the whole note: select all, document start or end.
    fn whole(&mut self, to: Whole, window: &mut Window, cx: &mut Context<Self>) {
        self.take(window, cx);
        let len = self.model.source().len();
        let anchor = self
            .model
            .selection()
            .map_or(0, |selection| selection.anchor.get());
        let selection = match to {
            Whole::All => Selection::of(0..len, false),
            Whole::Start => Selection::caret(0),
            Whole::End => Selection::caret(len),
            Whole::SelectToStart => Selection::of(0..anchor, true),
            Whole::SelectToEnd => Selection::of(anchor..len, false),
        };
        self.place(selection, Some(window), cx);
    }

    /// An edge key, before the text area sees it. True when it stops here.
    fn edge(
        &mut self,
        edge: Edge,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match std::mem::replace(&mut self.crossing, Crossing::Idle) {
            // The key sent again after the wider seat was laid out: it acts natively now.
            Crossing::Replaying => return false,
            // A key while an Up or Down waits for its frame: dropped (the next one acts).
            laying @ Crossing::Laying(_) => {
                self.crossing = laying;
                return true;
            }
            Crossing::Idle => {}
        }
        if self.composing(window, cx) || self.model.view().is_none() {
            return false;
        }
        self.take(window, cx);
        if !self.at_edge(edge, cx) {
            return false;
        }
        let widened = if edge.words {
            self.model.widen_to_words(edge.toward)
        } else {
            self.model.widen(edge.toward)
        };
        if !widened {
            return false;
        }
        self.sync(window, cx);
        if edge.test == Test::Row {
            self.crossing = Crossing::Laying(action.boxed_clone());
            cx.notify();
            return true;
        }
        false
    }

    /// Whether the selection is at the seat's edge for this key.
    fn at_edge(&self, edge: Edge, cx: &App) -> bool {
        let input = self.input.read(cx);
        let text = input.value();
        let range = input.selected_range();
        let reversed = input.is_selection_reversed();
        let head = if reversed { range.start } else { range.end };
        let end = match edge.toward {
            Toward::Start => 0,
            Toward::End => text.len(),
        };
        match edge.test {
            Test::Caret => range.is_empty() && range.start == end,
            Test::Head => head == end,
            Test::Row => {
                // Up from a selection starts at its start, Down at its end; a Shift form moves
                // the head.
                let at = match (edge.select, edge.toward) {
                    (true, _) => head,
                    (false, Toward::Start) => range.start,
                    (false, Toward::End) => range.end,
                };
                on_edge_row(input.display_map(), &text, at, edge.toward)
            }
        }
    }

    /// The Up or Down that waited: the wider seat is laid out, so the key goes to the text area
    /// once more (`Crossing::Replaying`) and the library takes the caret's column from that
    /// layout.
    fn replay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Box<dyn Action>> {
        let Crossing::Laying(action) = std::mem::replace(&mut self.crossing, Crossing::Replaying)
        else {
            return None;
        };
        // Words typed while it waited are the DM's; the seat stays wide for the key.
        self.take_view(window, cx);
        self.sync(window, cx);
        Some(action)
    }

    /// Scroll the column so the caret's line, with a line above and below, is in view.
    fn bring_caret_into_view(&mut self, line: gpui::Pixels, cx: &App) -> bool {
        let Some(view) = self.model.view() else {
            return false;
        };
        let head = view.selection.head.get();
        let Some(caret) = self.input.read(cx).range_to_bounds(&(head..head)) else {
            return false;
        };
        let column = self.scroll.bounds();
        let offset = self.scroll.offset();
        let (top, bottom) = (caret.top() - line, caret.bottom() + line);
        let y = if top < column.top() {
            offset.y + (column.top() - top)
        } else if bottom > column.bottom() {
            offset.y - (bottom - column.bottom())
        } else {
            return false;
        };
        self.scroll.set_offset(point(offset.x, y.min(px(0.0))));
        true
    }

    /// The type of the seat's words: a heading's own when the seat is one heading, `Mono` for
    /// one table, else `Prose`, as the Reader sets them.
    fn seat_type(&self) -> Type {
        match self.model.seat_kind() {
            Some(BlockKind::Heading(level)) => {
                pulldown_cmark::HeadingLevel::try_from(level as usize)
                    .map_or(Type::Prose, |level| {
                        super::markdown::heading_type(level, false)
                    })
            }
            Some(BlockKind::Table) => Type::Mono,
            _ => Type::Prose,
        }
    }
}

/// Whether byte `at` of `text` is on its first display row (`Start`) or its last (`End`). A
/// caret on a soft wrap boundary counts for both rows: widening there is harmless.
fn on_edge_row(map: &library::DisplayMap, text: &str, at: usize, toward: Toward) -> bool {
    let line = text[..at].matches('\n').count();
    let column = at - text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let here = library::BufferPoint::new(line, column);
    let row = map.buffer_pos_to_display_pos(here).row;
    match toward {
        Toward::Start => {
            row == 0
                || (row == 1
                    && map.display_pos_to_buffer_pos(library::DisplayPoint::new(1, 0)) == here)
        }
        Toward::End => row + 1 >= map.display_row_count(),
    }
}

/// What `NoteState::sync_with` does while the input method has marked text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Marked {
    /// Write nothing: the end of the composition writes it.
    Wait,
    /// Write now: a program write.
    Write,
}

/// A key that acts on the whole note.
#[derive(Clone, Copy)]
enum Whole {
    All,
    Start,
    End,
    SelectToStart,
    SelectToEnd,
}

/// When a key at the seat's edge must reach the next segment.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Test {
    /// Nothing selected, the caret at the edge (a move or a delete by one character or word).
    Caret,
    /// The selection's head at the edge (a Shift form).
    Head,
    /// On the first or last display row (Up, Down).
    Row,
}

#[derive(Clone, Copy)]
struct Edge {
    toward: Toward,
    test: Test,
    /// A word move or delete: past blank runs to the next words.
    words: bool,
    /// A Shift form.
    select: bool,
}

const fn edge(toward: Toward, test: Test, words: bool, select: bool) -> Edge {
    Edge {
        toward,
        test,
        words,
        select,
    }
}

/// Take `A` before the text area at the seat's edge (`NoteState::edge`).
fn take_edge<A: Action>(frame: Div, state: &Entity<NoteState>, edge: Edge) -> Div {
    let state = state.clone();
    frame.capture_action(move |action: &A, window, cx| {
        if state.update(cx, |state, cx| state.edge(edge, action, window, cx)) {
            cx.stop_propagation();
        }
    })
}

/// The edge keys: the library's actions whose result at the seat's edge must reach the next
/// segment.
fn edges(frame: Div, state: &Entity<NoteState>) -> Div {
    use Test::{Caret, Head, Row};
    use Toward::{End, Start};
    let frame = take_edge::<library::MoveLeft>(frame, state, edge(Start, Caret, false, false));
    let frame = take_edge::<library::MoveRight>(frame, state, edge(End, Caret, false, false));
    let frame =
        take_edge::<gpui_base::actions::SelectLeft>(frame, state, edge(Start, Head, false, true));
    let frame =
        take_edge::<gpui_base::actions::SelectRight>(frame, state, edge(End, Head, false, true));
    let frame = take_edge::<library::Backspace>(frame, state, edge(Start, Caret, false, false));
    let frame = take_edge::<library::Delete>(frame, state, edge(End, Caret, false, false));
    let frame = take_edge::<library::DeleteToBeginningOfLine>(
        frame,
        state,
        edge(Start, Caret, false, false),
    );
    let frame =
        take_edge::<library::DeleteToEndOfLine>(frame, state, edge(End, Caret, false, false));
    let frame =
        take_edge::<library::MoveToPreviousWord>(frame, state, edge(Start, Head, true, false));
    let frame = take_edge::<library::MoveToNextWord>(frame, state, edge(End, Head, true, false));
    let frame = take_edge::<library::SelectToPreviousWordStart>(
        frame,
        state,
        edge(Start, Head, true, true),
    );
    let frame =
        take_edge::<library::SelectToNextWordEnd>(frame, state, edge(End, Head, true, true));
    let frame = take_edge::<library::DeleteToPreviousWordStart>(
        frame,
        state,
        edge(Start, Caret, true, false),
    );
    let frame =
        take_edge::<library::DeleteToNextWordEnd>(frame, state, edge(End, Caret, true, false));
    let frame = take_edge::<library::MoveUp>(frame, state, edge(Start, Row, false, false));
    let frame = take_edge::<library::MoveDown>(frame, state, edge(End, Row, false, false));
    let frame =
        take_edge::<gpui_base::actions::SelectUp>(frame, state, edge(Start, Row, false, true));
    take_edge::<gpui_base::actions::SelectDown>(frame, state, edge(End, Row, false, true))
}

/// The keys the model answers: Undo, Redo, and the keys that act on the whole note.
fn note_keys(frame: Div, state: &Entity<NoteState>) -> Div {
    let step = |back: bool| {
        let state = state.clone();
        move |window: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| state.step(back, window, cx));
            cx.stop_propagation();
        }
    };
    let whole = |to: Whole| {
        let state = state.clone();
        move |window: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| state.whole(to, window, cx));
            cx.stop_propagation();
        }
    };
    let page = |up: bool| {
        let state = state.clone();
        move |_: &library::MovePageUp, _: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| state.page(up, cx));
            cx.stop_propagation();
        }
    };
    let (undo, redo) = (step(true), step(false));
    let (all, start, end) = (whole(Whole::All), whole(Whole::Start), whole(Whole::End));
    let (to_start, to_end) = (whole(Whole::SelectToStart), whole(Whole::SelectToEnd));
    frame
        .capture_action(move |_: &library::Undo, window, cx| undo(window, cx))
        .capture_action(move |_: &library::Redo, window, cx| redo(window, cx))
        .capture_action(move |_: &library::SelectAll, window, cx| all(window, cx))
        .capture_action(move |_: &library::MoveToStart, window, cx| start(window, cx))
        .capture_action(move |_: &library::MoveToEnd, window, cx| end(window, cx))
        .capture_action(move |_: &library::SelectToStart, window, cx| to_start(window, cx))
        .capture_action(move |_: &library::SelectToEnd, window, cx| to_end(window, cx))
        .capture_action(page(true))
        .capture_action(page_down(state))
        // More carets than one: the note has one selection.
        .capture_action(|_: &gpui_base::input::AddCursorAbove, _, cx| cx.stop_propagation())
        .capture_action(|_: &gpui_base::input::AddCursorBelow, _, cx| cx.stop_propagation())
}

/// PageDown: the column scrolls down a view (`NoteState::page`).
fn page_down(
    state: &Entity<NoteState>,
) -> impl Fn(&library::MovePageDown, &mut Window, &mut App) + use<> {
    let state = state.clone();
    move |_, _, cx| {
        state.update(cx, |state, cx| state.page(false, cx));
        cx.stop_propagation();
    }
}

impl NoteHandle {
    /// A note editor's state. `placeholder` shows in the text area while the note is empty.
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        Self(cx.new(|cx| NoteState::new(placeholder, window, cx)))
    }

    /// The selection in the whole note as the text area holds it now (its live words, marked
    /// text included), else as the model holds it; at rest the caret at 0.
    fn live(&self, cx: &App) -> Selection {
        let state = self.0.read(cx);
        match (state.model.seat(), state.behind) {
            (Some(seat), false) => {
                let (_, view) = state.view_of(cx);
                Selection {
                    anchor: seat.note(view.anchor),
                    head: seat.note(view.head),
                }
            }
            _ => state.model.selection().unwrap_or_default(),
        }
    }

    /// The caret, as a byte of the whole note (0 at rest). It can be read from the change
    /// handler.
    pub fn caret(&self, cx: &App) -> usize {
        self.live(cx).head.get()
    }

    /// Put the caret at byte `at` of the note (clipped to a character boundary), opening it.
    pub fn set_caret(&self, at: usize, cx: &mut App) {
        self.0
            .update(cx, |state, cx| state.place(Selection::caret(at), None, cx));
    }

    /// Select the bytes `range` (clipped to character boundaries), opening the note.
    pub fn select(&self, range: Range<usize>, cx: &mut App) {
        self.select_with_direction(range, false, cx);
    }

    /// The selected bytes of the note (empty at the caret), for a test of where a page put the
    /// caret.
    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> Range<usize> {
        self.live(cx).range()
    }

    /// The selected bytes (empty at the caret), and whether the caret is at the range's start.
    pub fn selected(&self, cx: &App) -> (Range<usize>, bool) {
        let selection = self.live(cx);
        (selection.range(), selection.reversed())
    }

    /// Select the bytes `range`, the caret at its start when `reversed`, opening the note.
    pub fn select_with_direction(&self, range: Range<usize>, reversed: bool, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.place(Selection::of(range, reversed), None, cx);
        });
    }

    /// The words the editor shows now, as it last took or sent them.
    pub fn shown_words(&self, cx: &App) -> SharedString {
        self.0.read(cx).last.clone()
    }

    /// The whole note as it shows now: the text area's live words (marked text included) in
    /// the seat's place.
    pub fn words(&self, cx: &App) -> SharedString {
        let state = self.0.read(cx);
        match (state.model.seat(), state.behind) {
            (Some(seat), false) => {
                let source = state.model.source();
                let (text, _) = state.view_of(cx);
                SharedString::from(format!(
                    "{}{}{}",
                    &source[..seat.start().get()],
                    text,
                    &source[seat.end().get()..]
                ))
            }
            _ => SharedString::from(state.model.source().to_owned()),
        }
    }

    /// Show `words` now, as the note's own edit (a command's result, words put in at the caret):
    /// one Undo step that Ctrl+Z takes back. For words from elsewhere, `show_other_words`.
    pub fn show_words(&self, words: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let words = words.into();
        self.0
            .update(cx, |state, cx| state.replace(words, true, window, cx));
    }

    /// Show words that did not come from the note's own edit (a reload, a discard): its Undo
    /// history ends there.
    pub fn show_other_words(
        &self,
        words: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = words.into();
        self.0
            .update(cx, |state, cx| state.replace(words, false, window, cx));
    }

    /// Where the character at byte `at` of the note was last drawn in the text area, in window
    /// coordinates (its line's height, no width). `None` while it is not in the open seat.
    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let state = self.0.read(cx);
        let seat = state.model.seat()?;
        let at = seat.seat(splat_content_ui::note_editor::NoteByte::new(at))?;
        state.input.read(cx).range_to_bounds(&(at.get()..at.get()))
    }

    /// Where the caret was last drawn, in window coordinates.
    pub fn caret_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.bounds_at(self.caret(cx), cx)
    }

    /// Whether the note has the keyboard: its text area, or at rest its frame.
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        let state = self.0.read(cx);
        state.input.read(cx).focus_handle(cx).is_focused(window) || state.focus.is_focused(window)
    }

    /// Give it the keyboard, opening it at byte 0 when at rest.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.model.open();
            state.sync(window, cx);
            state.input.update(cx, |input, cx| input.focus(window, cx));
        });
    }

    /// Start or go on with an input method's composition at the caret (tests).
    #[cfg(test)]
    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        let input = self.0.read(cx).input.clone();
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    /// Commit the composition as `text` (tests).
    #[cfg(test)]
    pub fn commit(&self, text: &str, window: &mut Window, cx: &mut App) {
        let input = self.0.read(cx).input.clone();
        input.update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    }

    /// The model, for tests.
    #[cfg(test)]
    pub(crate) fn model<R>(&self, cx: &App, read: impl FnOnce(&NoteModel) -> R) -> R {
        read(&self.0.read(cx).model)
    }
}

/// One note as one document: drawn blocks, and the seat as source (see the module).
#[derive(IntoElement)]
pub struct NoteEditor {
    id: ElementId,
    value: SharedString,
    handle: Option<NoteHandle>,
    name: Option<SharedString>,
    fill: bool,
    own_write: bool,
    links: Links,
    on_link: Option<OnChange>,
    on_change: Option<OnChange>,
    document: Option<uuid::Uuid>,
}

impl NoteEditor {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            handle: None,
            name: None,
            fill: false,
            own_write: false,
            links: Links::default(),
            on_link: None,
            on_change: None,
            document: None,
        }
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

    /// The value's change since the last frame, if any, is the note's own edit: one Undo step.
    /// Without it a changed value ends the history.
    pub fn own_write(mut self, own: bool) -> Self {
        self.own_write = own;
        self
    }

    /// A followed note link (a press on a drawn one, Ctrl+click in the source) goes to the
    /// caller, with the note it names. Other links keep the Reader's own routing.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.on_note = Some(Rc::new(handler));
        self
    }

    /// A press on a link in a drawn block, with its target, as `Markdown::on_link` gives it: it
    /// replaces the Reader's own routing (a caller that routes its Read view's links the same way).
    pub fn on_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_link = Some(Rc::new(handler));
        self
    }

    /// The DM's edit: the whole note's words after it.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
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
        let (value, own, on_change) = (self.value.clone(), self.own_write, self.on_change.clone());
        state.update(cx, |state, cx| {
            state.on_change = on_change;
            state.follow(&value, own, window, cx);
            if state.behind {
                state.sync(window, cx);
            }
        });
        let read = state.read(cx);
        let input = read.input.clone();
        let focused =
            input.read(cx).focus_handle(cx).is_focused(window) || read.focus.is_focused(window);
        let name = self.name.clone().unwrap_or_default();
        let ty = read.seat_type();
        let seat = read.model.seat().map(|seat| seat.range());
        let (words, rules, press, scroll, focus) = (
            read.words.clone(),
            read.rules.clone(),
            read.press.clone(),
            read.scroll.clone(),
            read.focus.clone(),
        );
        let laying = matches!(read.crossing, Crossing::Laying(_));
        let reveal = read.reveal;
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
            // A second or third press at the place of a press on a drawn word: the first press's
            // byte, not the character the opened block moved under the pointer.
            let again = state.clone();
            let area = area.capture_any_mouse_down(move |event, window, cx| {
                let taken = again.update(cx, |state, cx| match state.pointer {
                    Pointer::Released { at, origin }
                        if event.click_count >= 2 && near(origin, event.position) =>
                    {
                        state.pointer_down(at, event, window, cx);
                        true
                    }
                    _ => {
                        state.pointer = Pointer::Idle;
                        false
                    }
                });
                if taken {
                    cx.stop_propagation();
                }
            });
            field::follow_links_in(area, &input, &press, self.links.clone())
        });
        let empty = words.is_empty() && seat.is_none();
        let len = words.len();
        let column = if empty {
            // An empty note at rest: one muted line; a press opens it.
            let opener = state.clone();
            div()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    opener.update(cx, |state, cx| state.pointer_down(0, event, window, cx));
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
                words,
                seat,
                area,
                (&self.links, self.on_link.clone()),
                self.document,
                &state,
            )
        };
        // The room below the last block: a press puts the caret at the note's end.
        let below = {
            let state = state.clone();
            div().flex_1().min_h(Type::Prose.line()).on_mouse_down(
                gpui::MouseButton::Left,
                move |event, window, cx| {
                    state.update(cx, |state, cx| state.pointer_down(len, event, window, cx));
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
        let watch = (read.pointer != Pointer::Idle).then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let moves = state.clone();
                    window.on_mouse_event(
                        move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                moves.update(cx, |state, cx| {
                                    state.pointer_moved(event.position, window, cx)
                                });
                            }
                        },
                    );
                    let ups = state.clone();
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase.capture() {
                            ups.update(cx, |state, _| state.pointer_up());
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        // After the selection changed, the caret's line comes into view once it is laid out;
        // an Up or Down that crossed the seat's edge acts once the wider seat is laid out.
        let after = (reveal || laying).then(|| {
            let state = state.clone();
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, cx| {
                    let moved = state.update(cx, |state, cx| {
                        let moved = reveal && state.bring_caret_into_view(Type::Prose.line(), cx);
                        state.reveal = false;
                        moved
                    });
                    if moved {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                    if laying {
                        let state = state.clone();
                        window.defer(cx, move |window, cx| {
                            if let Some(action) =
                                state.update(cx, |state, cx| state.replay(window, cx))
                            {
                                window.dispatch_action(action, cx);
                            }
                        });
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
        let mut frame = field::frame(focused, Type::Prose.line())
            .key_context("NoteEditor")
            .track_focus(&focus)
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
        frame = frame.capture_key_down(move |_, _, cx| {
            keyed.update(cx, |state, _| {
                if matches!(state.pointer, Pointer::Released { .. }) {
                    state.pointer = Pointer::Idle;
                }
            });
        });
        frame = note_keys(edges(frame, &state), &state);
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// The note drawn as one document: the Reader in written spacing, the seat's text area in the
/// hole where its blocks would be. A press on a drawn word opens it there (`NoteState::pointer_down`);
/// a press on a task box toggles it (`NoteState::task`).
fn document(
    id: &ElementId,
    words: SharedString,
    seat: Option<Range<usize>>,
    area: Option<Div>,
    (links, on_link): (&Links, Option<OnChange>),
    from: Option<uuid::Uuid>,
    state: &Entity<NoteState>,
) -> AnyElement {
    let id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "document".into());
    let (pressed, ticked) = (state.clone(), state.clone());
    let mut reader = Markdown::new(id, words)
        .written()
        .full_width()
        .document(from)
        .on_press_source(move |at, event, window, cx| {
            pressed.update(cx, |state, cx| state.pointer_down(at, event, window, cx));
        })
        .on_task_press(move |at, window, cx| {
            ticked.update(cx, |state, cx| state.task(at, window, cx));
        });
    if let Some(on_link) = on_link {
        reader = reader.on_link(move |target, window, cx| on_link(target, window, cx));
    } else if let Some(on_note) = links.on_note.clone() {
        reader = reader.on_note(move |note, window, cx| on_note(note, window, cx));
    }
    match (seat, area) {
        (Some(seat), Some(area)) => reader.hole(seat, area),
        _ => reader,
    }
    .into_any_element()
}
