use super::{OnClick, button::element_name, target, tooltip::tip};
use crate::gui::icons;
use crate::gui::kit::v_flex;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, ICON_SLOT, RADIUS_CONTROL, RADIUS_LAYER, S, Type, TypeExt, TypeFace,
    XS, colors,
};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    KeyboardButton, KeyboardClickEvent, Keystroke, ParentElement, Pixels, Point, RenderOnce,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::{cell::RefCell, collections::HashMap, hash::Hash, rc::Rc};

const DROPDOWN_PADDING: Pixels = px(2.5);

#[derive(Default, Clone)]
enum PopupMode {
    #[default]
    Popover,
    Menu(Rc<[MenuRow]>),
    Reading,
}

#[derive(Default)]
pub(super) struct OpenPopup {
    open: Option<ElementId>,
    undo: Option<super::UndoScope>,
    inner_escape: Option<(ElementId, InnerEscape)>,
    opener: Option<FocusHandle>,
    focus_in: bool,
    mode: PopupMode,
    frame_focus: Option<FocusHandle>,
    scroll: ScrollHandle,
    reveal: bool,
    outside: Vec<(gpui::Bounds<Pixels>, Dismiss)>,
    triggers: Vec<gpui::HitboxId>,
    drawn: bool,
    fresh: bool,
    first_stop: bool,
    stand_in: Option<(gpui::Bounds<Pixels>, gpui::Bounds<Pixels>)>,
}

fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut OpenPopup {
    &mut super::layer::of(window, cx).popup
}

fn state_ref<'a>(window: &Window, cx: &'a App) -> Option<&'a OpenPopup> {
    super::layer::get(window, cx).map(|layers| &layers.popup)
}

type InnerEscape = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

type Dismiss = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn begin_frame(window: &mut Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.is_some() && !popup.fresh && !popup.drawn {
        popup.open = None;
        popup.mode = PopupMode::Popover;
        window.refresh();
    }
    popup.drawn = false;
    popup.fresh = false;
    let first = std::mem::take(&mut popup.first_stop)
        .then(|| popup.frame_focus.clone())
        .flatten();
    popup.inner_escape = None;
    popup.outside.clear();
    popup.triggers.clear();
    let open = popup.open.is_some();
    if open
        && let Some(frame) = first
        && frame.is_focused(window)
    {
        step_in(&frame, true, window, cx);
    }
}

pub fn dismiss_outside(dismiss: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let dismiss: Dismiss = Rc::new(dismiss);
    super::on_prepaint(move |bounds, window, cx| {
        state(window, cx).outside.push((bounds, dismiss));
    })
}

pub(super) fn trigger(button: gpui::Stateful<Div>, open: bool) -> gpui::Stateful<Div> {
    button.aria_expanded(open).when(!open, |button| {
        button
            .relative()
            .child(super::on_prepaint(|bounds, window, cx| {
                if any_open(window, cx) {
                    let hit = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                    state(window, cx).triggers.push(hit.id);
                }
            }))
    })
}

pub fn press_outside(
    position: Point<Pixels>,
    button: gpui::MouseButton,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(popup) = state_ref(window, cx) else {
        return false;
    };
    if popup.outside.is_empty()
        || popup
            .outside
            .iter()
            .any(|(bounds, _)| bounds.contains(&position))
    {
        return false;
    }
    let switch = button == gpui::MouseButton::Left
        && popup.open.is_some()
        && popup.triggers.iter().any(|hit| hit.is_hovered(window));
    let dismiss: Vec<Dismiss> = state(window, cx)
        .outside
        .drain(..)
        .map(|(_, dismiss)| dismiss)
        .collect();
    for dismiss in dismiss {
        dismiss(window, cx);
    }
    window.refresh();
    !switch
}

pub fn on_inner_escape(
    id: &ElementId,
    escape: impl Fn(&mut Window, &mut App) -> bool + 'static,
    window: &Window,
    cx: &mut App,
) {
    let popup = state(window, cx);
    if popup.open.as_ref() == Some(id) {
        popup.inner_escape = Some((id.clone(), Rc::new(escape)));
    }
}

pub fn escape_open_popup(window: &mut Window, cx: &mut App) -> bool {
    let inner = state_ref(window, cx).and_then(|popup| {
        popup
            .inner_escape
            .clone()
            .filter(|(id, _)| popup.open.as_ref() == Some(id))
    });
    if let Some((_, escape)) = inner
        && escape(window, cx)
    {
        window.refresh();
        return true;
    }
    close_open_popup(window, cx)
}

pub(super) fn mark_drawn(id: &ElementId, window: &Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.as_ref() == Some(id) {
        popup.drawn = true;
    }
}

pub(super) fn stand_in(
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<(gpui::Bounds<Pixels>, gpui::Bounds<Pixels>)> {
    let popup = state_ref(window, cx)?;
    popup.stand_in.filter(|_| popup.open.as_ref() == Some(id))
}

pub fn is_open(id: &ElementId, window: &Window, cx: &App) -> bool {
    state_ref(window, cx).is_some_and(|popup| popup.open.as_ref() == Some(id))
}

pub fn any_open(window: &Window, cx: &App) -> bool {
    state_ref(window, cx).is_some_and(|popup| popup.open.is_some())
}

pub(super) fn undo_scope(window: &Window, cx: &App) -> Option<super::UndoScope> {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())?
        .undo
        .clone()
}

pub fn close_open_popup(window: &mut Window, cx: &mut App) -> bool {
    close_layer(window, cx)
}

pub fn open_popup(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) {
    open_layer(id.into(), window, cx);
}

pub fn open_for_reading(id: ElementId, window: &mut Window, cx: &mut App) {
    let frame = open_layer(id, window, cx);
    state(window, cx).mode = PopupMode::Reading;
    give_keyboard(&frame, window, cx);
}

pub(super) fn open_layer(id: ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    let opener = window.focused(cx);
    let frame_focus = cx.focus_handle();
    let popup = state(window, cx);
    popup.open = Some(id);
    popup.undo = None;
    popup.opener = opener;
    popup.focus_in = true;
    popup.frame_focus = Some(frame_focus.clone());
    popup.mode = PopupMode::Popover;
    popup.scroll = ScrollHandle::new();
    popup.reveal = true;
    popup.fresh = true;
    popup.stand_in = None;
    window.refresh();
    frame_focus
}

fn give_keyboard(to: &FocusHandle, window: &mut Window, cx: &mut App) {
    state(window, cx).focus_in = false;
    window.focus(to, cx);
}

#[cfg(test)]
pub(crate) fn keyboard_inside(window: &Window, cx: &App) -> bool {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())
        .and_then(|popup| popup.frame_focus.as_ref())
        .is_some_and(|frame| frame.contains_focused(window, cx))
}

fn close_layer(window: &mut Window, cx: &mut App) -> bool {
    let popup = state(window, cx);
    let closed = popup.open.take().is_some();
    let opener = popup.opener.take();
    popup.focus_in = false;
    popup.mode = PopupMode::Popover;
    if closed {
        if let Some(opener) = opener.filter(|_| window.last_input_was_keyboard()) {
            window.focus(&opener, cx);
        }
        window.refresh();
    }
    closed
}

pub(super) fn toggle(id: &ElementId, window: &mut Window, cx: &mut App) {
    if is_open(id, window, cx) {
        close_layer(window, cx);
    } else {
        open_layer(id.clone(), window, cx);
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum ItemId {
    Command(SharedString),
    Choice(usize),
}

impl ItemId {
    fn element(&self, menu: &ElementId) -> ElementId {
        let child = |parent: &ElementId, name| {
            ElementId::NamedChild(std::sync::Arc::new(parent.clone()), name)
        };
        match self {
            Self::Command(name) => child(menu, name.clone()),
            Self::Choice(id) => child(&child(menu, "choice".into()), id.to_string().into()),
        }
    }
}

struct MenuRow {
    key: ItemId,
    focus: FocusHandle,
    bounds: Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    initial: Option<char>,
    act: Option<OnClick>,
}

pub fn watch_keys(cx: &mut App) -> gpui::Subscription {
    cx.intercept_keystrokes(|event, window, cx| {
        if menu_key(&event.keystroke, window, cx) {
            cx.stop_propagation();
        }
    })
}

fn menu_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some(PopupMode::Menu(rows)) = state_ref(window, cx).map(|popup| &popup.mode) else {
        return popover_key(keystroke, window, cx);
    };
    let rows = rows.clone();
    let Some(at) = rows.iter().position(|row| row.focus.is_focused(window)) else {
        return false;
    };
    let mods = keystroke.modifiers;
    if mods.control || mods.alt || mods.platform || mods.function {
        return false;
    }
    let count = rows.len();
    let to = match keystroke.key.as_str() {
        "down" if !mods.shift => (at + 1) % count,
        "up" if !mods.shift => (at + count - 1) % count,
        "home" if !mods.shift => 0,
        "end" if !mods.shift => count - 1,
        key @ ("pageup" | "pagedown") if !mods.shift => {
            let height = state(window, cx).scroll.bounds().size.height;
            let from = rows[at].bounds.get();
            if key == "pagedown" {
                rows.partition_point(|row| row.bounds.get().bottom() <= from.top() + height)
                    .saturating_sub(1)
                    .max(at + 1)
                    .min(count - 1)
            } else {
                rows.partition_point(|row| row.bounds.get().top() < from.bottom() - height)
                    .min(at.saturating_sub(1))
            }
        }
        key @ ("enter" | "space") if !mods.shift => {
            // Wheel scrolling can hide the focused choice. Show it before acting.
            let popup = state(window, cx);
            let scroll = &popup.scroll;
            let offset = scroll.offset().y;
            let reveal = super::reveal::offset_for(
                rows[at].bounds.get(),
                scroll.bounds(),
                offset,
                scroll.max_offset().y,
                super::reveal::Align::Least,
            );
            if (reveal - offset).abs() > HAIRLINE_WIDTH {
                popup.reveal = true;
                window.refresh();
                return true;
            }
            let button = if key == "enter" {
                KeyboardButton::Enter
            } else {
                KeyboardButton::Space
            };
            if let Some(act) = rows[at].act.clone() {
                let event = ClickEvent::Keyboard(KeyboardClickEvent {
                    button,
                    bounds: gpui::Bounds::default(),
                });
                act(&event, window, cx);
            }
            return true;
        }
        _ => match super::focus::type_ahead(keystroke, at, count, |i| rows[i].initial) {
            Some(next) if next != at => next,
            Some(_) => return true,
            None => return false,
        },
    };
    window.focus(&rows[to].focus, cx);
    state(window, cx).reveal = true;
    window.refresh();
    true
}

const WALK: usize = 4096;

fn popover_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some((frame, scroll, reading)) = state_ref(window, cx)
        .filter(|popup| popup.open.is_some())
        .and_then(|popup| {
            Some((
                popup.frame_focus.clone()?,
                popup.scroll.clone(),
                matches!(popup.mode, PopupMode::Reading),
            ))
        })
    else {
        return false;
    };
    if !(frame.is_focused(window) || frame.contains_focused(window, cx)) {
        return false;
    }
    let mods = keystroke.modifiers;
    if keystroke.key == "tab" && !(mods.control || mods.alt || mods.platform || mods.function) {
        super::focus::show_again(window, cx);
        return false;
    }
    if mods.modified() || super::field::typing(window) || super::key_list::walking(window) {
        return false;
    }
    // While reading, Down scrolls straight away. Tab moves to the controls.
    if reading || frame.is_focused(window) {
        let took = super::scroll::key_step(&scroll, &keystroke.key, window);
        if took && !frame.is_focused(window) {
            window.focus(&frame, cx);
        }
        return took;
    }
    match keystroke.key.as_str() {
        key @ ("down" | "up") => {
            let start = window.focused(cx);
            let stepped = step_in(&frame, key == "down", window, cx);
            if stepped && window.focused(cx) != start {
                return true;
            }
            super::scroll::key_step(&scroll, key, window) || stepped
        }
        key @ ("pagedown" | "pageup" | "home" | "end") => {
            super::scroll::key_step(&scroll, key, window)
        }
        _ => false,
    }
}

pub(crate) fn layer_scroll(window: &Window, cx: &App) -> Option<ScrollHandle> {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())
        .map(|popup| popup.scroll.clone())
}

pub(super) fn step_in(
    frame: &FocusHandle,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let start = window.focused(cx);
    for _ in 0..WALK {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        let Some(now) = window.focused(cx) else {
            break;
        };
        if now != *frame && frame.contains(&now, window) {
            window.refresh();
            return true;
        }
        if Some(&now) == start.as_ref() {
            break;
        }
    }
    match start {
        Some(start) => window.focus(&start, cx),
        None => window.blur(cx),
    }
    false
}

fn reveal_row(row: gpui::Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let popup = state(window, cx);
    if !popup.reveal {
        return;
    }
    let view = popup.scroll.bounds();
    if view.size.height <= px(0.0) {
        // The layer's own place is not known yet: the next frame tries again.
        crate::gui::kit::refresh_next_frame(window);
        return;
    }
    popup.reveal = false;
    // The layer's frame takes the ask (`kit::scroll::takes_asks`).
    super::reveal::ask(row, super::reveal::Align::Least, window, cx);
}

pub fn raised() -> Div {
    let c = colors();
    div()
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER)
        .shadow_lg()
        .child(super::layer::raised_mark())
}

fn frame(
    id: ElementId,
    content: AnyElement,
    scroll: ScrollHandle,
    mode: PopupMode,
    focus: Option<FocusHandle>,
    widest: Pixels,
    tallest: Pixels,
) -> AnyElement {
    use gpui_component::{FocusTrapElement, scroll::ScrollableElement as _};
    let layer = id.clone();
    let trap = ElementId::NamedChild(
        std::sync::Arc::new(id.clone()),
        SharedString::new_static("trap"),
    );
    // The row with the keyboard, or a field in it, comes into the layer's view.
    let asks = super::scroll::takes_asks(&scroll, gpui::Axis::Vertical);
    let frame = raised()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id),
            SharedString::new_static("layer"),
        ))
        .relative()
        .max_w(widest)
        .max_h(tallest)
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .occlude()
        .role(gpui::Role::Menu)
        .child(asks.0)
        .child(
            div()
                .p(XS)
                .when(matches!(mode, PopupMode::Menu(_)), |body| {
                    body.pr(XS + crate::gui::theme::SCROLL_BAR_WIDTH)
                })
                .child(content),
        )
        .child(asks.1)
        // Reading panels already supply the extra inset. Keep the bar still as the text moves.
        .when(!matches!(mode, PopupMode::Popover), |frame| {
            div().id("scroll-frame").relative().child(frame).child(
                div()
                    .absolute()
                    .inset_0()
                    .right(HAIRLINE_WIDTH)
                    .vertical_scrollbar(&scroll),
            )
        })
        .child(dismiss_outside(move |window, cx| {
            if is_open(&layer, window, cx) {
                close_layer(window, cx);
            }
        }));
    // Tab and Shift+Tab stay inside the layer while it is open.
    let frame = match focus {
        Some(focus) => frame
            .track_focus(&focus)
            .focus_trap(trap, &focus)
            .into_any_element(),
        None => frame.into_any_element(),
    };
    super::surface::raised(frame).into_any_element()
}

pub(super) fn open_from(
    container: Div,
    id: &ElementId,
    match_width: bool,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    open_capped(container, id, match_width, content, None, window, cx)
}

fn open_capped(
    container: Div,
    id: &ElementId,
    match_width: bool,
    content: impl IntoElement,
    height_limit: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let layer = id.clone();
    let content = content.into_any_element();
    let focused = window.focused(cx);
    let popup = state(window, cx);
    let scroll = popup.scroll.clone();
    let mode = popup.mode.clone();
    let focus = popup
        .frame_focus
        .clone()
        .filter(|_| popup.open.as_ref() == Some(id));
    if popup.open.as_ref() == Some(id)
        && popup.focus_in
        && focused == popup.opener
        && let Some(focus) = &focus
    {
        give_keyboard(focus, window, cx);
        state(window, cx).first_stop = true;
        crate::gui::kit::refresh_next_frame(window);
    }
    super::layer::attach(container, id, match_width, move |widest, tallest| {
        let tallest = height_limit.map_or(tallest, |limit| limit.min(tallest));
        frame(layer, content, scroll, mode, focus, widest, tallest)
    })
}

pub fn layer_for(
    id: &ElementId,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    open_from(div().w_full().h(px(0.0)), id, false, content, window, cx)
}

#[derive(IntoElement)]
pub struct LayerMenu {
    id: ElementId,
    trigger: Option<Box<Div>>,
    height_limit: Option<Pixels>,
    top: Option<AnyElement>,
    items: Vec<MenuItem>,
}

impl LayerMenu {
    pub fn new(id: ElementId) -> Self {
        Self {
            id,
            trigger: None,
            height_limit: None,
            top: None,
            items: Vec::new(),
        }
    }

    pub fn at(self, at: Point<Pixels>) -> Div {
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(HAIRLINE_WIDTH)
            .child(super::layer::in_window(self))
    }

    pub(crate) fn on_row(self) -> Div {
        div()
            .absolute()
            .inset_0()
            .child(self.on_trigger(div().size_full()))
    }

    pub(super) fn on_line(self, height: Pixels) -> Self {
        self.on_trigger(div().w_full().h(height))
    }

    pub(crate) fn on_trigger(mut self, trigger: Div) -> Self {
        self.trigger = Some(Box::new(trigger));
        self
    }

    pub fn height_limit(mut self, limit: Pixels) -> Self {
        self.height_limit = Some(limit);
        self
    }

    fn whole_rows(&self, limit: Pixels) -> Pixels {
        let mut height = (XS + HAIRLINE_WIDTH) * 2.;
        for item in &self.items {
            if self.top.is_some()
                || !item.one_line
                || item.detail.is_some()
                || item.blocked.is_some()
                || item.rule_before
            {
                return limit;
            }
            let mut next = height + Density::Read.control();
            if item.heading_before.is_some() {
                next += Type::Small.line_px() + XS * 2.;
            }
            if next > limit {
                break;
            }
            height = next;
        }
        height
    }

    pub fn top(mut self, top: impl IntoElement) -> Self {
        self.top = Some(top.into_any_element());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }
}

impl RenderOnce for LayerMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let height_limit = self.height_limit.map(|limit| self.whole_rows(limit));
        let column = v_flex()
            .children(self.top)
            .child(items(&self.id, self.items, window, cx));
        let trigger = self
            .trigger
            .map_or_else(|| div().w_full().h(px(0.)), |trigger| *trigger);
        open_capped(trigger, &self.id, false, column, height_limit, window, cx)
    }
}

#[derive(Clone)]
pub struct MenuItem {
    id: ItemId,
    label: SharedString,
    accessible_name: Option<SharedString>,
    icon: Option<&'static str>,
    checked: Option<bool>,
    blocked: Option<SharedString>,
    held: bool,
    detail: Option<SharedString>,
    destructive: bool,
    rule_before: bool,
    one_line: bool,
    choice_hint: Option<SharedString>,
    choice_limit: Option<Pixels>,
    small: bool,
    heading_before: Option<SharedString>,
    key: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self::keyed(label.clone(), label)
    }

    pub fn keyed(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self::with_id(ItemId::Command(id.into()), label.into())
    }

    fn with_id(id: ItemId, label: SharedString) -> Self {
        Self {
            id,
            label,
            accessible_name: None,
            icon: None,
            checked: None,
            blocked: None,
            held: false,
            detail: None,
            destructive: false,
            rule_before: false,
            one_line: false,
            choice_hint: None,
            choice_limit: None,
            small: false,
            heading_before: None,
            key: None,
            on_click: None,
        }
    }

    properties! {
        key(text),
        rule_before,
    }

    pub fn heading_before(mut self, words: impl Into<SharedString>) -> Self {
        self.heading_before = Some(words.into());
        self
    }

    pub fn accessible_name(mut self, words: impl Into<SharedString>) -> Self {
        self.accessible_name = Some(words.into());
        self
    }

    pub fn removal(self) -> Self {
        self.icon(icons::REMOVE)
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn detail(mut self, words: impl Into<SharedString>) -> Self {
        self.detail = Some(words.into());
        self
    }

    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    pub(super) fn held(mut self, blocked: bool) -> Self {
        self.held = blocked;
        self
    }

    fn enabled(&self) -> bool {
        self.blocked.is_none() && !self.held
    }

    properties! {
        destructive,
        one_line,
    }

    event_handler!(on_click(&gpui::ClickEvent));

    fn render(
        self,
        menu: &ElementId,
        icon_slot: bool,
        (take, reveal): (bool, bool),
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Option<MenuRow>) {
        let c = colors();
        let enabled = self.enabled();
        let key = self.id.element(menu);
        let focus = window
            .use_keyed_state(
                ElementId::NamedChild(
                    std::sync::Arc::new(key.clone()),
                    SharedString::new_static("focus"),
                ),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone()
            .tab_stop(enabled);
        // The row to bring into view: the one with the keyboard, or the one that takes it now.
        let reveal = enabled && reveal && (take || focus.is_focused(window));
        let ty = if self.small { Type::Small } else { Type::Body };
        let natural = self.one_line.then(|| {
            let icon = if icon_slot { ICON_SLOT } else { px(0.) };
            super::measure::width(window, ty, &self.label) + S * 2. + icon
        });
        let room = super::layer::trigger_of(menu, window, cx)
            .map_or(window.viewport_size().width - S * 2., |(_, room)| {
                room.size.width
            })
            - (XS + HAIRLINE_WIDTH) * 2.;
        let room = self.choice_limit.map_or(room, |limit| limit.min(room));
        let reading = (self.choice_hint.is_some() || natural.is_some_and(|width| width > room))
            && focus.is_focused(window)
            && window.last_input_was_keyboard();
        let beside = self.choice_hint.is_some();
        let hint = self.choice_hint.unwrap_or_else(|| self.label.clone());
        let bounds = Rc::new(std::cell::Cell::default());
        let words_color = if !enabled {
            c.disabled
        } else if self.destructive {
            c.destructive
        } else {
            c.text
        };
        let checked = self.checked;
        let mark = self.icon.or(checked.filter(|on| *on).map(|_| icons::OK));
        let note = self.blocked.clone().or(self.detail.clone());
        let name = self.accessible_name.as_ref().unwrap_or(&self.label);
        let spoken: SharedString = match &note {
            Some(note) => format!("{name}. {note}").into(),
            None => name.clone(),
        };
        let mut row = div()
            .id(key.clone())
            .flex()
            .flex_row()
            .items_center()
            .min_h(Density::Read.control())
            .when_some(natural, |row, width| row.min_w(width.min(room.max(px(0.)))))
            .px(S)
            .rounded(RADIUS_CONTROL)
            .text_color(words_color)
            .role(gpui::Role::MenuItem)
            .when(note.is_some(), |row| row.py(XS))
            .aria_label(spoken)
            // A checked item says so to assistive technology, as its painted mark does.
            .when_some(checked, |row, on| {
                row.aria_toggled(gpui::accesskit::Toggled::from(on))
            })
            .when(icon_slot, |row| {
                row.child(
                    div()
                        .w(ICON_SLOT)
                        .flex_none()
                        .icon_font(Type::Body)
                        .when_some(mark, |slot, mark| {
                            #[cfg(test)]
                            let slot = super::shown_text(slot, mark);
                            slot.child(SharedString::new_static(mark))
                        }),
                )
            })
            .when(self.one_line, |row| {
                if beside {
                    let (bounds, hint) = (bounds.clone(), hint.clone());
                    row.tooltip(move |_, cx| super::tooltip::beside(bounds.get(), hint.clone(), cx))
                } else {
                    row.tooltip(tip(hint.clone()))
                }
            })
            .child(
                super::v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .ty(ty)
                            .when(self.one_line, |words| words.truncate())
                            .child(self.label.clone()),
                    )
                    .when_some(note, |words, note| {
                        words.child(super::text::secondary_text(note))
                    }),
            )
            .when_some(self.key, |row, key| {
                row.child(
                    super::text::text(Type::Small, c.faint, key)
                        .flex_none()
                        .pl(S),
                )
            })
            .relative()
            .child(super::on_prepaint({
                let bounds = bounds.clone();
                move |rect, window, cx| {
                    bounds.set(rect);
                    if reveal {
                        reveal_row(rect, window, cx);
                    }
                    if reading && rect.intersects(&window.content_mask().bounds) {
                        let tip = if beside {
                            super::tooltip::beside_focus(hint)
                        } else {
                            super::tooltip::anchored("menu-label", hint)
                        };
                        let mut overlay = div().size_full().child(tip).into_any_element();
                        overlay.prepaint_as_root(rect.origin, rect.size.into(), window, cx);
                    }
                }
            }));
        let act: Option<OnClick> = self.on_click.map(|on_click| {
            Rc::new(
                move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let popup = state(window, cx);
                    let opener = popup.opener.clone();
                    let open = popup.open.clone();
                    let place = open
                        .as_ref()
                        .and_then(|open| super::layer::trigger_of(open, window, cx));
                    close_layer(window, cx);
                    on_click(event, window, cx);
                    let popup = state(window, cx);
                    if popup.open.is_some() {
                        if opener.is_some() {
                            popup.opener = opener;
                        }
                        popup.stand_in = place;
                    }
                },
            ) as OnClick
        });
        row = super::focus::tab_stop(row, &focus, super::focus::Ring::Border, window, cx);
        if enabled {
            row = row.cursor_pointer();
            if let Some(act) = act.clone() {
                row = row.on_click(move |event, window, cx| act(event, window, cx));
            }
        }
        let keys = enabled.then(|| MenuRow {
            key: self.id.clone(),
            focus,
            bounds,
            initial: super::focus::initial(&self.label),
            act,
        });
        // As for buttons, a choice can be found by its full name and its visible words.
        #[cfg(test)]
        let row = match self.accessible_name.filter(|name| *name != self.label) {
            Some(name) => super::target_as(row, name, Some(gpui::Role::MenuItem)),
            None => row,
        };
        let item = v_flex()
            .when(self.rule_before, |item| {
                item.child(div().py(XS).child(super::rule()))
            })
            .when_some(self.heading_before, |item, words| {
                item.child(div().px(S).py(XS).child(super::secondary_text(words)))
            })
            // Its hover is its layer's (`kit::surface`), chosen as the layer draws it.
            .child(super::surface::hovered(
                super::target_as(row, self.label.clone(), Some(gpui::Role::MenuItem)),
                enabled,
            ));
        let item = match checked {
            Some(true) => target(item, format!("{} (checked)", self.label)),
            _ => item,
        };
        (target(item, element_name(&key)).into_any_element(), keys)
    }
}

fn items(menu: &ElementId, mut items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> Div {
    items.sort_by_key(|item| item.icon == Some(icons::REMOVE));
    let icon_slot = items
        .iter()
        .any(|item| item.icon.is_some() || item.checked.is_some());
    let (open, take, reveal) = state_ref(window, cx)
        .filter(|popup| popup.open.as_ref() == Some(menu))
        .map_or((false, false, false), |popup| {
            (true, popup.focus_in, popup.reveal)
        });
    // The item that takes the keyboard as the menu opens: the chosen one, else the first enabled.
    let target = take
        .then(|| {
            let enabled = |item: &&MenuItem| item.enabled();
            items
                .iter()
                .filter(enabled)
                .find(|item| item.checked == Some(true))
                .or_else(|| items.iter().find(enabled))
                .map(|item| item.id.clone())
        })
        .flatten();
    let mut keys = std::collections::HashSet::with_capacity(items.len());
    let mut elements = Vec::with_capacity(items.len());
    let mut rows = Vec::new();
    for item in items {
        let fresh = keys.insert(item.id.clone());
        debug_assert!(
            fresh,
            "two items of the menu {menu:?} share the identity {:?}: give each its object's id \
             (MenuItem::keyed, Dropdown::keyed)",
            item.id
        );
        let takes = target.as_ref() == Some(&item.id);
        let (element, row) = item.render(menu, icon_slot, (takes, reveal), window, cx);
        elements.push(element);
        rows.extend(row);
    }
    if open {
        let popup = state(window, cx);
        if let PopupMode::Menu(before) = &popup.mode
            && before
                .iter()
                .any(|row| row.focus.is_focused(window) && !keys.contains(&row.key))
        {
            // The choice with the keyboard went: no key may act on the one in its place.
            close_layer(window, cx);
            crate::gui::kit::refresh_next_frame(window);
        } else {
            let first = target
                .and_then(|target| rows.iter().find(|row| row.key == target))
                .map(|row| row.focus.clone());
            popup.mode = PopupMode::Menu(rows.into());
            if let Some(first) = first {
                give_keyboard(&first, window, cx);
            }
        }
    }
    v_flex().children(elements)
}

impl super::IconButton {
    pub fn overflow(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self::new(id, icons::EXPAND, name)
    }

    pub fn more(id: impl Into<ElementId>, subject: &str) -> Self {
        let subject = if subject.trim().is_empty() {
            "the unnamed item"
        } else {
            subject
        };
        Self::overflow(id, format!("More actions for {subject}"))
    }

    pub fn row_menu(self, menu: &ElementId, window: &Window, cx: &App) -> Self {
        self.expanded(is_open(menu, window, cx)).row_shortcut()
    }

    pub fn row_shortcut(self) -> Self {
        self.hint("More actions (Shift+F10)")
    }
}

#[derive(IntoElement)]
pub struct MenuButton {
    id: ElementId,
    trigger: MenuTrigger,
    undo: Option<super::UndoScope>,
    field: Option<Box<super::TextField>>,
    heading: Option<SharedString>,
    items: Vec<MenuItem>,
    made: Option<Box<dyn FnOnce() -> Vec<MenuItem>>>,
    match_width: bool,
}

#[cfg(test)]
thread_local! {
    pub(crate) static ITEMS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

enum MenuTrigger {
    Link(super::Link),
    Button(super::Button),
    Icon(super::IconButton),
}

impl MenuButton {
    fn from_trigger(id: impl Into<ElementId>, trigger: MenuTrigger) -> Self {
        Self {
            id: id.into(),
            trigger,
            undo: None,
            field: None,
            heading: None,
            items: Vec::new(),
            made: None,
            match_width: false,
        }
    }

    pub fn new(id: impl Into<ElementId>, trigger: super::Button) -> Self {
        Self::from_trigger(id, MenuTrigger::Button(trigger))
    }

    pub fn more(id: impl Into<ElementId>, button: impl Into<ElementId>, subject: &str) -> Self {
        Self::icon(id, super::IconButton::more(button, subject))
    }

    pub(super) fn button_trigger(&self) -> Option<&super::Button> {
        match &self.trigger {
            MenuTrigger::Button(button) => Some(button),
            MenuTrigger::Icon(_) | MenuTrigger::Link(_) => None,
        }
    }

    pub(super) fn at_text_edge(mut self) -> Self {
        if let MenuTrigger::Button(button) = self.trigger {
            self.trigger = MenuTrigger::Button(button.at_text_edge());
        }
        self
    }

    pub fn link(id: impl Into<ElementId>, trigger: super::Link) -> Self {
        Self::from_trigger(id, MenuTrigger::Link(trigger))
    }

    pub fn icon(id: impl Into<ElementId>, trigger: super::IconButton) -> Self {
        Self::from_trigger(id, MenuTrigger::Icon(trigger))
    }

    pub fn undo_in(mut self, scope: super::UndoScope) -> Self {
        self.undo = Some(scope);
        self
    }

    pub fn in_field(mut self, field: super::TextField) -> Self {
        self.field = Some(Box::new(field));
        self.match_width = true;
        self
    }

    pub fn match_width(mut self) -> Self {
        self.match_width = true;
        self
    }

    pub fn heading(mut self, words: impl Into<SharedString>) -> Self {
        self.heading = Some(words.into());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items_when_open(mut self, make: impl FnOnce() -> Vec<MenuItem> + 'static) -> Self {
        self.made = Some(Box::new(make));
        self
    }
}

impl RenderOnce for MenuButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = is_open(&self.id, window, cx);
        let id = self.id.clone();
        let toggle =
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| toggle(&id, window, cx);
        let trigger = match self.trigger {
            MenuTrigger::Link(link) => link.expanded(open).on_click(toggle).into_any_element(),
            MenuTrigger::Button(button) => {
                button.expanded(open).on_click(toggle).into_any_element()
            }
            MenuTrigger::Icon(button) => button.expanded(open).on_click(toggle).into_any_element(),
        };
        let heading = self.heading.map(|words| {
            div()
                .px(S)
                .py(XS)
                .ty(Type::Small)
                .text_color(colors().muted)
                .child(words)
        });
        let menu = match self.field {
            Some(field) => v_flex().w_full().child(field.trailing(trigger)),
            None => v_flex().child(trigger),
        };
        if open {
            state(window, cx).undo = self.undo;
            let mut shown = self.items;
            if let Some(make) = self.made {
                let made = make();
                #[cfg(test)]
                ITEMS_MADE.with(|count| count.set(count.get() + made.len()));
                shown.extend(made);
            }
            open_from(
                menu,
                &self.id,
                self.match_width,
                v_flex()
                    .children(heading)
                    .child(items(&self.id, shown, window, cx)),
                window,
                cx,
            )
        } else {
            menu
        }
    }
}

pub fn side_options(sides: Vec<String>) -> impl Iterator<Item = (String, String)> {
    sides.into_iter().map(|side| {
        let words = crate::design::reader::human_label(&side);
        (side, words)
    })
}

#[derive(IntoElement)]
pub struct Dropdown<K: Eq + Hash + Clone + 'static> {
    id: ElementId,
    options: Vec<(K, SharedString)>,
    chosen: Option<K>,
    trigger_label: Option<SharedString>,
    placeholder: SharedString,
    name: SharedString,
    blocked: Option<SharedString>,
    width: Option<Pixels>,
    density: Density,
    extra: Vec<MenuItem>,
    remedies: Vec<MenuItem>,
    groups: Vec<usize>,
    locks: Vec<(K, SharedString)>,
    choice_hints: Vec<SharedString>,
    choice_limit: Option<Pixels>,
    locked_look: bool,
    focus: bool,
    small: bool,
    one_line: bool,
    on_select: Option<super::OnSelect<K>>,
}

impl Dropdown<&'static str> {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        options: impl IntoIterator<Item = &'static str>,
        chosen: Option<&'static str>,
    ) -> Self {
        Self::keyed(
            id,
            name,
            options.into_iter().map(|words| (words, words)),
            chosen,
        )
    }
}

impl<K: Eq + Hash + Clone + 'static> Dropdown<K> {
    pub fn keyed(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        options: impl IntoIterator<Item = (K, impl Into<SharedString>)>,
        chosen: Option<K>,
    ) -> Self {
        Self {
            id: id.into(),
            options: options
                .into_iter()
                .map(|(key, words)| (key, words.into()))
                .collect(),
            chosen,
            trigger_label: None,
            placeholder: SharedString::default(),
            name: name.into(),
            blocked: None,
            width: None,
            density: Density::Read,
            extra: Vec::new(),
            remedies: Vec::new(),
            groups: Vec::new(),
            locks: Vec::new(),
            choice_hints: Vec::new(),
            choice_limit: None,
            locked_look: false,
            focus: false,
            small: false,
            one_line: false,
            on_select: None,
        }
    }

    properties! {
        small,
        one_line,
    }

    pub fn group_at(mut self, index: usize) -> Self {
        self.groups.push(index);
        self
    }

    pub fn compact_choices(
        mut self,
        width: Pixels,
        hints: impl IntoIterator<Item = String>,
    ) -> Self {
        self.choice_limit = Some(width);
        self.choice_hints = hints.into_iter().map(SharedString::from).collect();
        self.one_line = true;
        self
    }

    pub fn trigger_label(mut self, key: K, label: impl Into<SharedString>) -> Self {
        if self.chosen.as_ref() == Some(&key) {
            self.trigger_label = Some(label.into());
        }
        self
    }

    pub fn blocked_choice(mut self, key: K, reason: impl Into<SharedString>) -> Self {
        self.locks.push((key, reason.into()));
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn lock_when_blocked(mut self) -> Self {
        self.locked_look = true;
        self
    }

    properties! {
        focus(bool),
        density(Density),
    }

    pub fn remedies(mut self, items: Vec<MenuItem>) -> Self {
        self.remedies = items;
        self
    }

    pub fn command(mut self, item: MenuItem) -> Self {
        self.extra.push(item);
        self
    }

    event_handler!(on_select(&K));
}

pub(super) fn blocked_reason(reason: SharedString) -> AnyElement {
    div()
        .px(S)
        .py(XS)
        .child(super::text::text(Type::Small, colors().muted, reason))
        .into_any_element()
}

pub(super) struct ChoiceFrame {
    pub id: ElementId,
    pub name: SharedString,
    pub words: Option<SharedString>,
    pub trigger_label: Option<SharedString>,
    pub placeholder: SharedString,
    pub blocked: Option<SharedString>,
    pub width: Option<Pixels>,
    pub density: Density,
    pub locked_look: bool,
    pub focus: bool,
    pub one_line: bool,
    pub shortcut: Option<SharedString>,
    pub ty: Type,
}

pub fn title_width(window: &Window, words: &str) -> Pixels {
    super::measure::width(window, Type::Title, words)
        + S
        + super::measure::icon_width(window, Type::Body, icons::DOWN)
        + HAIRLINE_WIDTH * 2.
}

impl ChoiceFrame {
    pub(super) fn column(self, window: &mut Window, cx: &mut App) -> Div {
        let c = colors();
        let title = self.ty == Type::Title;
        let short = self.trigger_label.filter(|_| self.words.is_some());
        let clipped = title || self.ty == Type::Small || self.one_line || short.is_some();
        let open = is_open(&self.id, window, cx);
        let enabled = self.blocked.is_none();
        let keyboard = window
            .use_keyed_state(
                ElementId::NamedChild(
                    std::sync::Arc::new(self.id.clone()),
                    SharedString::new_static("focus"),
                ),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone()
            .tab_stop(true);
        if self.focus && enabled {
            window.focus(&keyboard, cx);
        }
        let (words, words_color) = match self.words.clone() {
            Some(words) => (words, c.text),
            None => (self.placeholder.clone(), c.faint),
        };
        let toggle_id = self.id.clone();
        let trigger_id = ElementId::NamedChild(
            std::sync::Arc::new(self.id.clone()),
            SharedString::new_static("trigger"),
        );
        let trigger = div()
            .id(trigger_id.clone())
            .flex()
            .flex_row()
            .items_center()
            .gap(if title { S } else { XS })
            .min_h(self.density.control())
            .when(!title, |trigger| trigger.px(S))
            .py(DROPDOWN_PADDING)
            .rounded(RADIUS_CONTROL)
            .border(HAIRLINE_WIDTH)
            .border_color(if title {
                gpui::transparent_black()
            } else {
                c.field_border
            })
            .role(gpui::Role::ComboBox)
            .aria_label(self.name.clone())
            .map(|button| trigger(button, open))
            .when_some(self.words.clone(), |trigger, words| {
                trigger.aria_value(words)
            })
            .aria_placeholder(self.placeholder.clone())
            .child(target(
                div()
                    .when(!title, |text| text.flex_1())
                    .min_w_0()
                    .ty(self.ty)
                    .text_color(words_color)
                    .when(self.ty == Type::Small, |text| {
                        text.line_clamp(2).text_ellipsis()
                    })
                    .when(title || self.one_line, |text| text.truncate())
                    .map(|text| match short {
                        Some(label) => target(text, label.clone()).child(label),
                        None => {
                            #[cfg(test)]
                            let text = super::shown_text(text, &words);
                            text.child(words.clone())
                        }
                    }),
                format!("{} value", self.name),
            ))
            .child({
                let locked = !enabled && self.locked_look;
                div()
                    .flex_none()
                    .icon_font(Type::Body)
                    .text_color(if locked || title { c.muted } else { c.text })
                    .child(SharedString::new_static(if locked {
                        icons::READ_ONLY
                    } else {
                        icons::DOWN
                    }))
            });
        let mut trigger =
            super::focus::tab_stop(trigger, &keyboard, super::focus::Ring::Border, window, cx);
        trigger = match self.width {
            Some(width) => trigger.w(width),
            None => trigger.w_full(),
        };
        if let Some(reason) = self.blocked.clone() {
            if !self.locked_look {
                trigger = trigger.opacity(super::button::DISABLED_OPACITY);
            }
            trigger = trigger
                .aria_description(reason.clone())
                .tooltip(tip(if clipped {
                    format!("{words} · {reason}").into()
                } else {
                    reason
                }));
        } else {
            trigger = trigger.hover(|s| s.bg(c.hover));
            if let Some(chord) = self.shortcut {
                trigger = trigger
                    .aria_description(chord.clone())
                    .tooltip(tip(format!("{words} ({chord})").into()));
            } else if clipped {
                trigger = trigger.tooltip(tip(words));
            }
        }
        trigger = trigger
            .cursor_pointer()
            .on_click(move |_, window, cx| toggle(&toggle_id, window, cx));
        let trigger = target(trigger, self.name.clone());
        let trigger = target(trigger, element_name(&self.id));
        // The harness finds a locked drop-down by its name and `(locked)`.
        let trigger = if !enabled && self.locked_look {
            target(trigger, format!("{} (locked)", self.name))
        } else {
            trigger
        };
        v_flex()
            .when_some(self.width, |column, width| column.w(width))
            .when(self.width.is_none(), |column| column.w_full())
            .child(trigger)
    }
}

impl<K: Eq + Hash + Clone + 'static> RenderOnce for Dropdown<K> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = is_open(&self.id, window, cx);
        let column = ChoiceFrame {
            id: self.id.clone(),
            name: self.name.clone(),
            trigger_label: self.trigger_label,
            words: self
                .chosen
                .as_ref()
                .and_then(|chosen| self.options.iter().find(|(key, _)| key == chosen))
                .map(|(_, words)| words.clone()),
            placeholder: self.placeholder.clone(),
            blocked: self.blocked.clone(),
            width: self.width,
            density: self.density,
            locked_look: self.locked_look,
            focus: self.focus,
            one_line: self.one_line && !self.small,
            shortcut: None,
            ty: if self.small { Type::Small } else { Type::Body },
        }
        .column(window, cx);
        if !open {
            return column;
        }
        let ids = window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "choices".into()),
            cx,
            |_, _| RefCell::new(HashMap::<K, usize>::new()),
        );
        let mut ids = ids.read(cx).borrow_mut();
        let mut choices: Vec<MenuItem> = self
            .options
            .into_iter()
            .enumerate()
            .map(|(index, (key, words))| {
                let on_select = self.on_select.clone();
                let next = ids.len();
                let id = *ids.entry(key.clone()).or_insert(next);
                let mut item = MenuItem::with_id(ItemId::Choice(id), words)
                    .checked(self.chosen.as_ref() == Some(&key));
                item.rule_before = index > 0 && self.groups.contains(&index);
                item.one_line = self.one_line;
                item.choice_limit = self.choice_limit;
                item.choice_hint = self.choice_hints.get(index).cloned();
                item.small = self.small;
                item.blocked = self
                    .locks
                    .iter()
                    .find(|(value, _)| value == &key)
                    .map(|(_, reason)| reason.clone());
                item.on_click(move |_, window, cx| {
                    if let Some(on_select) = &on_select {
                        on_select(&key, window, cx);
                    }
                })
            })
            .collect();
        drop(ids);
        let small = self.small;
        choices.extend(self.extra.into_iter().map(|mut item| {
            item.small = small;
            item
        }));
        // Blocked: the reason at the top, and every choice and command held under it.
        if self.blocked.is_some() {
            for item in &mut choices {
                item.held = true;
            }
            if !self.remedies.is_empty() {
                if let Some(first) = choices.first_mut() {
                    first.rule_before = true;
                }
                choices.splice(
                    0..0,
                    self.remedies.into_iter().map(|mut item| {
                        item.small = small;
                        item
                    }),
                );
            }
        }
        let list = super::v_flex()
            .when_some(self.choice_limit, |list, width| list.max_w(width))
            .children(self.blocked.clone().map(blocked_reason))
            .child(items(&self.id, choices, window, cx));
        open_from(column, &self.id, true, list, window, cx)
    }
}

#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: Trigger,
    content: Content,
}

type MakeContent = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

enum Content {
    Made(AnyElement),
    WhenOpen(MakeContent),
}

enum Trigger {
    Button(super::Button),
    Status(super::status::StatusLink),
}

impl Popover {
    pub fn new(
        id: impl Into<ElementId>,
        trigger: super::Button,
        content: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: Trigger::Button(trigger),
            content: Content::Made(content.into_any_element()),
        }
    }

    pub fn on_status(
        id: impl Into<ElementId>,
        trigger: super::status::StatusLink,
        make: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            trigger: Trigger::Status(trigger),
            content: Content::WhenOpen(Box::new(make)),
        }
    }
}

impl RenderOnce for Popover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = is_open(&self.id, window, cx);
        let id = self.id.clone();
        let toggle =
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| toggle(&id, window, cx);
        let trigger = match self.trigger {
            Trigger::Button(button) => button.expanded(open).on_click(toggle).into_any_element(),
            Trigger::Status(link) => link.details(open).on_click(toggle).into_any_element(),
        };
        let popover = v_flex().child(trigger);
        if open {
            let content = match self.content {
                Content::Made(content) => content,
                Content::WhenOpen(make) => make(window, cx),
            };
            open_from(popover, &self.id, false, content, window, cx)
        } else {
            popover
        }
    }
}

#[derive(IntoElement)]
pub struct StatusMenu {
    id: ElementId,
    status: super::Status,
    hint: Option<SharedString>,
    items: Vec<MenuItem>,
}

impl StatusMenu {
    pub fn new(id: impl Into<ElementId>, status: super::Status) -> Self {
        Self {
            id: id.into(),
            status,
            hint: None,
            items: Vec::new(),
        }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }
}

impl RenderOnce for StatusMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = is_open(&self.id, window, cx);
        let id = self.id.clone();
        let trigger = super::status_link(
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "trigger".into()),
            self.status,
        )
        .choices(open)
        .on_click(move |_, window, cx| toggle(&id, window, cx));
        let trigger = if let Some(hint) = self.hint {
            trigger.hint(hint)
        } else {
            trigger
        };
        let menu = v_flex().child(trigger);
        if open {
            open_from(
                menu,
                &self.id,
                false,
                items(&self.id, self.items, window, cx),
                window,
                cx,
            )
        } else {
            menu
        }
    }
}
