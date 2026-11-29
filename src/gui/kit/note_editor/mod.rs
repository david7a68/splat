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
use super::markdown::{Markdown, SourceProbe};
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
    BlockKind, NoteModel, Revision, Seat, SeatByte, Selection, Stamped, Taken, Toward,
    ViewSelection,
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

/// The mouse on the note. A press records its byte, so a second and third press act on the
/// pressed character even though opening the block moved the layout under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Idle,
    /// The button is held after a press at byte `at`, made at `origin`: a move selects from `at`.
    Held {
        at: Stamped<usize>,
        origin: Point<Pixels>,
    },
    /// The button is up: a second press near `origin` acts on `at`. A key, an edit or a move
    /// past `CLICK_SLOP` ends it.
    Released {
        at: Stamped<usize>,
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
    /// The mouse on the note: a held press, or the record a second press acts on.
    pointer: Pointer,
    /// The x a run of Up and Down keeps across block edges; any other key, an edit or a press
    /// ends it.
    goal: Option<Stamped<Pixels>>,
    /// The seat when the drawn blocks were last laid out: the probe answers for it only.
    painted: Option<Stamped<Option<Seat>>>,
    /// The drawn blocks' source byte at a point (`Markdown::source_probe`).
    probe: SourceProbe,
    /// The seat and the words' revision the text area holds: a different one is written,
    /// whether or not its text is equal (two equal list items keep no shared history).
    seated: Option<(Seat, Revision)>,
    /// The text the decorations and section rules were made from.
    styled: SharedString,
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
            pointer: Pointer::Idle,
            goal: None,
            painted: None,
            probe: SourceProbe::default(),
            seated: None,
            styled: SharedString::default(),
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
        let key = self.model.seat().map(|seat| (seat, self.model.revision()));
        let reseat = text.as_ref() != view.text || self.seated != key;
        if reseat {
            let words = SharedString::from(view.text.to_owned());
            self.input
                .update(cx, |input, cx| input.set_value(words, window, cx));
            self.seated = key;
            #[cfg(test)]
            SET_VALUES.with(|count| count.set(count.get() + 1));
        }
        let shown = SharedString::from(view.text.to_owned());
        if reseat || selection != view.selection {
            let (range, reversed) = (view.selection.range(), view.selection.reversed());
            self.input.update(cx, |input, cx| {
                input.set_selected_range_with_direction(range, reversed, cx);
            });
        }
        self.restyle(&shown, cx);
    }

    /// The one place the decorations and section rules are made: from the text the text area
    /// holds, whenever it differs from the text they were last made from, whichever side
    /// changed it (the program's write, the DM's typing).
    fn restyle(&mut self, text: &SharedString, cx: &mut Context<Self>) {
        if *text == self.styled {
            return;
        }
        self.styled = text.clone();
        let style = super::markdown_source::style(text);
        self.rules = Rc::new(style.rules);
        self.input
            .update(cx, |input, cx| input.set_decorations(style.decorations, cx));
    }

    /// The text area changed (an edit, a caret move): the model takes it, the seat settles and
    /// the text area follows. Nothing while an Up or Down waits for its frame, nor while the
    /// input method has marked text (the composition's end comes back here).
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(window, cx) {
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
        // The text area holds the model's words now. (Its styles follow in `sync`, which comes
        // after every take.)
        self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
    }

    /// The one entry of the DM's own moves (a press, an edge key, a task box, Undo, the keys on
    /// the whole note): a composition ends first, its text plain at its place; the view is
    /// taken; then the move acts. A program's writes have their own entries (`replace`,
    /// `place`).
    fn dm<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        if self.composing(window, cx) {
            self.input
                .update(cx, |input, cx| input.unmark_text(window, cx));
        }
        self.take(window, cx);
        act(self, window, cx)
    }

    /// Whether the note's own keys are the DM's now: the keyboard is on the text area itself,
    /// or on the frame's own handle. A control inside a drawn block keeps its own keys.
    fn owns_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window) || self.focus.is_focused(window)
    }

    /// The DM changed the words: the Reader's copy follows and the caller hears of it, after
    /// this update (its handler may read the handle).
    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second press and a run of Up and Down act on the words they were made on.
        self.pointer = Pointer::Idle;
        self.goal = None;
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
        after: Option<(Range<usize>, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placed = after.is_some();
        self.model.replace(&words, own && self.shown, after);
        if placed {
            self.reveal = true;
        }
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
            self.replace(value.clone(), own, None, window, cx);
        }
    }

    /// A press at byte `at` of the note (a drawn word, the room below the note): the caret goes
    /// there and its block opens; held, a move selects from there. With Shift, the selection
    /// extends to `at`. A second press at the place of the first selects the word around the
    /// first press's byte, a third that byte's line, while the words are those it was made on.
    /// The text area takes the keyboard. Called inside `dm`.
    fn pointer_down(
        &mut self,
        at: usize,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal = None;
        let at = self.model.byte(at).get();
        let again = match self.pointer {
            Pointer::Released { at, origin }
                if event.click_count >= 2 && near(origin, event.position) =>
            {
                self.model.read(&at).map(|first| (*first, at, origin))
            }
            _ => None,
        };
        if let Some((first, kept, origin)) = again {
            let source = self.model.source();
            let range = if event.click_count == 2 {
                word_at(source, first)
            } else {
                line_at(source, first)
            };
            self.place(self.model.select(range, false), Some(window), cx);
            self.pointer = Pointer::Released { at: kept, origin };
        } else if event.modifiers.shift {
            let anchor = self
                .model
                .selection()
                .map_or(0, |selection| selection.anchor.get());
            self.place(
                self.model
                    .select(anchor.min(at)..anchor.max(at), at < anchor),
                Some(window),
                cx,
            );
            self.pointer = Pointer::Idle;
        } else {
            self.place(self.model.caret(at), Some(window), cx);
            self.pointer = Pointer::Held {
                at: self.model.stamp(at),
                origin: event.position,
            };
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// A press in the open block with the key that adds a caret, or starts a column selection:
    /// one caret, at the pressed character. The note has one selection.
    fn press_one_caret(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.view_byte_at(position, window, cx) else {
            return;
        };
        self.pointer = Pointer::Idle;
        self.goal = None;
        self.place(self.model.caret(at), Some(window), cx);
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The note's byte under `position` in the open block, as the text area lays it out; off
    /// its text, the seat's nearer edge.
    fn view_byte_at(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let seat = self.model.seat()?;
        let text = self.model.view()?.text.to_owned();
        let bounds = self.input.read(cx).input_bounds();
        let unit = self.input.update(cx, |input, cx| {
            input.character_index_for_point(position, window, cx)
        });
        // The UTF-16 unit to a byte of the seat.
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
        Some(seat.note(SeatByte::new(byte)).get())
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
                let Some(at) = self.model.read(&at).copied() else {
                    self.pointer = Pointer::Idle;
                    return;
                };
                let Some(head) = self.view_byte_at(position, window, cx) else {
                    return;
                };
                let selection = self.model.select(at.min(head)..at.max(head), head < at);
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
    /// and the selection stays. Called inside `dm`.
    fn task(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.toggle_task(at) {
            self.edited(window, cx);
            self.sync(window, cx);
        }
    }

    /// Undo or Redo, the model's. The words changed: the caller hears of it. Called inside `dm`.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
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

    /// A key that acts on the whole note: select all, document start or end. Called inside `dm`.
    fn whole(&mut self, to: Whole, window: &mut Window, cx: &mut Context<Self>) {
        self.goal = None;
        let len = self.model.source().len();
        let anchor = self
            .model
            .selection()
            .map_or(0, |selection| selection.anchor.get());
        let selection = match to {
            Whole::All => self.model.select(0..len, false),
            Whole::Start => self.model.caret(0),
            Whole::End => self.model.caret(len),
            Whole::SelectToStart => self.model.select(0..anchor, true),
            Whole::SelectToEnd => self.model.select(anchor..len, false),
        };
        self.place(selection, Some(window), cx);
    }

    /// An edge key, before the text area sees it; called inside `dm`. True when it stops here.
    /// A character or word key widens the seat by the next segment and lets the text area act
    /// natively; Up and Down cross to the block beside at once (`cross_row`).
    fn edge(&mut self, edge: Edge, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if edge.test != Test::Row {
            self.goal = None;
        }
        if self.model.view().is_none() || !self.at_edge(edge, cx) {
            return false;
        }
        if edge.test == Test::Row {
            return self.cross_row(edge, window, cx);
        }
        let widened = if edge.words {
            self.model.widen_to_words(edge.toward)
        } else {
            self.model.widen(edge.toward)
        };
        if widened {
            self.sync(window, cx);
        }
        false
    }

    /// Up on the seat's first display row, Down on its last: the caret goes to the block beside,
    /// in the same step. A blank run takes the caret on its nearest line. Else the drawn block
    /// answers which source byte lies at the goal x on its row next to the seat
    /// (`SourceProbe`), while its layout is the one of these words and this seat; otherwise the
    /// block's nearest end. With Shift the head moves and the anchor stays.
    fn cross_row(&mut self, edge: Edge, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Some(selection), Some(seat)) = (self.model.selection(), self.model.seat()) else {
            return false;
        };
        let Some(beside) = self.model.neighbour(edge.toward).cloned() else {
            return false;
        };
        let up = edge.toward == Toward::Start;
        let near_end = if up {
            beside.text.end
        } else {
            beside.text.start
        };
        let input = self.input.read(cx);
        let len = self.model.view().map_or(0, |view| view.text.len());
        let head = self
            .model
            .view()
            .map_or(0, |view| view.selection.head.get());
        let caret = input.range_to_bounds(&(head..head));
        let goal = self
            .goal
            .as_ref()
            .and_then(|goal| self.model.read(goal))
            .copied()
            .or(caret.map(|caret| caret.left()));
        let row = if up {
            input
                .range_to_bounds(&(0..0))
                .map(|first| first.top() - Type::Prose.line() / 2.0)
        } else {
            input
                .range_to_bounds(&(len..len))
                .map(|last| last.bottom() + Type::Prose.line() / 2.0)
        };
        let laid = self
            .painted
            .as_ref()
            .and_then(|painted| self.model.read(painted))
            == Some(&Some(seat));
        let target = match (beside.kind, goal, row) {
            (BlockKind::Blank, _, _) => near_end,
            (_, Some(x), Some(y)) if laid => self
                .probe
                .at(point(x, y))
                .filter(|at| beside.text.start <= *at && *at <= beside.text.end)
                .unwrap_or(near_end),
            _ => near_end,
        };
        let anchor = selection.anchor.get();
        let next = if edge.select {
            self.model
                .select(anchor.min(target)..anchor.max(target), target < anchor)
        } else {
            self.model.caret(target)
        };
        self.goal = goal.map(|x| self.model.stamp(x));
        self.place(next, Some(window), cx);
        true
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
/// caret on a soft wrap boundary is on the row that starts there.
fn on_edge_row(map: &library::DisplayMap, text: &str, at: usize, toward: Toward) -> bool {
    let line = text[..at].matches('\n').count();
    let column = at - text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let here = library::BufferPoint::new(line, column);
    let row = map.buffer_pos_to_display_pos(here).row;
    match toward {
        Toward::Start => row == 0,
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
/// A note key: it acts only while the note's own input has the keyboard (`owns_keys`), as the
/// DM's move (`dm`), and stops there when `act` says so. Else it goes on to the control that
/// has the keyboard (a typed roll field, a link in a drawn block).
fn note_key<A: Action>(
    frame: Div,
    state: &Entity<NoteState>,
    act: impl Fn(&mut NoteState, &mut Window, &mut Context<NoteState>) -> bool + 'static,
) -> Div {
    let state = state.clone();
    frame.capture_action(move |_: &A, window, cx| {
        if !state.read(cx).owns_keys(window, cx) {
            return;
        }
        if state.update(cx, |state, cx| state.dm(window, cx, &act)) {
            cx.stop_propagation();
        }
    })
}

/// Take `A` before the text area at the seat's edge (`NoteState::edge`).
fn take_edge<A: Action>(frame: Div, state: &Entity<NoteState>, edge: Edge) -> Div {
    note_key::<A>(frame, state, move |state, window, cx| {
        state.edge(edge, window, cx)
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
    let frame = note_key::<library::Undo>(frame, state, |state, window, cx| {
        state.step(true, window, cx);
        true
    });
    let frame = note_key::<library::Redo>(frame, state, |state, window, cx| {
        state.step(false, window, cx);
        true
    });
    let whole = |frame: Div, to: Whole| -> Div {
        let act = move |state: &mut NoteState, window: &mut Window, cx: &mut Context<NoteState>| {
            state.whole(to, window, cx);
            true
        };
        match to {
            Whole::All => note_key::<library::SelectAll>(frame, state, act),
            Whole::Start => note_key::<library::MoveToStart>(frame, state, act),
            Whole::End => note_key::<library::MoveToEnd>(frame, state, act),
            Whole::SelectToStart => note_key::<library::SelectToStart>(frame, state, act),
            Whole::SelectToEnd => note_key::<library::SelectToEnd>(frame, state, act),
        }
    };
    let frame = [
        Whole::All,
        Whole::Start,
        Whole::End,
        Whole::SelectToStart,
        Whole::SelectToEnd,
    ]
    .into_iter()
    .fold(frame, whole);
    let frame = note_key::<library::MovePageUp>(frame, state, |state, _, cx| {
        state.page(true, cx);
        true
    });
    let frame = note_key::<library::MovePageDown>(frame, state, |state, _, cx| {
        state.page(false, cx);
        true
    });
    // More carets than one: the note has one selection.
    let frame = note_key::<gpui_base::input::AddCursorAbove>(frame, state, |_, _, _| true);
    note_key::<gpui_base::input::AddCursorBelow>(frame, state, |_, _, _| true)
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
        self.0.update(cx, |state, cx| {
            let caret = state.model.caret(at);
            state.place(caret, None, cx);
        });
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
            let selection = state.model.select(range, reversed);
            state.place(selection, None, cx);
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

    /// Show `words` now as the note's own edit (a command's result, words put in at the caret),
    /// with `selection` (the caret at its start when `reversed`) as the write leaves it: one Undo
    /// step that Ctrl+Z takes back and Redo gives again, selection and all.
    pub fn show_words(
        &self,
        words: impl Into<SharedString>,
        selection: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = words.into();
        self.0.update(cx, |state, cx| {
            state.replace(words, true, Some((selection, reversed)), window, cx);
        });
    }

    /// Show words that did not come from the note's own edit (a reload, a discard): its Undo
    /// history ends there.
    pub fn show_other_words(
        &self,
        words: impl Into<SharedString>,
        selection: Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let words = words.into();
        self.0.update(cx, |state, cx| {
            state.replace(words, false, Some((selection, reversed)), window, cx);
        });
    }

    /// Where the character at byte `at` of the note was last drawn in the text area, in window
    /// coordinates (its line's height, no width). `None` while it is not in the open seat.
    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let state = self.0.read(cx);
        let seat = state.model.seat()?;
        let at = seat.seat(state.model.byte(at))?;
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
    load: u64,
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
            load: 0,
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

    /// Which load of the words these are (a draft's identity): a new one ends the note's
    /// history and everything kept from its words, whether or not the words differ.
    pub fn load(mut self, key: impl std::hash::Hash) -> Self {
        use std::hash::Hasher as _;
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        self.load = hasher.finish();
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
        let load = self.load;
        state.update(cx, |state, cx| {
            state.on_change = on_change;
            // Another load of the words: its history and everything kept are gone, and its
            // words are not the note's own edit.
            let fresh = state.model.load(load);
            if fresh {
                state.pointer = Pointer::Idle;
                state.goal = None;
            }
            state.follow(&value, own && !fresh, window, cx);
            if state.behind {
                state.sync(window, cx);
            }
            // The drawn blocks this frame lays out are those of this seat and these words.
            state.painted = Some(state.model.stamp(state.model.seat()));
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
        let probe = read.probe.clone();
        let reveal = read.reveal;
        let watching = read.pointer != Pointer::Idle;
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
                let taken = again.update(cx, |state, cx| {
                    state.dm(window, cx, |state, window, cx| {
                        if event.modifiers.alt {
                            state.press_one_caret(event.position, window, cx);
                            return true;
                        }
                        match state.pointer {
                            Pointer::Released { at, origin }
                                if event.click_count >= 2 && near(origin, event.position) =>
                            {
                                match state.model.read(&at).copied() {
                                    Some(at) => {
                                        state.pointer_down(at, event, window, cx);
                                        true
                                    }
                                    None => {
                                        state.pointer = Pointer::Idle;
                                        false
                                    }
                                }
                            }
                            _ => {
                                state.pointer = Pointer::Idle;
                                false
                            }
                        }
                    })
                });
                if taken {
                    cx.stop_propagation();
                }
            });
            field::follow_links_in(area, &input, &press, self.links.clone()).into_any_element()
        });
        let empty = words.is_empty() && seat.is_none();
        let len = words.len();
        let column = if empty {
            // An empty note at rest: one muted line; a press opens it.
            let opener = state.clone();
            div()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    opener.update(cx, |state, cx| {
                        state.dm(window, cx, |state, window, cx| {
                            state.pointer_down(0, event, window, cx)
                        })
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
                words,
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
                        state.dm(window, cx, |state, window, cx| {
                            state.pointer_down(len, event, window, cx)
                        })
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
        // After the selection changed, the caret's line comes into view once it is laid out.
        let after = reveal.then(|| {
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
        // A key ends the record a second press acts on; a key other than Up and Down ends the
        // column a run of them keeps.
        let keyed = state.clone();
        frame = frame.capture_key_down(move |event, _, cx| {
            let vertical = matches!(event.keystroke.key.as_str(), "up" | "down");
            keyed.update(cx, |state, _| {
                if matches!(state.pointer, Pointer::Released { .. }) {
                    state.pointer = Pointer::Idle;
                }
                if !vertical {
                    state.goal = None;
                }
            });
        });
        frame = note_keys(edges(frame, &state), &state);
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// The note drawn as one document: the Reader in written spacing, the seat's text area in the
/// hole where its blocks would be. A press on a drawn word opens it there; a press on a task box
/// toggles it; Up and Down ask it where a row's character lies (`SourceProbe`).
fn document(
    id: &ElementId,
    words: SharedString,
    seat: Option<Range<usize>>,
    area: Option<AnyElement>,
    links: &Links,
    from: Option<uuid::Uuid>,
    (state, probe, scroll): (&Entity<NoteState>, &SourceProbe, &ScrollHandle),
) -> AnyElement {
    let id = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "document".into());
    let (pressed, ticked) = (state.clone(), state.clone());
    let mut reader = Markdown::new(id, words)
        .written()
        .full_width()
        .document(from)
        // Its links are Tab stops that come into the note's view.
        .jump_in(scroll)
        .source_probe(probe)
        .on_press_source(move |at, event, window, cx| {
            pressed.update(cx, |state, cx| {
                // The byte is the drawn words' (`painted`): carried across a composition the
                // press ends first.
                let Some(kept) = state
                    .painted
                    .as_ref()
                    .map(|painted| state.model.stamp_like(painted, at))
                else {
                    return;
                };
                state.dm(window, cx, |state, window, cx| {
                    if let Some(at) = state.model.carry(&kept) {
                        state.pointer_down(at, event, window, cx);
                    }
                })
            });
        })
        .on_task_press(move |at, window, cx| {
            ticked.update(cx, |state, cx| {
                let Some(kept) = state
                    .painted
                    .as_ref()
                    .map(|painted| state.model.stamp_like(painted, at))
                else {
                    return;
                };
                state.dm(window, cx, |state, window, cx| {
                    if let Some(at) = state.model.carry(&kept) {
                        state.task(at, window, cx);
                    }
                })
            });
        });
    // A note link goes to the caller by the note it names (the Reader's typed routing); every
    // other link keeps the Reader's own.
    if let Some(on_note) = links.on_note.clone() {
        reader = reader.on_note(move |note, window, cx| on_note(note, window, cx));
    }
    match (seat, area) {
        (Some(seat), Some(area)) => reader.hole(seat, area),
        _ => reader,
    }
    .into_any_element()
}
