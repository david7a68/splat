//! The one owner of a note's model and of the text area the open seat shows in. The model is
//! reachable only through three methods:
//!
//! - [`Note::dm`]: a move of the DM's (a key, a press, Undo). A composition ends first, its
//!   letters plain where they are; the text area's words and selection go to the model; the seat
//!   settles; then the move runs on the model; then the text area shows what the model holds.
//! - [`Note::program`]: a write of the program's (words from the caller, a placed caret). The text
//!   area's words go to the model first (while the input method has marked text, the words
//!   around it); then the write runs and wins over the marked text.
//! - [`Note::read`]: the model, to read. A caller's words and selection come from it in one
//!   value ([`NoteRead`]), never from the text area.
//!
//! So the model never lags the text area at a move or a write, and the text area is written only
//! after the model took what it held (`sync` can never overwrite words it has not seen). One
//! function sets the text area's words, and it sets their styles with them ([`Note::show_text`]).
use super::{NoteRead, NoteState, OnChange};
use gpui::{AppContext as _, Context, Entity, EntityInputHandler as _, SharedString, Window};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::{NoteModel, Revision, Seat, Selection, Taken, ViewSelection};
use std::rc::Rc;

#[cfg(test)]
thread_local! {
    /// How many times the text area took new words (`show_text`): a test reads it, and a quiet
    /// frame takes none.
    pub(crate) static SET_VALUES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

thread_local! {
    /// How deep the thread is in a paint callback: no move of the model happens there.
    static PAINTING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Run `paint` as a paint callback: a move or a write of the model inside it is a fault
/// (`Note::dm` and `Note::program` assert it).
pub(super) fn painting<R>(paint: impl FnOnce() -> R) -> R {
    PAINTING.with(|depth| depth.set(depth.get() + 1));
    let result = paint();
    PAINTING.with(|depth| depth.set(depth.get() - 1));
    result
}

fn not_painting() {
    debug_assert_eq!(
        PAINTING.with(std::cell::Cell::get),
        0,
        "a paint callback moved the note's model"
    );
}

pub(super) struct Note {
    model: NoteModel,
    input: Entity<TextareaState>,
    /// Faint words in the text area while the whole note is empty.
    placeholder: SharedString,
    placeholder_shown: bool,
    /// The seat and the words' revision the text area holds: a different one is written, whether
    /// or not its text is equal (two equal list items keep no shared history or styles).
    seated: Option<(Seat, Revision)>,
    /// The text the decorations and section rules were made from.
    styled: SharedString,
    /// Where each section heading of the seat's text ends.
    rules: Rc<Vec<usize>>,
    /// The whole note, for the Reader: made again only when the words change.
    words: SharedString,
    /// The selection changed: the next layout brings the caret's line into view.
    reveal: bool,
    on_change: Option<OnChange>,
    /// The caller will hear of the DM's edit after this update (one call for several edits).
    change_pending: bool,
}

impl Note {
    pub(super) fn new(input: Entity<TextareaState>, placeholder: SharedString) -> Self {
        Self {
            model: NoteModel::new(""),
            input,
            placeholder,
            placeholder_shown: false,
            seated: None,
            styled: SharedString::default(),
            rules: Rc::default(),
            words: SharedString::default(),
            reveal: false,
            on_change: None,
            change_pending: false,
        }
    }

    /// The one read: the model as it is now.
    pub(super) fn read(&self) -> &NoteModel {
        &self.model
    }

    /// The words and the selection, from one revision of the model (at rest, the caret at 0).
    pub(super) fn now(&self) -> NoteRead {
        let selection = self.model.selection().unwrap_or_default();
        NoteRead {
            words: self.words.clone(),
            selection: selection.range(),
            reversed: selection.reversed(),
            revision: self.model.revision(),
            load: self.model.load(),
        }
    }

    pub(super) fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    pub(super) fn rules(&self) -> Rc<Vec<usize>> {
        self.rules.clone()
    }

    /// The text the styles were last made from (tests).
    #[cfg(test)]
    pub(super) fn styled(&self) -> &str {
        &self.styled
    }

    pub(super) fn words(&self) -> SharedString {
        self.words.clone()
    }

    pub(super) fn reveal(&self) -> bool {
        self.reveal
    }

    pub(super) fn revealed(&mut self) {
        self.reveal = false;
    }

    pub(super) fn set_on_change(&mut self, on_change: Option<OnChange>) {
        self.on_change = on_change;
    }

    /// Whether the input method has marked text in the text area (a composition).
    pub(super) fn composing(&self, window: &mut Window, cx: &mut Context<NoteState>) -> bool {
        self.input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    /// The text area changed (an edit, a caret move, its notify): the model takes it. Nothing
    /// while the input method has marked text: the end of the composition comes back here.
    pub(super) fn take(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        if !self.composing(window, cx) {
            self.dm(window, cx, |_, _, _| ());
        }
    }

    /// A move of the DM's (see the module). The seat settles before the move; a move that
    /// widens it leaves it wide for the text area's own key, and the take after that key
    /// settles it.
    pub(super) fn dm<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<NoteState>) -> R,
    ) -> R {
        not_painting();
        if self.composing(window, cx) {
            self.input
                .update(cx, |input, cx| input.unmark_text(window, cx));
        }
        let before = (self.model.revision(), self.model.selection());
        self.take_view(window, cx);
        self.model.settle();
        let result = act(&mut self.model, window, cx);
        self.after(before, true, window, cx);
        result
    }

    /// A write of the program's (see the module). The caller is not told of it: it made it.
    pub(super) fn program<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel) -> R,
    ) -> R {
        not_painting();
        let before = (self.model.revision(), self.model.selection());
        if self.composing(window, cx) {
            self.take_unmarked(window, cx);
        } else {
            self.take_view(window, cx);
        }
        self.model.settle();
        let result = act(&mut self.model);
        self.after(before, false, window, cx);
        result
    }

    /// After a move or a write: the Reader's copy follows the words, the caret comes into view,
    /// and the text area shows what the model holds.
    fn after(
        &mut self,
        (revision, selection): (Revision, Option<Selection>),
        dm: bool,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) {
        if self.model.revision() != revision && self.words.as_ref() != self.model.source() {
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
            if dm {
                self.changed(window, cx);
            }
        }
        if self.model.selection() != selection {
            self.reveal = true;
            cx.notify();
        }
        self.sync(window, cx);
    }

    /// The DM changed the words: the caller hears of it after this update, with the words and
    /// the selection of one read then (its handler may read the handle).
    fn changed(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        if self.change_pending || self.on_change.is_none() {
            return;
        }
        self.change_pending = true;
        let state = cx.entity();
        window.defer(cx, move |window, cx| {
            let (read, on_change) = state.update(cx, |state, _| {
                state.note.change_pending = false;
                (state.note.now(), state.note.on_change.clone())
            });
            if let Some(on_change) = on_change {
                on_change(&read, window, cx);
            }
        });
    }

    /// The text area's words and selection.
    fn view_of(&self, cx: &gpui::App) -> (SharedString, ViewSelection) {
        let input = self.input.read(cx);
        (
            input.value(),
            ViewSelection::of(input.selected_range(), input.is_selection_reversed()),
        )
    }

    /// The one path that reads the text area: its words and selection go to the model, which
    /// does nothing when they are what it holds. A changed text is the DM's edit.
    fn take_view(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        let (text, selection) = self.view_of(cx);
        self.take_text(&text, selection, window, cx);
    }

    fn take_text(
        &mut self,
        text: &str,
        selection: ViewSelection,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) {
        if self.model.take_view(text, selection) == Taken::Edited {
            // The text area holds the model's words now; their styles follow in `sync`.
            self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
            self.changed(window, cx);
        }
    }

    /// While the input method has marked text, a program write still wins; first the model
    /// takes what the text area holds around the marked letters (a change it has not taken).
    fn take_unmarked(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        let marked = self
            .input
            .update(cx, |input, cx| input.marked_text_range(window, cx));
        let (text, selection) = self.view_of(cx);
        let Some(marked) = marked else {
            return self.take_text(&text, selection, window, cx);
        };
        let bytes = |unit: usize| byte_of_unit(&text, unit);
        let (start, end) = (bytes(marked.start), bytes(marked.end));
        let around = format!("{}{}", &text[..start], &text[end..]);
        let place = |at: usize| {
            if at <= start {
                at
            } else if at >= end {
                at - (end - start)
            } else {
                start
            }
        };
        let range = selection.range();
        let selection =
            ViewSelection::of(place(range.start)..place(range.end), selection.reversed());
        self.take_text(&around, selection, window, cx);
    }

    /// The one path that writes the text area: what the model says it must show, written only
    /// where the text area differs. New words go in through `show_text`.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        let Some(view) = self.model.view() else {
            return;
        };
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
        let shown = SharedString::from(view.text.to_owned());
        let reseat = text.as_ref() != view.text || self.seated != key;
        let wanted = view.selection;
        if reseat {
            self.show_text(shown, window, cx);
            self.seated = key;
        } else if shown != self.styled {
            // The DM's typing changed the text area's words: their styles follow.
            self.restyle(shown, cx);
        }
        if reseat || selection != wanted {
            let (range, reversed) = (wanted.range(), wanted.reversed());
            self.input.update(cx, |input, cx| {
                input.set_selected_range_with_direction(range, reversed, cx);
            });
        }
    }

    /// The one function that sets the text area's words, and their styles with them. New words
    /// end the text area's own Undo history, so it never spans two seats.
    fn show_text(&mut self, text: SharedString, window: &mut Window, cx: &mut Context<NoteState>) {
        let words = text.clone();
        self.input
            .update(cx, |input, cx| input.set_value(words, window, cx));
        #[cfg(test)]
        SET_VALUES.with(|count| count.set(count.get() + 1));
        self.restyle(text, cx);
    }

    /// The decorations and section rules of `text`, set on the text area.
    fn restyle(&mut self, text: SharedString, cx: &mut Context<NoteState>) {
        let style = crate::gui::kit::markdown_source::style(&text);
        self.styled = text;
        self.rules = Rc::new(style.rules);
        self.input
            .update(cx, |input, cx| input.set_decorations(style.decorations, cx));
    }
}

/// The byte of `text` at UTF-16 unit `unit` (the text area's input method counts in units).
pub(super) fn byte_of_unit(text: &str, unit: usize) -> usize {
    let mut units = 0;
    text.char_indices()
        .find_map(|(byte, letter)| {
            let here = units >= unit;
            units += letter.len_utf16();
            here.then_some(byte)
        })
        .unwrap_or(text.len())
}
