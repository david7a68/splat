//! Text fields and the field block (`design::field`, `labelled_field`, `TextDraft` editors).
//!
//! - `TextField`: one line of text. `TextEditor`: several lines that wrap (a note, a description).
//!   Both wrap gpui-component's input and keep a two-way sync with the caller's `String`: give the
//!   current value each frame with `value`, and take the DM's edits in `on_change`. When the
//!   program changes the value (a load, a reset), the field shows the new words; while the DM
//!   types, the field keeps the caret and the words.
//! - `field`: a sentence-case muted `Small` caption, the control, help and an error, then `L`
//!   before the next thing, so help never reads as the next field's.
//! - `help`: `Small` muted words that wrap at `READER_MEASURE`.
//!
//! The field's GPUI state (its input entity, caret, Undo) is kept under its id, so the id says
//! whose text the field edits: give each object's field its own id (`("note", note_id)`), never a
//! place in the layout.
use super::{button::element_name, target};
use crate::gui::theme::{
    Density, FOCUS_WIDTH, HAIRLINE_WIDTH, L, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt, XS,
    colors,
};
use gpui::Focusable as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Subscription, Window, div, prelude::*,
};
use gpui_component::input::{
    InlineToken, InlineTokenError, Input, InputContent, InputEvent, InputState, TextDecoration,
    Textarea, TextareaState,
};
use std::ops::Range;
use std::rc::Rc;

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// The kept state of one field: its input, the words it last agreed with the caller on, and the
/// caller's latest change handler.
pub struct FieldState<S: 'static> {
    pub input: Entity<S>,
    last: SharedString,
    on_change: Option<OnChange>,
    /// The caller's handler of focus leaving the field (`TextField::on_blur`).
    on_blur: Option<super::OnAct>,
    /// The words are Markdown source, styled where they are typed (`TextEditor::markdown_source`).
    markdown: bool,
    /// Where each section heading of the source ends (its rule goes under that line).
    rules: Rc<Vec<usize>>,
    /// The fold of `splat:` marks, shared with an `EditorHandle`, which reads and places the
    /// caret through it while the field itself may be busy (its own change event).
    folding: Rc<std::cell::RefCell<Folding>>,
    /// A link that Ctrl+press found under the pointer, followed if the release is a click there.
    /// The words changing, focus leaving and the pointer moving past `CLICK_SLOP` drop it.
    pressed: Option<(gpui::Point<gpui::Pixels>, super::markdown::LinkTarget)>,
    /// The field has taken the caller's words once (`follow`).
    shown: bool,
    _changes: Subscription,
    /// The caret and the focus move: a mark on the caret's line opens, the others fold.
    _moves: Subscription,
}

/// A field whose words can carry decorations and folded marks (a text editor's Markdown
/// source); a one-line field carries none.
trait Decorate {
    fn decorate(&mut self, decorations: Vec<TextDecoration>, cx: &mut Context<Self>)
    where
        Self: Sized;
    /// Fold the tokens of `content`: its text is the field's, and the history stays.
    fn fold(
        &mut self,
        content: InputContent,
        cx: &mut Context<Self>,
    ) -> Result<(), InlineTokenError>
    where
        Self: Sized;
}

impl Decorate for InputState {
    fn decorate(&mut self, _: Vec<TextDecoration>, _: &mut Context<Self>) {}
    fn fold(&mut self, _: InputContent, _: &mut Context<Self>) -> Result<(), InlineTokenError> {
        Ok(())
    }
}

impl Decorate for TextareaState {
    fn decorate(&mut self, decorations: Vec<TextDecoration>, cx: &mut Context<Self>) {
        self.set_decorations(decorations, cx);
    }
    fn fold(
        &mut self,
        content: InputContent,
        cx: &mut Context<Self>,
    ) -> Result<(), InlineTokenError> {
        self.set_tokens(content, cx)
    }
}

macro_rules! field_state {
    ($state:ty) => {
        impl FieldState<$state> {
            fn create(input: Entity<$state>, window: &mut Window, cx: &mut Context<Self>) -> Self {
                let changes = cx.subscribe_in(
                    &input,
                    window,
                    |this: &mut Self, input, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                            this.refold(window, cx);
                        }
                        if matches!(event, InputEvent::Blur) {
                            // A press belongs to the gesture: focus left (a dialog opened).
                            this.pressed = None;
                            if let Some(on_blur) = this.on_blur.clone() {
                                on_blur(window, cx);
                            }
                            return;
                        }
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        let now = input.read(cx).value();
                        if now == this.last {
                            return;
                        }
                        this.last = now.clone();
                        this.pressed = None;
                        this.restyle(&now, window, cx);
                        if let Some(on_change) = this.on_change.clone() {
                            on_change(&now, window, cx);
                        }
                    },
                );
                let moves = cx.observe_in(&input, window, |this: &mut Self, _, window, cx| {
                    this.refold(window, cx)
                });
                Self {
                    input,
                    last: SharedString::default(),
                    on_change: None,
                    on_blur: None,
                    markdown: false,
                    rules: Rc::default(),
                    folding: Rc::default(),
                    pressed: None,
                    shown: false,
                    _changes: changes,
                    _moves: moves,
                }
            }

            /// Style the words again, when they are Markdown source: once per change of them.
            fn restyle(&mut self, words: &str, window: &Window, cx: &mut Context<Self>) {
                if !self.markdown {
                    return;
                }
                let style = super::markdown_source::style(words);
                self.rules = Rc::new(style.rules);
                {
                    let mut folding = self.folding.borrow_mut();
                    folding.folds = style.folds;
                    folding.key = None;
                }
                self.input
                    .update(cx, |input, cx| input.decorate(style.decorations, cx));
                self.refold(window, cx);
            }

            /// Fold each `splat:` mark that holds no end of the selection: with the keyboard, the
            /// marks on the selection's lines stay open too (egui's layouter). The fold never moves
            /// a selection: when the input refuses the tokens (an extra caret Splat cannot see is
            /// in a mark), every mark stays open.
            ///
            /// Cost: while the selection's two ends stay on their lines, a compare; else a binary
            /// search for the open marks, and only a change of them rebuilds the tokens.
            fn refold(&mut self, window: &Window, cx: &mut Context<Self>) {
                let folding = self.folding.clone();
                let mut folding = folding.borrow_mut();
                if !self.markdown || (folding.folds.is_empty() && folding.key.is_some()) {
                    return;
                }
                let input = self.input.read(cx);
                // The input changed words the field has not heard of yet: their change event
                // folds them.
                if input.text().len() != self.last.len() {
                    return;
                }
                let focused = input.focus_handle(cx).is_focused(window);
                let selection = input.selected_range();
                if folding.key.as_ref().is_some_and(|key| {
                    key.focused == focused
                        && within(&key.start_line, selection.start)
                        && within(&key.end_line, selection.end)
                }) {
                    return;
                }
                let line = |at| super::markdown_source::caret_lines(&self.last, at..at);
                let (start_line, end_line) = (line(selection.start), line(selection.end));
                let folds = &folding.folds;
                let open: Vec<usize> = if focused {
                    super::markdown_source::open_marks(folds, &(start_line.start..end_line.end))
                        .collect()
                } else {
                    let mut held: Vec<usize> = [selection.start, selection.end]
                        .into_iter()
                        .filter_map(|at| mark_holding(folds, at))
                        .collect();
                    held.dedup();
                    held
                };
                let changed = folding.key.as_ref().is_none_or(|key| key.open != open);
                if changed {
                    let content = folded_content(&self.last, folds, &open);
                    let text = self.last.clone();
                    self.input.update(cx, |input, cx| {
                        if input.fold(content, cx).is_err() {
                            let _ = input.fold(InputContent::new(text), cx);
                        }
                    });
                }
                folding.key = Some(FoldKey {
                    focused,
                    start_line,
                    end_line,
                    open,
                });
            }

            /// Take the caller's value: words the program changed replace the field's.
            ///
            /// `own`: the change is the field's own edit (a command typed in it took its words
            /// out, words went in at its caret, the page added words to the open note), so the
            /// field's Undo history stays and Ctrl+Z goes back through the change. Any other
            /// change (a load, a reload, another object's words) ends the history, so another
            /// object's words never come back through Ctrl+Z. A field that has shown no words yet
            /// takes its first words with no history either way.
            fn follow(
                &mut self,
                value: &SharedString,
                on_change: Option<OnChange>,
                own: bool,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                self.on_change = on_change;
                if *value != self.last {
                    let keep = own && self.shown;
                    self.last = value.clone();
                    // A press belongs to the words it was made on.
                    self.pressed = None;
                    self.shown = true;
                    let value = value.clone();
                    self.input.update(cx, |input, cx| {
                        if keep {
                            input.replace_all(value.clone(), window, cx);
                        } else {
                            input.set_value(value.clone(), window, cx);
                        }
                    });
                    self.restyle(&value, window, cx);
                }
                self.shown = true;
            }
        }
    };
}

field_state!(InputState);
field_state!(TextareaState);

/// The fold of a Markdown source's `splat:` marks (`FieldState::folding`), shared with an
/// `EditorHandle`, which places the caret while the field may be busy (its own change event).
#[derive(Default)]
struct Folding {
    /// The marks, in order (`kit::markdown_source`).
    folds: Vec<Range<usize>>,
    /// What the input folds now; `None` after a change of the words or a placed caret.
    key: Option<FoldKey>,
}

/// The selection's lines a fold was made for, and the marks it left open.
struct FoldKey {
    /// The field had the keyboard.
    focused: bool,
    /// The bytes of the line that holds the selection's start, and of the line of its end.
    start_line: Range<usize>,
    end_line: Range<usize>,
    /// The indices of the open marks, in order.
    open: Vec<usize>,
}

/// Put the selection at the bytes `range` exactly: no mark is a token while it moves, so none
/// pulls the caret to its edge (a caret placed after a program write); then `refold` folds every
/// mark that holds no end of it.
fn place(
    folding: &std::cell::RefCell<Folding>,
    input: &Entity<TextareaState>,
    range: Range<usize>,
    cx: &mut App,
) {
    folding.borrow_mut().key = None;
    input.update(cx, |input, cx| {
        let text = input.value();
        let _ = input.set_tokens(InputContent::new(text), cx);
        input.set_selected_range(range, cx);
    });
}

/// Whether byte `at` is on the line `line` (its end included).
fn within(line: &Range<usize>, at: usize) -> bool {
    line.start <= at && at <= line.end
}

/// The mark of `folds` (by index) whose inside holds byte `at`, if any. A binary search.
fn mark_holding(folds: &[Range<usize>], at: usize) -> Option<usize> {
    let index = folds.partition_point(|fold| fold.end <= at);
    folds
        .get(index)
        .filter(|fold| fold.start < at)
        .map(|_| index)
}

/// The words with every mark but the `open` ones as a token. gpui-base has no batch
/// constructor: `InputContent::with_token` checks each token's edges from the start of the
/// words. A mark that cannot be a token (its edge splits a letter) leaves every mark open.
fn folded_content(text: &SharedString, folds: &[Range<usize>], open: &[usize]) -> InputContent {
    let mut content = InputContent::new(text.clone());
    for (index, range) in folds.iter().enumerate() {
        if open.binary_search(&index).is_ok() {
            continue;
        }
        count_fold_visit();
        let token = InlineToken::new(
            super::markdown_source::FOLD_TOKEN,
            text[range.clone()].to_owned(),
        )
        .with_label(super::markdown_source::FOLD_MARK);
        match content.with_token(range.clone(), token) {
            Ok(next) => content = next,
            Err(_) => return InputContent::new(text.clone()),
        }
    }
    content
}

#[cfg(test)]
thread_local! {
    /// The marks the fold visited (a test reads it: a caret move inside a line visits none).
    static FOLD_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn count_fold_visit() {
    #[cfg(test)]
    FOLD_VISITS.with(|visits| visits.set(visits.get() + 1));
}

/// One line of text.
///
/// ```ignore
/// kit::TextField::new(("campaign-name", campaign.id), &self.draft.name)
///     .placeholder("Campaign name")
///     .on_change(cx.listener(|root, words: &str, _, cx| root.draft.name = words.to_owned()))
/// ```
#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    value: SharedString,
    placeholder: SharedString,
    name: Option<SharedString>,
    masked: bool,
    disabled: bool,
    width: Option<gpui::Pixels>,
    on_change: Option<OnChange>,
    on_enter: Option<super::OnAct>,
    on_escape: Option<super::OnAct>,
    on_blur: Option<super::OnAct>,
    focus: Option<FocusAt>,
    text_type: Option<Type>,
    search: bool,
    tight: bool,
    trailing: Option<gpui::AnyElement>,
}

impl TextField {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            placeholder: SharedString::default(),
            name: None,
            masked: false,
            disabled: false,
            width: None,
            on_change: None,
            on_enter: None,
            on_escape: None,
            on_blur: None,
            focus: None,
            text_type: None,
            search: false,
            tight: false,
            trailing: None,
        }
    }

    /// A search field (egui's `search_box`): the magnifier in muted at its left, then the words.
    pub fn search(mut self) -> Self {
        self.search = true;
        self
    }

    /// Only the frame's own padding round the words, as egui's number fields had: a narrow
    /// field (an amount, dice, an initiative total) shows its whole placeholder and number.
    pub fn tight(mut self) -> Self {
        self.tight = true;
        self
    }

    /// A control inside the field's frame, after the words: an editable combo's chevron
    /// (egui's `Dropdown::editable_value` with its `combo_icon`).
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    /// Faint words while the field is empty. Set it once: the field keeps its first placeholder.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// The accessible name, when no `field` caption names it.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Dots in place of the words (a password, a sign-in cookie).
    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Shown, not editable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A fixed width (default: its parent's).
    pub fn width(mut self, width: gpui::Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// The DM's edit: the field's whole words after it. Fits `cx.listener(|root, words: &str, ..|)`.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Enter in the field (a form's Create).
    pub fn on_enter(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_enter = Some(Rc::new(handler));
        self
    }

    /// Escape in the field (an amount that ends unused, a picker's Cancel). The press stops here:
    /// the window's Escape (close a panel) does not also run.
    pub fn on_escape(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_escape = Some(Rc::new(handler));
        self
    }

    /// Focus left the field (a length that the event takes when the DM moves on).
    pub fn on_blur(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_blur = Some(Rc::new(handler));
        self
    }

    /// Take the keyboard in this frame, the caret after the words (a field that opens for
    /// typing). Give `true` for one frame; the caller keeps the request.
    pub fn focus(mut self, focus: bool) -> Self {
        if focus {
            self.focus = Some(FocusAt::End);
        }
        self
    }

    /// The words' type (`Body` by default): `Heading` for a name that heads its editor, with the
    /// field one `Scan` control high.
    pub fn text_type(mut self, ty: Type) -> Self {
        self.text_type = Some(ty);
        self
    }

    /// Take the keyboard in this frame with all the words selected, so typing replaces them (a
    /// rename that a press opened, `design::focus_and_select`). Give `true` for one frame.
    pub fn focus_selected(mut self, focus: bool) -> Self {
        if focus {
            self.focus = Some(FocusAt::All);
        }
        self
    }
}

/// Where a field that takes the keyboard puts its caret.
#[derive(Clone, Copy)]
enum FocusAt {
    /// After the words.
    End,
    /// Around all the words.
    All,
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (placeholder, masked) = (self.placeholder.clone(), self.masked);
        let state = window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked)
            });
            FieldState::<InputState>::create(input, window, cx)
        });
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let on_blur = self.on_blur.clone();
        state.update(cx, |state, cx| {
            state.on_blur = on_blur;
            state.follow(&value, on_change, false, window, cx)
        });
        let input = state.read(cx).input.clone();
        input.update(cx, |input, cx| input.set_disabled(self.disabled, cx));
        match self.focus {
            Some(FocusAt::End) => input.update(cx, |input, cx| input.focus(window, cx)),
            Some(FocusAt::All) => {
                input.update(cx, |input, cx| input.focus(window, cx));
                window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
            }
            None => {}
        }
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| self.placeholder.clone());
        let (ty, height) = match self.text_type {
            Some(ty) if ty != Type::Body => (ty, Density::Scan.control()),
            _ => (Type::Body, Density::Read.control()),
        };
        // gpui-component sets a smaller size of its own; the field's words and placeholder are
        // the field's type, as egui's were.
        let mut element = Input::new(&input)
            .appearance(false)
            .aria_label(name.clone())
            .disabled(self.disabled)
            .text_size(ty.size());
        if self.tight {
            element = element.px_0();
        }
        if self.masked {
            element = element.mask_toggle();
        }
        let enter = self.on_enter.clone();
        let mut frame = frame(focused, height)
            .ty(ty)
            .text_color(colors().text)
            .when(self.search, |frame| {
                frame.child(
                    div()
                        .flex_none()
                        .pl(S - XS)
                        .icon_font(ty)
                        .text_color(colors().muted)
                        .child(SharedString::new_static(crate::gui::icons::SEARCH)),
                )
            });
        frame = match self.trailing {
            Some(trailing) => frame
                .child(div().flex_1().min_w_0().child(element))
                .child(trailing),
            None => frame.child(element),
        };
        // For tests: the words' own room, inside the frame's padding and the input's (its default
        // `Medium` size), under `<name> words` (a narrow field's placeholder must fit it whole).
        #[cfg(test)]
        {
            let inset = XS
                + if self.tight {
                    gpui::px(0.0)
                } else {
                    gpui_component::Size::Medium.input_px()
                };
            frame = frame.relative().child(target(
                div().absolute().top_0().bottom_0().left(inset).right(inset),
                format!("{name} words"),
            ));
        }
        frame = match self.width {
            Some(width) => frame.w(width),
            None => frame.w_full(),
        };
        if let Some(enter) = enter {
            frame = frame.on_key_down(move |event, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                    enter(window, cx);
                }
            });
        }
        if let Some(escape) = self.on_escape.clone() {
            frame = frame.on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    escape(window, cx);
                    cx.stop_propagation();
                }
            });
        }
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// Several lines that wrap: a note, a description, a template.
#[derive(IntoElement)]
pub struct TextEditor {
    id: ElementId,
    value: SharedString,
    placeholder: SharedString,
    name: Option<SharedString>,
    rows: usize,
    mono: bool,
    fill: bool,
    on_change: Option<OnChange>,
    focus: bool,
    handle: Option<EditorHandle>,
    ty: Option<Type>,
    markdown: bool,
    read_only: bool,
    own_write: bool,
    links: Option<Links>,
}

/// What Ctrl+click on a link in a text editor does (`TextEditor::follow_links`).
#[derive(Clone)]
struct Links {
    /// The note being edited, for a link relative to it.
    from: Option<uuid::Uuid>,
    /// The caller's own way to open a note link; else the Reader's (Lookup opens it).
    on_note: Option<OnChange>,
}

/// A text editor's state that the caller keeps (`TextEditor::handle`), so the caller can read and
/// place the caret and insert words: a note the program writes into at the caret. Keep one per
/// thing it edits, and drop it when that thing goes away.
#[derive(Clone)]
pub struct EditorHandle(
    Entity<FieldState<TextareaState>>,
    Entity<TextareaState>,
    Rc<std::cell::RefCell<Folding>>,
);

impl EditorHandle {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        let state = cx.new(|cx| FieldState::<TextareaState>::create(input.clone(), window, cx));
        let folding = state.read(cx).folding.clone();
        Self(state, input, folding)
    }

    /// The caret, as a byte offset into the words. It can be read from the change handler. A
    /// folded mark never moves it: while the editor does not have the keyboard and its caret is
    /// in a mark, this is that byte, not where the input waits.
    pub fn caret(&self, cx: &App) -> usize {
        self.1.read(cx).cursor()
    }

    /// Put the caret at byte offset `at` (clipped to a character boundary), exactly: a folded
    /// mark there opens first.
    pub fn set_caret(&self, at: usize, cx: &mut App) {
        place(&self.2, &self.1, at..at, cx);
    }

    /// Select the bytes `range` (clipped to character boundaries): a value the DM types over.
    pub fn select(&self, range: std::ops::Range<usize>, cx: &mut App) {
        place(&self.2, &self.1, range, cx);
    }

    /// The selected bytes (empty at the caret), for a test of where a page put the caret.
    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> std::ops::Range<usize> {
        self.1.read(cx).selected_range()
    }

    /// The byte ranges folded to a mark now (`kit::markdown_source`), for a test.
    #[cfg(test)]
    pub fn folded(&self, cx: &App) -> Vec<Range<usize>> {
        self.1
            .read(cx)
            .tokens()
            .iter()
            .map(|span| span.range())
            .collect()
    }

    /// Where the character at byte `at` was last drawn, in window coordinates (its line's
    /// height, no width): a place to open a menu at (the note's `/` menu). `None` while that
    /// line is not drawn.
    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.1.read(cx).range_to_bounds(&(at..at))
    }

    /// Where the caret was last drawn, in window coordinates.
    pub fn caret_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.bounds_at(self.caret(cx), cx)
    }

    /// Whether it has the keyboard.
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.1.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Give it the keyboard, its caret drawn at once. (`window.focus` alone does not start
    /// gpui-base's caret, so a field the program focused showed none until a key or a press.)
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.1.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The words it shows now.
    pub fn words(&self, cx: &App) -> SharedString {
        self.1.read(cx).value()
    }

    /// Show `words` now, before the editor draws again, so a caret placed next lands in the new
    /// words. They are the field's own edit (a command's result, words put in at the caret, the
    /// page's words added to the open note): the DM's Undo history stays under them, and Ctrl+Z
    /// takes the change back. For words from elsewhere (a reload, another note), use
    /// `show_other_words`.
    pub fn show_words(&self, words: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        self.show(words.into(), true, window, cx);
    }

    /// Show words that did not come from the field's own edit (a reload of an outside edit, a
    /// discard): its Undo history ends there.
    pub fn show_other_words(
        &self,
        words: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.show(words.into(), false, window, cx);
    }

    fn show(&self, words: SharedString, own: bool, window: &mut Window, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            let on_change = state.on_change.clone();
            state.follow(&words, on_change, own, window, cx);
        });
    }
}

impl TextEditor {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            placeholder: SharedString::default(),
            name: None,
            rows: 4,
            mono: false,
            fill: false,
            on_change: None,
            focus: false,
            handle: None,
            ty: None,
            markdown: false,
            read_only: false,
            own_write: false,
            links: None,
        }
    }

    /// With Ctrl held (Cmd on a Mac), a click on a link in the words follows it (egui's
    /// `pressed_note_link`): a note link opens in Lookup, a web link in the browser. A link that
    /// names nothing in the campaign and a dice link do nothing (rolls are made in a reader). A
    /// plain press only places the caret. `from` is the note being edited.
    pub fn follow_links(mut self, from: Option<uuid::Uuid>) -> Self {
        let on_note = self.links.take().and_then(|links| links.on_note);
        self.links = Some(Links { from, on_note });
        self
    }

    /// As `follow_links`, with the caller's own way to open a note link (a session note opens an
    /// event in the Timeline). It gets the note the link names.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        let from = self.links.take().and_then(|links| links.from);
        self.links = Some(Links {
            from,
            on_note: Some(Rc::new(handler)),
        });
        self
    }

    /// The words can be read, selected and copied, but not changed (a built-in entry's source).
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// The value's change since the last frame, if any, is the field's own edit (the owner's
    /// own write into the words the DM may be typing: a recording's summary, a plan's link), so
    /// the DM's Undo history stays under it (`docs/design-system.md`, text fields). Without it a
    /// changed value ends the history.
    pub fn own_write(mut self, own: bool) -> Self {
        self.own_write = own;
        self
    }

    /// The words are Markdown source (a note): styled where they are typed, as the Reader sets
    /// them, with a rule under each section heading (`kit::markdown_source`). Every character
    /// stays, markup included. Its words are `Prose` (the body serif at reading size, with
    /// italics) unless `text_type` says otherwise.
    pub fn markdown_source(mut self) -> Self {
        self.markdown = true;
        self
    }

    /// Use the caller's state (`EditorHandle`) in place of one kept under the id.
    pub fn handle(mut self, handle: &EditorHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// The words' type (default `Body`; `Mono` with `mono`; `Prose` with `markdown_source`).
    pub fn text_type(mut self, ty: Type) -> Self {
        self.ty = Some(ty);
        self
    }

    /// Take the keyboard in this frame. Give it once, not every frame.
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Its height in rows when it does not fill its parent (default 4).
    pub fn rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }

    /// Source text in `Type::Mono` (a Markdown source, a template).
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// As tall as its parent (a document editor).
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TextEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (placeholder, rows) = (self.placeholder.clone(), self.rows);
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(placeholder)
                        .rows(rows)
                });
                FieldState::<TextareaState>::create(input, window, cx)
            }),
        };
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let markdown = self.markdown;
        let own_write = self.own_write;
        state.update(cx, |state, cx| {
            if markdown && !state.markdown {
                state.markdown = true;
                let words = state.input.read(cx).value();
                state.restyle(&words, window, cx);
            }
            state.follow(&value, on_change, own_write, window, cx)
        });
        let input = state.read(cx).input.clone();
        if self.focus {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let ty = self.ty.unwrap_or(if self.mono {
            Type::Mono
        } else if self.markdown {
            Type::Prose
        } else {
            Type::Body
        });
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| self.placeholder.clone());
        let mut frame = frame(focused, ty.line() * self.rows as f32)
            .ty(ty)
            .text_color(colors().text)
            .items_start()
            .w_full()
            .child({
                // The text area fills the frame's rows, so a press anywhere in the frame puts
                // the caret in it (a frame of no fixed height gives `h_full` nothing to fill).
                let area = Textarea::new(&input)
                    .when(self.markdown, |area| {
                        area.token(|token, _, _| fold_mark(token.line_height()))
                    })
                    .appearance(false)
                    .readonly(self.read_only)
                    .aria_label(name.clone())
                    .h_full()
                    .when(!self.fill, |area| {
                        area.min_h(ty.line() * self.rows as f32 - FOCUS_WIDTH * 2.0)
                    });
                // gpui-component sets its own small size and line; the editor's type replaces
                // them always, as egui's editors drew in their type.
                area.text_size(ty.size())
                    .line_height(ty.line())
                    .font_family(ty.family())
            });
        if self.fill {
            frame = frame.h_full();
        }
        if let Some(links) = self.links.clone() {
            // egui's `pressed_note_link`: a completed click with Ctrl (Cmd) held. The press finds
            // the link before the caret's move can open a mark and move the words; the release
            // follows it only where it was pressed, with no selection made (not the end of a drag).
            let (down, up) = (state.clone(), state.clone());
            let (down_input, up_input) = (input.clone(), input.clone());
            frame = frame
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    let link = event
                        .modifiers
                        .secondary(cx)
                        .then(|| link_at_point(&down_input, event.position, window, cx))
                        .flatten();
                    down.update(cx, |state, _| {
                        state.pressed = link.map(|target| (event.position, target));
                    });
                })
                .on_mouse_move({
                    let state = state.clone();
                    move |event, _, cx| {
                        let far = state.read(cx).pressed.as_ref().is_some_and(|(at, _)| {
                            (event.position.x - at.x)
                                .abs()
                                .max((event.position.y - at.y).abs())
                                > CLICK_SLOP
                        });
                        if far {
                            state.update(cx, |state, _| state.pressed = None);
                        }
                    }
                })
                .on_mouse_up(gpui::MouseButton::Left, move |event, window, cx| {
                    let Some((at, target)) = up.update(cx, |state, _| state.pressed.take()) else {
                        return;
                    };
                    let moved = (event.position.x - at.x)
                        .abs()
                        .max((event.position.y - at.y).abs());
                    if !event.modifiers.secondary(cx)
                        || moved > CLICK_SLOP
                        || !up_input.read(cx).selected_range().is_empty()
                    {
                        return;
                    }
                    follow_link(target, &links, window, cx);
                });
        }
        if self.markdown {
            frame = frame
                .relative()
                .child(section_rules(input, state.read(cx).rules.clone()));
        }
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// A folded `splat:` mark: a faint `⋯` in the icon face, `XS` of room round it, on its line.
fn fold_mark(line: gpui::Pixels) -> impl IntoElement {
    div()
        .h(line)
        .flex()
        .items_center()
        .px(XS / 2.0)
        .child(super::text::icon(
            super::markdown_source::FOLD_MARK,
            Type::Body,
            colors().faint,
        ))
}

/// How far a press may move and still be a click on a link.
const CLICK_SLOP: gpui::Pixels = gpui::px(3.0);

/// The link whose characters are under the pointer at `position`, if any.
fn link_at_point(
    input: &Entity<TextareaState>,
    position: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<super::markdown::LinkTarget> {
    use gpui::EntityInputHandler as _;
    let at = input.update(cx, |input, cx| {
        input.character_index_for_point(position, window, cx)
    })?;
    let words = input.read(cx).value();
    // The index is in UTF-16 units; the links are in bytes.
    let mut units = 0;
    let byte = words.char_indices().find_map(|(byte, letter)| {
        let here = units >= at;
        units += letter.len_utf16();
        here.then_some(byte)
    })?;
    super::markdown_source::link_at(&words, byte)
}

/// Follow a link clicked in the words, as egui's editor did: a note link opens (the caller's
/// way, else in Lookup), a web link opens the browser. A link that names nothing, a dice link and
/// anything else do nothing: the source is not where rolls are made, and a roll there would land
/// in another reader's result.
fn follow_link(
    target: super::markdown::LinkTarget,
    links: &Links,
    window: &mut Window,
    cx: &mut App,
) {
    use super::markdown::LinkTarget;
    match target {
        LinkTarget::Url(url) => cx.open_url(&url),
        LinkTarget::Note(note) => {
            let ctx = cx
                .try_global::<super::markdown::Host>()
                .map(|host| host.0.clone());
            let index = ctx
                .as_ref()
                .and_then(|ctx| ctx.get(crate::requests::LINK_INDEX));
            if index.is_some_and(|index| {
                matches!(
                    index.resolve_link(&note, links.from),
                    crate::world::Go::Missing(_)
                )
            }) {
                return;
            }
            match &links.on_note {
                Some(on_note) => on_note(&note, window, cx),
                None => {
                    if let Some(ctx) = &ctx {
                        crate::markdown_view::send_note_link(ctx, note, links.from);
                    }
                }
            }
            window.refresh();
        }
        LinkTarget::Missing | LinkTarget::Lookup(_) | LinkTarget::Roll(_) => {}
    }
}

/// The rule under each section heading of a Markdown source, as the Reader draws it: a hairline
/// in the rule colour `RULE_GAP` under the heading's last line, across the text. Only headings in
/// view have a place (`range_to_bounds`), so a frame paints only those.
fn section_rules(input: Entity<TextareaState>, rules: Rc<Vec<usize>>) -> impl IntoElement {
    /// The gap between a heading's line and its rule in Markdown source.
    const RULE_GAP: gpui::Pixels = gpui::px(3.0);
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let input = input.read(cx);
            let Some(text) = input.text_bounds() else {
                return;
            };
            let color = colors().rule;
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for end in rules.iter() {
                    let Some(line) = input.range_to_bounds(&(*end..*end)) else {
                        continue;
                    };
                    let y = line.bottom() + RULE_GAP;
                    if y < bounds.top() || y > bounds.bottom() {
                        continue;
                    }
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(
                            gpui::point(text.left(), y),
                            gpui::size(text.size.width, HAIRLINE_WIDTH),
                        ),
                        color,
                    ));
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The well and edge every input shows: the well colour, a 3:1 field edge, and the focus colour
/// at 2 px while it has the keyboard.
fn frame(focused: bool, height: gpui::Pixels) -> Div {
    let c = colors();
    div()
        .flex()
        .items_center()
        .min_h(height)
        .px(XS)
        .rounded(RADIUS_CONTROL)
        .bg(c.well)
        .border(if focused { FOCUS_WIDTH } else { HAIRLINE_WIDTH })
        .border_color(if focused { c.focus } else { c.field_border })
}

/// A form field: its caption, its control, its help and its error, then `L`.
pub fn field(
    caption: impl Into<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    let c = colors();
    div()
        .flex()
        .flex_col()
        .gap(XS)
        .pb(L)
        .child(super::text::text(Type::Small, c.muted, caption))
        .child(control)
        .when_some(help, |block, words| block.child(self::help(words)))
        .when_some(error, |block, words| {
            block.child(super::outcome::Message::new(super::outcome::Tone::Error, words).small())
        })
}

/// Help under a field or a section: `Small` muted words that wrap at `READER_MEASURE`.
pub fn help(words: impl Into<SharedString>) -> Div {
    super::text::text(Type::Small, colors().muted, words).max_w(READER_MEASURE)
}

#[cfg(test)]
mod tests {
    use super::{EditorHandle, FOLD_VISITS, TextEditor};
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use gpui::{IntoElement, Modifiers, point, px};
    use std::cell::RefCell;
    use std::rc::Rc;

    const MARK: &str = "<!-- splat:check journey=j-1 at=12 sum=9f3a -->";

    /// A Markdown editor shown in place of the page: its handle, and the words its `on_change`
    /// last gave (the caller's model).
    struct Shown {
        handle: EditorHandle,
        model: Rc<RefCell<String>>,
    }

    /// Show a Markdown editor of `words` in place of the page, with `links` on. With `focus`, the
    /// program gives it the keyboard in the frame that makes it (a page that opens a note for
    /// typing).
    fn show(shell: &mut Shell, words: &str, links: bool, focus: bool) -> Shown {
        let kept: Rc<RefCell<Option<EditorHandle>>> = Rc::default();
        let draw_kept = kept.clone();
        let model = Rc::new(RefCell::new(words.to_owned()));
        let draw_model = model.clone();
        shell.update(move |root, _, cx| {
            let (kept, words) = (draw_kept.clone(), draw_model.clone());
            root.pages.reader.preview = Some(Rc::new(move |_, window, cx| {
                let fresh = kept.borrow().is_none();
                let handle = kept
                    .borrow_mut()
                    .get_or_insert_with(|| EditorHandle::new("", window, cx))
                    .clone();
                if focus && fresh {
                    handle.focus(window, cx);
                }
                let typed = words.clone();
                let editor = TextEditor::new("source-editor", words.borrow().clone())
                    .on_change(move |now: &str, _, _| *typed.borrow_mut() = now.to_owned())
                    .handle(&handle)
                    .name("Source editor")
                    .markdown_source()
                    .rows(8);
                if links {
                    editor.follow_links(None)
                } else {
                    editor
                }
                .into_any_element()
            }));
            cx.notify();
        });
        let handle = kept.borrow().clone().expect("the editor's handle");
        Shown { handle, model }
    }

    impl Shown {
        /// The folded marks, the input's words, the caret callers read and the selection.
        fn read(
            &self,
            shell: &mut Shell,
        ) -> (
            Vec<std::ops::Range<usize>>,
            String,
            usize,
            std::ops::Range<usize>,
        ) {
            let handle = self.handle.clone();
            shell.update(move |_, _, cx| {
                (
                    handle.folded(cx),
                    handle.words(cx).to_string(),
                    handle.caret(cx),
                    handle.selection(cx),
                )
            })
        }

        fn words(&self, shell: &mut Shell) -> String {
            self.read(shell).1
        }

        fn folded(&self, shell: &mut Shell) -> Vec<std::ops::Range<usize>> {
            self.read(shell).0
        }

        fn set_caret(&self, shell: &mut Shell, at: usize) {
            let handle = self.handle.clone();
            shell.update(move |_, _, cx| handle.set_caret(at, cx));
        }

        fn select(&self, shell: &mut Shell, range: std::ops::Range<usize>) {
            let handle = self.handle.clone();
            shell.update(move |_, _, cx| handle.select(range, cx));
        }

        fn focus(&self, shell: &mut Shell) {
            let handle = self.handle.clone();
            shell.update(move |_, window, cx| handle.focus(window, cx));
        }

        /// The field's own write (`show_words`), as a page's write into the note.
        fn write(&self, shell: &mut Shell, words: &str) {
            let (handle, model, words) =
                (self.handle.clone(), self.model.clone(), words.to_owned());
            shell.update(move |_, window, cx| {
                *model.borrow_mut() = words.clone();
                handle.show_words(words, window, cx);
            });
        }

        /// The words, the caller's model and the editor agree.
        fn agree(&self, shell: &mut Shell, words: &str, what: &str) {
            assert_eq!(self.words(shell), words, "{what}: the input's words");
            assert_eq!(
                *self.model.borrow(),
                words,
                "{what}: the words on_change gave"
            );
        }
    }

    fn blur(shell: &mut Shell) {
        shell.update(|_, window, cx| window.blur(cx));
    }

    /// A `splat:` mark folds while the caret is off its line and opens on it, as egui's did, and
    /// a mark that holds an end of the selection stays open with or without the keyboard: the
    /// fold never moves a selection. It never changes the words, what `on_change` gives, the
    /// caret callers read or the Undo history: around a blur in a mark, a program write and a
    /// caret placed in a mark, a selection across a mark (collapsed, then deleted), a delete next
    /// to a mark, a paste of a mark and a reload of shorter Unicode words. The focused editor
    /// draws its caret in a capture.
    #[test]
    fn a_splat_mark_folds_off_the_carets_line_and_the_caret_shows() {
        let mut shell = Shell::new("gpui-source-fold", Seed::Campaign);
        let other = MARK.replace("j-1", "j-2");
        let text = format!("\nThe road east.\n{MARK}\nWolves at dusk.\n{other}\n");
        let editor = show(&mut shell, &text, false, true);
        let start = text.find(MARK).unwrap();
        let mark = start..start + MARK.len();
        let second = text.find(&other).unwrap();
        let mark2 = second..second + other.len();
        let both = vec![mark.clone(), mark2.clone()];
        // The caret is drawn in an editor the program gave the keyboard as it made it: the window
        // has the keyboard, and the caret does not blink (`docs/design-system.md`, Motion). Half
        // a second on, a blinking caret would be in its hidden half. On the empty first line only
        // the caret differs from the well beside it.
        shell.wait(std::time::Duration::from_millis(500));
        let caret = {
            let handle = editor.handle.clone();
            shell.update(move |_, _, cx| handle.caret_bounds(cx))
        }
        .expect("the caret's place");
        let image = shell.screenshot();
        let at = |x: f32, y: f32| *image.get_pixel(x as u32, y as u32);
        let (x, y) = (f32::from(caret.left()), f32::from(caret.center().y));
        let well = at(x + 20.0, y);
        assert!(
            (-1..=1).any(|dx| at(x + dx as f32, y) != well),
            "a caret is drawn at {caret:?}"
        );
        assert_eq!(editor.folded(&mut shell), both, "off their lines");
        // Down onto the mark's line: it opens, letter by letter.
        shell.press("down down");
        assert_eq!(
            editor.folded(&mut shell),
            vec![mark2.clone()],
            "on its line it opens"
        );
        shell.press("down");
        assert_eq!(editor.folded(&mut shell), both, "and folds after");
        // Words typed elsewhere keep the mark whole, and it stays folded.
        shell.type_text("Grey ");
        let text = format!("\nThe road east.\n{MARK}\nGrey Wolves at dusk.\n{other}\n");
        let mark2 = mark2.start + 5..mark2.end + 5;
        let both = vec![mark.clone(), mark2.clone()];
        editor.agree(&mut shell, &text, "typing");
        assert_eq!(editor.folded(&mut shell), both);
        shell.capture("gpui-source-fold__01-caret-off-the-mark__1200x800");

        // A backward selection inside the open mark, then a blur: the mark that holds the
        // selection stays open and the other folds; the selection, its direction and the caret do
        // not move; typing after the keyboard comes back replaces exactly that selection.
        let inside = start + 24;
        editor.set_caret(&mut shell, inside + 2);
        shell.press("shift-left shift-left");
        let backward = inside..inside + 2;
        assert_eq!(
            editor.read(&mut shell).2,
            inside,
            "the caret is the selection's start"
        );
        blur(&mut shell);
        let (folded, words, caret, selection) = editor.read(&mut shell);
        assert_eq!(
            folded,
            vec![mark2.clone()],
            "the held mark stays open, the other folds"
        );
        assert_eq!(words, text, "the fold keeps every byte");
        assert_eq!(
            (caret, selection),
            (inside, backward.clone()),
            "nothing moved"
        );
        editor.focus(&mut shell);
        assert_eq!(editor.read(&mut shell).2, inside, "the direction stays");
        shell.type_text("Q");
        let typed = format!("{}Q{}", &text[..inside], &text[inside + 2..]);
        editor.agree(&mut shell, &typed, "typing over the kept selection");
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo gave the two letters back");

        // A program write while the editor lacks the keyboard, then a caret placed in a mark (the
        // Notes panel puts a letter at its saved caret): the caret lands on that byte and its
        // mark stays open; the next letter goes there; Undo takes back the letter, then the write.
        blur(&mut shell);
        let written = format!("{text}Ash.\n");
        editor.write(&mut shell, &written);
        editor.agree(&mut shell, &written, "a program write");
        assert_eq!(editor.folded(&mut shell), both);
        editor.set_caret(&mut shell, inside);
        assert_eq!(editor.read(&mut shell).2, inside, "placed exactly");
        assert_eq!(
            editor.folded(&mut shell),
            vec![mark2.clone()],
            "its mark opens"
        );
        let part = start + 4..start + 9;
        editor.select(&mut shell, part.clone());
        assert_eq!(
            editor.read(&mut shell).3,
            part,
            "a partial selection in a mark stays partial"
        );
        editor.set_caret(&mut shell, inside);
        editor.focus(&mut shell);
        assert_eq!(
            editor.read(&mut shell).2,
            inside,
            "still exact with the keyboard"
        );
        shell.type_text("Q");
        let typed = format!("{}Q{}", &written[..inside], &written[inside..]);
        editor.agree(&mut shell, &typed, "a letter at the placed caret");
        assert_eq!(editor.read(&mut shell).2, inside + 1);
        shell.press("secondary-z");
        editor.agree(&mut shell, &written, "Undo took the letter");
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo took the write");

        // A selection across the mark's line opens it; collapsed to its end (another line), the
        // mark folds again; selected again and deleted, the words lose exactly those bytes.
        let line_start = text.find("The road").unwrap() + 4;
        let after = text.find("Grey").unwrap() + 2;
        editor.select(&mut shell, line_start..after);
        assert_eq!(
            editor.folded(&mut shell),
            vec![mark2.clone()],
            "the selected lines' mark is open"
        );
        shell.press("right");
        assert_eq!(
            editor.read(&mut shell).3,
            after..after,
            "collapsed to its end"
        );
        assert_eq!(
            editor.folded(&mut shell),
            both,
            "the mark off the caret's line folds again"
        );
        editor.select(&mut shell, line_start..after);
        shell.press("backspace");
        let cut = format!("{}{}", &text[..line_start], &text[after..]);
        editor.agree(&mut shell, &cut, "a selection across a mark, deleted");
        assert_eq!(editor.read(&mut shell).2, line_start);
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo gave the mark back");

        // A delete next to the mark: Backspace at the start of the next line joins the lines.
        editor.set_caret(&mut shell, mark.end + 1);
        shell.press("backspace");
        let joined = format!("{}{}", &text[..mark.end], &text[mark.end + 1..]);
        editor.agree(&mut shell, &joined, "a delete next to a mark");
        assert_eq!(editor.read(&mut shell).2, mark.end);
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo split them again");

        // A paste of a mark on the first line: it stays whole, and folds once the caret leaves.
        editor.set_caret(&mut shell, 0);
        shell.insert_text(MARK);
        let pasted = format!("{MARK}{text}");
        editor.agree(&mut shell, &pasted, "a pasted mark");
        assert_eq!(editor.read(&mut shell).2, MARK.len());
        shell.press("down");
        let n = MARK.len();
        assert_eq!(
            editor.folded(&mut shell),
            vec![
                0..n,
                mark.start + n..mark.end + n,
                mark2.start + n..mark2.end + n
            ],
            "the pasted mark folds off its line"
        );
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo took the paste");

        // Shorter Unicode words from elsewhere (a reload): the caret is in the new words, on a
        // letter's edge, and their mark folds off its line.
        let reload = format!("Ünïcödé\n{MARK}\n");
        let (handle, model, words) = (editor.handle.clone(), editor.model.clone(), reload.clone());
        shell.update(move |_, window, cx| {
            *model.borrow_mut() = words.clone();
            handle.show_other_words(words, window, cx);
        });
        editor.agree(&mut shell, &reload, "a reload");
        let (folded, _, caret, _) = editor.read(&mut shell);
        assert!(
            caret <= reload.len() && reload.is_char_boundary(caret),
            "caret {caret}"
        );
        let at = reload.find(MARK).unwrap();
        assert_eq!(folded, vec![at..at + MARK.len()]);
    }

    /// Splat's own fold work does not grow with the note on a caret move inside a line, on a
    /// repaint or on a move between lines with no mark: it visits no mark then. (gpui-base checks
    /// every token on each layout itself: `fold_frame_cost_report` measures that.)
    #[test]
    fn a_caret_move_in_a_line_visits_no_mark() {
        let mut shell = Shell::new("gpui-source-fold-cost", Seed::Campaign);
        let text = marked_note(200);
        let editor = show(&mut shell, &text, false, true);
        assert_eq!(editor.folded(&mut shell).len(), 200, "all folded");
        let visits = || FOLD_VISITS.with(|visits| visits.get());
        let before = visits();
        shell.press("right right right");
        assert_eq!(visits() - before, 0, "moves inside a line");
        shell.update(|_, _, cx| cx.refresh_windows());
        assert_eq!(visits() - before, 0, "Splat's fold on a repaint");
        shell.press("down");
        assert_eq!(visits() - before, 0, "a move to a line with no mark");
        shell.press("down");
        assert_eq!(
            visits() - before,
            199,
            "onto a mark's line: the others fold once"
        );
    }

    /// Two plain lines, then `marks` lines of one mark each.
    fn marked_note(marks: usize) -> String {
        let mut text = String::from("Words on the first line.\nWords on the second line.\n");
        for _ in 0..marks {
            text.push_str(MARK);
            text.push('\n');
        }
        text
    }

    /// The time of an unchanged frame with 1 and with 200 folded marks below the view: gpui-base
    /// checks every token's width on each layout (`measure_tokens`), a known limit
    /// (`docs/design-system.md`, Editor). Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "a timing report, not a check"]
    fn fold_frame_cost_report() {
        let mut costs = Vec::new();
        for marks in [1, 200] {
            let mut shell = Shell::new("gpui-source-fold-time", Seed::Campaign);
            show(&mut shell, &marked_note(marks), false, true);
            costs.push((marks, shell.frame_cost(200)));
        }
        println!("fold frame cost: {costs:?}");
    }

    /// A click with Ctrl (Cmd on a Mac) on a link in the words follows it, as egui's editor did; a
    /// plain click only places the caret; a link that names nothing does nothing; a drag that
    /// ends on a link selects and follows nothing; a dice link does not roll (the source is not
    /// where rolls are made, and its roll would land in another reader's result).
    #[test]
    fn ctrl_click_on_a_link_in_the_editor_follows_it() {
        let mut shell = Shell::new("gpui-source-links", Seed::World);
        for _ in 0..300 {
            if shell.read(|root| root.app.lookup.index().is_some()) {
                break;
            }
            shell.wait(std::time::Duration::from_millis(100));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let dice = crate::content::dice_text::RollLink::d20(
            crate::content::dice_text::D20::Check,
            6,
            "Strength",
        );
        let text = format!(
            "Ride to [[Verori|The home country]] or [[Nowhere at all]]. Lift: {}\n",
            dice.markdown("+6")
        );
        let editor = show(&mut shell, &text, true, false);
        shell.click("Source editor");
        let place = |shell: &mut Shell, words: &str| {
            let (handle, at) = (editor.handle.clone(), text.find(words).unwrap() + 2);
            let bounds = shell
                .update(move |_, _, cx| handle.bounds_at(at, cx))
                .expect("the words are drawn");
            point(bounds.left() + px(1.0), bounds.center().y)
        };
        let key = shell.update(|_, _, cx| Modifiers::secondary_key(cx));
        let open = |shell: &mut Shell| shell.read(|root| root.app.lookup.open);
        let home = place(&mut shell, "home");
        shell.click_at(home);
        assert!(!open(&mut shell), "a plain click only places the caret");
        let nowhere = place(&mut shell, "Nowhere");
        shell.click_at_with(nowhere, key);
        assert!(!open(&mut shell), "a link to nothing does nothing");
        // A drag with the key held, from the words to the link: a selection, not a press.
        let ride = place(&mut shell, "Ride");
        shell.drag_with(ride, home, key);
        assert!(
            !editor.read(&mut shell).3.is_empty(),
            "the drag selected words"
        );
        assert!(
            !open(&mut shell),
            "a drag that ends on a link follows nothing"
        );
        // A press belongs to the words and the gesture it was made on: the words changing, the
        // keyboard leaving (a dialog opened) and a move past the click's room each end it, so the
        // release follows nothing.
        use crate::gui::harness::MouseInput::{Down, Move, Up};
        shell.mouse(Down, home, key);
        let changed = format!("{text}!");
        editor.write(&mut shell, &changed);
        shell.mouse(Up, home, key);
        assert!(!open(&mut shell), "the words changed under the press");
        shell.mouse(Down, home, key);
        blur(&mut shell);
        editor.focus(&mut shell);
        shell.mouse(Up, home, key);
        assert!(!open(&mut shell), "the keyboard left during the press");
        shell.mouse(Down, home, key);
        shell.mouse(Move, point(home.x + px(40.0), home.y), key);
        shell.mouse(Move, home, key);
        shell.mouse(Up, home, key);
        assert!(!open(&mut shell), "the pointer went away and came back");
        // A dice link: no roll, so another reader's result stays its own.
        shell.update(|root, _, _| crate::rolls::set_entry(&root.ctx, "Gate Mechanics"));
        let lift = place(&mut shell, "+6");
        shell.click_at_with(lift, key);
        let rolled = shell
            .read(|root| crate::rolls::plain::preview_words(&root.ctx, "Gate Mechanics", &[&dice]));
        assert!(rolled.is_none(), "the editor rolled nothing: {rolled:?}");
        shell.click_at_with(home, key);
        assert!(open(&mut shell), "Ctrl+click opened the note in Lookup");
        assert_eq!(
            *editor.model.borrow(),
            changed,
            "following a link changed no word"
        );
    }
}
