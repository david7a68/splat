//! The one owner of a note's model and of the text area the open seat shows in. The model is
//! reachable only through three methods:
//!
//! - [`Note::dm`]: a move of the DM's (a key, a press, Undo). A composition ends first, its
//!   letters plain where they are; the text area's words and selection go to the model; the seat
//!   settles; then the move runs on the model; then the text area shows what the model holds.
//! - [`Note::hold`]: a drag's move while the left button is held: the selection runs, and the
//!   seat stays (`Mode::Holding`). No settle, so the hold goes on; the DM's next move ends it.
//! - [`Note::program`]: a write of the program's (words from the caller, a placed caret). A
//!   composition ends first, as at a move of the DM's; the text area's words go to the model;
//!   then the write runs.
//! - [`Note::read`]: the model, to read. A caller's words and selection come from it, never from
//!   the text area.
//!
//! So the model never lags the text area at a move or a write, and the text area is written only
//! after the model took what it held (`sync` can never overwrite words it has not seen). One
//! function sets the text area's words, and it sets their styles with them ([`Note::show_text`]).
//!
//! What the text area did that the model has not taken yet is one state (`Typing`), moved by one
//! function (`Note::typing`): the replacements its input reported, or a composition with the
//! place it began. The DM's edit is made from that state only: the range the input replaced and
//! the words in its place, never a comparison of the words before and after (which cannot tell
//! a typed letter over a selection from a deletion, and so cannot carry it to newer words).
//!
//! Each of the DM's edits the model hands over waits here ([`Note::take_edits`]) for the draft,
//! which owns the words: `NoteState::flush` sends it, in order, before anything else reads them.
use super::{Hit, NoteState};
use crate::gui::theme::Type;
use gpui::{AppContext as _, Context, Entity, EntityInputHandler as _, SharedString, Window};
use gpui_component::input::{InputEdit, InputEditsEvent, Rope, TextareaState};
use splat_content_ui::note_editor::history::{Edit, Joining};
use splat_content_ui::note_editor::{
    NoteByte, NoteModel, PartRule, Revision, Seat, Selection, Stamped, Taken, ViewSelection,
};
use std::ops::Range;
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
    debug_assert_eq!(PAINTING.get(), 0, "a paint callback moved the note’s model");
}

/// What the text area did that the model has not taken yet: the one state of the input
/// (`Note::typing` is its one function of moves). Whether a composition is open is the text
/// area's own (its marked text, `Note::composing`, which the pages read); this state keeps only
/// what the model needs to take it.
#[derive(Clone, Debug, PartialEq)]
enum Typing {
    /// The model holds the text area's words, or the words of the last report it took: each
    /// report is taken when it comes, with its own words (`Note::report`).
    Plain,
    /// A move of the DM's ended the composition (`Note::end_composition`) and the model took it
    /// from the text area, with these words: the input's report of that end comes after, and is
    /// that edit, already taken.
    Taken(SharedString),
    /// The input method holds marked text. The bytes of the seat's words it replaces, read when
    /// it began, in the words of the stamp: nothing of it is taken until it ends, and then the
    /// edit is those bytes with the words it ended with. Clearing the mark without words
    /// cancels that replacement (a sync meanwhile waits, `follow`).
    Composing(Stamped<Range<usize>>),
    /// A move of the DM's ended the composition (`Note::end_composition`); the take that follows
    /// makes it the DM's edit, and the input's report of it comes later (`Taken`).
    Ended(Stamped<Range<usize>>),
}

/// One move of the input's state (`Note::typing`).
enum TypingStep<'a> {
    /// The input reported replacements of its words, in order, each with the words it left
    /// (`InputEditsEvent`): each is taken with those words, never with the text area's words
    /// now, which may be later.
    Reported(&'a InputEditsEvent),
    /// The text area changed (its `Change` or its notify): whether the model may take it now. A
    /// composition that begins or goes on waits, and so does a change whose report has not come
    /// yet. Nothing is taken here: the take that follows is the DM's move (`Note::dm`).
    Notified,
    /// The model takes what the text area holds now (a move or a write starts from the words
    /// the DM sees).
    Take,
}

/// A moved caret needs to be in view. A visible caret stays on its line
/// when the heights of the blocks above it change on a mode switch.
#[derive(Clone, Copy)]
pub(super) enum Reveal {
    Nearest,
    Keep(gpui::Pixels),
}

pub(super) struct Note {
    model: NoteModel,
    /// What the text area did that the model has not taken yet (`Typing`).
    typing: Typing,
    input: Entity<TextareaState>,
    /// Faint words in the text area while the whole note is empty.
    placeholder: SharedString,
    placeholder_shown: bool,
    /// The seat and the words' revision the text area holds: a different one is written, whether
    /// or not its text is equal (two equal list items keep no shared history or styles).
    seated: Option<(Seat, Revision)>,
    /// The text the decorations and section rules were made from.
    styled: SharedString,
    pub(super) skip_spelling: Vec<Range<usize>>,
    pub(super) links: Vec<Range<usize>>,
    /// The face the text area wraps this prose in, from the same styles as its decorations.
    pub(super) prose: Type,
    /// Where each section heading of the seat's text ends.
    rules: Rc<Vec<usize>>,
    /// The whole note, for the Reader: made again only when the words change.
    words: SharedString,
    /// Where the next layout puts the caret's line.
    reveal: Option<Reveal>,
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
            typing: Typing::Plain,
            input,
            placeholder,
            placeholder_shown: false,
            seated: None,
            styled: SharedString::default(),
            skip_spelling: Vec::new(),
            links: Vec::new(),
            prose: Type::Prose,
            rules: Rc::default(),
            words: SharedString::default(),
            reveal: None,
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

    pub(super) fn reveal(&self) -> Option<Reveal> {
        self.reveal
    }

    pub(super) fn keep_at(&mut self, top: gpui::Pixels) {
        self.reveal.get_or_insert(Reveal::Keep(top));
    }

    pub(super) fn revealed(&mut self) {
        self.reveal = None;
    }

    pub(super) fn reveal_caret(&mut self, cx: &mut Context<NoteState>) {
        self.reveal = Some(Reveal::Nearest);
        cx.notify();
    }

    /// Whether the input method has marked text in the text area (a composition).
    pub(super) fn composing(&self, window: &mut Window, cx: &mut Context<NoteState>) -> bool {
        self.input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    /// The input reported replacements of its words (`InputEditsEvent`): the model takes each
    /// with the words it left (`Typing`), before the `Change` that follows.
    pub(super) fn reported(
        &mut self,
        event: &InputEditsEvent,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) {
        if self.typing(TypingStep::Reported(event), window, cx)
            && let Some((_, last)) = event.edits().last()
            && let (text, _) = self.view_of(cx)
            && *last == text.as_ref()
            && self
                .model
                .display()
                .is_some_and(|view| view.text != text.as_ref())
        {
            // Closing a span can hide marks just typed. A cell can escape a pipe.
            // Publish the new offsets before the next input uses them.
            self.sync(None, window, cx);
        }
    }

    /// The text area changed (an edit, a caret move, its notify): the model takes it. Nothing
    /// while the input method has marked text (its start is kept): the end of the composition
    /// comes back here. A change whose report has not come yet waits for it. During a hold, a
    /// text area that shows the hold's part (its own notify after `sync`) is no move, and the
    /// hold goes on.
    pub(super) fn take(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        if !self.typing(TypingStep::Notified, window, cx) {
            return;
        }
        if self.model.holding() {
            self.take_view(window, cx);
            if self.model.holding() {
                return;
            }
        }
        self.act(None, window, cx, |_, _, _| ());
    }

    /// A drag's move while the left button is held (`NoteModel::hold`): the model takes the
    /// text area first, then the move runs, with no settle, so a hold goes on and the seat
    /// stays; then the text area shows the hold's part in the seat. The caller is told at the
    /// hold's end (`dm`), not here.
    pub(super) fn hold<R>(
        &mut self,
        pointer: Option<Hit>,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel, Option<NoteByte>) -> R,
    ) -> R {
        not_painting();
        let before = (self.model.revision(), self.model.selection());
        self.take_view(window, cx);
        let head = pointer.and_then(|hit| self.model.carry(&hit.at));
        let result = act(&mut self.model, head);
        self.after(pointer, before, window, cx);
        result
    }

    /// A move of the DM's begins: a composition ends where it is, and the model takes the text
    /// area. Its edits go to the draft before the move acts (`NoteState::dm`).
    pub(super) fn end(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        not_painting();
        self.end_composition(window, cx);
        self.take_view(window, cx);
    }

    /// A move of the DM's (see the module), after the draft took what ended before it: `Sent`
    /// is made only by the one order of a move (`NoteState::dm`).
    pub(super) fn dm<R>(
        &mut self,
        _sent: super::order::Sent,
        pointer: Option<Hit>,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<NoteState>) -> R,
    ) -> R {
        self.act(pointer, window, cx, act)
    }

    /// The move itself. The seat settles before the move; a move that widens it leaves it wide
    /// for the text area's own key, and the take after that key settles it.
    fn act<R>(
        &mut self,
        pointer: Option<Hit>,
        window: &mut Window,
        cx: &mut Context<NoteState>,
        act: impl FnOnce(&mut NoteModel, &mut Window, &mut Context<NoteState>) -> R,
    ) -> R {
        not_painting();
        self.end_composition(window, cx);
        let before = (self.model.revision(), self.model.selection());
        self.take_view(window, cx);
        // A hold ends here: the DM made its selection with the pointer.
        let held = self.model.holding();
        self.model.settle();
        let result = act(&mut self.model, window, cx);
        // The DM's move moved the caret: same words, another selection, or a hold's own.
        let moved =
            self.model.revision() == before.0 && (held || self.model.selection() != before.1);
        self.after(pointer, before, window, cx);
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
        self.end_composition(window, cx);
        let before = (self.model.revision(), self.model.selection());
        self.take_view(window, cx);
        self.model.settle();
        let result = act(&mut self.model);
        self.after(None, before, window, cx);
        result
    }

    /// A paste uses the selection and the same seat rules as a write from the text area.
    /// It owns one history step, so neither the typing before it nor the typing after joins it.
    pub(super) fn paste(
        &mut self,
        words: &str,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) -> bool {
        let Some(edit) = self.program(window, cx, |model| Self::insert(model, words)) else {
            return false;
        };
        self.edited(edit);
        true
    }

    /// Pasted words and words passed on by another field use the same display and cell rules.
    pub(super) fn insert(model: &mut NoteModel, words: &str) -> Option<Edit> {
        let view = model.display()?;
        let range = view.selection.range();
        let end = range.start + words.len();
        let mut text = view.text.to_owned();
        text.replace_range(range.clone(), words);
        let taken = model.take_display(&text, ViewSelection::of(end..end, false), Some(range));
        let Taken::Edited(mut edit) = taken else {
            return None;
        };
        if let Edit::Replace { joining, .. } = &mut edit {
            *joining = Joining::Alone;
        }
        Some(edit)
    }

    /// The text area's words go to the model, and nothing more: no move, no write to the text
    /// area. A changed text is the DM's edit, which waits for the draft (`edits`). Nothing of a
    /// composition that goes on.
    pub(super) fn take_only(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        not_painting();
        self.take_view(window, cx);
    }

    /// The input method's marked letters become plain where they are (a move or a write of the
    /// program's comes): the composition ends, and the next take makes it the DM's edit.
    fn end_composition(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        if !self.composing(window, cx) {
            return;
        }
        // Where it began, if this is the first the owner hears of it.
        self.typing(TypingStep::Notified, window, cx);
        self.input
            .update(cx, |input, cx| input.unmark_text(window, cx));
        if let Typing::Composing(began) = &self.typing {
            self.typing = Typing::Ended(began.clone());
        }
    }

    /// After a move or a write: the Reader's copy follows the words, the caret comes into view,
    /// and the text area shows what the model holds.
    fn after(
        &mut self,
        pointer: Option<Hit>,
        (revision, selection): (Revision, Option<Selection>),
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) {
        if self.model.revision() != revision && self.words.as_ref() != self.model.source() {
            self.words = SharedString::from(self.model.source().to_owned());
            cx.notify();
        }
        if self.model.selection() != selection {
            self.reveal_caret(cx);
        }
        self.sync(pointer, window, cx);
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
    fn take_view(&mut self, window: &mut Window, cx: &mut Context<NoteState>) {
        self.typing(TypingStep::Take, window, cx);
    }

    /// The one function of the input's moves (`Typing`): every pair of state and step is named
    /// here. True when the model took the text area, or may take it (`Notified`); false: it
    /// waits, for a report or for a composition's end.
    fn typing(
        &mut self,
        step: TypingStep<'_>,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) -> bool {
        let marked = self
            .input
            .update(cx, |input, cx| input.marked_text_range(window, cx));
        let was = std::mem::replace(&mut self.typing, Typing::Plain);
        let (next, took) = match (was, step) {
            // A composition reports nothing until it ends, and its end's report is the edit its
            // start says (`Composing`, `Ended`).
            (state @ (Typing::Composing(_) | Typing::Ended(_)), TypingStep::Reported(_)) => {
                (state, false)
            }
            // The first report after a move ended a composition is that end, already taken.
            (Typing::Taken(taken), TypingStep::Reported(event)) => {
                let mut edits = event.edits().iter().peekable();
                if edits
                    .peek()
                    .is_some_and(|(_, words)| *words == taken.as_ref())
                {
                    edits.next();
                }
                for (edit, words) in edits {
                    self.report(edit, words, cx);
                }
                (Typing::Plain, true)
            }
            (Typing::Plain, TypingStep::Reported(event)) => {
                for (edit, words) in event.edits() {
                    self.report(edit, words, cx);
                }
                (Typing::Plain, true)
            }
            // The input method holds marked text: it goes on, or it begins here.
            (Typing::Composing(began), TypingStep::Notified | TypingStep::Take)
                if marked.is_some() =>
            {
                (Typing::Composing(began), false)
            }
            (Typing::Plain | Typing::Taken(_), TypingStep::Notified | TypingStep::Take)
                if let Some(marked) = marked =>
            {
                (Typing::Composing(self.began(marked, cx)), false)
            }
            // The composition ended: the take that follows makes it the DM's edit.
            (state @ (Typing::Composing(_) | Typing::Ended(_)), TypingStep::Notified) => {
                (state, true)
            }
            // The bytes it began over, with the words it left there; when a move ended it, its
            // report comes later and is this edit.
            (Typing::Composing(began), TypingStep::Take) => {
                self.take_composed(&began, window, cx);
                (Typing::Plain, true)
            }
            (Typing::Ended(began), TypingStep::Take) => {
                let next = match self.take_composed(&began, window, cx) {
                    Some(words) => Typing::Taken(words),
                    None => Typing::Plain,
                };
                (next, true)
            }
            // A change whose report has not come yet waits for it.
            (state @ (Typing::Plain | Typing::Taken(_)), TypingStep::Notified) => {
                let (text, _) = self.view_of(cx);
                let same = self
                    .model
                    .display()
                    .is_none_or(|view| view.text == text.as_ref());
                (state, same)
            }
            // The model takes the text area as it is: a caret move, or (words no report gave
            // yet) an edit of the whole seat.
            (state @ (Typing::Plain | Typing::Taken(_)), TypingStep::Take) => {
                let (text, selection) = self.view_of(cx);
                self.take_text(&text, selection, None, cx);
                (state, true)
            }
        };
        self.typing = next;
        took
    }

    /// One replacement the input reported, with the words it left (`words`): the model takes
    /// it on those words. The text area's selection goes with it when the text area still
    /// holds those words; else the caret after the replacement.
    fn report(&mut self, edit: &InputEdit, words: &Rope, cx: &mut Context<NoteState>) {
        let (start, old_end, new_end) = (edit.start_byte, edit.old_end_byte, edit.new_end_byte);
        if start == old_end && old_end == new_end {
            return;
        }
        let words = SharedString::from(words.to_string());
        let (text, selection) = self.view_of(cx);
        let selection = if text == words {
            selection
        } else {
            ViewSelection::of(new_end..new_end, false)
        };
        self.take_text(&words, selection, Some(start..old_end), cx);
    }

    /// A composition that ended: the model takes the text area's words as the DM's edit of the
    /// bytes it began over (`began`). The words it took, when they changed (the input reports
    /// that change after); `None` when the composition was cancelled or left the words as they were.
    fn take_composed(
        &mut self,
        began: &Stamped<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<NoteState>,
    ) -> Option<SharedString> {
        let (text, selection) = self.view_of(cx);
        let same = self
            .model
            .display()
            .is_none_or(|view| view.text == text.as_ref());
        let replaced = if same {
            None
        } else {
            self.model.read(began).cloned()
        };
        // The input method cleared the marked letters. Its view now lacks the selection
        // they covered. Restore it before any further take can read that as a deletion.
        if let Some(range) = &replaced
            && let Some(view) = self.model.display()
            && let Some(prefix) = view.text.get(..range.start)
            && let Some(suffix) = view.text.get(range.end..)
            && text.strip_prefix(prefix) == Some(suffix)
        {
            self.sync(None, window, cx);
            return None;
        }
        self.take_text(&text, selection, replaced, cx);
        (!same).then_some(text)
    }

    /// The bytes of the model's seat words a composition that just began replaces: from where
    /// its marked letters start, to where the words after them start in the model's words.
    /// The whole seat when the words around the marked letters are not the model's.
    fn began(&self, marked: Range<usize>, cx: &mut Context<NoteState>) -> Stamped<Range<usize>> {
        let (text, _) = self.view_of(cx);
        let old = self.model.display().map_or("", |view| view.text);
        let (start, end) = (
            byte_of_unit(&text, marked.start),
            byte_of_unit(&text, marked.end),
        );
        let after = text.len() - end;
        let around_kept = after <= old.len()
            && start <= old.len() - after
            && text.as_bytes()[..start] == old.as_bytes()[..start]
            && text.as_bytes()[end..] == old.as_bytes()[old.len() - after..];
        let range = if around_kept {
            start..old.len() - after
        } else {
            0..old.len()
        };
        self.model.stamp(range)
    }

    /// Words of the text area and a selection go to the model, `replaced` the bytes of the
    /// seat's words its input replaced (`Typing`).
    fn take_text(
        &mut self,
        text: &str,
        selection: ViewSelection,
        replaced: Option<Range<usize>>,
        cx: &mut Context<NoteState>,
    ) {
        if let Taken::Edited(edit) = self.model.take_display(text, selection, replaced) {
            // The text area holds the model's words now; their styles follow in `sync`.
            self.seated = self.model.seat().map(|seat| (seat, self.model.revision()));
            self.words = SharedString::from(self.model.source().to_owned());
            // Input already moved the selection before `after` takes its snapshot.
            self.reveal_caret(cx);
            self.edits.push(edit);
        }
    }

    /// The one path that writes the text area: what the model says it must show, written only
    /// where the text area differs. New words go in through `show_text`.
    fn sync(&mut self, pointer: Option<Hit>, window: &mut Window, cx: &mut Context<NoteState>) {
        let Some(view) = self.model.display() else {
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
        let reseat = text.as_ref() != view.text || self.seated != key;
        let wanted = view.selection;
        if reseat {
            self.show_text(SharedString::from(view.text.to_owned()), window, cx);
            self.seated = key;
        } else if text != self.styled {
            // The DM's typing changed the text area's words: their styles follow.
            self.restyle(text, cx);
        }
        // Two clicks can have the same byte on opposite sides of a wrap.
        // Only the head the pointer actually hit can inherit that side.
        let affinity = pointer.and_then(|hit| {
            let head = self.model.selection()?.head;
            (self.model.stamp(head) == hit.at).then_some(hit.line_end)
        });
        if reseat || selection != wanted || affinity.is_some() {
            let (range, reversed) = (wanted.range(), wanted.reversed());
            self.input.update(cx, |input, cx| {
                input.set_selected_range_with_affinity(
                    range,
                    reversed,
                    affinity.unwrap_or(false),
                    cx,
                );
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

    /// Style the open words in their Markdown context.
    fn restyle(&mut self, text: SharedString, cx: &mut Context<NoteState>) {
        use crate::gui::kit::markdown::LinkTarget;
        let (source, start) = self.model.style_source();
        let mut style = crate::gui::kit::markdown_source::style_from(source, start);
        // Cache only links the input can follow. The accent colour also
        // marks image captions and dice, which have no Ctrl+click action.
        self.links.clear();
        if source.contains(['[', '<']) {
            self.links.extend(
                crate::gui::kit::markdown_source::links(source)
                    .into_iter()
                    .filter(|(range, target)| {
                        range.start >= start
                            && matches!(target, LinkTarget::Note(_) | LinkTarget::Url(_))
                    })
                    .map(|(range, _)| range.start - start..range.end - start),
            );
        }
        if let Some(map) = self.model.projection() {
            let project = |range: &mut Range<usize>| {
                *range = map.shown(range.start)..map.shown(range.end);
                range.start < range.end
            };
            style
                .decorations
                .retain_mut(|decoration| project(&mut decoration.range));
            style.skip_spelling.retain_mut(project);
            self.links.retain_mut(project);
            for rule in &mut style.rules {
                *rule = map.shown(*rule);
            }
        }
        self.skip_spelling = style.skip_spelling;
        self.styled = text;
        self.prose = style.prose;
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
