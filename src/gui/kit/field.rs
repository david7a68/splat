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
use gpui_base::input::{InputBaseState, InputMode, InputModeKind, TextareaMode};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use std::ops::Range;
use std::rc::Rc;

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;

struct FieldState<M: InputModeKind> {
    input: Entity<InputBaseState<M>>,
    last: SharedString,
    on_change: Option<OnChange>,
    on_blur: Option<super::OnAct>,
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
                        if let Some(on_blur) = this.on_blur.clone() {
                            on_blur(window, cx);
                        }
                    }
                    InputEvent::Change if now != this.last => {
                        this.last = now.clone();
                        if let Some(change) = &this.on_change {
                            change(&now, window, cx);
                        }
                    }
                    _ => {}
                }
            },
        );
        Self {
            input,
            last: SharedString::default(),
            on_change: None,
            on_blur: None,
            _changes: changes,
        }
    }

    /// `own` words are an edit of the field, which its Undo steps through.
    fn show(
        &mut self,
        words: &SharedString,
        own: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if *words == self.last {
            return;
        }
        let own = own && !self.last.is_empty();
        self.last = words.clone();
        self.input.update(cx, |input, cx| match own {
            true => input.replace_all(words.clone(), window, cx),
            false => input.set_value(words.clone(), window, cx),
        });
    }
}

#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    prepared: Option<Entity<FieldState<InputMode>>>,
    value: SharedString,
    placeholder: SharedString,
    name: Option<SharedString>,
    warning: Option<SharedString>,
    masked: bool,
    disabled: bool,
    width: Option<gpui::Pixels>,
    on_change: Option<OnChange>,
    on_enter: Option<super::OnAct>,
    on_escape: Option<super::OnAct>,
    on_blur: Option<super::OnAct>,
    on_focused: Option<super::OnAct>,
    focus: Option<FocusAt>,
    text_type: Option<Type>,
    search: bool,
    tight: bool,
    compact: bool,
    clear: Option<(ElementId, &'static str)>,
    on_clear: Option<super::OnAct>,
    trailing: Option<AnyElement>,
    list_keys: Option<ListKeys>,
}

type ListKeys = Rc<dyn Fn(&gpui::KeyDownEvent, &mut Window, &mut App)>;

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
    pub(super) fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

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
            placeholder: SharedString::default(),
            name: None,
            warning: None,
            masked: false,
            disabled: false,
            width: None,
            on_change: None,
            on_enter: None,
            on_escape: None,
            on_blur: None,
            on_focused: None,
            focus: None,
            text_type: None,
            search: false,
            tight: false,
            compact: false,
            clear: None,
            on_clear: None,
            trailing: None,
            list_keys: None,
        }
    }

    fn state(&self, window: &mut Window, cx: &mut App) -> Entity<FieldState<InputMode>> {
        let (placeholder, masked) = (self.placeholder.clone(), self.masked);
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

    event_handler!(list_keys(&gpui::KeyDownEvent));

    properties! {
        search,
        tight,
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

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

    pub fn clearable(mut self, id: impl Into<ElementId>, name: &'static str) -> Self {
        self.clear = Some((id.into(), name));
        self
    }

    // An act of the page's own in place of an empty field, which Clear then always offers.
    event_handler!(on_clear());

    properties! { placeholder(impl Into<SharedString>), }

    properties! {
        name(text),
        masked,
        disabled(bool),
    }

    properties! { width(gpui::Pixels), }

    pub(super) fn warning(mut self, warning: Option<SharedString>) -> Self {
        self.warning = warning;
        self
    }

    pub fn on_change(mut self, change: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(change));
        self
    }

    event_handler!(on_enter());

    event_handler!(on_escape());

    event_handler!(on_focused());

    event_handler!(on_blur());

    pub fn focus(mut self, focus: bool) -> Self {
        if focus {
            self.focus = Some(FocusAt::End);
        }
        self
    }

    properties! { text_type(Type), }

    pub fn focus_selected(mut self, focus: bool) -> Self {
        if focus {
            self.focus = Some(FocusAt::All);
        }
        self
    }
}

#[derive(Clone, Copy)]
enum FocusAt {
    End,
    All,
}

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
        let value = self.value;
        state.update(cx, |state, cx| {
            state.on_blur = self.on_blur;
            state.on_change = self.on_change;
            state.show(&value, false, window, cx);
        });
        let input = state.read(cx).input.clone();
        input.update(cx, |input, cx| {
            input.set_disabled(self.disabled, cx);
            if input.presentation().placeholder() != &self.placeholder {
                input.set_placeholder(self.placeholder.clone(), window, cx);
            }
        });
        if let Some(at) = self.focus {
            input.update(cx, |input, cx| input.focus(window, cx));
            if matches!(at, FocusAt::All) {
                window.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
            }
        }
        let keyboard = input.read(cx).focus_handle(cx);
        let focused = keyboard.is_focused(window);
        #[cfg(test)]
        if focused {
            FOCUSED_INPUT.with(|kept| *kept.borrow_mut() = Some(input.clone()));
        }
        if focused && let Some(on_focused) = &self.on_focused {
            on_focused(window, cx);
        }
        let name = self.name.unwrap_or_else(|| self.placeholder.clone());
        let ty = self.text_type.unwrap_or(Type::Body);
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
                    super::icon(crate::gui::icons::SEARCH, ty, colors().muted)
                        .flex_none()
                        .pr(S),
                )
            });
        let mut escape = self.on_escape;
        let clear = self.clear.or_else(|| {
            let id = (self.id.clone(), "clear").into();
            self.search.then_some((id, "Clear search"))
        });
        let clear = clear.map(|(id, name)| {
            let slot = div()
                .flex_none()
                .w(crate::gui::theme::Density::Read.control());
            if self.disabled || value.is_empty() && self.on_clear.is_none() {
                return slot;
            }
            let field = input.clone();
            let own = self.on_clear.clone();
            let clear: super::OnAct = Rc::new(move |window, cx| {
                field.update(cx, |input, cx| {
                    if own.is_none() && !input.is_composing() && input.is_editable() {
                        input.replace_all(SharedString::default(), window, cx);
                    }
                    input.focus(window, cx);
                });
                if let Some(own) = &own {
                    own(window, cx);
                }
            });
            if self.on_clear.is_none() {
                escape = Some(clear.clone());
            }
            slot.child(
                super::IconButton::new(id, crate::gui::icons::CLOSE, name)
                    .on_click(move |_, window, cx| clear(window, cx)),
            )
        });
        if self.search && self.on_clear.is_none() && !self.disabled && !value.is_empty() {
            frame = frame.key_context("SplatTextField FilledSearch");
        }
        let words = div().flex_1().min_w_0().child(element);
        #[cfg(test)]
        let words = target(words, format!("{name} words"));
        frame = frame
            .child(words)
            .children(clear)
            .children(self.trailing)
            .child(caret_mark(input.clone()));
        if self.search {
            frame = frame.child(super::find::register(super::find::Target::Search(
                input.clone(),
            )));
        }
        frame = match self.width {
            Some(width) => frame.w(width),
            None => frame.w_full(),
        };
        if let Some(keys) = self.list_keys {
            let input = input.clone();
            frame = frame.capture_key_down(move |event, window, cx| {
                if !input.read(cx).is_composing() {
                    keys(event, window, cx);
                }
            });
        }
        for (key, act) in [("enter", self.on_enter), ("escape", escape)] {
            if let Some(act) = act {
                frame = frame.on_key_down(move |event, window, cx| {
                    if event.keystroke.key == key && !event.keystroke.modifiers.modified() {
                        act(window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        }
        let frame =
            super::row_control(frame).children(super::focus::field_ask(&keyboard, window, cx));
        #[cfg(test)]
        let frame = if value.is_empty() && !self.placeholder.is_empty() {
            let hint = input.read(cx).presentation().placeholder().clone();
            target(frame, format!("Hint for {name}: {hint}"))
        } else {
            frame
        };
        target(target(frame, name), element_name(&self.id))
    }
}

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
    text_type: Option<Type>,
    read_only: bool,
    links: Option<Links>,
    indent: bool,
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
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        let state = cx.new(|cx| FieldState::create(input.clone(), window, cx));
        Self(state, input)
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.1.read(cx).cursor()
    }

    pub fn set_caret(&self, at: usize, cx: &mut App) {
        self.select(at..at, cx);
    }

    pub fn select(&self, range: std::ops::Range<usize>, cx: &mut App) {
        self.1
            .update(cx, |input, cx| input.set_selected_range(range, cx));
    }

    #[cfg(test)]
    pub fn selection(&self, cx: &App) -> std::ops::Range<usize> {
        self.1.read(cx).selected_range()
    }

    pub fn selected(&self, cx: &App) -> (std::ops::Range<usize>, bool) {
        let input = self.1.read(cx);
        (input.selected_range(), input.is_selection_reversed())
    }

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

    pub fn shown_words(&self, cx: &App) -> SharedString {
        self.0.read(cx).last.clone()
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

    #[cfg(test)]
    pub(crate) fn input(&self) -> Entity<TextareaState> {
        self.1.clone()
    }

    pub fn bounds_at(&self, at: usize, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.1.read(cx).range_to_bounds(&(at..at))
    }

    pub fn caret_bounds(&self, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.bounds_at(self.caret(cx), cx)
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
        self.0
            .update(cx, |state, cx| state.show(&words, true, window, cx));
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
            text_type: None,
            read_only: false,
            links: None,
            indent: false,
        }
    }

    pub(crate) fn wrapped_line(mut self, enter: super::OnAct) -> Self {
        self.rows = 2;
        self.wrapped_line = Some(enter);
        self
    }

    properties! { indent(bool), }

    pub fn follow_links(mut self, from: Option<crate::lookup::NoteFile>) -> Self {
        self.links.get_or_insert_default().from = from;
        self
    }

    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.links.get_or_insert_default().on_note = Some(Rc::new(handler));
        self
    }

    properties! { read_only(bool), }

    pub fn handle(mut self, handle: &EditorHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    properties! { text_type(Type), }

    properties! { focus(bool), placeholder(impl Into<SharedString>), }

    properties! {
        name(text),
        rows(usize),
        mono,
        fill,
    }

    event_handler!(on_change(&str));
}

impl RenderOnce for TextEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rows = self.rows;
        let state = match &self.handle {
            Some(handle) => handle.0.clone(),
            None => window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                let input = cx.new(|cx| {
                    let input =
                        TextareaState::new(window, cx).placeholder(self.placeholder.clone());
                    if self.wrapped_line.is_some() {
                        input.auto_grow(rows, 4)
                    } else {
                        input.rows(rows)
                    }
                });
                FieldState::create(input, window, cx)
            }),
        };
        state.update(cx, |state, cx| {
            state.on_change = self.on_change;
            state.show(&self.value, false, window, cx);
        });
        let input = state.read(cx).input.clone();
        if self.focus {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let keyboard = input.read(cx).focus_handle(cx);
        let focused = keyboard.is_focused(window);
        let plain = if self.mono { Type::Mono } else { Type::Body };
        let ty = self.text_type.unwrap_or(plain);
        let name = self.name.unwrap_or_else(|| self.placeholder.clone());
        let mut frame = frame(focused, ty.line_px() * self.rows as f32, self.fill)
            .ty(ty)
            .text_color(colors().text)
            .items_start()
            .w_full()
            .child({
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
                area.font(ty.font())
                    .text_size(ty.size_px())
                    .line_height(ty.line_px())
            });
        frame = frame.child(caret_mark(input.clone()));
        if self.fill {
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
            frame = follow_links_in(frame, &input, links, whole, None);
        }
        frame = tab_keys(frame, self.indent);
        let frame = frame.children(super::focus::field_ask(&keyboard, window, cx));
        let frame = target(frame, name);
        target(frame, element_name(&self.id))
    }
}

const CLICK_SLOP: gpui::Pixels = gpui::px(3.0);

pub(super) fn past_slop(at: gpui::Point<gpui::Pixels>, now: gpui::Point<gpui::Pixels>) -> bool {
    (now.x - at.x).abs().max((now.y - at.y).abs()) > CLICK_SLOP
}

fn tab_keys(frame: Div, indent: bool) -> Div {
    let moves = move |back: bool, window: &mut Window, cx: &mut App| {
        let out = super::layer::of(window, cx).tab_out.take();
        if indent && !out.is_some_and(|focus| focus.is_focused(window)) {
            return;
        }
        if back {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        cx.stop_propagation();
    };
    use gpui_component::input::{Escape, IndentInline, OutdentInline};
    let back = moves.clone();
    frame
        .capture_action(move |_: &IndentInline, window, cx| moves(false, window, cx))
        .capture_action(move |_: &OutdentInline, window, cx| back(true, window, cx))
        .capture_action(|_: &Escape, window, cx| {
            let focus = window.focused(cx);
            super::layer::of(window, cx).tab_out = focus;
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
                follow_link(target, &links, window, cx);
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
    (keys.secondary(cx) && !keys.shift && !keys.alt)
        .then(|| link_at_point(input, whole, event.position, window, cx))
        .flatten()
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

pub const CARET_WIDTH: gpui::Pixels = gpui::px(2.0);

pub(super) fn caret_mark<M: InputModeKind>(input: Entity<InputBaseState<M>>) -> impl IntoElement {
    super::on_paint(move |_, window, cx| {
        let field = input.read(cx);
        let writing = field.focus_handle(cx).is_focused(window)
            && window.is_window_active()
            && !field.presentation().is_disabled();
        let Some(at) = field.prepaint_caret_geometry().filter(|_| writing) else {
            return;
        };
        paint_caret(at.cursor_bounds(), at.input_bounds(), window);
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
pub(crate) fn compose_in_focused_field(text: &str, window: &mut Window, cx: &mut App) {
    use gpui::EntityInputHandler as _;
    let input = FOCUSED_INPUT
        .with(|kept| kept.borrow().clone())
        .expect("a field with the keyboard");
    input.update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, text, None, window, cx);
    });
}

const TYPING: &str = "SplatTextField";

pub fn typing(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(TYPING) || context.contains("NoteEditor"))
}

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
        let text = format!("Ride to [[Verori|The home country]]\n{MARK}\n");
        let model = Rc::new(RefCell::new(text.clone()));
        let handle = shell.update(|_, window, cx| EditorHandle::new("", window, cx));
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
        shell.press("backspace");
        assert_eq!(*model.borrow(), text.replace(MARK, ""));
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
