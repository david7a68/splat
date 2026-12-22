use super::focus::Ring;
use super::outcome::{Choices, MessageAction};
use super::{OnClick, target, target_as, tooltip::tip};
use crate::gui::kit::wrapping_row;
use crate::gui::theme::{
    CONTROL_HEIGHT, Density, HAIRLINE_WIDTH, ICON_SLOT, M, RADIUS_CONTROL, S, Type, TypeExt, XS,
    colors,
};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
    Destructive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Normal,
    Hanging,
    Flush,
}

#[derive(Default)]
pub(super) enum Primary {
    #[default]
    Available,
    Reserved(ElementId),
    Taken,
}

impl Primary {
    fn take(&mut self, id: &ElementId) -> bool {
        match self {
            Self::Taken => return false,
            Self::Reserved(owner) if owner != id => return false,
            _ => {}
        }
        *self = Self::Taken;
        true
    }
}

#[derive(IntoElement)]
pub struct ActionButton<const ICON: bool> {
    listed: bool,
    id: ElementId,
    label: SharedString,
    reserve_label: Option<SharedString>,
    name: Option<SharedString>,
    kind: Kind,
    icon: Option<&'static str>,
    icon_after: Option<&'static str>,
    blocked: Option<SharedString>,
    hint: Option<SharedString>,
    height: Pixels,
    key: Option<(SharedString, bool)>,
    key_before: Option<(SharedString, bool)>,
    selected: Option<bool>,
    expanded: Option<bool>,
    compact: bool,
    start: Start,
    full_width: bool,
    fit: bool,
    focus: Option<gpui::FocusHandle>,
    ring_always: bool,
    on_click: Option<OnClick>,
    mark: Option<gpui::AnyElement>,
}

pub type Button = ActionButton<false>;
pub type IconButton = ActionButton<true>;

impl<const ICON: bool> ActionButton<ICON> {
    fn make(kind: Kind, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            listed: false,
            reserve_label: None,
            name: None,
            kind,
            icon: None,
            icon_after: None,
            blocked: None,
            hint: None,
            height: CONTROL_HEIGHT,
            key: None,
            key_before: None,
            selected: None,
            expanded: None,
            compact: false,
            start: Start::Normal,
            full_width: false,
            fit: false,
            focus: None,
            ring_always: false,
            on_click: None,
            mark: None,
        }
    }

    pub(super) fn element_id(&self) -> &ElementId {
        &self.id
    }

    pub(super) fn has_key(&self) -> bool {
        matches!(self.key, Some((_, true)))
    }

    pub(crate) fn mark(mut self, mark: impl IntoElement) -> Self {
        self.mark = Some(mark.into_any_element());
        self
    }

    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.ring_always = true;
        self.track(handle)
    }

    pub fn track(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
}
impl Button {
    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Primary, id, label)
    }

    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Secondary, id, label)
    }

    pub fn primary_when(
        primary: bool,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::make(
            if primary {
                Kind::Primary
            } else {
                Kind::Secondary
            },
            id,
            label,
        )
    }

    pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Quiet, id, label)
    }

    pub fn row_add(id: impl Into<ElementId>) -> Self {
        Self::quiet(id, "Add")
            .icon(crate::gui::icons::ADD)
            .density(Density::Read)
    }

    pub fn destructive(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::make(Kind::Destructive, id, label)
    }

    properties! { icon_after(&'static str), icon(&'static str), }
}
impl<const ICON: bool> ActionButton<ICON> {
    properties! {
        name(text),
        reserve_label(text),
        blocked(reason),
        hint(text),
    }

    pub fn density(mut self, density: Density) -> Self {
        self.height = density.control();
        self
    }

    pub fn key(self, key: impl Into<SharedString>) -> Self {
        self.key_when(key, true)
    }

    pub fn key_when(mut self, key: impl Into<SharedString>, shown: bool) -> Self {
        self.key = Some((key.into(), shown));
        self
    }

    pub fn key_before(mut self, key: Option<impl Into<SharedString>>, shown: bool) -> Self {
        self.key_before = key.map(|key| (key.into(), shown));
        self
    }

    properties! { selected(bool), }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.kind == Kind::Quiet
    }

    pub(super) fn at_text_edge(mut self) -> Self {
        if self.lead_in() > px(0.) {
            self.start = Start::Hanging;
        }
        self
    }

    fn flush(mut self) -> Self {
        if self.is_quiet() && !self.full_width {
            self.start = Start::Flush;
        }
        self
    }

    properties! {
        fit,
        full_width,
    }

    event_handler!(on_click(&gpui::ClickEvent));

    pub(super) fn is_primary(&self) -> bool {
        self.kind == Kind::Primary
    }

    pub(super) fn is_destructive(&self) -> bool {
        self.kind == Kind::Destructive
    }

    pub(super) fn font(&self) -> Type {
        match self.kind {
            Kind::Primary => Type::Heading,
            Kind::Destructive => Type::Strong,
            Kind::Quiet | Kind::Secondary => Type::Body,
        }
    }

    pub fn opens_form(mut self) -> Self {
        self.name.get_or_insert_with(|| self.label.clone());
        self.label = format!("{}…", self.label).into();
        self
    }

    pub fn copied(mut self, copied: bool) -> Self {
        self.name.get_or_insert_with(|| self.label.clone());
        let mut alternate = SharedString::new_static("Copied");
        if copied {
            std::mem::swap(&mut self.label, &mut alternate);
        }
        self.reserve_label(alternate)
    }

    pub(super) fn padding(&self) -> Pixels {
        if self.compact {
            XS
        } else if self.kind == Kind::Quiet {
            S
        } else {
            M
        }
    }

    pub fn width(&self, window: &gpui::Window) -> Pixels {
        let keys = self
            .key_before
            .iter()
            .chain(&self.key)
            .fold(px(0.), |sum, (key, _)| {
                sum + Self::key_room(super::measure::width(window, Type::Small, key))
            });
        let after = self.icon_after.map_or(px(0.), |icon| {
            XS + super::measure::icon_width(window, Type::Body, icon)
        });
        let width = |words| super::measure::width(window, self.font(), words);
        let mut words = width(&self.label);
        if let Some(reserve) = &self.reserve_label {
            words = words.max(width(reserve));
        }
        self.measured_width(words + keys + after)
    }

    pub(super) fn width_of(&self, words: Pixels) -> Pixels {
        debug_assert!(self.key.is_none() && self.key_before.is_none());
        self.measured_width(words)
    }

    fn measured_width(&self, words: Pixels) -> Pixels {
        let icon = self.icon.map_or(px(0.), |_| ICON_SLOT);
        let sides = self.padding() * if self.start == Start::Flush { 1. } else { 2. };
        let edges = if self.reserve_label.is_some() || self.outside_border() {
            HAIRLINE_WIDTH * 2.
        } else {
            px(0.)
        };
        (sides + icon + words + edges).max(self.height)
    }

    fn outside_border(&self) -> bool {
        matches!(self.kind, Kind::Secondary | Kind::Destructive)
    }

    pub(super) fn key_room(words: Pixels) -> Pixels {
        S + words
    }

    pub(super) fn hang(&self) -> Pixels {
        if self.start != Start::Hanging {
            return px(0.0);
        }
        self.lead_in()
    }

    fn lead_in(&self) -> Pixels {
        if !self.is_quiet() || self.full_width || self.start == Start::Flush {
            return px(0.);
        }
        self.padding() + self.icon.map_or(px(0.), |_| ICON_SLOT)
    }

    pub fn leading_width(&self, window: &Window) -> Pixels {
        self.width(window) - self.lead_in()
    }
}

type Control = gpui::Stateful<gpui::Div>;

pub(super) fn with_hint(control: Control, hint: SharedString, focused: bool) -> Control {
    control
        .aria_description(hint.clone())
        .tooltip(tip(hint.clone()))
        .when(focused, |button| {
            button
                .relative()
                .child(super::tooltip::anchored("button-hint", hint))
        })
}

/// What every control has: a stop for the keyboard with its ring, a hint or the reason why it is
/// blocked, a press, and the names that find it.
pub(super) struct Press {
    pub id: ElementId,
    pub name: SharedString,
    pub role: gpui::Role,
    pub keyboard: Option<gpui::FocusHandle>,
    pub ring: Ring,
    /// The page moves the keyboard here, so the ring also shows after a mouse press.
    pub ring_always: bool,
    pub hint: Option<SharedString>,
    pub blocked: Option<SharedString>,
    pub on_click: Option<OnClick>,
}

impl Press {
    pub fn new(id: ElementId, name: impl Into<SharedString>, role: gpui::Role) -> Self {
        Self {
            id,
            name: name.into(),
            role,
            keyboard: None,
            ring: Ring::Border,
            ring_always: false,
            hint: None,
            blocked: None,
            on_click: None,
        }
    }

    pub fn on(mut self, element: Control, window: &mut Window, cx: &mut App) -> Control {
        let keyboard = self.keyboard.take();
        let keyboard = keyboard.unwrap_or_else(|| super::focus::own_handle(&self.id, window, cx));
        let keyboard = keyboard.tab_stop(true);
        let shown = super::link_card::keyboard_on(&keyboard, window);
        let marked = self.ring_always && !shown && keyboard.is_focused(window);
        let element = super::focus::tab_stop(element, &keyboard, self.ring, window, cx);
        let element = element.when(marked, |element| element.child(self.ring.stroke()));
        self.without_stop(element, shown)
    }

    /// A control in a list: the list has the keyboard.
    fn without_stop(self, element: Control, focused: bool) -> Control {
        let blocked = self.blocked.is_some();
        let press = self.on_click.filter(|_| !blocked);
        let element = element
            .role(self.role)
            .aria_label(self.name.clone())
            .when_some(self.blocked.or(self.hint), |element, words| {
                with_hint(element, words, focused)
            })
            .when(blocked && !focused, |element| {
                element.opacity(DISABLED_OPACITY)
            })
            .when_some(press, |element, press| {
                element
                    .cursor_pointer()
                    .on_click(move |event, window, cx| press(event, window, cx))
            });
        let element = target_as(element, self.name, Some(self.role));
        target(element, element_name(&self.id))
    }
}

impl<const ICON: bool> RenderOnce for ActionButton<ICON> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let enabled = self.blocked.is_none();
        let selected = self.selected.unwrap_or_default();
        if self.kind == Kind::Primary
            && enabled
            && !selected
            && !super::layer::of(window, cx).primary.take(&self.id)
        {
            self.kind = Kind::Secondary;
        }
        let clear = gpui::transparent_black();
        let (fill, edge, words) = match self.kind {
            _ if selected => (c.selected, Some(c.field_border), c.text),
            Kind::Primary if enabled => (c.accent_fill, None, c.on_accent),
            Kind::Primary => (clear, Some(c.field_border), c.muted),
            Kind::Secondary => (clear, Some(c.field_border), c.text),
            Kind::Quiet => (clear, None, c.muted),
            Kind::Destructive => (clear, Some(c.destructive), c.destructive),
        };
        let primary = self.kind == Kind::Primary && enabled && !selected;
        let quiet = self.is_quiet();
        let padding = if !self.outside_border() && edge.is_some() {
            self.padding() - HAIRLINE_WIDTH
        } else {
            self.padding()
        };
        let keyboard = match self.focus.take() {
            Some(keyboard) => keyboard,
            None => super::focus::own_handle(&self.id, window, cx),
        };
        let focused = super::link_card::keyboard_on(&keyboard, window);
        let width = self.width(window);
        let small = |ink, words| div().ty(Type::Small).text_color(ink).child(words);
        let glyph = |icon: &'static str| div().icon_font(Type::Body).flex_none().child(icon);
        let mut button = super::h_flex()
            .id(self.id.clone())
            .flex_none()
            .when(self.fit, |button| button.flex_shrink(1.0))
            .h(self.height)
            .min_w(self.height)
            .ml(-self.hang())
            .rounded(RADIUS_CONTROL)
            .bg(fill)
            .ty(self.font())
            .text_color(if quiet && focused { c.text } else { words })
            .whitespace_nowrap()
            .when_some(edge, |button, edge| {
                button.border(HAIRLINE_WIDTH).border_color(edge)
            })
            .when_some(self.selected, |button, on| button.aria_toggled(on.into()))
            .when_some(self.expanded, super::menu::trigger);
        if self.full_width {
            button = button.w_full().ml(px(0.0));
        } else if self.reserve_label.is_some() {
            button = button.w(width).justify_center();
        }
        button = button
            .children(self.icon.map(|icon| glyph(icon).w(ICON_SLOT)))
            .children(
                self.key_before
                    .take()
                    .map(|(key, shown)| small(if shown { c.muted } else { c.faint }, key).pr(S)),
            );
        button = if ICON {
            let button = button.w(IconButton::SIZE).justify_center();
            button.icon_font(Type::Heading).child(self.label.clone())
        } else {
            let start = if self.start == Start::Flush {
                px(0.)
            } else {
                padding
            };
            let label = super::markdown::select::label(self.label.clone());
            let button = button.pl(start).pr(padding).overflow_hidden();
            button.child(div().min_w_0().truncate().child(label))
        };
        button = button.children(self.icon_after.map(|icon| glyph(icon).pl(XS)));
        if let Some((key, visible)) = self.key.take() {
            let ink = if primary {
                words.opacity(KEY_ON_ACCENT_OPACITY)
            } else {
                c.faint
            };
            let shown = small(ink, key.clone()).pl(S);
            #[cfg(test)]
            let shown = shown.when(visible, |hint| super::shown_text(hint, &key));
            button = button.child(shown.when(!visible, |hint| hint.invisible()));
        }
        if enabled {
            let (hover, pressed) = if primary {
                (c.accent_hover, c.accent_hover)
            } else if selected {
                (c.selected, c.selected)
            } else {
                (c.hover, c.selected)
            };
            let listed = self.listed;
            button = button
                .cursor_pointer()
                .hover(move |s| {
                    let s = if listed { s } else { s.bg(hover) };
                    if quiet { s.text_color(c.text) } else { s }
                })
                .active(move |s| s.bg(pressed));
        }
        let name = self.name.unwrap_or_else(|| self.label.clone());
        let hint = self.hint.or_else(|| ICON.then(|| name.clone()));
        if self.fit && enabled && hint.is_none() {
            // The whole label of a button that is cut.
            let label = self.label.clone();
            button = button.tooltip(tip(label.clone())).when(focused, |button| {
                button
                    .relative()
                    .child(super::on_prepaint(move |rect, window, cx| {
                        if rect.size.width + px(0.5) < width {
                            let tip = super::tooltip::anchored("button-hint", label);
                            super::tooltip::show_at(rect, tip, window, cx);
                        }
                    }))
            });
        }
        #[cfg(test)]
        let button = if primary {
            target(button, format!("primary:{}", self.label))
        } else {
            button
        };
        let button = if ICON || name == self.label {
            button
        } else {
            target_as(button, self.label, Some(gpui::Role::Button))
        };
        let press = Press {
            keyboard: Some(keyboard),
            ring: if primary {
                Ring::OnAccent
            } else {
                Ring::Border
            },
            ring_always: self.ring_always,
            hint,
            blocked: self.blocked,
            on_click: self.on_click,
            ..Press::new(self.id, name, gpui::Role::Button)
        };
        let button = if self.listed {
            press.without_stop(button, false)
        } else {
            press.on(button, window, cx)
        };
        match self.mark {
            Some(mark) => button.relative().child(mark),
            None => button,
        }
    }
}

pub fn toolbar(first: impl MessageAction) -> gpui::Div {
    super::h_flex().gap(S).child(first.at_text_edge())
}

pub fn create_actions(
    cancel: impl MessageAction,
    create: Button,
    destination: Result<String, String>,
) -> gpui::Div {
    use super::WithTooltip as _;
    let (line, create) = match destination {
        Ok(path) => {
            let id = ElementId::NamedChild(std::sync::Arc::new(create.id.clone()), "path".into());
            let words = format!("Will create {path}");
            let preview = super::text::path_line(Type::Small, colors().muted, words.clone())
                .id(id)
                .with_tooltip(words);
            (preview.into_any_element(), create)
        }
        Err(reason) => (
            super::secondary_text(reason.clone()).into_any_element(),
            create.blocked(Some(reason)),
        ),
    };
    super::v_flex()
        .gap(S)
        .child(line)
        .child(form_actions(cancel, create))
}

pub fn inset_toolbar(first: Button) -> gpui::Div {
    let inset = first.lead_in();
    toolbar(first).pl(inset)
}

pub fn form_actions(cancel: impl MessageAction, commit: Button) -> gpui::Div {
    form_choices(cancel.at_text_edge(), commit)
}

fn form_choices(cancel: impl MessageAction, commit: Button) -> gpui::Div {
    let mut choices = Choices::new();
    choices.push(cancel, |button| button.into_any_element());
    choices.push(commit, |button| button.fit().into_any_element());
    choices.row()
}

pub fn inline_form_actions(cancel: Button, commit: Button) -> gpui::Div {
    form_choices(cancel, commit).flex_none()
}

pub fn form_with_hint(
    cancel: Option<Button>,
    hint: Option<impl IntoElement>,
    commit: Button,
) -> gpui::Div {
    super::h_flex()
        .gap(S)
        .children(cancel.map(Button::at_text_edge))
        .child(div().flex_1().min_w_0().children(hint))
        .child(commit)
}

pub fn line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    action_line(actions.into_iter().map(Button::at_text_edge))
}

pub fn flush_line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    action_line(actions.into_iter().map(Button::flush))
}

pub fn inline_line(actions: impl IntoIterator<Item = Button>) -> gpui::Div {
    wrapping_row()
        .gap(S)
        .children(actions.into_iter().map(Button::fit))
}

fn action_line(actions: impl Iterator<Item = Button>) -> gpui::Div {
    let actions: Vec<Button> = actions.map(Button::fit).collect();
    if actions.len() == 1 {
        return super::h_flex().min_w_0().children(actions);
    }
    let reach = actions.iter().map(Button::hang).fold(px(0.0), Pixels::max) + S;
    wrapping_row()
        .gap_y(S)
        .ml(-reach)
        .children(actions.into_iter().map(|action| {
            div()
                .flex()
                .flex_shrink(1.0)
                .min_w_0()
                .ml(reach)
                .child(action)
        }))
}

pub const DISABLED_OPACITY: f32 = 0.6;

const KEY_ON_ACCENT_OPACITY: f32 = 0.8;

pub fn element_name(id: &ElementId) -> SharedString {
    SharedString::from(format!("id:{id}"))
}

impl Button {
    properties! { compact, }
}

impl IconButton {
    pub(super) fn compact(mut self, compact: bool) -> Self {
        if compact {
            self.height = crate::gui::theme::MIN_TARGET;
        }
        self
    }

    pub const SIZE: Pixels = Density::Read.control();

    pub fn history(
        id: impl Into<ElementId>,
        step: crate::history::Step,
        name: impl Into<SharedString>,
    ) -> Self {
        let icon = match step {
            crate::history::Step::Back => crate::gui::icons::HISTORY_BACK,
            crate::history::Step::Forward => crate::gui::icons::phosphor::ARROW_RIGHT,
        };
        Self::new(id, icon, name)
    }

    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        name: impl Into<SharedString>,
    ) -> Self {
        Self::make(Kind::Quiet, id, icon)
            .name(name)
            .density(Density::Read)
    }

    pub(super) fn listed(mut self, _: super::list::Listed) -> Self {
        self.listed = true;
        self
    }

    pub fn toggled(self, on: bool) -> Self {
        self.selected(on)
    }
}
