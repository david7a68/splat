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

type OnChange = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type OnReplace = Rc<dyn Fn(&str, &str, &mut App) -> bool>;

#[derive(Clone)]
enum Change {
    Words(OnChange),
    Replace(OnReplace),
}

pub struct FieldState<S: 'static> {
    pub input: Entity<S>,
    last: SharedString,
    on_change: Option<Change>,
    on_blur: Option<super::OnAct>,
    markdown: bool,
    rules: Rc<Vec<usize>>,
    press: Entity<LinkPress>,
    shown: bool,
    _changes: Subscription,
}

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
        custom: Option<super::OnAct>,
    },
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
                // InputEvent::Change is the only path to the owner.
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

    pub(crate) fn search_tool(mut self, tool: impl IntoElement) -> Self {
        self.search_tool = Some(tool.into_any_element());
        self
    }

    event_handler!(list_keys(&gpui::KeyDownEvent));

    properties! {
        search,
        tight,
    }

    pub fn suggestion_field(
        mut self,
        caption: impl Into<SharedString>,
        names: Vec<String>,
        exact: Option<AnyElement>,
    ) -> Self {
        self.suggestions = Some((caption.into(), names, exact));
        self
    }

    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(Trailing::Control(trailing.into_any_element()));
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
        self.trailing = Some(Trailing::Clear {
            id: id.into(),
            name,
            when_empty: false,
            custom: None,
        });
        self
    }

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

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    properties! {
        name(text),
        masked,
        disabled(bool),
    }

    pub fn width(mut self, width: gpui::Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub(super) fn warning(mut self, warning: Option<SharedString>) -> Self {
        self.warning = warning;
        self
    }

    pub fn on_change(mut self, change: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Change::Words(Rc::new(change)));
        self
    }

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

    pub fn text_type(mut self, ty: Type) -> Self {
        self.text_type = Some(ty);
        self
    }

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
            state.follow(&value, self.on_change, false, window, cx)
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
        let words = div().flex_1().min_w_0().child(element);
        #[cfg(test)]
        let words = target(words, format!("{name} words"));
        frame = frame.child(words).children(trailing);
        frame = frame
            .children(self.search_tool)
            .child(caret_mark(input_caret(input.clone())));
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

#[derive(Clone, Default)]
pub(super) struct Links {
    pub(super) from: Option<crate::lookup::NoteFile>,
    pub(super) on_note: Option<OnChange>,
    pub(super) on_table: Option<super::markdown::OnTable>,
}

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

#[derive(Clone)]
pub struct EditorHandle(Entity<FieldState<TextareaState>>, Entity<TextareaState>);

impl EditorHandle {
    pub fn new(placeholder: impl Into<SharedString>, window: &mut Window, cx: &mut App) -> Self {
        let placeholder = placeholder.into();
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder(placeholder));
        let state = cx.new(|cx| FieldState::<TextareaState>::create(input.clone(), window, cx));
        Self(state, input)
    }

    pub fn caret(&self, cx: &App) -> usize {
        self.1.read(cx).cursor()
    }

    pub fn set_caret(&self, at: usize, cx: &mut App) {
        self.1
            .update(cx, |input, cx| input.set_selected_range(at..at, cx));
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
        self.show(words.into(), true, window, cx);
    }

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

    pub(crate) fn wrapped_line(mut self, enter: super::OnAct) -> Self {
        self.rows = 2;
        self.wrapped_line = Some(enter);
        self
    }

    properties! { indent(bool), }

    pub fn follow_links(mut self, from: Option<crate::lookup::NoteFile>) -> Self {
        let on_note = self.links.take().and_then(|links| links.on_note);
        self.links = Some(Links {
            from,
            on_note,
            on_table: None,
        });
        self
    }

    pub fn on_note_link(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        let from = self.links.take().and_then(|links| links.from);
        self.links = Some(Links {
            from,
            on_note: Some(Rc::new(handler)),
            on_table: None,
        });
        self
    }

    properties! { read_only(bool), own_write(bool), }

    pub fn markdown_source(mut self) -> Self {
        self.markdown = true;
        self
    }

    pub fn handle(mut self, handle: &EditorHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    pub fn text_type(mut self, ty: Type) -> Self {
        self.ty = Some(ty);
        self
    }

    properties! { focus(bool), }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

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
        frame = frame.child(caret_mark(area_caret(input.clone())));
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

const CLICK_SLOP: gpui::Pixels = gpui::px(3.0);

pub(super) fn past_slop(at: gpui::Point<gpui::Pixels>, now: gpui::Point<gpui::Pixels>) -> bool {
    (now.x - at.x).abs().max((now.y - at.y).abs()) > CLICK_SLOP
}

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

struct TabOut {
    armed: bool,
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
    // The index is in UTF-16 units; the links are in bytes.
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

type CaretAt =
    Rc<dyn Fn(&Window, &App) -> Option<(gpui::Bounds<gpui::Pixels>, gpui::Bounds<gpui::Pixels>)>>;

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

pub const CARET_WIDTH: gpui::Pixels = gpui::px(2.0);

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
                .markdown_source()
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
        use crate::gui::harness::MouseInput::{Down, Exit, Up};
        shell.mouse(Down, home, key);
        shell.mouse(Exit, home, key);
        shell.mouse(Up, home, key);
        assert!(!shell.read_app(|app| app.lookup.open));
        shell.click_at_with(home, key);
        assert!(shell.read_app(|app| app.lookup.open));
        assert_eq!(*model.borrow(), text);
    }
}
