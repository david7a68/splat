use super::{button::element_name, target};
use crate::design::ResultOrder;
use crate::gui::kit::v_flex;
use crate::gui::theme::{
    CONTROL_HEIGHT, HAIRLINE_WIDTH, L, RADIUS_CONTROL, READER_MEASURE, S, Type, TypeExt, TypeFace,
    XS, colors,
};
use gpui::Focusable as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Subscription, Window, div, prelude::*,
};
use gpui_base::input::{InputBaseState, InputMode, InputModeKind, TextareaMode};
use gpui_component::Sizable as _;
use gpui_component::input::{
    Input, InputContentType, InputEvent, InputState, Redo, Textarea, TextareaState, Undo,
};
use std::ops::Range;
use std::rc::Rc;

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnKey = Rc<dyn Fn(&gpui::KeyDownEvent, &mut Window, &mut App)>;

/// The edits of a field, each with its words after it and its place among the acts of the app.
#[derive(Default)]
struct Edits {
    done: Vec<(SharedString, ResultOrder)>,
    /// What each Undo took, and when.
    undone: Vec<(Vec<(SharedString, ResultOrder)>, ResultOrder)>,
}

/// The last edit of each field or note in this window.
pub(super) type Typed = Vec<(ResultOrder, gpui::WeakFocusHandle)>;

/// A closed search no longer counts. Another field can still have newer edits than the act.
pub(super) fn typed(window: &Window, cx: &App) -> Option<ResultOrder> {
    super::layer::get(window, cx)?
        .typed
        .iter()
        .filter_map(|(at, field)| field.upgrade()?.is_rendered(window).then_some(*at))
        .max()
}

/// `at`: the place of the last letters of this field, or `None` when it has none that a key can
/// take. Newer letters in another field on the screen stay the newest.
pub(super) fn set_typed(
    at: Option<ResultOrder>,
    field: &gpui::FocusHandle,
    window: &Window,
    cx: &mut App,
) {
    let edits = &mut super::layer::of(window, cx).typed;
    // A hidden note can come back with the same history.
    edits.retain(|(_, other)| *other != *field && other.upgrade().is_some());
    if let Some(at) = at {
        edits.push((at, field.downgrade()));
    }
}

impl Edits {
    /// `replay`: an Undo or a Redo (true) of the field made this change.
    fn changed(&mut self, words: &SharedString, replay: Option<bool>) {
        match replay {
            None => {
                self.undone.clear();
                self.done.push((words.clone(), ResultOrder::letter()));
            }
            Some(false) => {
                let earlier = self.done.len().saturating_sub(1);
                let stays = self.done[..earlier].iter().rposition(|(w, _)| w == words);
                let taken = self.done.split_off(stays.map_or(0, |at| at + 1));
                self.undone.push((taken, ResultOrder::issue()));
            }
            Some(true) => {
                while let Some((again, _)) = self.undone.pop() {
                    self.done.extend(again);
                    if self.done.last().is_some_and(|(w, _)| w == words) {
                        break;
                    }
                }
            }
        }
    }

    /// The place of the edit that the next Undo or Redo takes. With no edit left the first one
    /// that an Undo took holds the key, so that one press too many takes no older act.
    fn next(&self, redo: bool) -> Option<ResultOrder> {
        let done = self.done.last().filter(|_| !redo).map(|(_, order)| *order);
        done.or_else(|| {
            let (taken, at) = self.undone.last()?;
            let first = taken.first().filter(|_| !redo);
            Some(first.map_or(*at, |(_, order)| *order))
        })
    }
}

struct FieldState<M: InputModeKind> {
    input: Entity<InputBaseState<M>>,
    last: SharedString,
    /// The edits to step through. Words from outside end them, and so does an Enter or a leave that
    /// puts the words in the app's history.
    edits: Edits,
    /// The field has one line, so its edits have a place among the acts.
    one_line: bool,
    /// The change that comes now is an Undo or a Redo (true) of the field.
    replay: Option<bool>,
    /// The page has the last key. Words that it brings, such as the next date, are an edit.
    page_key: bool,
    on_change: Option<OnChange>,
    on_replay: Option<OnChange>,
    on_blur: Option<super::OnAct>,
    // A press that gave a number the keyboard. Selection waits for release so a drag wins.
    first_press: Option<gpui::Point<gpui::Pixels>>,
    number: bool,
    _changes: Subscription,
}

impl<M: InputModeKind> FieldState<M> {
    fn create(
        input: Entity<InputBaseState<M>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let changes = cx.subscribe_in(
            &input,
            window,
            |this: &mut Self, input, event: &InputEvent, window, cx| {
                let now = input.read(cx).value();
                match event {
                    InputEvent::Blur => {
                        if let Some(on_blur) = this.on_blur.clone()
                            && takes_step(&on_blur, window, cx)
                        {
                            this.end_edits(window, cx);
                        }
                    }
                    InputEvent::Focus if this.number => {
                        // A press after a Tab selects on release.
                        if window.last_input_was_keyboard() && super::layer::of(window, cx).tabbed {
                            select_number(input, window, cx);
                        }
                    }
                    InputEvent::Change if now != this.last => {
                        this.last = now.clone();
                        // Replaying an edit can remove the control that had the keyboard.
                        if this.one_line && this.replay.is_some() {
                            input.read(cx).focus_handle(cx).focus(window, cx);
                        }
                        let replay = this.on_replay.as_ref().filter(|_| this.replay.is_some());
                        if let Some(change) = replay.or(this.on_change.as_ref()) {
                            change(&now, window, cx);
                        }
                        // After an act that the change itself makes.
                        if this.one_line {
                            this.changed(&now, this.replay, window, cx);
                            cx.notify();
                        } else if this.replay.is_none() {
                            let field = input.read(cx).focus_handle(cx);
                            set_typed(Some(ResultOrder::letter()), &field, window, cx);
                        }
                    }
                    _ => {}
                }
            },
        );
        Self {
            input,
            last: SharedString::default(),
            edits: Edits::default(),
            one_line: false,
            replay: None,
            page_key: false,
            on_change: None,
            on_replay: None,
            on_blur: None,
            first_press: None,
            number: false,
            _changes: changes,
        }
    }

    fn changed(
        &mut self,
        words: &SharedString,
        replay: Option<bool>,
        window: &Window,
        cx: &mut App,
    ) {
        self.edits.changed(words, replay);
        let field = self.input.read(cx).focus_handle(cx);
        let last = self.edits.done.last().map(|(_, at)| *at);
        set_typed(last, &field, window, cx);
    }

    /// The app has the words now, or wrote others. The letters are no edit that a key can take, so
    /// from another field too they come before no act.
    fn end(&mut self, window: &Window, cx: &mut App) {
        self.edits = Edits::default();
        let field = self.input.read(cx).focus_handle(cx);
        set_typed(None, &field, window, cx);
    }

    /// `own` words are an edit of the field, which its Undo steps through.
    fn show(
        &mut self,
        words: &SharedString,
        own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = std::mem::take(&mut self.page_key) || own;
        if *words == self.last {
            return;
        }
        self.last = words.clone();
        match own {
            true => self.changed(words, None, window, cx),
            false => self.end(window, cx),
        }
        use gpui::EntityInputHandler as _;
        self.input.update(cx, |input, cx| match own {
            // One letter in an empty field is typing, so the next letters join its Undo.
            true if input.value().is_empty() && words.chars().nth(1).is_none() => {
                input.replace_text_in_range(None, words, window, cx);
            }
            true => {
                input.replace_all(words.clone(), window, cx);
                // A field with several lines goes back to its start.
                input.set_selected_range(words.len()..words.len(), cx);
            }
            false => input.set_value(words.clone(), window, cx),
        });
    }

    /// The app's history has these words now, so Ctrl+Z goes there and not to the old edits.
    fn end_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end(window, cx);
        self.input.update(cx, |input, cx| {
            let (caret, reversed) = (input.selected_range(), input.is_selection_reversed());
            input.set_value(input.value(), window, cx);
            input.set_selected_range_with_direction(caret, reversed, cx);
        });
        cx.notify();
    }
}

/// Whether the act added a step with an Undo to the app's history. A refused value, a search or a
/// roll adds none, so the field keeps its own Undo.
fn takes_step(act: &super::OnAct, window: &mut Window, cx: &mut App) -> bool {
    let before = ResultOrder::latest_with_undo();
    act(window, cx);
    ResultOrder::latest_with_undo() != before
}

/// A number that the keyboard comes to is selected, so the DM types the new one.
fn select_number<M: InputModeKind>(
    input: &Entity<InputBaseState<M>>,
    window: &mut Window,
    cx: &mut App,
) {
    input.update(cx, |input, cx| {
        if input.focus_handle(cx).is_focused(window)
            && input.is_editable()
            && !input.is_composing()
            && input.selected_range().is_empty()
        {
            input.select_all(window, cx);
        }
    });
}

fn keyboard<M: InputModeKind>(
    id: &ElementId,
    input: &Entity<InputBaseState<M>>,
    words: Option<&SharedString>,
    window: &Window,
    cx: &mut App,
) -> gpui::FocusHandle {
    let state = input.read(cx);
    let keyboard = state.focus_handle(cx);
    let caret = (state.selected_range(), state.is_selection_reversed());
    let moved = super::pane_step::field(id, &keyboard, caret, words, window, cx);
    if let Some((range, reversed)) = moved {
        input.update(cx, |state, cx| {
            state.set_selected_range_with_direction(range, reversed, cx);
        });
    }
    keyboard
}

#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    prepared: Option<Entity<FieldState<InputMode>>>,
    value: SharedString,
    clear: Option<(ElementId, &'static str)>,
    set: FieldSettings,
}

#[derive(PartialEq)]
enum FieldFocus {
    Caret,
    Select,
    Typed,
}

#[derive(Default)]
struct FieldSettings {
    placeholder: SharedString,
    name: Option<SharedString>,
    warning: Option<SharedString>,
    masked: Option<SharedString>,
    disabled: bool,
    width: Option<gpui::Pixels>,
    on_change: Option<OnChange>,
    on_replay: Option<OnChange>,
    on_enter: Option<super::OnAct>,
    on_escape: Option<super::OnAct>,
    on_blur: Option<super::OnAct>,
    on_focused: Option<super::OnAct>,
    focus: Option<FieldFocus>,
    number: bool,
    text_type: Option<Type>,
    search: bool,
    tight: bool,
    /// Escape belongs to the panel around the search, and leaves the words.
    keeps_on_escape: bool,
    trailing: Option<AnyElement>,
    list_keys: Option<OnKey>,
    /// `list_keys` changes the words, as a step of a date does. The change is an edit of the DM.
    keys_edit: bool,
    list_copy: Option<OnCopy>,
}

/// Copies something else when no words are selected. False: there is nothing to copy.
type OnCopy = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

#[derive(Clone)]
pub(crate) struct SearchEdit {
    input: Entity<InputState>,
    pub words: SharedString,
}

impl SearchEdit {
    pub fn caret(&self, cx: &App) -> usize {
        let input = self.input.read(cx);
        if input.value() == self.words {
            input.cursor()
        } else {
            // The field has yet to receive the new words.
            self.words.len()
        }
    }

    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
    }

    pub fn replace(&self, words: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| {
            if input.value() == self.words && input.is_editable() && !input.is_composing() {
                input.replace_all(words, window, cx);
                input.focus(window, cx);
            }
        });
    }
}

pub fn roll(id: impl Into<ElementId>, typed: String, label: &str) -> TextField {
    TextField::new(id, typed)
        .placeholder("Enter a roll")
        .name(format!("Enter a roll for {label}"))
        .width(crate::gui::theme::XXL * 3.0)
}

pub fn roll_label(typed: &str, automatic: &str) -> String {
    if typed.trim().is_empty() {
        automatic.to_owned()
    } else {
        "Use roll".to_owned()
    }
}

impl TextField {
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
            value: value.into(),
            clear: None,
            set: FieldSettings::default(),
        }
    }

    fn state(&self, window: &mut Window, cx: &mut App) -> Entity<FieldState<InputMode>> {
        let (placeholder, masked) = (self.set.placeholder.clone(), self.set.masked.is_some());
        window.use_keyed_state(self.id.clone(), cx, |window, cx| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked)
            });
            FieldState::create(input, window, cx)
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

    pub(super) fn in_find_bar(
        mut self,
        row: Div,
        target: impl FnOnce(Entity<InputState>) -> super::find::Target,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let input = self.search_edit(window, cx).input;
        row.child(super::find::register(target(input))).child(self)
    }

    properties! {
        in set:
        search,
        tight,
        masked(text),
        keeps_on_escape,
        keys_edit,
        name(text),
        warning(Option<SharedString>),
        disabled(bool),
        width(gpui::Pixels),
        text_type(Type),
        placeholder(impl Into<SharedString>),
        list_keys(fn(&gpui::KeyDownEvent)),
        on_change(fn(&str)),
        // Takes the place of `on_change` for an Undo or a Redo in the field.
        on_replay(fn(&str)),
        on_enter(fn()),
        on_escape(fn()),
        on_focused(fn()),
        on_blur(fn()),
    }

    pub(super) fn has_warning(&self) -> bool {
        self.set.warning.is_some()
    }

    pub(super) fn list_copy(
        mut self,
        copy: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.set.list_copy = Some(Rc::new(copy));
        self
    }

    /// The panel around the field has its own use for Escape.
    pub(super) fn escape_is_taken(&self) -> bool {
        self.set.keeps_on_escape
    }

    pub fn focus(mut self, wanted: bool) -> Self {
        if wanted {
            self.set.focus = Some(FieldFocus::Caret);
        }
        self
    }

    pub fn focus_selected(mut self, wanted: bool) -> Self {
        if wanted {
            self.set.focus = Some(FieldFocus::Select);
        }
        self
    }

    /// Tab or a click selects the whole number.
    pub fn number(mut self) -> Self {
        self.set.number = true;
        self
    }

    /// Accept a keystroke sent here by the page as an edit of this field.
    pub fn focus_typed(mut self) -> Self {
        self.set.focus = Some(FieldFocus::Typed);
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.set.trailing = Some(trailing.into_any_element());
        self
    }

    pub fn with_browse(
        self,
        id: impl Into<ElementId>,
        configure: impl FnOnce(super::Button) -> super::Button,
    ) -> Div {
        with_button(self, configure(super::Button::quiet(id, "Browse…")))
    }

    pub fn clearable(mut self, id: impl Into<ElementId>, name: &'static str) -> Self {
        self.clear = Some((id.into(), name));
        self
    }
}

fn with_button(field: impl IntoElement, button: super::Button) -> Div {
    super::h_flex()
        .gap(S)
        .child(div().flex_1().min_w_0().child(field))
        .child(button)
}

/// A paste is visible only while its own button has the keyboard. A new paste starts hidden.
fn mask_button(
    id: ElementId,
    subject: SharedString,
    input: &Entity<InputState>,
    available: bool,
    replaced: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<super::Button> {
    let keyboard = super::focus::own_stop(&id, window, cx);
    let was_shown = !input.read(cx).presentation().is_masked();
    let shown = was_shown
        && available
        && !replaced
        && keyboard.is_focused(window)
        && window.is_window_active();
    // Dots and letters have different widths. Check the paste from its start and
    // give the editor its own view back unless the DM clicked a different letter.
    let position = window.use_keyed_state((id.clone(), "masked-position"), cx, |_, _| {
        (0, gpui::Point::default())
    });
    let input = input.clone();
    let toggle = move |window: &mut Window, cx: &mut App| {
        input.update(cx, |input, cx| {
            if input.presentation().is_masked() {
                position.update(cx, |at, _| *at = (input.cursor(), input.scroll_offset()));
                input.set_scroll_offset(Default::default(), cx);
            } else {
                let (caret, offset) = *position.read(cx);
                if !replaced && input.cursor() == caret {
                    input.set_scroll_offset(offset, cx);
                }
            }
            input.toggle_masked(window, cx);
        });
    };
    if was_shown && !shown {
        toggle(window, cx);
    }
    if !available {
        return None;
    }
    let (verb, other) = if shown {
        ("Hide", "Show")
    } else {
        ("Show", "Hide")
    };
    Some(
        super::Button::secondary(id, verb)
            .reserve_label(other)
            .name(format!("{verb} {subject}"))
            .selected(shown)
            .track(&keyboard)
            .on_click(move |_, window, cx| {
                window.focus(&keyboard, cx);
                toggle(window, cx);
                window.refresh();
            }),
    )
}

/// The button keeps focus. Each move overlaps the previous view, even for a narrow field.
fn read_paste(row: Div, input: Entity<InputState>) -> Div {
    row.on_key_down(move |event, _, cx| {
        let field = input.read(cx);
        if field.presentation().is_masked() || event.keystroke.modifiers.modified() {
            return;
        }
        let mut offset = field.scroll_offset();
        let half = field.input_bounds().size.width / 2.;
        // The input clamps this offset to its laid-out text.
        offset.x = match event.keystroke.key.as_str() {
            "home" => gpui::Pixels::ZERO,
            "end" => gpui::Pixels::MIN,
            "left" => offset.x + half,
            "right" => offset.x - half,
            _ => return,
        };
        input.update(cx, |input, cx| input.set_scroll_offset(offset, cx));
        cx.stop_propagation();
    })
}

/// Clear takes the words out of a field and leaves the keyboard in it.
pub(super) fn empty(field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    field.update(cx, |input, cx| {
        if !input.is_composing() && input.is_editable() {
            input.replace_all(SharedString::default(), window, cx);
        }
        input.focus(window, cx);
    });
}

/// GPUI lets the input finish its action before it dispatches the same press to key listeners.
/// The rendered context still says who owned that press. Stop it before a form or picker gets it.
pub(crate) fn stop_composing_escape(event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App) {
    let key = &event.keystroke;
    if key.key == "escape" && !key.modifiers.modified() && composing(window) {
        cx.stop_propagation();
    }
}

/// Escape first ends composition, then clears a search, then leaves the picker or panel.
pub(crate) fn keeps_escape(window: &Window) -> bool {
    // Only a search inside the open layer can take Escape before that layer closes.
    composing(window)
        || window
            .context_stack()
            .iter()
            .rev()
            .take_while(|context| !context.contains(super::menu::LAYER))
            .any(|context| context.contains("FilledSearch"))
}

/// A field or its enclosing form handles Escape.
pub(crate) fn has_own_escape(window: &Window) -> bool {
    in_context("OwnEscape", window)
}

pub(crate) fn in_context(name: &str, window: &Window) -> bool {
    let stack = window.context_stack();
    stack.iter().any(|context| context.contains(name))
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self
            .prepared
            .clone()
            .unwrap_or_else(|| self.state(window, cx));
        let (value, set) = (self.value, self.set);
        let replaced = set.masked.is_some() && state.read(cx).last != value;
        let left = set.on_blur.clone();
        state.update(cx, |state, cx| {
            state.on_blur = set.on_blur;
            state.on_change = set.on_change;
            state.on_replay = set.on_replay;
            state.number = set.number;
            state.one_line = true;
            state.show(&value, set.focus == Some(FieldFocus::Typed), window, cx);
        });
        let input = state.read(cx).input.clone();
        input.update(cx, |input, cx| {
            input.set_disabled(set.disabled, cx);
            if input.presentation().placeholder() != &set.placeholder {
                input.set_placeholder(set.placeholder.clone(), window, cx);
            }
        });
        if set.focus.is_some() || super::pane_step::requested(&self.id, window, cx) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        if set.focus == Some(FieldFocus::Typed) {
            // Also when the page sent the words that were there, selected: the next key goes on.
            input.update(cx, |input, cx| {
                input.set_selected_range(value.len()..value.len(), cx);
            });
        }
        if set.focus == Some(FieldFocus::Select) {
            window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
        }
        let words = set.masked.is_none().then_some(&value);
        let keyboard = keyboard(&self.id, &input, words, window, cx);
        let focused = keyboard.is_focused(window);
        if let Some(left) = left.filter(|_| focused) {
            super::menu::writes_in(&keyboard, left, window, cx);
        }
        #[cfg(test)]
        if focused {
            FOCUSED_INPUT.with(|kept| *kept.borrow_mut() = Some(input.clone()));
        }
        if focused && let Some(on_focused) = &set.on_focused {
            on_focused(window, cx);
        }
        let name = set.name.unwrap_or_else(|| set.placeholder.clone());
        let ty = set.text_type.unwrap_or(Type::Body);
        let mut element = Input::new(&input)
            .appearance(false)
            .aria_label(name.clone())
            .disabled(set.disabled)
            .text_size(ty.size_px())
            .when(ty.line_px() > Type::Body.line_px(), |input| {
                input.line_height(ty.line_px()).py_0()
            })
            .px_0();
        if let Some(reason) = set.warning {
            element = element.aria_description(reason);
        }
        let button = if let Some(subject) = set.masked {
            // A focused input is always masked. Keep the value private for screen readers
            // when the button reveals it, without inviting password autofill while typing.
            if !focused {
                element = element.content_type(InputContentType::Password);
            }
            mask_button(
                (self.id.clone(), "visibility").into(),
                subject,
                &input,
                !value.is_empty() && !set.disabled,
                replaced,
                window,
                cx,
            )
        } else {
            None
        };
        let inset = if set.tight { XS } else { S };
        let mut frame = frame(focused, CONTROL_HEIGHT, false)
            .h(CONTROL_HEIGHT)
            .px(inset)
            .ty(ty)
            .text_color(colors().text)
            .when(set.search, |frame| {
                let icon = super::icon(crate::gui::icons::SEARCH, ty, colors().muted);
                frame.child(icon.flex_none().pr(S))
            });
        let mut escape = set.on_escape;
        let clear = self.clear.or_else(|| {
            let id = (self.id.clone(), "clear").into();
            set.search.then_some((id, "Clear search"))
        });
        let clear = clear.map(|(id, name)| {
            let slot = div()
                .flex_none()
                .w(crate::gui::theme::Density::Read.control());
            if set.disabled || value.is_empty() {
                return slot;
            }
            let field = input.clone();
            let clear: super::OnAct = Rc::new(move |window, cx| empty(&field, window, cx));
            if !set.keeps_on_escape {
                escape = Some(clear.clone());
            }
            slot.child(
                super::IconButton::new(id, crate::gui::icons::CLOSE, name)
                    .on_click(move |_, window, cx| clear(window, cx)),
            )
        });
        let composing = input.read(cx).is_composing();
        let mut context = input_context(TYPING, composing);
        if !composing {
            let edits = &state.read(cx).edits;
            let next = [false, true].map(|redo| edits.next(redo));
            if next == [None, None] {
                context.add(UNEDITED);
            } else if clear.is_some() || set.trailing.is_some() {
                frame = undo_from_control(frame, input.clone());
            }
            for (name, order) in EDITED.into_iter().zip(next) {
                if let Some(order) = order {
                    context.set(name, order.word());
                }
            }
        }
        if escape.is_some() {
            context.add("OwnEscape");
        }
        if set.search && !set.keeps_on_escape && !set.disabled && !value.is_empty() {
            context.add("FilledSearch");
        }
        if set.number && !set.disabled {
            let (pressed, released) = (state.clone(), state.clone());
            frame = frame
                .capture_any_mouse_down(move |down, window, cx| {
                    pressed.update(cx, |field, cx| {
                        let input = field.input.read(cx);
                        let first = down.button == gpui::MouseButton::Left
                            && down.click_count == 1
                            && !down.modifiers.modified()
                            && !input.focus_handle(cx).is_focused(window)
                            && !input.is_composing();
                        field.first_press = first.then_some(down.position);
                    });
                })
                .on_mouse_up(gpui::MouseButton::Left, move |up, window, cx| {
                    let at = released.update(cx, |field, _| field.first_press.take());
                    if at.is_some_and(|at| !past_slop(at, up.position)) {
                        let field = released.read(cx).input.clone();
                        select_number(&field, window, cx);
                    }
                });
        }
        frame = replays(frame.key_context(context), &state);
        // Clear and the trailing control take their own keys. Only the input submits
        // or chooses a row. Escape still leaves or clears the whole field.
        let mut words = div()
            .relative()
            .flex_1()
            .min_w_0()
            .child(element)
            .child(super::on_prepaint(super::menu::passes));
        if let Some(keys) = set.list_keys {
            let (input, state) = (input.clone(), state.clone());
            words = words.capture_key_down(move |event, window, cx| {
                if !input.read(cx).is_composing() {
                    state.update(cx, |state, _| state.page_key = set.keys_edit);
                    keys(event, window, cx);
                }
            });
        }
        let on_key = |target: Div, key: &'static str, act: Option<super::OnAct>| {
            // The input can finish composing before this key reaches the field.
            let Some(act) = act.filter(|_| !composing) else {
                return target;
            };
            let (input, state) = (input.clone(), state.clone());
            target.on_key_down(move |event, window, cx| {
                if event.keystroke.key == key
                    && !event.keystroke.modifiers.modified()
                    && !input.read(cx).is_composing()
                {
                    if takes_step(&act, window, cx) {
                        state.update(cx, |state, cx| state.end_edits(window, cx));
                    }
                    cx.stop_propagation();
                }
            })
        };
        words = on_key(words, "enter", set.on_enter);
        frame = on_key(frame, "escape", escape);
        #[cfg(test)]
        let words = target(words, format!("{name} words"));
        frame = frame
            .child(words)
            .children(clear)
            .children(set.trailing)
            .child(caret_in_view(input.clone()))
            .child(caret_mark(input.clone(), SelectionEnds::BOTH));
        if set.search {
            frame = frame.child(super::find::register(super::find::Target::Search(
                self.id.clone(),
                input.clone(),
            )));
        }
        frame = match set.width {
            Some(width) => frame.w(width),
            None => frame.w_full(),
        };
        if let Some(copy) = set.list_copy {
            let input = input.clone();
            frame = frame.capture_action(move |_: &gpui_component::input::Copy, window, cx| {
                if input.read(cx).selected_range().is_empty() && copy(window, cx) {
                    cx.stop_propagation();
                }
            });
        }
        let frame = super::row_control(frame)
            .children(super::focus::field_ask(&keyboard, window, cx))
            .children(focused.then(super::focus::keep_field_visible));
        #[cfg(test)]
        let frame = if value.is_empty() && !set.placeholder.is_empty() {
            let hint = input.read(cx).presentation().placeholder().clone();
            target(frame, format!("Hint for {name}: {hint}"))
        } else {
            frame
        };
        let frame = super::control_as(frame, &self.id, name, gpui::Role::TextInput);
        let frame = target(frame, element_name(&self.id));
        match button {
            Some(button) => read_paste(with_button(frame, button), input),
            None => frame,
        }
    }
}

#[derive(IntoElement)]
pub struct TextEditor {
    id: ElementId,
    value: SharedString,
    set: EditorSettings,
}

#[derive(Default, PartialEq)]
enum Surface {
    #[default]
    Field,
    Document,
    Inset,
}

#[derive(Default)]
struct EditorSettings {
    name: Option<SharedString>,
    /// 4 when the page gives none.
    rows: Option<usize>,
    wrapped_line: Option<super::OnAct>,
    mono: bool,
    surface: Surface,
    on_change: Option<OnChange>,
    focus: bool,
    caret: Option<usize>,
    typed: bool,
    handle: Option<EditorHandle>,
    text_type: Option<Type>,
    read_only: bool,
    links: Option<Links>,
}

#[derive(Clone, Default)]
pub(super) struct Links {
    pub(super) from: Option<crate::lookup::NoteFile>,
    pub(super) on_note: Option<OnChange>,
    pub(super) on_table: Option<super::markdown::OnTable>,
}

#[derive(Clone)]
pub struct EditorHandle(Entity<FieldState<TextareaMode>>, Entity<TextareaState>);

impl EditorHandle {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx));
        let state = cx.new(|cx| FieldState::create(input.clone(), window, cx));
        Self(state, input)
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.1.read(cx).cursor()
    }

    pub fn set_caret(&self, at: usize, cx: &mut App) {
        self.select(at..at, cx);
    }

    pub fn select(&self, range: Range<usize>, cx: &mut App) {
        self.1
            .update(cx, |input, cx| input.set_selected_range(range, cx));
    }

    pub fn selected(&self, cx: &App) -> (Range<usize>, bool) {
        let input = self.1.read(cx);
        (input.selected_range(), input.is_selection_reversed())
    }

    #[cfg(test)]
    pub fn compose(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.1.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    }

    #[cfg(test)]
    pub fn commit(&self, text: &str, window: &mut Window, cx: &mut App) {
        use gpui::EntityInputHandler as _;
        self.1.update(cx, |input, cx| {
            input.replace_text_in_range(None, text, window, cx);
        });
    }

    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.1.read(cx).range_to_bounds(&(at..at))
    }

    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.1.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.1.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn words(&self, cx: &App) -> SharedString {
        self.1.read(cx).value()
    }

    pub fn show_words(&self, words: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let words = words.into();
        self.0.update(cx, |state, cx| {
            state.show(&words, !state.last.is_empty(), window, cx)
        });
    }
}

impl TextEditor {
    pub fn new(id: impl Into<ElementId>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            set: EditorSettings::default(),
        }
    }

    pub(crate) fn wrapped_line(mut self, enter: super::OnAct) -> Self {
        self.set.rows = Some(2);
        self.set.wrapped_line = Some(enter);
        self
    }

    properties! {
        in set:
        read_only(bool),
        focus(bool),
        mono,
        name(text),
        rows(usize),
        text_type(Type),
        on_change(fn(&str)),
    }

    /// Where the caret goes when the page gives the editor the keyboard. None is after the words.
    pub fn caret(mut self, at: Option<usize>) -> Self {
        self.set.caret = at;
        self
    }

    /// As `TextField::focus_typed`: the caret stands after the letter, and Undo takes it back.
    pub fn focus_typed(mut self) -> Self {
        (self.set.focus, self.set.typed) = (true, true);
        self
    }

    pub fn fill(mut self) -> Self {
        self.set.surface = Surface::Document;
        self
    }

    /// Fill a surface whose reading text starts one small space from the edge.
    pub fn inset(mut self) -> Self {
        self.set.surface = Surface::Inset;
        self
    }

    pub fn follow_links(mut self, from: Option<crate::lookup::NoteFile>) -> Self {
        self.set.links.get_or_insert_default().from = from;
        self
    }

    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.set.links.get_or_insert_default().on_note = Some(Rc::new(handler));
        self
    }

    pub fn handle(mut self, handle: &EditorHandle) -> Self {
        self.set.handle = Some(handle.clone());
        self
    }
}

impl RenderOnce for TextEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let set = self.set;
        let rows = set.rows.unwrap_or(4);
        let state = match &set.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                let input = cx.new(|cx| {
                    let input = TextareaState::new(window, cx);
                    if set.wrapped_line.is_some() {
                        input.auto_grow(rows, 4)
                    } else {
                        input.rows(rows)
                    }
                });
                FieldState::create(input, window, cx)
            }),
        };
        state.update(cx, |state, cx| {
            state.on_change = set.on_change;
            state.show(&self.value, set.typed, window, cx);
        });
        let input = state.read(cx).input.clone();
        if set.focus {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                // The words that the page sent have the caret at their end already.
                if !set.typed {
                    let end = self.value.len();
                    let at = set
                        .caret
                        .map_or(end, |at| self.value.floor_char_boundary(at.min(end)));
                    input.set_selected_range(at..at, cx);
                }
            });
        }
        let keyboard = keyboard(&self.id, &input, Some(&self.value), window, cx);
        let focused = keyboard.is_focused(window);
        let plain = if set.mono { Type::Mono } else { Type::Body };
        let ty = set.text_type.unwrap_or(plain);
        let name = set.name.unwrap_or_default();
        let height = ty.line_px() * rows as f32;
        let area = Textarea::new(&input)
            .appearance(false)
            .readonly(set.read_only)
            .aria_label(name.clone());
        let fill = set.surface != Surface::Field;
        let inset = set.surface == Surface::Inset;
        let small = gpui_component::Size::Small;
        let area = area.when(inset, |area| area.with_size(small));
        let area = match (&set.wrapped_line, fill) {
            (Some(_), _) => area,
            (None, true) => area.h_full(),
            _ => area.h(height + gpui_component::Size::default().input_py() * 2.0),
        };
        let area = area
            .font(ty.font())
            .text_size(ty.size_px())
            .line_height(ty.line_px());
        let mut frame = frame(focused, height, fill)
            .key_context(input_context(TYPING, input.read(cx).is_composing()))
            .ty(ty)
            .text_color(colors().text)
            .items_start()
            .w_full()
            .child(area)
            .child(caret_in_view(input.clone()))
            .child(caret_mark(input.clone(), SelectionEnds::BOTH))
            .child(super::on_prepaint(super::menu::passes))
            .when(fill, |frame| frame.h_full().min_h_0())
            .when(inset, |frame| {
                frame
                    .border_0()
                    .px(S - small.input_px())
                    .py(S - small.input_py())
            });
        if let Some(enter) = set.wrapped_line {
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
                        super::key_table::submitted(window, cx);
                        enter(window, cx);
                        cx.stop_propagation();
                    }
                });
        }
        if let Some(links) = set.links.clone() {
            let whole = field_link_at(&input, links.from.clone());
            frame = follow_links_in(frame, &input, links, whole, None);
        }
        frame = replays(tab_keys(frame), &state);
        let frame = frame.children(super::focus::field_ask(&keyboard, window, cx));
        let frame = super::control_as(frame, &self.id, name, gpui::Role::TextInput);
        target(frame, element_name(&self.id))
    }
}

const CLICK_SLOP: gpui::Pixels = gpui::px(3.0);

pub(super) fn past_slop(at: gpui::Point<gpui::Pixels>, now: gpui::Point<gpui::Pixels>) -> bool {
    (now.x - at.x).abs().max((now.y - at.y).abs()) > CLICK_SLOP
}

fn tab_keys(frame: Div) -> Div {
    use gpui_component::input::{IndentInline, OutdentInline};
    frame
        .capture_action(|_: &IndentInline, window, cx| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window, cx| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
}

pub(super) fn follow_links_in(
    frame: Div,
    input: &Entity<TextareaState>,
    links: Links,
    whole: LinkAt,
    repair: Option<RepairLink>,
) -> Div {
    let input = input.clone();
    frame
        .relative()
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            let Some((byte, target)) = link_press(&input, &whole, event, window, cx) else {
                return;
            };
            if !missing_link(&target, &links, cx) {
                let to = note_of(&target, &links, cx);
                if !super::link::beside(to.as_ref(), event.modifiers, window, cx) {
                    follow_link(target, &links, window, cx);
                }
            } else if let Some(repair) = &repair {
                repair(byte, window, cx);
            }
        })
}

pub(super) fn link_press(
    input: &Entity<TextareaState>,
    whole: &LinkAt,
    event: &gpui::MouseDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> Option<(usize, super::markdown::LinkTarget)> {
    let keys = event.modifiers;
    if !keys.secondary(cx) || keys.shift || keys.alt {
        return None;
    }
    let byte = character_at_point(input, event.position, window, cx)?;
    Some((byte, whole(byte, cx)?))
}

pub(super) type LinkAt = Rc<dyn Fn(usize, &App) -> Option<super::markdown::LinkTarget>>;
pub(super) type RepairLink = Rc<dyn Fn(usize, &mut Window, &mut App)>;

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

fn field_link_at(input: &Entity<TextareaState>, from: Option<crate::lookup::NoteFile>) -> LinkAt {
    let input = input.clone();
    Rc::new(move |byte, cx| {
        super::markdown_source::link_at(&input.read(cx).value(), byte, from.as_ref(), cx)
    })
}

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
    let mut units = 0;
    let byte = words.char_indices().find_map(|(byte, letter)| {
        let here = units >= at;
        units += letter.len_utf16();
        here.then_some(byte)
    })?;
    if position.x < input.read(cx).range_to_bounds(&(byte..byte))?.left() {
        return None;
    }
    Some(byte)
}

/// The note or the entry that a link leads to, or the choices among several.
pub(super) fn note_of(
    target: &super::markdown::LinkTarget,
    links: &Links,
    cx: &App,
) -> Option<super::link_card::Destination> {
    let super::markdown::LinkTarget::Note(note) = target else {
        return None;
    };
    let index = super::markdown::link_index_of(cx);
    let from = links.from.as_ref();
    let to = super::link_card::Destination::from_note(index.as_deref(), note, from);
    super::link::has_place_beside(&to).then_some(to)
}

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
            if let Some(on_note) = &links.on_note {
                on_note(&note, window, cx);
            } else if let Some(host) = cx.try_global::<super::markdown::Host>() {
                crate::markdown_view::send_note_link(&host.0, note, links.from.clone());
            }
            window.refresh();
        }
        LinkTarget::Missing(_) | LinkTarget::Lookup(_) | LinkTarget::Roll(_) => {}
    }
}

pub(super) struct AreaLines {
    pub shown: Range<usize>,
    bounds: gpui::Bounds<gpui::Pixels>,
    line: gpui::Pixels,
}

impl AreaLines {
    /// The wrap map knows the row even when the page has not drawn it yet.
    pub fn top(input: &TextareaState, at: usize) -> Option<gpui::Pixels> {
        let map = input.display_map();
        let row = map.offset_to_display_row(at.min(map.text().len()), false);
        Some(input.input_bounds().top() + input.line_height()? * row as f32)
    }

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

    pub fn each(
        &self,
        input: &TextareaState,
        range: &Range<usize>,
        mut mark: impl FnMut(gpui::Bounds<gpui::Pixels>),
    ) {
        // A passage can run across the view with one or both ends off screen.
        let range = range.start.max(self.shown.start)..range.end.min(self.shown.end);
        if range.is_empty() {
            return;
        }
        let Some(mut part) = input.range_to_bounds(&range) else {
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

pub const CARET_WIDTH: gpui::Pixels = gpui::px(2.0);

/// A selection can run across several parts of a note. Only mark the two outer ends.
#[derive(Clone, Copy)]
pub(super) struct SelectionEnds {
    pub start: bool,
    pub end: bool,
}

impl SelectionEnds {
    pub const BOTH: Self = Self {
        start: true,
        end: true,
    };

    pub fn in_part<T: Ord>(selected: &Range<T>, part: &Range<T>) -> Self {
        Self {
            start: part.start <= selected.start,
            end: selected.end <= part.end,
        }
    }
}

/// The fixed end of a selection has a thinner line than the caret.
pub(super) fn selection_edge(
    mut bounds: gpui::Bounds<gpui::Pixels>,
    right: bool,
    window: &mut Window,
) {
    if right {
        bounds.origin.x = bounds.right() - HAIRLINE_WIDTH;
    }
    bounds.size.width = HAIRLINE_WIDTH;
    window.paint_quad(gpui::fill(bounds, colors().accent_fill));
}

pub(super) fn caret_mark<M: InputModeKind>(
    input: Entity<InputBaseState<M>>,
    ends: SelectionEnds,
) -> impl IntoElement {
    super::on_paint(move |_, window, cx| {
        let field = input.read(cx);
        let writing = field.focus_handle(cx).is_focused(window)
            && window.is_window_active()
            && !field.presentation().is_disabled();
        let caret = field.prepaint_caret_geometry().filter(|_| writing);
        let selected = field.selected_range();
        if !selected.is_empty() && !field.is_composing() && field.has_selection_focus(window, cx) {
            // A menu keeps the selection but hides the caret.
            let bounds = field.input_bounds();
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                for (show, byte, right) in [
                    (ends.start, selected.start, false),
                    (ends.end, selected.end, true),
                ] {
                    if !show || caret.is_some() && right != field.is_selection_reversed() {
                        continue;
                    }
                    // The layout of a masked field holds one bullet per character.
                    let byte = if field.presentation().is_masked() {
                        use gpui_base::input::RopeExt as _;
                        field.text().offset_to_char_index(byte) * '•'.len_utf8()
                    } else {
                        byte
                    };
                    if let Some(end) = field.range_to_bounds(&(byte..byte)) {
                        selection_edge(end, right, window);
                    }
                }
            });
        }
        let Some(at) = caret else {
            return;
        };
        paint_caret(at.cursor_bounds(), at.input_bounds(), window);
        #[cfg(test)]
        if selected.is_empty() {
            let view = window.content_mask().bounds;
            super::probe::note_caret((at.cursor_bounds(), at.input_bounds(), view));
        }
        super::results::caret_at(at.cursor_bounds(), selected, window, cx);
    })
}

/// The DM sees the words that they write: a move of the caret brings its line into view, or the
/// whole of a field with one line.
fn caret_in_view<M: InputModeKind>(input: Entity<InputBaseState<M>>) -> impl IntoElement {
    super::on_prepaint(move |field, window, cx| {
        let state = input.read(cx);
        let at = state.prepaint_caret_geometry();
        let at = at.filter(|_| state.focus_handle(cx).is_focused(window));
        let Some(at) = at.filter(|_| super::pane_step::caret_moved(window, cx)) else {
            return;
        };
        let line = at.cursor_bounds().intersect(&at.input_bounds());
        if field.size.height < line.size.height * 3. {
            window.request_autoscroll(field);
        } else if !line.is_empty() {
            window.request_autoscroll(line);
        }
    })
}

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
    static FOCUSED_INPUT: std::cell::RefCell<Option<Entity<InputState>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn focused_input() -> Entity<InputState> {
    FOCUSED_INPUT
        .with(|kept| kept.borrow().clone())
        .expect("a field with the keyboard")
}

/// Read the actual mask of this field after the keyboard has moved to a button.
#[cfg(test)]
pub(crate) fn field_mask() -> impl Fn(&App) -> bool {
    let input = focused_input();
    move |cx| input.read(cx).presentation().is_masked()
}

/// Which whole characters of a shown paste fit in the field, without returning its words.
#[cfg(test)]
pub(crate) fn visible_paste() -> impl Fn(&App) -> Range<usize> {
    let input = focused_input();
    move |cx| {
        let input = input.read(cx);
        assert!(!input.presentation().is_masked());
        let room = input.input_bounds();
        let words = input.value();
        let mut visible = words.char_indices().filter_map(|(start, ch)| {
            let bytes = start..start + ch.len_utf8();
            let at = input.range_to_bounds(&bytes)?;
            (at.size.width > gpui::px(0.) && at.left() >= room.left() && at.right() <= room.right())
                .then_some(bytes)
        });
        let first = visible.next().expect("at least one whole character");
        first.start..visible.next_back().unwrap_or(first).end
    }
}

#[cfg(test)]
pub(crate) fn compose_in_focused_field(text: &str, window: &mut Window, cx: &mut App) {
    use gpui::EntityInputHandler as _;
    focused_input().update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

const TYPING: &str = "SplatTextField";
pub(super) const UNEDITED: &str = "SplatUneditedField";
/// The place of the edit that Undo takes next, and of the one that Redo takes.
const EDITED: [&str; 2] = ["SplatFieldUndo", "SplatFieldRedo"];
const COMPOSING: &str = "Composing";

pub(super) fn input_context(name: &'static str, composing: bool) -> gpui::KeyContext {
    let mut context = gpui::KeyContext::default();
    context.add(name);
    if composing {
        context.add(COMPOSING);
    }
    context
}

/// The keyboard is in a field of one line or a note that the DM has not edited, so it has no Undo or
/// Redo of its own. A document (`TextEditor`) always keeps its keys.
pub(super) fn unedited(window: &Window) -> bool {
    in_context(UNEDITED, window)
}

/// The place among the acts of the edit that the field with the keyboard takes next.
pub(crate) fn next_edit(redo: bool, window: &Window) -> Option<ResultOrder> {
    let stack = window.context_stack();
    let words = stack.iter().find_map(|c| c.get(EDITED[usize::from(redo)]));
    words.and_then(|words| ResultOrder::of_word(words))
}

pub(super) fn edited(window: &Window) -> bool {
    EDITED.iter().any(|name| in_context(name, window))
}

/// The control has no Input binding. Dispatch to the input without moving focus, so the window
/// can take a newer act first, exactly as it does when the DM types.
fn undo_from_control(frame: Div, field: Entity<InputState>) -> Div {
    frame.on_key_down(move |event, window, cx| {
        let input = field.read(cx);
        let keyboard = input.focus_handle(cx);
        if !keyboard.is_focused(window)
            && input.is_editable()
            && !input.is_composing()
            && let Some(redo) = super::undo_key::direction(event, cx)
            && !super::menu::behind_layer(&keyboard, window, cx)
        {
            keyboard.dispatch_action(if redo { &Redo } else { &Undo }, window, cx);
            cx.stop_propagation();
        }
    })
}

/// The field knows which changes are an Undo or a Redo of its own. They come after the press, in the
/// same turn.
fn replays<M: InputModeKind>(frame: Div, state: &Entity<FieldState<M>>) -> Div {
    let press = |redo| {
        let state = state.clone();
        move |cx: &mut App| {
            state.update(cx, |state, _| state.replay = Some(redo));
            let state = state.downgrade();
            let end = move |cx: &mut App| drop(state.update(cx, |state, _| state.replay = None));
            cx.defer(move |cx| cx.defer(end));
        }
    };
    let (undo, redo) = (press(false), press(true));
    frame
        .capture_action(move |_: &Undo, _, cx| undo(cx))
        .capture_action(move |_: &Redo, _, cx| redo(cx))
}

pub(crate) fn composing(window: &Window) -> bool {
    in_context(COMPOSING, window)
}

/// A key that only moves the caret among the letters, so no act comes from it.
pub(crate) fn moves_caret(key: &gpui::Keystroke, window: &Window) -> bool {
    let moves = matches!(&*key.key, "left" | "right" | "home" | "end");
    moves && !key.modifiers.alt && typing(window)
}

pub fn typing(window: &Window) -> bool {
    in_context(TYPING, window) || in_context("NoteEditor", window)
}

pub(super) fn in_note(window: &Window) -> bool {
    in_context("NoteEditor", window)
}

/// `fill`: a document. It has no box and no ring, and its text cursor shows the keyboard.
pub(super) fn frame(focused: bool, height: gpui::Pixels, fill: bool) -> Div {
    let c = colors();
    #[cfg(test)]
    let probe = focused.then(super::focus::probe_focused);
    #[cfg(not(test))]
    let probe: Option<gpui::Empty> = None;
    div()
        .children(probe)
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
        .when(focused && !fill, |frame| {
            let ring = super::focus::stroke(c.focus).size_auto();
            frame.child(ring.inset(-HAIRLINE_WIDTH))
        })
}

impl TextField {
    pub fn field(
        mut self,
        caption: impl Into<SharedString>,
        warning: Option<SharedString>,
        help: Option<SharedString>,
    ) -> Div {
        let caption = caption.into();
        self.set.name.get_or_insert_with(|| caption.clone());
        self.set.warning = warning.clone();
        field_block(caption, self, warning, help, None)
    }
}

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
            block.child(super::Message::new(super::Tone::Error, words).small())
        })
}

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

    #[test]
    fn edit_markdown_and_follow_links() {
        let mut shell = Shell::new("gpui-source-links", Seed::World);
        shell.expect_index();
        shell.inspect(|cx| {
            let at = |text: &str| crate::gui::kit::markdown_source::link_at(text, 3, None, cx);
            assert_eq!(at("[[Guide.pdf|the guide]]"), None);
            assert!(at("[[Guide.pdf.md|the notes]]").is_some());
        });
        let text = format!("Ride to [[Verori|The home country]]\n{MARK}\n");
        let model = Rc::new(RefCell::new(text.clone()));
        let handle = shell.update(|_, window, cx| EditorHandle::new(window, cx));
        let shown = handle.clone();
        let words = model.clone();
        shell.show_preview(Rc::new(move |_, _, _| {
            let typed = words.clone();
            TextEditor::new("source-editor", words.borrow().clone())
                .on_change(move |now, _, _| *typed.borrow_mut() = now.to_owned())
                .handle(&shown)
                .name("Source editor")
                .rows(8)
                .follow_links(None)
                .into_any_element()
        }));
        shell.click("Source editor");
        let start = text.find(MARK).unwrap();
        shell.update(|_, _, cx| handle.select(start..start + MARK.len(), cx));
        let act = crate::design::ResultOrder::issue();
        shell.press("backspace");
        assert_eq!(*model.borrow(), text.replace(MARK, ""));
        let typed = shell.read_window(super::typed);
        assert!(typed > Some(act), "the words are newer than the act");
        shell.press("secondary-z");
        assert_eq!(*model.borrow(), text);
        shell.update(|_, window, cx| {
            handle.set_caret(start, cx);
            handle.compose("a", window, cx);
        });
        shell.update(|_, window, cx| handle.commit("雨", window, cx));
        assert_eq!(*model.borrow(), text.replace(MARK, &format!("雨{MARK}")));
        shell.press("secondary-z");
        assert_eq!(shell.inspect(|cx| handle.words(cx)), text);
        let home = shell
            .inspect(|cx| handle.bounds_at(text.find("home").unwrap() + 2, cx))
            .unwrap();
        let home = point(home.left() + px(1.), home.center().y);
        let key = shell.update(|_, _, cx| Modifiers::secondary_key(cx));
        shell.click_at(home);
        assert!(!shell.read_app(|app| app.lookup.open));
        shell.click_at_with(home, key);
        assert!(shell.read_app(|app| app.lookup.open));
        assert_eq!(*model.borrow(), text);
    }
}
