//! Menus, drop-downs and popovers (`design::menu_popup`, `Dropdown`, `row_menu`).
//!
//! - `MenuButton`: a button that opens a menu of `MenuItem`s under it (a row's `⋯`, `New ▾`).
//! - `Dropdown`: a choice of one value from a list, shown in a field-like frame with a caret (the
//!   campaign switcher, a kind).
//! - `Popover`: any content in a raised layer under a trigger.
//!
//! One layer is open at a time in each window. The window's layers (`kit::layer::Layers`) keep
//! which one (`OpenPopup`), so a caller keeps no open flag, and a layer open in one window is not
//! open in another. A press on another trigger switches layers. Other outside presses
//! only close it. A choice closes it, and the root's Escape closes it
//! (`escape_open_popup`; a layer with levels of its own closes its inner one first,
//! `on_inner_escape`). A close by a key gives the keyboard back to what had it when the layer
//! opened.
//!
//! A popover's keys (`popover_key`): as it opens, its first Tab stop takes the keyboard (its
//! content's own focus, such as a search field, first). Down and Up move to the next and the
//! previous Tab stop inside it and wrap, except in a text field or a key list, whose arrows are
//! their own; Enter or Space acts on the control with the keyboard (its own click); Tab stays
//! inside; Escape closes it and gives the keyboard back to its opener. A popover taller than its
//! room scrolls by key: Down and Up by a line when no other Tab stop is left to move to (the Keys
//! panel's one button), Page Down and Page Up by its view less a line, Home and End to its ends.
//! Tab and Shift+Tab bring the control with the keyboard back into view.
//!
//! A menu's keys (`watch_keys`): as it opens, its chosen item, else its first enabled one, takes
//! the keyboard. Down and Up move over the enabled items and wrap at the ends, Home and End go to
//! the first and the last. Page Up and Page Down move by a view, keeping one row of context.
//! A typed letter or digit goes to the next item whose words start with
//! it, and Enter or Space acts. Each item keeps its own focus under its key, so the keyboard stays
//! on the same item when the items around it change. The layer opens
//! under its trigger, or above it when there is more room there, inside the pane or column that
//! holds the trigger (`kit::layer`); a long one scrolls.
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

/// The drop-down frame's padding above and below its words (a two-line name fills 39 px).
const DROPDOWN_PADDING: Pixels = px(2.5);

#[derive(Default, Clone)]
enum PopupMode {
    #[default]
    Popover,
    /// The enabled choices, in keyboard order. A menu may have none.
    Menu(Rc<[MenuRow]>),
    /// The arrows scroll the panel. Tab reaches its actions.
    Reading,
}

/// Which layer is open in one window, what had the keyboard when it opened, and the open menu's
/// keys. A part of that window's layers (`kit::layer::Layers`), reached only through the window
/// ([`state`], [`state_ref`]).
#[derive(Default)]
pub(super) struct OpenPopup {
    open: Option<ElementId>,
    /// Only a menu whose actions share an Undo scope may pass Ctrl+Z to it.
    undo: Option<super::UndoScope>,
    /// What Escape closes first inside the open layer, as the layer last drew it
    /// (`on_inner_escape`).
    inner_escape: Option<(ElementId, InnerEscape)>,
    /// What had the keyboard as the layer opened: it gets the keyboard back when the layer
    /// closes (`close_layer`).
    opener: Option<FocusHandle>,
    /// The layer opened and its menu has not yet given the keyboard to an item (`items`), nor
    /// its frame to itself (`open_from`).
    focus_in: bool,
    mode: PopupMode,
    /// The open layer's frame: it takes the keyboard as the layer opens when no item or field of
    /// its content took it, and holds Tab inside (`frame`).
    frame_focus: Option<FocusHandle>,
    /// The open layer's scroll, so the row with the keyboard can be brought into view.
    scroll: ScrollHandle,
    /// The row with the keyboard is to be brought into view as it is next placed: as the layer
    /// opens, and after each key that moves the keyboard.
    reveal: bool,
    /// Each layer drawn open in this frame (a kit layer, the note's `/` menu): the place it
    /// covers and how it closes. A press outside all of them closes them (`press_outside`).
    outside: Vec<(gpui::Bounds<Pixels>, Dismiss)>,
    /// Only another visible popup trigger may take the same press that closes this one.
    triggers: Vec<gpui::HitboxId>,
    /// The open layer was drawn from its trigger, in view, in the last frame.
    drawn: bool,
    /// The open layer opened since the last frame began, so it has not been drawn yet.
    fresh: bool,
    /// Its frame took the keyboard as it opened: as the next frame begins, the layer's first Tab
    /// stop takes it (`begin_frame`).
    first_stop: bool,
    /// Where the open layer opens while its own trigger is out of view: the trigger and room of
    /// the menu whose item opened it (`stand_in`). Only a menu item's act sets it.
    stand_in: Option<(gpui::Bounds<Pixels>, gpui::Bounds<Pixels>)>,
}

/// The open layer of `window`.
fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut OpenPopup {
    &mut super::layer::of(window, cx).popup
}

/// The open layer of `window`, if the window has layers yet.
fn state_ref<'a>(window: &Window, cx: &'a App) -> Option<&'a OpenPopup> {
    super::layer::get(window, cx).map(|layers| &layers.popup)
}

/// One level inside an open layer that Escape closes first; true when it closed one.
type InnerEscape = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

/// How an open layer closes on a press outside it.
type Dismiss = Rc<dyn Fn(&mut Window, &mut App)>;

/// As each frame starts (the root calls it): a layer that stayed open but was not drawn in the
/// last frame closes. Its trigger left the window (a row a reload removed, a form that closed)
/// or was scrolled out of its room. So no invisible menu keeps the global keys refused or eats the
/// next press.
pub fn begin_frame(window: &mut Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.is_some() && !popup.fresh && !popup.drawn {
        popup.open = None;
        popup.mode = PopupMode::Popover;
        window.refresh();
    }
    popup.drawn = false;
    popup.fresh = false;
    // The layer was drawn with its frame holding the keyboard: its first Tab stop takes it now,
    // unless its content took it as it drew.
    let first = std::mem::take(&mut popup.first_stop)
        .then(|| popup.frame_focus.clone())
        .flatten();
    // The open layers give their inner Escape and their places again as they draw. The rows
    // stay until the menu draws again, which compares them with its new ones (`items`).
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

/// An open layer's mark of the place it covers (its last child, in a `relative` layer): while
/// it is drawn, a press outside it calls `dismiss` (`press_outside`). Every
/// layer over the page uses it, the kit's own and a page's (the note's `/` menu).
pub fn dismiss_outside(dismiss: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let dismiss: Dismiss = Rc::new(dismiss);
    super::on_prepaint(move |bounds, window, cx| {
        state(window, cx).outside.push((bounds, dismiss));
    })
}

/// An expanded control and its hit area. Use the window's hit test so a trigger hidden
/// behind a dialog or outside a scroll cannot pass a press to the control above it.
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

/// A press outside closes the layer. Consume it except on another popup trigger.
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

/// While the open layer `id` draws: what Escape closes inside it first (a filter menu's open
/// fact). `escape` returns true when it closed one level, and the layer stays open; false lets the
/// Escape close the layer (`escape_open_popup`).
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

/// The root's Escape: one level inside the open layer (`on_inner_escape`), else the layer
/// (`close_open_popup`). True when it closed something.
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

/// The open layer `id` was placed in view in this frame (`kit::layer`).
pub(super) fn mark_drawn(id: &ElementId, window: &Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.as_ref() == Some(id) {
        popup.drawn = true;
    }
}

/// While layer `id` is open from a menu item: the trigger and room of that menu, where the layer
/// opens when its own trigger is out of view (`kit::layer`).
pub(super) fn stand_in(
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<(gpui::Bounds<Pixels>, gpui::Bounds<Pixels>)> {
    let popup = state_ref(window, cx)?;
    popup.stand_in.filter(|_| popup.open.as_ref() == Some(id))
}

/// Whether the layer of `id` is open in `window`.
pub fn is_open(id: &ElementId, window: &Window, cx: &App) -> bool {
    state_ref(window, cx).is_some_and(|popup| popup.open.as_ref() == Some(id))
}

/// Whether any kit layer is open in `window` (a modal test).
pub fn any_open(window: &Window, cx: &App) -> bool {
    state_ref(window, cx).is_some_and(|popup| popup.open.is_some())
}

pub(super) fn undo_scope(window: &Window, cx: &App) -> Option<super::UndoScope> {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())?
        .undo
        .clone()
}

/// Close the open layer, if any; true when one closed. The root calls it on Escape first.
pub fn close_open_popup(window: &mut Window, cx: &mut App) -> bool {
    close_layer(window, cx)
}

/// Open the layer of `id` from code (a key that opens a menu).
pub fn open_popup(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) {
    open_layer(id.into(), window, cx);
}

/// A reference panel opens with the keyboard on the scrolling frame. Tab reaches its controls.
pub fn open_for_reading(id: ElementId, window: &mut Window, cx: &mut App) {
    let frame = open_layer(id, window, cx);
    state(window, cx).mode = PopupMode::Reading;
    give_keyboard(&frame, window, cx);
}

/// Keep the opener for Escape and return the new layer's frame. A text
/// input can keep its selection highlighted while the menu has focus.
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

/// The one way the open layer takes the keyboard as it opens: to its row (`items`), else to its
/// frame (`open_from`). Until one of them takes it, `focus_in` stays, so a menu with no row to
/// take it (every choice blocked) leaves it to the frame and never behind the layer.
fn give_keyboard(to: &FocusHandle, window: &mut Window, cx: &mut App) {
    state(window, cx).focus_in = false;
    window.focus(to, cx);
}

/// Tests: the open layer has the keyboard (its frame, or a row or a field inside it).
#[cfg(test)]
pub(crate) fn keyboard_inside(window: &Window, cx: &App) -> bool {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())
        .and_then(|popup| popup.frame_focus.as_ref())
        .is_some_and(|frame| frame.contains_focused(window, cx))
}

/// The one way a layer closes on the DM's act (a choice, a press outside, Escape, its trigger).
/// A close by a key (Escape, Enter or Space on an item) gives the keyboard back to what had it as
/// the layer opened; a close by the pointer leaves the keyboard where the pointer put it (on a
/// press that no control took, the page: a scope chosen with the mouse, then Down walks the list).
/// True when a layer was open.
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

/// A drop-down can offer commands as well as values. Keep their identities separate.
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

/// One enabled item of the open menu, for its keys.
struct MenuRow {
    /// The item's identity in its menu (`MenuItem::keyed`, `Dropdown::keyed`).
    key: ItemId,
    focus: FocusHandle,
    bounds: Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    /// The first letter or digit of its words, in lower case (type-ahead).
    initial: Option<char>,
    act: Option<OnClick>,
}

/// The open menu's keys, before any binding of a page or a part (so the Library's Up, Down and
/// Space, or the run's letters, do not take them): only while one of its items has the keyboard.
/// The root keeps the subscription.
pub fn watch_keys(cx: &mut App) -> gpui::Subscription {
    cx.intercept_keystrokes(|event, window, cx| {
        if menu_key(&event.keystroke, window, cx) {
            cx.stop_propagation();
        }
    })
}

/// The open menu's answer to `keystroke`, or the open popover's; true when it took the key.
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
            // Leave the current row in view. Headers, blocked choices and wrapped
            // details occupy space even though none is a separate keyboard stop.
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

/// The most Tab stops a popover's arrow walks over before it gives up.
const WALK: usize = 4096;

/// The open popover's keys (a layer with no menu items: `Popover`, a status's list, the Keys
/// panel): while the keyboard is in it and not in a text field or a key list, Down and Up move it
/// to the next and the previous Tab stop inside the layer, wrapping. A layer taller than its room
/// scrolls by key: Down and Up by a line when it holds no other Tab stop to move to, Page Down
/// and Page Up by its view less a line, Home and End to its ends (`scroll::key_step`). Tab and
/// Shift+Tab bring the control with the keyboard back into view and go on to the focus trap. True
/// when it took the key.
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
        // A scroll key may have taken the control with the keyboard out of view; Tab and
        // Shift+Tab bring it back, also when they leave the keyboard on it (the layer's only
        // stop). The focus trap moves the keyboard.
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
            // The walk came back to the stop it left (the layer's only one), or found none: the
            // arrow scrolls the layer.
            super::scroll::key_step(&scroll, key, window) || stepped
        }
        key @ ("pagedown" | "pageup" | "home" | "end") => {
            super::scroll::key_step(&scroll, key, window)
        }
        _ => false,
    }
}

/// The open layer's scroll, the one its frame follows.
pub(crate) fn layer_scroll(window: &Window, cx: &App) -> Option<ScrollHandle> {
    state_ref(window, cx)
        .filter(|popup| popup.open.is_some())
        .map(|popup| popup.scroll.clone())
}

/// Give the keyboard to the next (`forward`) or the previous Tab stop inside `frame`, wrapping;
/// true when one took it. The walk goes over the window's Tab stops and leaves the keyboard where it
/// was when none is inside.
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

/// The row with the keyboard was placed at `row`: when it is to be revealed, it asks the layer
/// to show it whole.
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

/// The raised surface of a layer over the page (a menu, a popover, the note's `/` menu): the
/// raised colour, the rule's hairline, the layer's corners and its shadow. Every layer over the
/// page starts from it, so none can draw another, and each one marks its window as holding a
/// raised layer (`layer::raised_drawn`: F6 waits under it). The design lint keeps the layer's
/// shadow here.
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

/// The raised layer's frame around `content`: at most as wide and tall as its room allows, and
/// it scrolls past that. A press outside it closes it and does nothing else (`dismiss_outside`).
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
        // GPUI adds scroll padding to the bounds of every child, including
        // the marker that fills the frame. Only the content needs the inset.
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

/// `container` (the trigger's box) with the layer of `id` open from it (`kit::layer::attach`).
/// `match_width`: the layer is at least as wide as the trigger (a drop-down's list).
///
/// The one focus rule of every layer: a menu's item takes the keyboard as it opens (`items`);
/// a layer whose content took nothing (a popover of words, the Keys panel) gives it to its own
/// frame, so a key never reaches a field behind the layer. Its close gives it back to the opener
/// (`close_layer`).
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
    // The content did not take the keyboard as it was made (no row it can take, as in a menu
    // whose every choice is blocked): the keyboard is still where the layer opened from.
    if popup.open.as_ref() == Some(id)
        && popup.focus_in
        && focused == popup.opener
        && let Some(focus) = &focus
    {
        give_keyboard(focus, window, cx);
        // Once the layer is drawn, its first Tab stop takes the keyboard from the frame
        // (`begin_frame`), unless its content took it in the meantime (a field that takes it as
        // it draws).
        state(window, cx).first_stop = true;
        crate::gui::kit::refresh_next_frame(window);
    }
    super::layer::attach(container, id, match_width, move |widest, tallest| {
        let tallest = height_limit.map_or(tallest, |limit| limit.min(tallest));
        frame(layer, content, scroll, mode, focus, widest, tallest)
    })
}

/// The raised layer of `id` for a menu that opens from code, such as a row's right-click menu
/// (`open_popup`): draw it after the element it belongs to while `is_open(id)`. It opens under the
/// place it is drawn, or above it when there is more room there.
pub fn layer_for(
    id: &ElementId,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    open_from(div().w_full().h(px(0.0)), id, false, content, window, cx)
}

/// A menu that opens from code (`open_popup`), such as a run row's right-click menu: what it
/// asks (`top`) above its items, drawn through `layer_for` and keyed by `items` as every kit
/// menu is (arrows, Home, End, type-ahead, Enter, Escape, a press outside). Use `on_row`
/// inside a row while `is_open(id)`.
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

    /// Open at a point in the parent, with room to cross a narrow pane.
    pub fn at(self, at: Point<Pixels>) -> Div {
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(HAIRLINE_WIDTH)
            .child(super::layer::in_window(self))
    }

    /// Add to the row as a child. Use both edges of the row for placement
    /// without contributing to its height or taking its press.
    pub(crate) fn on_row(self) -> Div {
        div()
            .absolute()
            .inset_0()
            .child(self.on_trigger(div().size_full()))
    }

    /// Keep the whole line clear whether the menu fits below it or opens above.
    pub(super) fn on_line(self, height: Pixels) -> Self {
        self.on_trigger(div().w_full().h(height))
    }

    /// Place the menu against the control itself. An empty line after a
    /// control at the bottom of the window can fall outside the menu room.
    pub(crate) fn on_trigger(mut self, trigger: Div) -> Self {
        self.trigger = Some(Box::new(trigger));
        self
    }

    /// Leave some of the page visible beside a long, scrollable list.
    pub fn height_limit(mut self, limit: Pixels) -> Self {
        self.height_limit = Some(limit);
        self
    }

    /// End a history menu after a whole choice. For free-form content the
    /// text itself determines row heights, so use the original limit.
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

    /// Words above the items, such as the question its choices answer.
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

/// One choice in a menu: its words, an optional icon, and a reason when it is blocked (shown as
/// a note under its words, as `choice_note` does).
#[derive(Clone)]
pub struct MenuItem {
    /// Its identity in its menu: its element, its keyboard focus and its place in the menu's
    /// keys. No two items of one menu share it (`items` asserts it).
    id: ItemId,
    label: SharedString,
    accessible_name: Option<SharedString>,
    icon: Option<&'static str>,
    checked: Option<bool>,
    blocked: Option<SharedString>,
    /// Blocked by its menu, whose reason heads the layer (`blocked_reason`): no note of its own.
    held: bool,
    /// One muted line under its words that says what the choice is.
    detail: Option<SharedString>,
    destructive: bool,
    rule_before: bool,
    /// Its words keep one line, whole on hover and keyboard focus (`one_line`).
    one_line: bool,
    choice_hint: Option<SharedString>,
    choice_limit: Option<Pixels>,
    /// Its words in `Small` (a small drop-down's list).
    small: bool,
    /// A muted heading above this item, which starts a named group (`heading_before`).
    heading_before: Option<SharedString>,
    key: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl MenuItem {
    /// An item of the app's own fixed words, which are its identity in its menu.
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self::keyed(label.clone(), label)
    }

    /// An item built from the DM's data (an encounter, a note): `id` is that object's id, so two
    /// objects of one name stay two items, and the keyboard stays on its object when the list
    /// changes.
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
        /// The key that does the same outside the menu (`Ctrl+S`), shown at the row's end in faint
        /// `Small`, as a button's key is.
        key(text),
        /// A rule above this item: it starts a new group.
        rule_before,
    }

    /// A heading in muted `Small` above this item: it starts a named group (a run row's
    /// `Concentration save, DC 15`).
    pub fn heading_before(mut self, words: impl Into<SharedString>) -> Self {
        self.heading_before = Some(words.into());
        self
    }

    /// Retain the group name for a row whose visible heading is shared with its neighbours.
    pub fn accessible_name(mut self, words: impl Into<SharedString>) -> Self {
        self.accessible_name = Some(words.into());
        self
    }

    /// A reversible removal keeps the normal text colour. Add `.destructive()`
    /// only when the next step can lose work without Undo.
    pub fn removal(self) -> Self {
        self.icon(icons::REMOVE)
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A choice that is on or off (a filter): a check before its words when on.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// One muted `Small` line under its words that says what the choice is (a tile kind's
    /// `about`). A blocked item shows its reason in that place instead.
    pub fn detail(mut self, words: impl Into<SharedString>) -> Self {
        self.detail = Some(words.into());
        self
    }

    /// Disabled, with its reason under its words.
    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    /// The group's heading gives the shared reason these choices are unavailable.
    pub(super) fn held(mut self, blocked: bool) -> Self {
        self.held = blocked;
        self
    }

    /// It takes a press and the keyboard: not blocked, by its own reason or by its menu's.
    fn enabled(&self) -> bool {
        self.blocked.is_none() && !self.held
    }

    properties! {
        /// Red words for an action without Undo.
        destructive,
        /// Its words keep one line in any room: a long name is cut at its end, and is whole on
        /// hover, on keyboard focus and in its accessible name.
        one_line,
    }

    event_handler!(on_click(&gpui::ClickEvent));

    /// The item's element, and its row for the menu's keys while it is enabled. `take`: it takes
    /// the keyboard as the menu opens; `reveal`: the row with the keyboard is to come into view.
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
        // The item's own keyboard focus, kept under its identity, so the menu's keys move it by
        // the item and not by its place.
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
        // Give one-line choices room for their full label. When the label still
        // cannot fit, show the same words on keyboard focus as on hover.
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
        // The one checked value the painted mark, the accessible state and the tests' record are
        // all made from, here.
        let checked = self.checked;
        let mark = self.icon.or(checked.filter(|on| *on).map(|_| icons::OK));
        // The line under the words (a blocked reason, else the detail) is part of the item: in
        // its one target, its one focus place and its accessible name.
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
            // The words keep one line while the layer's room allows; a narrow room wraps them,
            // or cuts them at their end for a one-line item, whole on hover.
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
                    // Both hints defer drawing outside the menu clip. Only schedule
                    // one while this frame still shows part of the focused row.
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
        // A choice closes the menu (by a key, the keyboard goes back to its opener), then acts:
        // by a press, or by Enter or Space from the menu's keys.
        // A layer the act opens (a picker, from `Move to another encounter…`) gives the keyboard
        // back to what had it as this menu opened, and opens from this menu's trigger while its
        // own is out of view (`stand_in`).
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
        // Tests: the checked value the mark and the accessible state are made from, by the
        // item's words.
        let item = match checked {
            Some(true) => target(item, format!("{} (checked)", self.label)),
            _ => item,
        };
        (target(item, element_name(&key)).into_any_element(), keys)
    }
}

/// The menu's column of items. While the menu is open, it gives its enabled items to the menu's
/// keys (`watch_keys`), and as it opens its chosen item, else its first enabled one, takes the
/// keyboard.
///
/// Each item is known by its identity, never by its place: two items of one menu with one
/// identity are a fault of the caller (an object's words used where its id belongs), and a
/// debug build stops on it. When the item with the keyboard leaves the menu (a sync removed its
/// object), the menu closes before a key can act on another item.
fn items(menu: &ElementId, mut items: Vec<MenuItem>, window: &mut Window, cx: &mut App) -> Div {
    // Keep all removals after the safe choices before assigning keyboard focus.
    // A plain sort is stable, so edits, moves and multiple removals retain their order.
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
    /// Overflow with its own name (e.g. "More suggestions" or a tab's commands).
    /// For actions on an object, use `more` so the name always includes the object.
    pub fn overflow(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self::new(id, icons::EXPAND, name)
    }

    /// The same name on hover, on keyboard focus and in the accessibility tree.
    pub fn more(id: impl Into<ElementId>, subject: &str) -> Self {
        let subject = if subject.trim().is_empty() {
            "the unnamed item"
        } else {
            subject
        };
        Self::overflow(id, format!("More actions for {subject}"))
    }

    /// A row that anchors its own `LayerMenu` also opens it by Shift+F10.
    /// Announce the actual layer state and allow switching from another open menu.
    pub fn row_menu(self, menu: &ElementId, window: &Window, cx: &App) -> Self {
        self.expanded(is_open(menu, window, cx)).row_shortcut()
    }

    /// For a menu anchored to its button but also available from the row's keys.
    pub fn row_shortcut(self) -> Self {
        self.hint("More actions (Shift+F10)")
    }
}

/// A button that opens a menu under it.
///
/// ```ignore
/// kit::MenuButton::more(("row-menu", id), ("row-more", id), "Ash Tower")
///     .item(kit::MenuItem::new("Rename").on_click(...))
/// ```
#[derive(IntoElement)]
pub struct MenuButton {
    id: ElementId,
    trigger: MenuTrigger,
    undo: Option<super::UndoScope>,
    field: Option<Box<super::TextField>>,
    heading: Option<SharedString>,
    items: Vec<MenuItem>,
    /// Items made only while the menu is open (`items_when_open`).
    made: Option<Box<dyn FnOnce() -> Vec<MenuItem>>>,
    match_width: bool,
}

#[cfg(test)]
thread_local! {
    /// How many items menus made from data on this thread (`MenuButton::items_when_open`): a
    /// closed menu makes none.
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

    /// `trigger` is a kit button; its own `on_click` is replaced by the toggle.
    pub fn new(id: impl Into<ElementId>, trigger: super::Button) -> Self {
        Self::from_trigger(id, MenuTrigger::Button(trigger))
    }

    /// An object's actions. Keep the layer id separate from its button's focus id.
    pub fn more(id: impl Into<ElementId>, button: impl Into<ElementId>, subject: &str) -> Self {
        Self::icon(id, super::IconButton::more(button, subject))
    }

    pub(super) fn button_trigger(&self) -> Option<&super::Button> {
        match &self.trigger {
            MenuTrigger::Button(button) => Some(button),
            MenuTrigger::Icon(_) | MenuTrigger::Link(_) => None,
        }
    }

    /// Only a text button has padding to hang in the gutter.
    pub(super) fn at_text_edge(mut self) -> Self {
        if let MenuTrigger::Button(button) = self.trigger {
            self.trigger = MenuTrigger::Button(button.at_text_edge());
        }
        self
    }

    /// A link under an empty-state message can open a choice of next steps.
    pub fn link(id: impl Into<ElementId>, trigger: super::Link) -> Self {
        Self::from_trigger(id, MenuTrigger::Link(trigger))
    }

    /// A square icon trigger for a menu in a compact row.
    pub fn icon(id: impl Into<ElementId>, trigger: super::IconButton) -> Self {
        Self::from_trigger(id, MenuTrigger::Icon(trigger))
    }

    /// The commands in this menu belong to the given surface. Ctrl+Z closes
    /// the menu and uses that surface's newest Undo.
    pub fn undo_in(mut self, scope: super::UndoScope) -> Self {
        self.undo = Some(scope);
        self
    }

    /// An editable combo. The button stays inside the field, but the menu
    /// takes the full field as its anchor, including when opening above.
    pub fn in_field(mut self, field: super::TextField) -> Self {
        self.field = Some(Box::new(field));
        self.match_width = true;
        self
    }

    /// The menu at least as wide as its button (a menu of short words under a wider button).
    pub fn match_width(mut self) -> Self {
        self.match_width = true;
        self
    }

    /// Muted words above the items that say what they apply to (`This roll only`).
    pub fn heading(mut self, words: impl Into<SharedString>) -> Self {
        self.heading = Some(words.into());
        self
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    /// Items made from data (a note's headings) after those given by `item`: `make` runs only
    /// in a frame that draws the menu open, so a closed menu costs nothing however long its
    /// list would be.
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

/// A side is identified by its original name. Formatting may change spaces or case.
pub fn side_options(sides: Vec<String>) -> impl Iterator<Item = (String, String)> {
    sides.into_iter().map(|side| {
        let words = crate::design::reader::human_label(&side);
        (side, words)
    })
}

/// A choice of one value from a list (`design::Dropdown`): the chosen words (or the placeholder in
/// faint) and a caret in a field-like frame; its menu lists every choice with a check on the
/// chosen one.
#[derive(IntoElement)]
pub struct Dropdown<K: Eq + Hash + Clone + 'static> {
    id: ElementId,
    /// Each choice's identity (its value) and words.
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
    /// Only fixed application words can serve as their own keys.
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
    /// A choice among the DM's data (sessions, campaigns, events): each choice's value (its id)
    /// and words, so two choices of one name stay two, and the keyboard stays on its value when
    /// the list changes.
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
        /// Its words in `Small`, in the control and in its list (the rail's campaign switcher, two
        /// lines of a long name); by default they are `Body`, as a text field's are.
        small,
        /// A normal-size trigger and each choice keep one line, cut at the end and whole on hover (`MenuItem::one_line`): a
        /// list of the DM's names in a narrow column.
        one_line,
    }

    /// The choices from `index` on start a new group, under a rule (`Everything` apart from
    /// `D&D 2024` and the packages).
    pub fn group_at(mut self, index: usize) -> Self {
        self.groups.push(index);
        self
    }

    /// Bound one-line choices independently of the trigger. In row order, give
    /// their full names and identifying details on focus as well as hover.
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

    /// A short label for a narrow trigger. The menu, tooltip and accessible
    /// value keep the full text of the chosen option.
    pub fn trigger_label(mut self, key: K, label: impl Into<SharedString>) -> Self {
        if self.chosen.as_ref() == Some(&key) {
            self.trigger_label = Some(label.into());
        }
        self
    }

    /// The choice with `key` cannot be chosen now, with its reason on its row (`Already linked
    /// to another campaign.`).
    pub fn blocked_choice(mut self, key: K, reason: impl Into<SharedString>) -> Self {
        self.locks.push((key, reason.into()));
        self
    }

    /// Words shown while nothing is chosen.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Its choices cannot be chosen now: it still opens, by a press or a key, with `reason` at
    /// the top of its list and every choice blocked (`blocked_reason`).
    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    /// A fixed width (default: its parent's).
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    /// While blocked, it shows a lock in place of its caret and keeps its words in the text
    /// colour, so the DM reads the value and sees that it cannot change now (the campaign
    /// switcher during a run or a draft). The reason heads its list, and shows on hover.
    pub fn lock_when_blocked(mut self) -> Self {
        self.locked_look = true;
        self
    }

    properties! {
        /// Take the keyboard in this frame (a form that opens on this choice). Give `true` for one
        /// frame; the caller keeps the request.
        focus(bool),
        density(Density),
    }

    /// A way to resolve a block. These stay usable above the locked choices.
    pub fn remedies(mut self, items: Vec<MenuItem>) -> Self {
        self.remedies = items;
        self
    }

    /// A command after the choices (`Add campaign…`).
    pub fn command(mut self, item: MenuItem) -> Self {
        self.extra.push(item);
        self
    }

    event_handler!(
        /// The value the DM chose, even if the list was reordered.
        on_select(&K)
    );
}

/// The top of a blocked trigger's layer (`Dropdown::blocked`, `Picker::blocked`): why nothing
/// in it can be chosen now, in the place a blocked choice's note takes, as a choice's note reads.
pub(super) fn blocked_reason(reason: SharedString) -> AnyElement {
    div()
        .px(S)
        .py(XS)
        .child(super::text::text(Type::Small, colors().muted, reason))
        .into_any_element()
}

/// What a choice's field-like trigger shows (`Dropdown`, `kit::picker::Picker`).
pub(super) struct ChoiceFrame {
    pub id: ElementId,
    pub name: SharedString,
    /// The chosen words; `None` shows the placeholder in faint.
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

/// The frame beside the title words, including the caret, gap and borders.
pub fn title_width(window: &Window, words: &str) -> Pixels {
    super::measure::width(window, Type::Title, words)
        + S
        + super::measure::icon_width(window, Type::Body, icons::DOWN)
        + HAIRLINE_WIDTH * 2.
}

impl ChoiceFrame {
    /// The trigger in its column: the chosen words and a caret in a field-like frame, with its
    /// keyboard focus kept under the id. A press on it opens or closes the layer of `id`.
    pub(super) fn column(self, window: &mut Window, cx: &mut App) -> Div {
        let c = colors();
        let title = self.ty == Type::Title;
        let short = self.trigger_label.filter(|_| self.words.is_some());
        let clipped = title || self.ty == Type::Small || self.one_line || short.is_some();
        let open = is_open(&self.id, window, cx);
        let enabled = self.blocked.is_none();
        // The trigger's keyboard focus, kept under the drop-down's id so the caller can give it
        // the keyboard (`focus`).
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
        // A blocked trigger still opens, by a press or a key: its layer says why at its top
        // and its choices are blocked (`blocked_reason`), so the DM on the keyboard reads the
        // reason too. Its accessible description is the reason.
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
        // This state lives only while the menu is drawn open. Never recycle a removed
        // value's ID for its replacement, even when both have the same words.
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

/// Any content in a raised layer under a trigger (a form that opens from a button, a picker).
/// `Popover::on_status` opens it from a status link instead (a count of faults whose list opens
/// under it), and makes its content only while it is open.
#[derive(IntoElement)]
pub struct Popover {
    id: ElementId,
    trigger: Trigger,
    content: Content,
}

/// What makes a popover's content in a frame where its layer is open.
type MakeContent = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;

/// What a popover's layer holds: made with the popover, or made only while the layer is open.
enum Content {
    Made(AnyElement),
    WhenOpen(MakeContent),
}

/// What a popover opens from.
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

    /// A popover under a status link (`kit::status_link`); its own `on_click` is replaced by the
    /// toggle. `make` makes the content only in a frame where the layer is open, so a closed
    /// layer costs no row of a long list.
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

/// A status that opens a menu under it (`TitleLine::status`): the page header's
/// `2 notes need fixing`, whose menu lists each note. The status keeps its icon, word and colour;
/// the press opens or closes the menu as a `MenuButton`'s does.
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
