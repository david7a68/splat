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
use crate::gui::kit::v_flex;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{
    CONTROL_HEIGHT, FOCUS_WIDTH, HAIRLINE_WIDTH, L, RADIUS_CONTROL, READER_MEASURE, S, Type,
    TypeExt, XS, colors,
};
use gpui::Focusable as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Subscription, Window, div, prelude::*,
};
use gpui_component::input::{
    Input, InputEvent, InputState, TextDecoration, Textarea, TextareaState,
};
use std::ops::Range;
use std::rc::Rc;

/// A physical die result beside its roll action.
pub fn roll(id: impl Into<ElementId>, typed: String, label: &str) -> TextField {
    TextField::new(id, typed)
        .placeholder("Enter a roll")
        .name(format!("Enter a roll for {label}"))
        .width(crate::gui::theme::XXL * 3.0)
}

pub fn roll_label(typed: &str, automatic: &str) -> String {
    if typed.trim().is_empty() {
        automatic
    } else {
        "Use roll"
    }
    .to_owned()
}

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnReplace = Rc<dyn Fn(&str, &str, &mut App) -> bool>;

#[derive(Clone)]
enum Change {
    Words(OnChange),
    Replace(OnReplace),
}

/// The kept state of one field: its input, the words it last agreed with the caller on, and the
/// caller's latest change handler.
pub struct FieldState<S: 'static> {
    pub input: Entity<S>,
    last: SharedString,
    on_change: Option<Change>,
    /// The caller's handler of focus leaving the field (`TextField::on_blur`).
    on_blur: Option<super::OnAct>,
    /// The words are Markdown source, styled where they are typed (`TextEditor::markdown_source`).
    markdown: bool,
    /// Where each section heading of the source ends (its rule goes under that line).
    rules: Rc<Vec<usize>>,
    /// A link that Ctrl+press found under the pointer (`LinkPress`).
    press: Entity<LinkPress>,
    /// The field has taken the caller's words once (`follow`).
    shown: bool,
    _changes: Subscription,
}

/// A field whose words can carry decorations (a text editor's Markdown source); a one-line
/// field carries none.
trait Decorate {
    fn decorate(&mut self, decorations: Vec<TextDecoration>, cx: &mut Context<Self>)
    where
        Self: Sized;
}

impl Decorate for InputState {
    fn decorate(&mut self, _: Vec<TextDecoration>, _: &mut Context<Self>) {}
}

impl Decorate for TextareaState {
    fn decorate(&mut self, decorations: Vec<TextDecoration>, cx: &mut Context<Self>) {
        self.set_decorations(decorations, cx);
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
                        if matches!(event, InputEvent::Blur) {
                            // A press belongs to the gesture: focus left (a dialog opened).
                            this.press.update(cx, LinkPress::drop);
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
                        let before = std::mem::replace(&mut this.last, now.clone());
                        this.press.update(cx, LinkPress::drop);
                        this.restyle(&now, cx);
                        match &this.on_change {
                            Some(Change::Words(change)) => change(&now, window, cx),
                            Some(Change::Replace(replace)) if !replace(&before, &now, cx) => {
                                // An outside write won. Drop the stale history even when the
                                // attempted Undo happened to produce the newly loaded value.
                                this.last = before.clone();
                                input.update(cx, |input, cx| input.set_value(before, window, cx));
                            }
                            Some(Change::Replace(_)) | None => {}
                        }
                    },
                );
                Self {
                    input,
                    last: SharedString::default(),
                    on_change: None,
                    on_blur: None,
                    markdown: false,
                    rules: Rc::default(),
                    press: cx.new(|_| LinkPress::default()),
                    shown: false,
                    _changes: changes,
                }
            }

            /// Style the words again, when they are Markdown source: once per change of them.
            fn restyle(&mut self, words: &str, cx: &mut Context<Self>) {
                if !self.markdown {
                    return;
                }
                self.rules = self.input.update(cx, |input, cx| {
                    let style = super::markdown_source::style(words);
                    input.decorate(style.decorations, cx);
                    Rc::new(style.rules)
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
                on_change: Option<Change>,
                own: bool,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                self.on_change = on_change;
                if *value != self.last {
                    let keep = own && self.shown;
                    self.last = value.clone();
                    // A press belongs to the words it was made on.
                    self.press.update(cx, LinkPress::drop);
                    self.shown = true;
                    let value = value.clone();
                    self.input.update(cx, |input, cx| {
                        if keep {
                            input.replace_all(value.clone(), window, cx);
                        } else {
                            input.set_value(value.clone(), window, cx);
                        }
                    });
                    self.restyle(&value, cx);
                }
                self.shown = true;
            }
        }
    };
}

field_state!(InputState);
field_state!(TextareaState);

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
    prepared: Option<Entity<FieldState<InputState>>>,
    search_tool: Option<AnyElement>,
    value: SharedString,
    placeholder: SharedString,
    name: Option<SharedString>,
    warning: Option<SharedString>,
    masked: bool,
    disabled: bool,
    width: Option<gpui::Pixels>,
    on_change: Option<Change>,
    suggestions: Option<(SharedString, Vec<String>, Option<AnyElement>)>,
    on_enter: Option<super::OnAct>,
    on_escape: Option<super::OnAct>,
    on_blur: Option<super::OnAct>,
    on_focused: Option<super::OnAct>,
    focus: Option<FocusAt>,
    text_type: Option<Type>,
    search: bool,
    tight: bool,
    compact: bool,
    trailing: Option<Trailing>,
    list_keys: Option<ListKeys>,
}

enum Trailing {
    Control(AnyElement),
    Clear {
        id: ElementId,
        name: &'static str,
        when_empty: bool,
        /// Lookup's Clear also closes its reader. Escape still belongs to the panel.
        custom: Option<super::OnAct>,
    },
}

/// The keys of a list under a search field (`TextField::list_keys`).
type ListKeys = Rc<dyn Fn(&gpui::KeyDownEvent, &mut Window, &mut App)>;

/// A command on the search words the DM saw. Keep the same field, focus
/// and typing history as an edit made at its keyboard.
#[derive(Clone)]
pub(crate) struct SearchEdit {
    input: Entity<InputState>,
    pub words: SharedString,
}

impl SearchEdit {
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
    }

    pub fn replace(&self, words: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            if input.value() == self.words && input.is_editable() && !input.is_composing() {
                // InputEvent::Change is the only path to the owner.
                input.replace_all(words, window, cx);
                input.focus(window, cx);
            }
        });
    }
}

/// A physical roll has the same field in encounter checks and due notices.
pub fn roll(id: impl Into<ElementId>, typed: String, label: &str) -> TextField {
    TextField::new(id, typed)
        .placeholder("Enter a roll")
        .name(format!("Enter a roll for {label}"))
        .width(crate::gui::theme::XXL * 3.0)
}

/// A filled field must never invite the DM to generate a different result.
pub fn roll_label(typed: &str, automatic: &str) -> String {
    if typed.trim().is_empty() {
        automatic.to_owned()
    } else {
        "Use roll".to_owned()
    }
}

impl TextField {
    /// A stepper in a minimum-height row. Keep the well's normal text inset.
    pub(super) fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// A named search input, with its change handler bound to the view that owns its words.
    pub fn search_for<V: 'static>(
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        name: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        cx: &Context<V>,
        change: impl Fn(&mut V, &str) + 'static,
    ) -> Self {
        Self::new(id, words)
            .search()
            .name(name)
            .placeholder(placeholder)
            .on_change(super::on_edit(cx, change))
    }

    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            prepared: None,
            search_tool: None,
            value: value.into(),
            placeholder: SharedString::default(),
            name: None,
            warning: None,
            masked: false,
            disabled: false,
            width: None,
            on_change: None,
            suggestions: None,
            on_enter: None,
            on_escape: None,
            on_blur: None,
            on_focused: None,
            focus: None,
            text_type: None,
            search: false,
            tight: false,
            compact: false,
            trailing: None,
            list_keys: None,
        }
    }

    fn state(&self, window: &mut Window, cx: &mut App) -> Entity<FieldState<InputState>> {
        let (placeholder, masked) = (self.placeholder.clone(), self.masked);
        window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked)
            });
            FieldState::<InputState>::create(input, window, cx)
        })
    }

    pub(crate) fn search_edit(&mut self, window: &mut Window, cx: &mut App) -> SearchEdit {
        let state = self.state(window, cx);
        let input = state.read(cx).input.clone();
        self.prepared = Some(state);
        SearchEdit {
            input,
            words: self.value.clone(),
        }
    }

    /// A second search action next to the existing Clear button.
    pub(crate) fn search_tool(mut self, tool: impl IntoElement) -> Self {
        self.search_tool = Some(tool.into_any_element());
        self
    }

    event_handler!(
        /// The keys of the list this field searches (`kit::Keys`, `kit::Picker`), heard before the
        /// field's own. While an input method composes, every key is the field's: Enter commits
        /// the words and picks nothing. The handler stops only the keys it takes.
        list_keys(&gpui::KeyDownEvent)
    );

    properties! {
        /// A search field: the magnifier in muted at its left, then the words.
        search,
        /// The words `XS` in from the edge, not `S`: a narrow field (an amount, dice, an initiative
        /// total) shows its whole placeholder and number.
        tight,
    }

    /// Keep a completion or an exact-match link beside the caption. Neither changes
    /// the input's position while typing. A choice is one undoable text edit.
    pub fn suggestion_field(
        mut self,
        caption: impl Into<SharedString>,
        names: Vec<String>,
        exact: Option<AnyElement>,
    ) -> Self {
        self.suggestions = Some((caption.into(), names, exact));
        self
    }

    /// A control inside the field's frame, after the words: an editable combo's chevron.
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(Trailing::Control(trailing.into_any_element()));
        self
    }

    /// Keep Browse beside a folder field. The field gives way first on a narrow form.
    /// The caller configures the button and decides what to do with a picked path.
    pub fn with_browse(
        self,
        id: impl Into<ElementId>,
        configure: impl FnOnce(super::Button) -> super::Button,
    ) -> Div {
        super::h_flex()
            .gap(S)
            .child(div().flex_1().min_w_0().child(self))
            .child(configure(super::Button::quiet(id, "Browse…")))
    }

    /// A list filter clears on Escape or the trailing button. Both leave the caret here.
    pub fn clearable(mut self, id: impl Into<ElementId>, name: &'static str) -> Self {
        self.trailing = Some(Trailing::Clear {
            id: id.into(),
            name,
            when_empty: false,
            custom: None,
        });
        self
    }

    /// For Lookup, which has a distinct Clear command and handles Escape itself.
    pub fn clear_with(
        mut self,
        id: impl Into<ElementId>,
        has_entry: bool,
        clear: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.trailing = Some(Trailing::Clear {
            id: id.into(),
            name: if has_entry && self.value.is_empty() {
                "Clear entry"
            } else {
                "Clear"
            },
            when_empty: has_entry,
            custom: Some(Rc::new(clear)),
        });
        self
    }

    /// Faint words while the field is empty. A new hint preserves typing history.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    properties! {
        /// The accessible name, when no `field` caption names it.
        name(text),
        /// Dots in place of the words (a password, a sign-in cookie).
        masked,
        /// Shown, not editable.
        disabled(bool),
    }

    /// A fixed width (default: its parent's).
    pub fn width(mut self, width: gpui::Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// Read the validation message drawn beside a numeric well.
    pub(super) fn warning(mut self, warning: Option<SharedString>) -> Self {
        self.warning = warning;
        self
    }

    /// The DM's edit: the field's whole words after it.
    pub fn on_change(mut self, change: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Change::Words(Rc::new(change)));
        self
    }

    /// Give the owner the actual words replaced by each edit, even between draws. An owner
    /// that can load other words returns false for a stale change, including Undo.
    pub fn on_replace<V: 'static>(
        mut self,
        cx: &Context<V>,
        replace: impl Fn(&mut V, &str, &str) -> bool + 'static,
    ) -> Self {
        let view = cx.weak_entity();
        self.on_change = Some(Change::Replace(Rc::new(move |before, after, cx| {
            view.update(cx, |view, cx| {
                let accepted = replace(view, before, after);
                cx.notify();
                accepted
            })
            .unwrap_or(false)
        })));
        self
    }

    event_handler!(
        /// Enter in the field (a form's Create).
        on_enter()
    );

    event_handler!(
        /// Escape in the field (an amount that ends unused, a picker's Cancel). The press stops here:
        /// the window's Escape (close a panel) does not also run.
        on_escape()
    );

    event_handler!(
        /// Focus left the field (a length that the event takes when the DM moves on).
        /// Told on each frame it is drawn with the keyboard (a Reader keeps the row that holds it
        /// drawn).
        on_focused()
    );

    event_handler!(on_blur());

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

/// A nonempty local filter owns Escape before its containing picker, panel or dialog.
pub(crate) fn clears_on_escape(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains("FilledSearch"))
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self
            .prepared
            .clone()
            .unwrap_or_else(|| self.state(window, cx));
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let on_blur = self.on_blur.clone();
        state.update(cx, |state, cx| {
            state.on_blur = on_blur;
            state.follow(&value, on_change, false, window, cx)
        });
        let input = state.read(cx).input.clone();
        input.update(cx, |input, cx| {
            input.set_disabled(self.disabled, cx);
            if input.presentation().placeholder() != &self.placeholder {
                input.set_placeholder(self.placeholder.clone(), window, cx);
            }
        });
        match self.focus {
            Some(FocusAt::End) => input.update(cx, |input, cx| input.focus(window, cx)),
            Some(FocusAt::All) => {
                input.update(cx, |input, cx| input.focus(window, cx));
                window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
            }
            None => {}
        }
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        #[cfg(test)]
        if focused {
            FOCUSED_INPUT.with(|kept| *kept.borrow_mut() = Some(input.clone()));
        }
        if focused && let Some(on_focused) = &self.on_focused {
            on_focused(window, cx);
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| self.placeholder.clone());
        let ty = self.text_type.unwrap_or(Type::Body);
        // gpui-component sets a smaller size and padding of its own; the field's words and
        // placeholder are the field's type, and their inset is the frame's.
        let mut element = Input::new(&input)
            .appearance(false)
            .aria_label(name.clone())
            .disabled(self.disabled)
            .text_size(ty.size_px())
            .px_0();
        if let Some(reason) = self.warning {
            element = element.aria_description(reason);
        }
        if self.masked {
            element = element.mask_toggle();
        }
        let enter = self.on_enter.clone();
        // One line, one control high (the button beside it is too); the words start where a
        // drop-down's do, `S` in, or `XS` in a narrow field.
        let inset = if self.tight { XS } else { S };
        let height = if self.compact {
            crate::gui::theme::MIN_TARGET
        } else {
            CONTROL_HEIGHT
        };
        let mut frame = frame(focused, height, false)
            .h(height)
            .px(inset)
            .ty(ty)
            .text_color(colors().text)
            .when(self.search, |frame| {
                frame.child(
                    div()
                        .flex_none()
                        .pr(S)
                        .icon_font(ty)
                        .text_color(colors().muted)
                        .child(SharedString::new_static(crate::gui::icons::SEARCH)),
                )
            });
        let mut escape = self.on_escape;
        let trailing = self.trailing.or_else(|| {
            self.search.then(|| Trailing::Clear {
                id: ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "clear".into()),
                name: "Clear search",
                when_empty: false,
                custom: None,
            })
        });
        let trailing = match trailing {
            Some(Trailing::Clear {
                id,
                name,
                when_empty,
                custom,
            }) => {
                let mut slot = div()
                    .flex_none()
                    .w(crate::gui::theme::Density::Read.control());
                if !self.disabled && (when_empty || !value.is_empty()) {
                    let field = input.clone();
                    let local = custom.is_none();
                    let clear: super::OnAct = Rc::new(move |window, cx| {
                        if field.read(cx).is_composing() || !field.read(cx).is_editable() {
                            return;
                        }
                        if let Some(clear) = &custom {
                            clear(window, cx);
                        } else {
                            field.update(cx, |input, cx| {
                                input.replace_all(SharedString::default(), window, cx)
                            });
                        }
                        field.update(cx, |input, cx| input.focus(window, cx));
                    });
                    if local {
                        if self.search {
                            frame = frame.key_context("SplatTextField FilledSearch");
                        }
                        escape = Some(clear.clone());
                    }
                    slot = slot.child(
                        super::IconButton::new(id, crate::gui::icons::CLOSE, name)
                            .on_click(move |_, window, cx| clear(window, cx)),
                    );
                }
                Some(slot.into_any_element())
            }
            Some(Trailing::Control(control)) => Some(control),
            None => None,
        };
        // Measure just the words. With a trailing control, the inner wrapper
        // excludes both it and the magnifier, even while Clear is hidden.
        #[cfg(test)]
        if trailing.is_none() {
            let inset = HAIRLINE_WIDTH + inset;
            frame = frame.relative().child(target(
                div().absolute().top_0().bottom_0().left(inset).right(inset),
                format!("{name} words"),
            ));
        }
        frame = match trailing {
            Some(trailing) => {
                let words = div().flex_1().min_w_0().child(element);
                #[cfg(test)]
                let words = target(words, format!("{name} words"));
                frame.child(words).child(trailing)
            }
            None => frame.child(element),
        };
        frame = frame
            .children(self.search_tool)
            .child(caret_mark(input_caret(input.clone())));
        // A search field is where Ctrl+F puts the keyboard in its part of the window
        // (`find::fallback`).
        if self.search {
            frame = frame.child(super::find::register(super::find::Target::Search(
                input.clone(),
            )));
        }
        frame = match self.width {
            Some(width) => frame.w(width),
            None => frame.w_full(),
        };
        if let Some(enter) = enter {
            frame = frame.on_key_down(move |event, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                    enter(window, cx);
                    // A handled Enter must not also replace selected text with a newline.
                    cx.stop_propagation();
                }
            });
        }
        if let Some(keys) = self.list_keys.clone() {
            let input = input.clone();
            frame = frame.capture_key_down(move |event, window, cx| {
                use gpui::EntityInputHandler as _;
                let composing = input
                    .update(cx, |input, cx| input.marked_text_range(window, cx))
                    .is_some();
                if !composing {
                    keys(event, window, cx);
                }
            });
        }
        if let Some(escape) = escape {
            frame = frame.on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    escape(window, cx);
                    cx.stop_propagation();
                }
            });
        }
        // In the frame a key gives it the keyboard, the whole field comes into view.
        let keyboard = input.read(cx).focus_handle(cx);
        let frame =
            super::row_control(frame).children(super::focus::field_ask(&keyboard, window, cx));
        // Read the placeholder of the drawn control, independently of keyboard focus.
        #[cfg(test)]
        let frame = if value.is_empty() && !self.placeholder.is_empty() {
            let hint = input.read(cx).presentation().placeholder().clone();
            target(frame, format!("Hint for {name}: {hint}"))
        } else {
            frame
        };
        let frame = target(target(frame, name), element_name(&self.id));
        let Some((caption, suggestions, exact)) = self.suggestions else {
            return frame.into_any_element();
        };
        let density = crate::gui::theme::Density::Read;
        let mut heading = super::h_flex()
            .gap(S)
            .min_h(density.control())
            .child(super::secondary_text(caption).flex_none())
            .children(exact);
        if !self.disabled && !suggestions.is_empty() {
            let id = std::sync::Arc::new(self.id);
            let edit = SearchEdit {
                input,
                words: value,
            };
            let choose = |words: SharedString| {
                let edit = edit.clone();
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    edit.replace(words.clone(), window, cx);
                }
            };
            let mut names = suggestions.into_iter();
            if let Some(first) = names.next() {
                heading = heading.child(
                    super::Button::secondary(
                        ElementId::NamedChild(id.clone(), "first".into()),
                        format!("Use {first}"),
                    )
                    .density(density)
                    .fit()
                    .on_click(choose(first.into())),
                );
            }
            if names.len() > 0 {
                let mut more = super::MenuButton::icon(
                    ElementId::NamedChild(id.clone(), "suggestions".into()),
                    super::IconButton::overflow(
                        ElementId::NamedChild(id, "more".into()),
                        "More suggestions",
                    ),
                );
                for name in names {
                    more =
                        more.item(super::MenuItem::new(name.clone()).on_click(choose(name.into())));
                }
                heading = heading.child(more);
            }
        }
        v_flex()
            .gap(XS)
            .pb(L)
            .child(heading)
            .child(frame)
            .into_any_element()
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
    wrapped_line: Option<super::OnAct>,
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
    indent: bool,
}

/// What Ctrl+click on a link in a text editor does (`TextEditor::follow_links`).
#[derive(Clone, Default)]
pub(super) struct Links {
    /// The file of the note being edited, which its links resolve from.
    pub(super) from: Option<crate::lookup::NoteFile>,
    /// The caller's own way to open a note link; else the Reader's (Lookup opens it).
    pub(super) on_note: Option<OnChange>,
    /// The caller's acts under a roll table, in a note's drawn words (`Markdown::on_table`).
    pub(super) on_table: Option<super::markdown::OnTable>,
}

/// A link that Ctrl+press found under the pointer in a Markdown source field, followed if the
/// release is a click there. The words changing, focus leaving, and the pointer moving past
/// `CLICK_SLOP` or out of the field drop it (`press_watch`).
#[derive(Default)]
pub(super) struct LinkPress(
    Option<(
        gpui::Point<gpui::Pixels>,
        usize,
        super::markdown::LinkTarget,
    )>,
);

impl LinkPress {
    pub(super) fn drop(&mut self, _: &mut Context<Self>) {
        self.0 = None;
    }
}

/// A text editor's state that the caller keeps (`TextEditor::handle`), so the caller can read and
/// place the caret and insert words: a note the program writes into at the caret. Keep one per
/// thing it edits, and drop it when that thing goes away.
#[derive(Clone)]
pub struct EditorHandle(Entity<FieldState<TextareaState>>, Entity<TextareaState>);

impl EditorHandle {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        let state = cx.new(|cx| FieldState::<TextareaState>::create(input.clone(), window, cx));
        Self(state, input)
    }

    /// The caret, as a byte offset into the words. It can be read from the change handler.
    pub fn caret(&self, cx: &App) -> usize {
        self.1.read(cx).cursor()
    }

    /// Put the caret at byte offset `at` (clipped to a character boundary).
    pub fn set_caret(&self, at: usize, cx: &mut App) {
        self.1
            .update(cx, |input, cx| input.set_selected_range(at..at, cx));
    }

    /// Select the bytes `range` (clipped to character boundaries): a value the DM types over.
    pub fn select(&self, range: std::ops::Range<usize>, cx: &mut App) {
        self.1
            .update(cx, |input, cx| input.set_selected_range(range, cx));
    }

    /// The selected bytes (empty at the caret), for a test of where a page put the caret.
    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> std::ops::Range<usize> {
        self.1.read(cx).selected_range()
    }

    /// The selected bytes (empty at the caret), and whether the caret is at the range's start:
    /// a page that replaces the words keeps them with it (`select_with_direction` after
    /// `show_words`).
    pub fn selected(&self, cx: &App) -> (std::ops::Range<usize>, bool) {
        let input = self.1.read(cx);
        (input.selected_range(), input.is_selection_reversed())
    }

    /// Select the bytes `range`, the caret at its start when `reversed` (clipped to character
    /// boundaries).
    pub fn select_with_direction(
        &self,
        range: std::ops::Range<usize>,
        reversed: bool,
        cx: &mut App,
    ) {
        self.1.update(cx, |input, cx| {
            input.set_selected_range_with_direction(range, reversed, cx);
        });
    }

    /// The words the field shows now, as it last took or sent them.
    pub fn shown_words(&self, cx: &App) -> SharedString {
        self.0.read(cx).last.clone()
    }

    /// Start or go on with an input method's composition at the caret: `text` is marked, not
    /// yet committed (tests).
    #[cfg(test)]
    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.1.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    /// Commit the composition as `text` (tests).
    #[cfg(test)]
    pub fn commit(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.1.update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    }

    /// The text area (tests).
    #[cfg(test)]
    pub(crate) fn input(&self) -> Entity<TextareaState> {
        self.1.clone()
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
            wrapped_line: None,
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
            indent: false,
        }
    }

    /// A form value that may wrap. Two rows keep nearby actions still for most edits.
    /// Plain Enter submits the form. Longer values grow up to four rows, then scroll.
    pub(crate) fn wrapped_line(mut self, enter: super::OnAct) -> Self {
        self.rows = 2;
        self.wrapped_line = Some(enter);
        self
    }

    /// Tab and Shift+Tab indent and outdent the line, for words where a tab is part of the text.
    /// Escape, then Tab or Shift+Tab, still moves the keyboard on (`tab_keys`). Without it, Tab and
    /// Shift+Tab move the keyboard, as in every other field.
    pub fn indent(mut self, indent: bool) -> Self {
        self.indent = indent;
        self
    }

    /// With Ctrl held (Cmd on a Mac), a click on a link in the words follows it: a note link opens
    /// in Lookup, a web link in the browser. A link that names nothing in the campaign and a dice
    /// link do nothing (rolls are made in a reader). A plain press only places the caret. `from` is
    /// the note being edited.
    pub fn follow_links(mut self, from: Option<crate::lookup::NoteFile>) -> Self {
        let on_note = self.links.take().and_then(|links| links.on_note);
        self.links = Some(Links {
            from,
            on_note,
            on_table: None,
        });
        self
    }

    /// As `follow_links`, with the caller's own way to open a note link (a session note opens an
    /// event in the Timeline). It gets the note the link names.
    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        let from = self.links.take().and_then(|links| links.from);
        self.links = Some(Links {
            from,
            on_note: Some(Rc::new(handler)),
            on_table: None,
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

    properties! {
        name(text),
        /// Its height in rows when it does not fill its parent (default 4).
        rows(usize),
        /// Source text in `Type::Mono` (a Markdown source, a template).
        mono,
        /// As tall as its parent (a document editor).
        fill,
    }

    event_handler!(on_change(&str));
}

impl RenderOnce for TextEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (placeholder, rows) = (self.placeholder.clone(), self.rows);
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                let input = cx.new(|cx| {
                    let input = TextareaState::new(window, cx).placeholder(placeholder);
                    if self.wrapped_line.is_some() {
                        input.auto_grow(rows, 4)
                    } else {
                        input.rows(rows)
                    }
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
                state.restyle(&words, cx);
            }
            state.follow(&value, on_change.map(Change::Words), own_write, window, cx)
        });
        let input = state.read(cx).input.clone();
        if self.focus {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let keyboard = input.read(cx).focus_handle(cx);
        let focused = keyboard.is_focused(window);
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
        let mut frame = frame(focused, ty.line_px() * self.rows as f32, self.fill)
            .ty(ty)
            .text_color(colors().text)
            .items_start()
            .w_full()
            .child({
                // With only a minimum height, an EditorHandle's input receives presses
                // on the first row alone. Size the input for every row and both insets.
                let area = Textarea::new(&input)
                    .appearance(false)
                    .readonly(self.read_only)
                    .aria_label(name.clone());
                let area = if self.wrapped_line.is_some() {
                    area
                } else if self.fill {
                    area.h_full()
                } else {
                    area.h(ty.line_px() * self.rows as f32
                        + gpui_component::Size::default().input_py() * 2.0)
                };
                // gpui-component sets its own small size and line; the editor's type replaces
                // them always.
                area.font(ty.font())
                    .text_size(ty.size_px())
                    .line_height(ty.line_px())
            });
        frame = frame.child(caret_mark(area_caret(input.clone())));
        if self.fill {
            // A filled editor scrolls within the height its parent gave it.
            // A row minimum here would paint over the next control in a short pane.
            frame = frame.h_full().min_h_0();
        }
        if let Some(enter) = self.wrapped_line {
            let field = input.clone();
            frame =
                frame.capture_action(move |action: &gpui_component::input::Enter, window, cx| {
                    use gpui::EntityInputHandler as _;
                    if !action.secondary
                        && !action.shift
                        && field
                            .update(cx, |input, cx| input.marked_text_range(window, cx))
                            .is_none()
                    {
                        enter(window, cx);
                        cx.stop_propagation();
                    }
                });
        }
        if let Some(links) = self.links.clone() {
            let whole = field_link_at(&input, links.from.clone());
            frame = follow_links_in(frame, &input, &state.read(cx).press, links, whole, None);
        }
        frame = tab_keys(
            frame,
            &self.id,
            &input,
            (self.indent, self.markdown),
            window,
            cx,
        );
        if self.markdown {
            frame = super::markdown_source::keys(frame, &input);
            frame = frame.relative().child(section_rules(
                input,
                state.read(cx).rules.clone(),
                gpui::px(0.0),
            ));
        }
        // In the frame a key gives it the keyboard, the whole field comes into view.
        let frame = frame.children(super::focus::field_ask(&keyboard, window, cx));
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

/// How far a press may move and still be a click on a link.
const CLICK_SLOP: gpui::Pixels = gpui::px(3.0);

/// Whether the pointer at `now` is past `CLICK_SLOP` from the press at `at`: the one allowance
/// of a click, a link's in the source and the note editor's alike.
pub(super) fn past_slop(at: gpui::Point<gpui::Pixels>, now: gpui::Point<gpui::Pixels>) -> bool {
    (now.x - at.x).abs().max((now.y - at.y).abs()) > CLICK_SLOP
}

/// Tab and Shift+Tab in a text editor move the keyboard to the next and the last control, so
/// the keyboard is never caught in a field of several lines. With `indent`, they indent and
/// outdent; in Markdown source (`nests`), in a list item they nest the item or move it out
/// (`markdown_source::tab`). Then Escape, then Tab or Shift+Tab, moves the keyboard on: while
/// the selection and the words are still those Escape found. They are gpui-base's indent
/// actions, taken here before the text area acts on them.
fn tab_keys(
    frame: Div,
    id: &ElementId,
    input: &Entity<TextareaState>,
    (indent, nests): (bool, bool),
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let out = window.use_keyed_state(
        ElementId::NamedChild(std::sync::Arc::new(id.clone()), "tab-out".into()),
        cx,
        TabOut::new,
    );
    let moves = {
        let (out, input) = (out.clone(), input.clone());
        Rc::new(move |back: bool, window: &mut Window, cx: &mut App| {
            if !out.read(cx).after {
                if indent {
                    // The text area indents.
                    return;
                }
                if nests && super::markdown_source::tab(&input, back, window, cx) {
                    cx.stop_propagation();
                    return;
                }
            }
            if back {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
        })
    };
    let back = moves.clone();
    frame
        .capture_action(move |_: &gpui_component::input::IndentInline, window, cx| {
            moves(false, window, cx)
        })
        .capture_action(
            move |_: &gpui_component::input::OutdentInline, window, cx| back(true, window, cx),
        )
        .capture_action(move |_: &gpui_component::input::Escape, _, cx| {
            out.update(cx, |out, _| out.armed = true);
        })
}

/// The way out of a field whose Tab is its own (`tab_keys`): the field's Escape arms it, every
/// keystroke in the window disarms it before it is dispatched, so the next Tab or Shift+Tab
/// after Escape, and only that one, moves the keyboard on.
struct TabOut {
    /// Whether the window's last keystroke was the field's Escape.
    armed: bool,
    /// Whether the keystroke before the one being dispatched was the field's Escape.
    after: bool,
    _keystrokes: gpui::Subscription,
}

impl TabOut {
    fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let this = cx.weak_entity();
        let home = window.window_handle();
        let keystrokes = cx.intercept_keystrokes(move |_, window, cx| {
            if window.window_handle() != home {
                return;
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |out, _| out.after = std::mem::take(&mut out.armed));
            }
        });
        Self {
            armed: false,
            after: false,
            _keystrokes: keystrokes,
        }
    }
}

/// Ctrl+click on a link in the Markdown source of `input`, inside `frame`: a completed click with
/// Ctrl (Cmd) held follows the link. The press finds the link; the release follows it only if the
/// pointer never went past `CLICK_SLOP` from the press nor left the field (`press_watch` sees every
/// move in the window). The click limit is a distance, not a change of character: a press that
/// moves 1 px over a letter's edge is still a click. A text editor's and the note editor's.
pub(super) fn follow_links_in(
    frame: Div,
    input: &Entity<TextareaState>,
    press: &Entity<LinkPress>,
    links: Links,
    whole: LinkAt,
    repair: Option<RepairLink>,
) -> Div {
    let (down, up) = (press.clone(), press.clone());
    let down_input = input.clone();
    frame
        .relative()
        .child(press_watch(press.clone()))
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            let link = link_press(&down_input, &whole, event, window, cx);
            down.update(cx, |press, _| {
                press.0 = link.map(|(byte, target)| (event.position, byte, target));
            });
        })
        .on_mouse_up(gpui::MouseButton::Left, move |event, window, cx| {
            let Some((at, byte, target)) = up.update(cx, |press, _| press.0.take()) else {
                return;
            };
            if event.modifiers.secondary(cx) && !past_slop(at, event.position) {
                if missing_link(&target, &links, cx) {
                    if let Some(repair) = &repair {
                        repair(byte, window, cx);
                    }
                } else {
                    follow_link(target, &links, window, cx);
                }
            }
        })
}

/// The link a press follows at its release (`follow_links_in`): a press with Ctrl (Cmd) on a
/// link's characters. Shift and Alt with the key are the input's own selection gestures (extend;
/// add a caret, or a block selection): they never follow a link.
pub(super) fn link_press(
    input: &Entity<TextareaState>,
    whole: &LinkAt,
    event: &gpui::MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> Option<(usize, super::markdown::LinkTarget)> {
    let keys = event.modifiers;
    (keys.secondary(cx) && !keys.shift && !keys.alt)
        .then(|| link_at_point(input, whole, event.position, window, cx))
        .flatten()
}

/// Watches the whole window while a Ctrl+press on a link is held (an element's own move and
/// release handlers see only the pointer over it): a move past `CLICK_SLOP`, a move out of the
/// editor, the pointer leaving the window and a release outside the editor each drop the press, so
/// a drag out and back opens nothing.
fn press_watch(state: Entity<LinkPress>) -> impl IntoElement {
    super::on_paint(move |bounds, window, _| {
        let moves = state.clone();
        window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
            let gone = phase.capture()
                && moves.read(cx).0.as_ref().is_some_and(|(at, ..)| {
                    !bounds.contains(&event.position) || past_slop(*at, event.position)
                });
            if gone {
                moves.update(cx, LinkPress::drop);
            }
        });
        // The pointer left the window: the input ends its own drag there, and a return to the
        // press point must not pass for a click.
        let exits = state.clone();
        window.on_mouse_event(move |_: &gpui::MouseExitEvent, phase, _, cx| {
            if phase.capture() && exits.read(cx).0.is_some() {
                exits.update(cx, LinkPress::drop);
            }
        });
        let ups = state.clone();
        window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
            if phase.capture() && !bounds.contains(&event.position) && ups.read(cx).0.is_some() {
                ups.update(cx, LinkPress::drop);
            }
        });
    })
}

/// Resolve a displayed byte in the enclosing note.
pub(super) type LinkAt = Rc<dyn Fn(usize, &App) -> Option<super::markdown::LinkTarget>>;
pub(super) type RepairLink = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Ctrl+Enter and Ctrl+click must agree which editor links need a choice.
pub(super) fn missing_link(target: &super::markdown::LinkTarget, links: &Links, cx: &App) -> bool {
    use super::markdown::LinkTarget;
    match target {
        LinkTarget::Missing(_) => true,
        LinkTarget::Note(note) => super::markdown::link_index_of(cx).is_some_and(|index| {
            matches!(
                index.resolve_link(note, links.from.as_ref()),
                crate::world::Go::Missing(_)
            )
        }),
        _ => false,
    }
}

/// In a plain field the input already holds the whole document.
fn field_link_at(input: &Entity<TextareaState>, from: Option<crate::lookup::NoteFile>) -> LinkAt {
    let input = input.clone();
    Rc::new(move |byte, cx| {
        super::markdown_source::link_at(&input.read(cx).value(), byte, from.as_ref(), cx)
    })
}

/// The link whose characters are under the pointer at `position`, if any.
fn link_at_point(
    input: &Entity<TextareaState>,
    whole: &LinkAt,
    position: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(usize, super::markdown::LinkTarget)> {
    let byte = character_at_point(input, position, window, cx)?;
    Some((byte, whole(byte, cx)?))
}

/// The displayed byte under the pointer, for Ctrl+click and a link's context menu.
pub(super) fn character_at_point(
    input: &Entity<TextareaState>,
    position: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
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
    // GPUI gives the first character for a press in the blank indent of a wrapped row.
    // Its drawn start includes that indent, so only presses from there on can follow it.
    if position.x < input.read(cx).range_to_bounds(&(byte..byte))?.left() {
        return None;
    }
    Some(byte)
}

/// Follow a link after the caller has handled a missing target. A note link opens the caller's
/// way or in Lookup. A web link opens the browser. A dice link and anything else do nothing: the
/// source is not where rolls are made, and a roll there would land in another reader's result.
pub(super) fn follow_link(
    target: super::markdown::LinkTarget,
    links: &Links,
    window: &mut Window,
    cx: &mut App,
) {
    use super::markdown::LinkTarget;
    match target {
        LinkTarget::Url(url) => cx.open_url(&url),
        LinkTarget::Relative(path) => {
            if let Some(host) = cx.try_global::<super::markdown::Host>() {
                crate::markdown_view::send_relative_link(&host.0, path, links.from.clone());
                window.refresh();
            }
        }
        LinkTarget::Note(note) => {
            match &links.on_note {
                Some(on_note) => on_note(&note, window, cx),
                None => {
                    if let Some(host) = cx.try_global::<super::markdown::Host>() {
                        crate::markdown_view::send_note_link(&host.0, note, links.from.clone());
                    }
                }
            }
            window.refresh();
        }
        LinkTarget::Missing(_) | LinkTarget::Lookup(_) | LinkTarget::Roll(_) => {}
    }
}

/// Visible rows of a text area. Find and spelling mark the same wrapped lines.
pub(super) struct AreaLines {
    pub shown: Range<usize>,
    bounds: gpui::Bounds<gpui::Pixels>,
    line: gpui::Pixels,
}

impl AreaLines {
    pub fn visible(
        input: &TextareaState,
        clip: gpui::Bounds<gpui::Pixels>,
        len: usize,
    ) -> Option<Self> {
        let bounds = input.input_bounds();
        let visible = bounds.intersect(&clip);
        if visible.is_empty() || input.is_composing() {
            return None;
        }
        let line = input.line_height()?;
        let map = input.display_map();
        let start = |y: gpui::Pixels| {
            let row = ((y - bounds.top()) / line).max(0.) as usize;
            if row >= map.display_row_count() {
                len
            } else {
                map.display_row_column_to_offset(row, 0).min(len)
            }
        };
        Some(Self {
            shown: start(visible.top())..start(visible.bottom() + line),
            bounds,
            line,
        })
    }

    /// The input puts a wrap's byte at the start of the next row. Each
    /// piece of a wrapped mark belongs to the same range.
    pub fn each(
        &self,
        input: &TextareaState,
        range: &Range<usize>,
        mut mark: impl FnMut(gpui::Bounds<gpui::Pixels>),
    ) {
        let Some(mut part) = input.range_to_bounds(range) else {
            return;
        };
        let end = part.bottom_right();
        while part.size.height > self.line + gpui::px(0.5) {
            part.size.height = self.line;
            part.size.width = self.bounds.right() - part.left();
            mark(part);
            part = gpui::Bounds::from_corners(gpui::point(self.bounds.left(), part.bottom()), end);
        }
        if !part.is_empty() {
            mark(part);
        }
    }
}

/// The rule under each section heading of a Markdown source, as the Reader draws it: a hairline
/// in the rule colour `RULE_GAP` under the heading's last line, across the text. Only headings in
/// view have a place (`range_to_bounds`), so a frame paints only those.
///
/// `below` is the room under the field where a rule may still be drawn: a note's open heading is
/// one line high, and its rule lies under that line, where the Reader draws it.
pub(super) fn section_rules(
    input: Entity<TextareaState>,
    rules: Rc<Vec<usize>>,
    below: gpui::Pixels,
) -> impl IntoElement {
    const RULE_GAP: gpui::Pixels = super::markdown::SECTION_RULE_GAP;
    super::on_paint(move |bounds, window, cx| {
        let bounds = gpui::Bounds::new(
            bounds.origin,
            gpui::size(bounds.size.width, bounds.size.height + below),
        );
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
    })
}

/// Where the caret of a text area that has the keyboard was laid out this frame, and the room it
/// is drawn in. gpui-base paints its caret at this place from this same geometry, after the
/// layout that the caller's paint follows.
type CaretAt =
    Rc<dyn Fn(&Window, &App) -> Option<(gpui::Bounds<gpui::Pixels>, gpui::Bounds<gpui::Pixels>)>>;

/// The caret of a one-line field (`caret_mark`).
fn input_caret(input: Entity<InputState>) -> CaretAt {
    Rc::new(move |window, cx| {
        let input = input.read(cx);
        if !input.focus_handle(cx).is_focused(window) || input.presentation().is_disabled() {
            return None;
        }
        let at = input.prepaint_caret_geometry()?;
        Some((at.cursor_bounds(), at.input_bounds()))
    })
}

/// The caret of a text area: an editor, a note editor (`caret_mark`).
pub(super) fn area_caret(input: Entity<TextareaState>) -> CaretAt {
    Rc::new(move |window, cx| {
        let input = input.read(cx);
        if !input.focus_handle(cx).is_focused(window) || input.presentation().is_disabled() {
            return None;
        }
        let at = input.prepaint_caret_geometry()?;
        Some((at.cursor_bounds(), at.input_bounds()))
    })
}

/// How wide the caret is drawn: a 1 px stroke at the text edge of an empty line is hard to find
/// from a seat at the table.
pub const CARET_WIDTH: gpui::Pixels = gpui::px(2.0);

/// The caret of every field the kit draws (a text field, an editor, the note editor):
/// `CARET_WIDTH` in the focus colour, steady, over the text area's own 1 px caret at its place.
/// gpui-base draws its caret 1 px wide and gives no way to change that, so the kit owns the
/// caret's width here. It shows while the text area has the keyboard and the window is active,
/// as gpui-base's does, and only inside the text area's room.
pub(super) fn caret_mark(caret: CaretAt) -> impl IntoElement {
    super::on_paint(move |_, window, cx| {
        if !window.is_window_active() {
            return;
        }
        let Some((at, room)) = caret(window, cx) else {
            return;
        };
        paint_caret(at, room, window);
    })
}

/// A drop has a caret even before the editor or its window takes focus.
pub(super) fn paint_caret(
    at: gpui::Bounds<gpui::Pixels>,
    room: gpui::Bounds<gpui::Pixels>,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let snap = |value: gpui::Pixels| gpui::px((f32::from(value) * scale).round() / scale);
    let mark = gpui::Bounds::new(
        gpui::point(snap(at.left()), at.top()),
        gpui::size(CARET_WIDTH, at.size.height),
    );
    window.with_content_mask(Some(gpui::ContentMask { bounds: room }), |window| {
        window.paint_quad(gpui::fill(mark, colors().focus));
    });
}

#[cfg(test)]
thread_local! {
    /// The one-line field that last drew with the keyboard (tests: an input method's text).
    static FOCUSED_INPUT: std::cell::RefCell<Option<Entity<InputState>>> =
        const { std::cell::RefCell::new(None) };
}

/// Start or go on with an input method's composition in the one-line field that has the
/// keyboard: `text` is marked, not yet committed (tests).
#[cfg(test)]
pub(crate) fn compose_in_focused_field(text: &str, window: &mut Window, cx: &mut App) {
    use gpui::EntityInputHandler as _;
    let input = FOCUSED_INPUT
        .with(|kept| kept.borrow().clone())
        .expect("a field with the keyboard");
    input.update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

/// The key context of every field the kit draws (`frame`), which tells a page's keys that the
/// keyboard is typing ([`typing`]).
const TYPING: &str = "SplatTextField";

/// Whether a field that takes typed words has the keyboard (a kit field, or a note editor): then
/// a typed character is the field's, never a page's key. Every page that gives a plain character
/// a meaning asks here.
pub fn typing(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(TYPING) || context.contains("NoteEditor"))
}

/// A field in a form has a well and a 3:1 edge. An editor that fills its pane reads
/// on the host's surface. Both reserve the same inset, so the focus ring never moves
/// the words or anything under a held pointer.
pub(super) fn frame(focused: bool, height: gpui::Pixels, fill: bool) -> Div {
    let c = colors();
    #[cfg(test)]
    let probe = focused.then(super::focus::probe_focused);
    #[cfg(not(test))]
    let probe: Option<gpui::Empty> = None;
    div()
        .children(probe)
        .key_context(TYPING)
        .relative()
        .child(super::markdown::select::field())
        .flex()
        .items_center()
        .min_h(height)
        .px(XS)
        .rounded(RADIUS_CONTROL)
        .border(HAIRLINE_WIDTH)
        .border_color(gpui::transparent_black())
        .when(!fill, |frame| frame.bg(c.well).border_color(c.field_border))
        .when(focused, |frame| {
            frame.child(
                div()
                    .absolute()
                    .top(-HAIRLINE_WIDTH)
                    .bottom(-HAIRLINE_WIDTH)
                    .left(-HAIRLINE_WIDTH)
                    .right(-HAIRLINE_WIDTH)
                    .rounded(RADIUS_CONTROL)
                    .border(FOCUS_WIDTH)
                    .border_color(c.focus),
            )
        })
}

impl TextField {
    /// A missing value can block work now. Read that warning with the input
    /// and show it before its help. An ordinary validation error follows help.
    pub fn field(
        mut self,
        caption: impl Into<SharedString>,
        warning: Option<SharedString>,
        help: Option<SharedString>,
    ) -> Div {
        let caption = caption.into();
        self.name.get_or_insert_with(|| caption.clone());
        self.warning = warning.clone();
        field_block(caption, self, warning, help, None)
    }
}

/// A form field: its caption, its control, its help and its error, then `L`.
pub fn field(
    caption: impl Into<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
    control: impl IntoElement,
) -> Div {
    field_block(caption.into(), control, None, help, error)
}

fn field_block(
    caption: SharedString,
    control: impl IntoElement,
    warning: Option<SharedString>,
    help: Option<SharedString>,
    error: Option<SharedString>,
) -> Div {
    v_flex()
        .gap(XS)
        .pb(L)
        .child(super::text::secondary_text(caption))
        .child(control)
        .when_some(warning, |block, reason| {
            block.child(super::Message::new(super::Tone::Warning, reason).small())
        })
        .when_some(help, |block, words| block.child(self::help(words)))
        .when_some(error, |block, words| {
            block.child(super::outcome::Message::new(super::outcome::Tone::Error, words).small())
        })
}

/// Help under a field or a section: `Small` muted words that wrap at `READER_MEASURE`.
pub fn help(words: impl Into<SharedString>) -> Div {
    super::text::secondary_text(words).max_w(READER_MEASURE)
}

#[cfg(test)]
mod tests {
    use super::{EditorHandle, TextEditor};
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
        /// The input's words, the caret callers read and the selection.
        fn read(&self, shell: &mut Shell) -> (String, usize, std::ops::Range<usize>) {
            shell.inspect(|cx| {
                (
                    self.handle.words(cx).to_string(),
                    self.handle.caret(cx),
                    self.handle.selection(cx),
                )
            })
        }

        fn words(&self, shell: &mut Shell) -> String {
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

    /// A focused editor draws its caret, and a `splat:` mark stays raw: nothing changes the
    /// words, what `on_change` gives, the caret callers read or the Undo history, around typing,
    /// a program write and a caret placed in a mark, a selection across a mark deleted, a delete
    /// next to a mark, a paste of a mark and a reload of shorter Unicode words.
    #[test]
    fn a_focused_editor_draws_its_caret_and_keeps_its_words() {
        let mut shell = Shell::new("gpui-source-editor", Seed::Campaign);
        let text = format!("\nThe road east.\n{MARK}\nWolves at dusk.\n");
        let editor = show(&mut shell, &text, false, true);
        let start = text.find(MARK).unwrap();
        let mark = start..start + MARK.len();
        // The caret is drawn in an editor the program gave the keyboard as it made it: the window
        // has the keyboard, and the caret does not blink (`docs/design-system.md`, Motion). Half
        // a second on, a blinking caret would be in its hidden half. On the empty first line only
        // the caret differs from the well beside it.
        shell.wait(std::time::Duration::from_millis(500));
        let caret = {
            let handle = editor.handle.clone();
            shell.inspect(|cx| handle.caret_bounds(cx))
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
        shell.press("down down down");
        shell.type_text("Grey ");
        let text = format!("\nThe road east.\n{MARK}\nGrey Wolves at dusk.\n");
        editor.agree(&mut shell, &text, "typing");

        // A program write while the editor lacks the keyboard, then a caret placed in a mark (the
        // Notes panel puts a letter at its saved caret): the next letter goes on that byte; Undo
        // takes back the letter, then the write.
        let inside = start + 24;
        blur(&mut shell);
        let written = format!("{text}Ash.\n");
        editor.write(&mut shell, &written);
        editor.agree(&mut shell, &written, "a program write");
        let part = start + 4..start + 9;
        editor.select(&mut shell, part.clone());
        assert_eq!(
            editor.read(&mut shell).2,
            part,
            "a partial selection in a mark"
        );
        editor.set_caret(&mut shell, inside);
        editor.focus(&mut shell);
        assert_eq!(editor.read(&mut shell).1, inside, "placed exactly");
        shell.type_text("Q");
        let typed = format!("{}Q{}", &written[..inside], &written[inside..]);
        editor.agree(&mut shell, &typed, "a letter at the placed caret");
        assert_eq!(editor.read(&mut shell).1, inside + 1);
        shell.press("secondary-z");
        editor.agree(&mut shell, &written, "Undo took the letter");
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo took the write");

        // A selection across the mark deleted: the words lose exactly those bytes.
        let line_start = text.find("The road").unwrap() + 4;
        let after = text.find("Grey").unwrap() + 2;
        editor.select(&mut shell, line_start..after);
        shell.press("backspace");
        let cut = format!("{}{}", &text[..line_start], &text[after..]);
        editor.agree(&mut shell, &cut, "a selection across a mark, deleted");
        assert_eq!(editor.read(&mut shell).1, line_start);
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo gave the mark back");

        // A delete next to the mark: Backspace at the start of the next line joins the lines.
        editor.set_caret(&mut shell, mark.end + 1);
        shell.press("backspace");
        let joined = format!("{}{}", &text[..mark.end], &text[mark.end + 1..]);
        editor.agree(&mut shell, &joined, "a delete next to a mark");
        assert_eq!(editor.read(&mut shell).1, mark.end);
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo split them again");

        // A paste of a mark on the first line: it stays whole.
        editor.set_caret(&mut shell, 0);
        shell.insert_text(MARK);
        let pasted = format!("{MARK}{text}");
        editor.agree(&mut shell, &pasted, "a pasted mark");
        assert_eq!(editor.read(&mut shell).1, MARK.len());
        shell.press("secondary-z");
        editor.agree(&mut shell, &text, "Undo took the paste");

        // Shorter Unicode words from elsewhere (a reload): the caret is in the new words, on a
        // letter's edge.
        let reload = format!("Ünïcödé\n{MARK}\n");
        let (handle, model, words) = (editor.handle.clone(), editor.model.clone(), reload.clone());
        shell.update(move |_, window, cx| {
            *model.borrow_mut() = words.clone();
            handle.show_other_words(words, window, cx);
        });
        editor.agree(&mut shell, &reload, "a reload");
        let caret = editor.read(&mut shell).1;
        assert!(
            caret <= reload.len() && reload.is_char_boundary(caret),
            "caret {caret}"
        );
    }

    /// A click with Ctrl (Cmd on a Mac) on a link in the words follows it; a plain click only
    /// places the caret; a link that names nothing does nothing; a drag that ends on a link selects
    /// and follows nothing; a dice link does not roll (the source is not where rolls are made, and
    /// its roll would land in another reader's result).
    #[test]
    fn ctrl_click_on_a_link_in_the_editor_follows_it() {
        let mut shell = Shell::new("gpui-source-links", Seed::World);
        shell.expect_index();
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
        let open = |shell: &mut Shell| shell.read_app(|app| app.lookup.open);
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
            !editor.read(&mut shell).2.is_empty(),
            "the drag selected words"
        );
        assert!(
            !open(&mut shell),
            "a drag that ends on a link follows nothing"
        );
        // A press belongs to the words and the gesture it was made on: the words changing, the
        // keyboard leaving (a dialog opened) and a move past the click's room each end it, so the
        // release follows nothing.
        use crate::gui::harness::MouseInput::{Down, Exit, Move, Up};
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
        // A drag out of the editor and straight back to the press point: the input's selection
        // collapses again, and still nothing opens.
        let frame = shell.expect_bounds("Source editor", "the editor");
        shell.mouse(Down, home, key);
        shell.mouse(Move, point(home.x, frame.bottom() + px(60.0)), key);
        shell.mouse(Move, home, key);
        shell.mouse(Up, home, key);
        assert!(
            editor.read(&mut shell).2.is_empty(),
            "no selection at the release"
        );
        assert!(
            !open(&mut shell),
            "the pointer left the editor and came back"
        );
        // The pointer leaves the window and comes back to the press point: the input ended its
        // drag at the exit, and the release follows nothing.
        shell.mouse(Down, home, key);
        shell.mouse(Exit, home, key);
        shell.mouse(Up, home, key);
        assert!(!open(&mut shell), "the pointer left the window");
        // Alt with the key is the input's own gesture (another caret, a block selection).
        let with_alt = Modifiers { alt: true, ..key };
        shell.click_at_with(home, with_alt);
        assert!(!open(&mut shell), "Alt with the key follows no link");
        // A dice link: no roll, so another reader's result stays its own.
        let asks = crate::rolls::ASKS.with(|n| n.get());
        let lift = place(&mut shell, "+6");
        shell.click_at_with(lift, key);
        assert!(
            shell.read_app(|app| app.rail_preview.is_none()),
            "the editor rolled nothing"
        );
        assert_eq!(crate::rolls::ASKS.with(|n| n.get()), asks);
        // A wrapped link starts after the repeated indent. Only its letters are a target.
        let wrapped = format!("   [[Verori|{}]]", "home country ".repeat(30));
        editor.write(&mut shell, &wrapped);
        let input = editor.handle.input();
        let (indent, first) = shell.update(move |_, _, cx| {
            let input = input.read(cx);
            let row = gpui_component::input::DisplayPoint::new(1, 0);
            let start = input.display_map().display_pos_to_buffer_pos(row).col;
            let first = input.range_to_bounds(&(start..start)).unwrap();
            let indent = point(input.input_bounds().left() + px(1.0), first.center().y);
            assert!(
                start > 3 && first.left() > indent.x,
                "a wrapped, indented row"
            );
            (indent, point(first.left() + px(1.0), first.center().y))
        });
        shell.click_at_with(indent, key);
        assert!(!open(&mut shell), "the blank indent followed the link");
        let input = editor.handle.input();
        assert!(
            shell.update(move |_, window, cx| {
                let whole = super::field_link_at(&input, None);
                super::link_at_point(&input, &whole, first, window, cx).is_some()
            }),
            "the first letter after the indent still links"
        );
        editor.write(&mut shell, &changed);
        // A click that moves 1 px over a letter's edge inside the link, with a redraw between
        // press and release, is still a click: it opens the note once.
        let letter = |shell: &mut Shell, at: usize| {
            let handle = editor.handle.clone();
            shell
                .update(move |_, _, cx| handle.bounds_at(at, cx))
                .expect("the letter is drawn")
        };
        let o = text.find("home").unwrap() + 1;
        let (left, right) = (
            letter(&mut shell, o).left(),
            letter(&mut shell, o + 1).left(),
        );
        let middle = point((left + right) / 2.0, letter(&mut shell, o).center().y);
        shell.mouse(Down, point(middle.x - px(0.6), middle.y), key);
        shell.mouse(Move, point(middle.x + px(0.6), middle.y), key);
        shell.update(|_, _, cx| cx.notify());
        shell.mouse(Up, point(middle.x + px(0.6), middle.y), key);
        assert!(open(&mut shell), "Ctrl+click opened the note in Lookup");
        assert_eq!(
            *editor.model.borrow(),
            changed,
            "following a link changed no word"
        );
    }
}
