//! The one owner of a note's model and of the text area the open seat shows in. The model is
//! reachable only through three methods:
//!
//! - [`Note::dm`]: a move of the DM's (a key, a press, Undo). A composition ends first, its
//!   letters plain where they are; the text area's words and selection go to the model; the seat
//!   settles; then the move runs on the model; then the text area shows what the model holds.
//! - [`Note::hold`]: a drag's move while the left button is held: the selection runs, and the
//!   seat stays (`Mode::Holding`). No settle, so the hold goes on; the DM's next move ends it.
//! - [`Note::program`]: a write of the program's (words from the caller, a placed caret). The text
//!   area's words go to the model first (while the input method has marked text, the words
//!   around it); then the write runs and wins over the marked text.
//! - [`Note::read`]: the model, to read. A caller's words and selection come from it, never from
//!   the text area.
//!
//! So the model never lags the text area at a move or a write, and the text area is written only
//! after the model took what it held (`sync` can never overwrite words it has not seen). One
//! function sets the text area's words, and it sets their styles with them ([`Note::show_text`]).
//!
//! Each of the DM's edits the model hands over waits here ([`Note::take_edits`]) for the draft,
//! which owns the words: `NoteState::flush` sends it, in order, before anything else reads them.
use super::NoteState;
use gpui::{AppContext as _, Context, Entity, EntityInputHandler as _, SharedString, Window};
use gpui_component::input::TextareaState;
use splat_content_ui::note_editor::history::Edit;
use splat_content_ui::note_editor::{
    NoteModel, PartRule, Revision, Seat, Selection, Taken, ViewSelection,
};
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
        "a paint callback moved the note’s model"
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
    /// The DM's edits the model handed over, oldest first, not yet sent to the draft.
    edits: Vec<Edit>,
    /// Told when a move of the DM's moved the caret (`NoteEditor::on_move`).
    pub(super) on_move: Option<super::OnMove>,
}

impl Note {
    /// `part`: the view shows the note's part, which this rule finds (`NoteModel::with_part`).
    pub(super) fn new(
        input: Entity<TextareaState>,
        placeholder: SharedString,
        part: Option<PartRule>,
    ) -> Self {
        let model = NoteModel::new("");
        Self {
            model: match part {
                Some(rule) => model.with_part(rule),
                None => model,
            },
            input,
            placeholder,
            placeholder_shown: false,
            seated: None,
            styled: SharedString::default(),
            rules: Rc::default(),
            words: SharedString::default(),
            reveal: false,
            edits: Vec::new(),
            on_move: None,
        }
    }

    /// The one read: the model as it is now.
    pub(super) fn read(&self) -> &NoteModel {
        &self.model
    }

    /// The DM's edits not yet sent to the draft, oldest first; they leave here.
    pub(super) fn take_edits(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.edits)
    }

    /// Whether an edit waits for the draft.
    pub(super) fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    /// An edit a move of the DM's made on the model (a task box): it waits for the draft.
    pub(super) fn edited(&mut self, edit: Edit) {
        self.edits.push(edit);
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

    /// Whether the input method has marked text in the text area (a composition).
    pub(super) fn composing(&self, window: &mut Window, cx: &mut Context<NoteState>) -> bool {
        self.input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    /// The text area changed (an edit, a caret move, its notify): the model takes it. Nothing
    /// while the input method has marked text: the end of the composition comes back here.
    /// During a hold, a text area that shows the hold's part (its own notify after `sync`) is
    /// no move, and the hold goes on.
    pub(super) fn take(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        if self.composing(window, cx) {
            return;
        }
        if self.model.holding() {
            self.take_view(cx);
            if self.model.holding() {
                return;
            }
        }
        self.dm(window, cx, |_, _, _| ());
    }

    /// A drag's move while the left button is held (`NoteModel::hold`): the model takes the
    /// text area first, then the move runs, with no settle, so a hold goes on and the seat
    /// stays; then the text area shows the hold's part in the seat. The caller is told at the
    /// hold's end (`dm`), not here.
    pub(super) fn hold<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel) -> R,
    ) -> R {
        not_painting();
        let before = (self.model.revision(), self.model.selection());
        self.take_view(cx);
        let result = act(&mut self.model);
        self.after(before, window, cx);
        result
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
        self.take_view(cx);
        // A hold ends here: the DM made its selection with the pointer.
        let held = self.model.holding();
        self.model.settle();
        let result = act(&mut self.model, window, cx);
        // The DM's move moved the caret: same words, another selection, or a hold's own.
        let moved = self.model.revision() == before.0
            && (held || self.model.selection() != before.1);
        self.after(before, window, cx);
        if moved && let Some(on_move) = self.on_move.clone() {
            on_move(window, cx);
        }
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
            self.take_view(cx);
        }
        self.model.settle();
        let result = act(&mut self.model);
        self.after(before, window, cx);
        result
    }

    /// The text area's words go to the model (while the input method has marked text, the
    /// words around it), and nothing more: no move, no write to the text area. A changed text
    /// is the DM's edit, which waits for the draft (`edits`).
    pub(super) fn take_only(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        not_painting();
        if self.composing(window, cx) {
            self.take_unmarked(window, cx);
        } else {
            self.take_view(cx);
        }
    }

    /// After a move or a write: the Reader's copy follows the words, the caret comes into view,
    /// and the text area shows what the model holds.
    fn after(
        &mut self,
        (revision, selection): (Revision, Option<Selection>),
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) {
        if self.model.revision() != revision && self.words.as_ref() != self.model.source() {
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
        }
        if self.model.selection() != selection {
            self.reveal = true;
            cx.notify();
        }
        self.sync(window, cx);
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
    /// does nothing when they are what it holds. A changed text is the DM's edit, which waits
    /// for the draft (`edits`).
    fn take_view(&mut self, cx: &mut Context<NoteState>) {
        let (text, selection) = self.view_of(cx);
        self.take_text(&text, selection, cx);
    }

    fn take_text(&mut self, text: &str, selection: ViewSelection, cx: &mut Context<NoteState>) {
        if let Taken::Edited(edit) = self.model.take_view(text, selection) {
            // The text area holds the model's words now; their styles follow in `sync`.
            self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
            self.edits.push(edit);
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
            return self.take_text(&text, selection, cx);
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
        self.take_text(&around, selection, cx);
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
