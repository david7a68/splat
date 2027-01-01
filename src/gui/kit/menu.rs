use super::{OnClick, button::element_name, target};
use crate::gui::icons;
use crate::gui::kit::v_flex;
use crate::gui::theme::{
    Density, HAIRLINE_WIDTH, ICON_SLOT, RADIUS_CONTROL, RADIUS_LAYER, S, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement, IntoElement,
    Keystroke, ParentElement, Pixels, Point, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::{cell::Cell, fmt::Debug, rc::Rc};

const DROPDOWN_PADDING: Pixels = px(2.5);
pub(super) const LAYER: &str = "SplatPopup";

#[derive(Default, Clone)]
enum PopupMode {
    #[default]
    Popover,
    Menu(Rc<[MenuRow]>),
    Reading,
}

struct MenuRow {
    focus: FocusHandle,
    words: SharedString,
    bounds: Rc<Cell<gpui::Bounds<Pixels>>>,
}

#[derive(PartialEq)]
enum Exit {
    Chosen,
    Dismissed,
    Gone,
}

struct Roll {
    /// Present only during combat, including for a preview in Lookup.
    heading: Option<FocusHandle>,
    takes_keyboard: bool,
}

#[derive(Default)]
pub(super) struct OpenPopup {
    open: Option<ElementId>,
    opener: Option<FocusHandle>,
    roll: Option<Roll>,
    /// The opener is a `Button::no_return`.
    no_return: bool,
    focus_in: bool,
    initial_item: Option<SharedString>,
    mode: PopupMode,
    row: Option<Vec<MenuItem>>,
    /// Where the pointer was, when a press opened it.
    pressed_at: Option<Pixels>,
    frame_focus: Option<FocusHandle>,
    scroll: ScrollHandle,
    reveal: bool,
    outside: Vec<(gpui::Bounds<Pixels>, Dismiss)>,
    /// The menu triggers, list rows and text fields. A press on one closes the layer and does its work.
    passes: Vec<gpui::HitboxId>,
    drawn: bool,
    first_stop: bool,
    stand_in: Option<super::layer::Anchor>,
    writing: Option<(FocusHandle, super::OnAct)>,
}

fn state<'a>(window: &Window, cx: &'a mut App) -> &'a mut OpenPopup {
    &mut super::layer::of(window, cx).popup
}

/// The layer that is open.
fn open<'a>(window: &Window, cx: &'a App) -> Option<&'a OpenPopup> {
    let popup = &super::layer::get(window, cx)?.popup;
    popup.open.is_some().then_some(popup)
}

type Dismiss = Rc<dyn Fn(&mut Window, &mut App)>;

pub fn begin_frame(window: &mut Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.is_some() && !popup.drawn {
        *popup = OpenPopup::default();
        window.refresh();
    }
    popup.drawn = false;
    popup.outside.clear();
    popup.passes.clear();
    popup.writing = None;
    if std::mem::take(&mut popup.first_stop)
        && let Some(frame) = popup.frame_focus.clone()
        && frame.is_focused(window)
    {
        step_in(&frame, true, window, cx);
    }
}

/// The field of the open layer that has the keyboard. A press outside closes the layer before the
/// field can say that the DM left it, so the layer says it.
pub(super) fn writes_in(field: &FocusHandle, left: super::OnAct, window: &Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.is_some() {
        popup.writing = Some((field.clone(), left));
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
                passes(bounds, window, cx);
            }))
    })
}

/// A press here closes the layer that is open and does its own work too.
/// The values under a filter are such a layer, and no menu is open then.
pub(super) fn passes(bounds: gpui::Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let hit = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
    state(window, cx).passes.push(hit.id);
}

pub fn press_outside(
    position: Point<Pixels>,
    button: gpui::MouseButton,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let popup = state(window, cx);
    let inside = popup.outside.iter();
    let inside = inside.map(|(bounds, _)| bounds);
    if popup.outside.is_empty() || inside.clone().any(|bounds| bounds.contains(&position)) {
        return false;
    }
    let switch =
        button == gpui::MouseButton::Left && popup.passes.iter().any(|hit| hit.is_hovered(window));
    let writing = state(window, cx).writing.take();
    let writing = writing.filter(|(field, _)| field.is_focused(window));
    for (_, dismiss) in std::mem::take(&mut state(window, cx).outside) {
        dismiss(window, cx);
    }
    if let Some((_, left)) = writing {
        window.defer(cx, move |window, cx| left(window, cx));
    }
    window.refresh();
    !switch
}

pub(super) fn mark_drawn(id: &ElementId, window: &Window, cx: &mut App) {
    let popup = state(window, cx);
    if popup.open.as_ref() == Some(id) {
        popup.drawn = true;
    }
}

pub(super) fn stand_in(id: &ElementId, window: &Window, cx: &App) -> Option<super::layer::Anchor> {
    let popup = open(window, cx)?;
    popup.stand_in.filter(|_| popup.open.as_ref() == Some(id))
}

pub fn is_open(id: &ElementId, window: &Window, cx: &App) -> bool {
    open(window, cx).is_some_and(|popup| popup.open.as_ref() == Some(id))
}

pub fn any_open(window: &Window, cx: &App) -> bool {
    open(window, cx).is_some()
}

/// The control that gets the keyboard back from the menu.
pub(super) fn opener(window: &Window, cx: &App) -> Option<FocusHandle> {
    let popup = open(window, cx).filter(|popup| !popup.no_return)?;
    popup.opener.clone()
}

/// `list` has the keyboard, and gets it back from the menu that is open now.
pub(super) fn opened_from(list: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(list, cx);
    if any_open(window, cx) {
        state(window, cx).opener = Some(list.clone());
    }
}

/// A row with its own controls can also open their menu from anywhere on the row.
pub fn row_shortcuts<E: InteractiveElement>(row: E, menu: ElementId) -> E {
    menu_asks(row, move |window, cx| open_popup(menu.clone(), window, cx))
}

/// The menu of a name that has no button for it. `make` builds the items as the menu opens.
pub fn name_menu<E: InteractiveElement + ParentElement + Styled>(
    name: E,
    menu: ElementId,
    make: impl Fn(&mut Window, &mut App) -> Vec<MenuItem> + 'static,
    window: &Window,
    cx: &App,
) -> E {
    let shown = row_menu(|| menu.clone(), window, cx);
    let name = menu_asks(name, move |window, cx| {
        let items = make(window, cx);
        open_row(menu.clone(), items, window, cx);
    });
    name.relative().children(shown)
}

/// A right click, Shift+F10 and the Menu key ask for the menu.
pub(super) fn menu_asks<E: InteractiveElement>(
    row: E,
    open: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let open = Rc::new(open);
    let keyed = open.clone();
    row.on_mouse_down(gpui::MouseButton::Right, move |_, window, cx| {
        open(window, cx);
        cx.stop_propagation();
    })
    .on_key_down(move |event, window, cx| {
        let key = &event.keystroke;
        let ctrl = key.modifiers.secondary(cx);
        if super::key_table::find(super::ROW_KEYS, &key.key, key.modifiers, ctrl)
            == Some(super::RowAction::Menu)
        {
            keyed(window, cx);
            cx.stop_propagation();
        }
    })
}

pub fn open_popup(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) {
    open_layer(id.into(), window, cx);
}

/// Open a menu from a link to one particular choice. A missing or disabled choice
/// leaves the keyboard on the frame so Enter cannot run an unrelated command.
pub fn open_item(
    id: impl Into<ElementId>,
    item: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    open_layer(id.into(), window, cx);
    state(window, cx).initial_item = Some(item.into());
}

pub(super) fn open_roll(
    id: ElementId,
    heading: Option<FocusHandle>,
    participant: bool,
    window: &mut Window,
    cx: &mut App,
) {
    open_layer(id, window, cx);
    state(window, cx).roll = Some(Roll {
        heading,
        takes_keyboard: participant && super::pane_step::writing_beside_fight(window, cx),
    });
}

pub(super) fn open_row(id: ElementId, items: Vec<MenuItem>, window: &mut Window, cx: &mut App) {
    open_layer(id, window, cx);
    state(window, cx).row = Some(items);
}

pub(super) fn row_menu(key: impl FnOnce() -> ElementId, window: &Window, cx: &App) -> Option<Div> {
    let rows = open(window, cx)?.row.clone()?;
    let mut menu = LayerMenu::new(key());
    menu.items = rows;
    is_open(&menu.id, window, cx).then(|| menu.on_row())
}

pub fn open_for_reading(id: ElementId, window: &mut Window, cx: &mut App) {
    let frame = open_layer(id, window, cx);
    state(window, cx).mode = PopupMode::Reading;
    give_keyboard(&frame, window, cx);
}

pub fn open_layer(id: ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    let opener = window.focused(cx);
    let no_return = super::pane_step::no_return(window, cx);
    let frame_focus = cx.focus_handle();
    let pressed_at = (!window.last_input_was_keyboard()).then(|| window.mouse_position().x);
    let popup = state(window, cx);
    *popup = OpenPopup {
        pressed_at,
        open: Some(id),
        opener,
        no_return,
        focus_in: true,
        frame_focus: Some(frame_focus.clone()),
        reveal: true,
        drawn: true,
        ..Default::default()
    };
    window.refresh();
    frame_focus
}

fn give_keyboard(to: &FocusHandle, window: &mut Window, cx: &mut App) {
    state(window, cx).focus_in = false;
    window.focus(to, cx);
}

/// True one time while a layer opens: the caller gives the keyboard to a field of the layer.
pub fn takes_keyboard(window: &Window, cx: &mut App) -> bool {
    std::mem::take(&mut state(window, cx).focus_in)
}

impl OpenPopup {
    fn return_to(&self, exit: Exit, window: &Window, cx: &App) -> Option<FocusHandle> {
        let from = self
            .opener
            .as_ref()
            .filter(|from| !self.no_return && from.is_rendered(window));
        let Some(roll) = &self.roll else {
            return from.filter(|_| exit != Exit::Gone).cloned();
        };
        if exit == Exit::Dismissed {
            return from.cloned();
        }
        // A digit meant for the fight must never replace words in another pane.
        if exit == Exit::Chosen
            && roll.takes_keyboard
            && let Some(heading) = roll.heading.as_ref().filter(|h| h.is_rendered(window))
        {
            return Some(heading.clone());
        }
        if let Some(field) = from.and_then(|from| super::find::roll_input(from, window, cx)) {
            field.protect_enter();
        } else if exit == Exit::Gone
            && let Some(heading) = &roll.heading
        {
            // Never let Enter intended for a vanished menu act on Amount.
            return heading.is_rendered(window).then(|| heading.clone());
        }
        from.cloned()
    }
}

/// The focused element left the window. A visible layer keeps the keyboard.
pub fn take_lost_focus(page: &FocusHandle, window: &mut Window, cx: &mut App) {
    let to = open(window, cx).and_then(|popup| {
        if popup.drawn {
            return popup.frame_focus.clone();
        }
        popup.return_to(Exit::Gone, window, cx)
    });
    window.focus(to.as_ref().unwrap_or(page), cx);
}

fn focused_layer<'a>(window: &Window, cx: &'a App) -> Option<&'a FocusHandle> {
    open(window, cx)?
        .frame_focus
        .as_ref()
        .filter(|frame| frame.contains_focused(window, cx))
}

/// A menu can be a child of its trigger's field. Only fields inside the layer keep their keys.
pub(super) fn behind_layer(field: &FocusHandle, window: &Window, cx: &App) -> bool {
    focused_layer(window, cx).is_some_and(|frame| !frame.contains(field, window))
}

#[cfg(feature = "test-support")]
pub fn keyboard_inside(window: &Window, cx: &App) -> bool {
    focused_layer(window, cx).is_some()
}

pub fn close_open_popup(window: &mut Window, cx: &mut App) -> bool {
    close_popup(Exit::Dismissed, window, cx)
}

fn close_popup(exit: Exit, window: &mut Window, cx: &mut App) -> bool {
    let popup = state(window, cx);
    if popup.open.is_none() {
        return false;
    }
    let old = std::mem::take(popup);
    if let Some(opener) = old.return_to(exit, window, cx) {
        super::focus::restored(&opener, window, cx);
        window.focus(&opener, cx);
    }
    window.refresh();
    true
}

pub(super) fn toggle(id: &ElementId, window: &mut Window, cx: &mut App) {
    if is_open(id, window, cx) {
        close_open_popup(window, cx);
    } else {
        open_layer(id.clone(), window, cx);
    }
}

pub fn watch_keys(cx: &mut App) -> gpui::Subscription {
    cx.intercept_keystrokes(|event, window, cx| {
        let mods = event.keystroke.modifiers;
        let tab = event.keystroke.key == "tab";
        let layers = super::layer::of(window, cx);
        layers.tabbed = tab && !(mods.control || mods.alt || mods.platform);
        if menu_key(&event.keystroke, window, cx) {
            cx.stop_propagation();
        }
    })
}

fn menu_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some((PopupMode::Menu(rows), frame)) =
        open(window, cx).map(|popup| (&popup.mode, &popup.frame_focus))
    else {
        return popover_key(keystroke, window, cx);
    };
    let rows = rows.clone();
    let at = rows.iter().position(|row| row.focus.is_focused(window));
    if at.is_none() && !frame.as_ref().is_some_and(|frame| frame.is_focused(window)) {
        return false;
    }
    let mods = keystroke.modifiers;
    if mods.control || mods.alt || mods.platform || mods.function {
        return false;
    }
    let count = rows.len();
    use super::ListCommand;
    let to = match ListCommand::from_key(keystroke, false) {
        // GPUI sends Enter and Space to the focused row's click handler on release.
        Some(ListCommand::Open) => return at.is_none(),
        Some(command) => {
            let view = state(window, cx).scroll.bounds().size.height;
            let page = at.map_or(0, |at| {
                let here = rows[at].bounds.get();
                let way = match command {
                    ListCommand::PageUp => &rows[..at],
                    _ => &rows[at + 1..],
                };
                let fits = |row: &&MenuRow| row.bounds.get().union(&here).size.height <= view;
                way.iter().filter(fits).count()
            });
            match command.step(at, count, page, command.is_arrow()) {
                Some(to) => to,
                None => return false,
            }
        }
        None => {
            // With no active row the walk starts at the first one.
            let from = at.unwrap_or((count * 2).saturating_sub(1));
            let handles: Vec<_> = rows.iter().map(|row| row.focus.clone()).collect();
            let words = |row: usize| &rows[row].words;
            let typed = super::focus::type_ahead(keystroke, from, &handles, words, window, cx);
            if typed {
                state(window, cx).reveal = true;
                window.refresh();
            }
            return typed;
        }
    };
    window.focus(&rows[to].focus, cx);
    state(window, cx).reveal = true;
    window.refresh();
    true
}

const WALK: usize = 4096;

fn popover_key(keystroke: &Keystroke, window: &mut Window, cx: &mut App) -> bool {
    let Some(popup) = open(window, cx) else {
        return false;
    };
    let scroll = popup.scroll.clone();
    let reading = matches!(popup.mode, PopupMode::Reading);
    let Some(frame) = focused_layer(window, cx).cloned() else {
        return false;
    };
    let key = keystroke.key.as_str();
    if key == "tab" {
        super::focus::show_again(window, cx);
        return false;
    }
    // A filter over words to read leaves the keys that scroll them.
    let scrolls = reading && matches!(key, "down" | "up" | "pagedown" | "pageup");
    if keystroke.modifiers.modified()
        || super::field::typing(window) && !scrolls
        || super::key_list::walking(window)
    {
        return false;
    }
    let steps = matches!(key, "down" | "up") && !reading && !frame.is_focused(window);
    if steps && step_in(&frame, key == "down", window, cx) {
        return true;
    }
    let scrolled = super::scroll::key_step(&scroll, gpui::Axis::Vertical, key, window);
    // A reader who moves on leaves the button, so a later Enter cannot press it out of view.
    if scrolled && reading && !super::field::typing(window) {
        window.focus(&frame, cx);
    }
    scrolled
}

pub fn layer_scroll(window: &Window, cx: &App) -> Option<ScrollHandle> {
    open(window, cx).map(|popup| popup.scroll.clone())
}

/// Moves the keyboard to the next stop inside `frame`.
pub fn step_in(frame: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) -> bool {
    let start = window.focused(cx);
    for _ in 0..WALK {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        let now = window.focused(cx);
        if now.is_none() || now == start {
            break;
        }
        if now.is_some_and(|now| now != *frame && frame.contains(&now, window)) {
            window.refresh();
            return true;
        }
    }
    if let Some(start) = start {
        window.focus(&start, cx);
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
        crate::gui::kit::refresh_next_frame(window);
        return;
    }
    popup.reveal = false;
    super::reveal::ask(row, super::reveal::Align::Least, window, cx);
}

pub fn raised() -> Div {
    let surface = floating_bar().child(super::layer::raised_mark());
    #[cfg(feature = "test-support")]
    let surface = surface.child(super::probe::raised());
    surface
}

/// A toolbar floats over its content without taking the pane and tab keys.
pub fn floating_bar() -> Div {
    let c = colors();
    div()
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER)
        .shadow_lg()
}

pub(super) fn open_from(
    container: Div,
    id: &ElementId,
    match_width: bool,
    content: impl IntoElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    open_fitting(container, id, match_width, |_, _| content, window, cx)
}

/// The padding and border between content and the outside edge of a popup.
pub(super) fn frame_inset() -> Pixels {
    XS + HAIRLINE_WIDTH
}

/// `content` gets the widest and the tallest that it can be inside the frame.
pub(super) fn open_fitting<E: IntoElement>(
    container: Div,
    id: &ElementId,
    match_width: bool,
    content: impl FnOnce(gpui::Pixels, gpui::Pixels) -> E + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    use gpui_component::FocusTrapElement;
    let layer = id.clone();
    let focused = window.focused(cx);
    let popup = state(window, cx);
    let scroll = popup.scroll.clone();
    let menu = matches!(popup.mode, PopupMode::Menu(_));
    let bar = !matches!(popup.mode, PopupMode::Popover);
    let focus = popup
        .frame_focus
        .clone()
        .filter(|_| popup.open.as_ref() == Some(id));
    if popup.focus_in
        && focused == popup.opener
        && let Some(focus) = &focus
    {
        // A link whose choice disappeared must not fall through to the first command.
        let first_stop = popup.initial_item.is_none();
        give_keyboard(focus, window, cx);
        state(window, cx).first_stop = first_stop;
        crate::gui::kit::refresh_next_frame(window);
    }
    super::layer::attach(container, id, match_width, move |widest, tallest| {
        let asks = super::scroll::takes_asks(&scroll, gpui::Axis::Vertical);
        let trap = ElementId::from((layer.clone(), "trap"));
        let body = div().p(XS).when(menu, |body| {
            body.pr(XS + crate::gui::theme::SCROLL_BAR_WIDTH)
        });
        let edges = frame_inset() * 2.;
        let frame = raised()
            .id((layer.clone(), "layer"))
            .relative()
            .max_w(widest)
            .max_h(tallest)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .occlude()
            .role(gpui::Role::Menu)
            .child(asks.0)
            .child(body.child(content(widest - edges, tallest - edges)))
            .child(asks.1)
            .when(bar, |frame| {
                let handle = super::scroll::Bar::new(&scroll);
                // The space under the last row.
                handle.state.empty.set(XS);
                let bar = div().absolute().inset_0().right(HAIRLINE_WIDTH);
                let bar = super::scroll::barred(bar, &layer, &handle, gpui::Axis::Vertical);
                div().id("scroll-frame").relative().child(frame).child(bar)
            })
            .child(dismiss_outside(move |window, cx| {
                if is_open(&layer, window, cx) {
                    close_open_popup(window, cx);
                }
            }));
        match focus {
            Some(focus) => frame
                .key_context(LAYER)
                .track_focus(&focus)
                .focus_trap(trap, &focus)
                .into_any_element(),
            None => frame.into_any_element(),
        }
    })
}

pub fn layer_for(
    id: &ElementId,
    content: impl IntoElement + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    open_from(div().w_full(), id, false, content, window, cx)
}

#[derive(IntoElement)]
pub struct LayerMenu {
    id: ElementId,
    trigger: Div,
    top: Option<AnyElement>,
    items: Vec<MenuItem>,
    opens_at_first: bool,
    of_row: bool,
    at_point: bool,
}

impl LayerMenu {
    properties! {
        /// The first enabled item has the keyboard, not a chosen one below other commands.
        opens_at_first,
    }

    pub fn new(id: ElementId) -> Self {
        Self {
            id,
            trigger: div().w_full().h(px(0.)),
            top: None,
            items: Vec::new(),
            opens_at_first: false,
            of_row: false,
            at_point: false,
        }
    }

    /// At the pointer. A long menu moves up until it fits in the window.
    pub fn at(mut self, at: Point<Pixels>) -> Div {
        self.at_point = true;
        div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(HAIRLINE_WIDTH)
            .child(super::layer::in_window(self))
    }

    /// Under the row. It starts at the pointer: near the button of the row or a right-click.
    pub fn on_row(mut self) -> Div {
        self.of_row = true;
        div()
            .absolute()
            .inset_0()
            .child(self.on_trigger(div().size_full()))
    }

    pub fn on_trigger(mut self, trigger: Div) -> Self {
        self.trigger = trigger;
        self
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
        let column = v_flex().children(self.top).child(items(
            &self.id,
            self.items,
            self.opens_at_first,
            window,
            cx,
        ));
        let menu = open_from(self.trigger, &self.id, false, column, window, cx);
        let pressed_at = open(window, cx).and_then(|popup| popup.pressed_at);
        let id = self.id.clone();
        let menu = menu.when(self.at_point, |menu| {
            menu.child(super::on_prepaint(move |_, window, cx| {
                super::layer::at_point(&id, window, cx);
            }))
        });
        menu.when_some(pressed_at.filter(|_| self.of_row), |menu, x| {
            menu.child(super::on_prepaint(move |_, window, cx| {
                super::layer::start_at(&self.id, x, window, cx);
            }))
        })
    }
}

#[derive(Clone, Default)]
pub struct MenuItem {
    id: SharedString,
    label: SharedString,
    accessible_name: Option<SharedString>,
    icon: Option<&'static str>,
    checked: Option<bool>,
    blocked: Option<SharedString>,
    held: bool,
    detail: Option<SharedString>,
    destructive: bool,
    rule_before: bool,
    small: bool,
    heading_before: Option<SharedString>,
    key: Option<SharedString>,
    pub(super) on_click: Option<OnClick>,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self::keyed(label.clone(), label)
    }

    pub fn keyed(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            ..Default::default()
        }
    }

    properties! {
        key(text),
        rule_before,
        heading_before(text),
        accessible_name(text),
        icon(&'static str),
        checked(bool),
        detail(text),
        blocked(reason),
        destructive,
        held(bool),
    }

    pub fn removal(self) -> Self {
        self.icon(icons::REMOVE)
    }

    fn enabled(&self) -> bool {
        self.blocked.is_none() && !self.held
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
        let key = ElementId::from((menu.clone(), self.id.clone()));
        let focus = super::focus::own_handle(&key, window, cx).tab_stop(enabled);
        let reveal = enabled && reveal && (take || focus.is_focused(window));
        let ty = if self.small { Type::Small } else { Type::Body };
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
        let words = div().ty(ty).child(self.label.clone());
        let words = v_flex().flex_1().min_w_0().child(words);
        let shortcut = self.key.map(|key| super::text(Type::Small, c.faint, key));
        let shortcut = shortcut.map(|key| key.flex_none().pl(S));
        let bounds = Rc::new(Cell::default());
        let drawn = bounds.clone();
        let mut row = super::h_flex()
            .id(key.clone())
            .min_h(Density::Read.control())
            .px(S)
            .py(XS)
            .rounded(RADIUS_CONTROL)
            .text_color(words_color)
            .role(gpui::Role::MenuItem)
            .aria_label(spoken)
            .when_some(checked, |row, on| {
                row.aria_toggled(gpui::accesskit::Toggled::from(on))
            })
            .children(icon_slot.then(|| {
                let slot = div().w(ICON_SLOT).flex_none().icon_font(Type::Body);
                #[cfg(feature = "test-support")]
                let slot = slot.when_some(mark, super::shown_text);
                slot.children(mark)
            }))
            .child(words.children(note.map(super::secondary_text)))
            .children(shortcut)
            .relative()
            .child(super::on_prepaint(move |at, window, cx| {
                drawn.set(at);
                if reveal {
                    reveal_row(at, window, cx);
                }
            }));
        if enabled {
            row = super::focus::tab_stop(row, &focus, super::focus::Ring::Border, window, cx);
        }
        if let Some(click) = self.on_click.filter(|_| enabled) {
            let menu = menu.clone();
            row = row.cursor_pointer().on_click(move |event, window, cx| {
                let opener = opener(window, cx);
                let place = super::layer::trigger_of(&menu, window, cx);
                close_popup(Exit::Chosen, window, cx);
                super::results::menu_pressed(window, cx);
                click(event, window, cx);
                let popup = state(window, cx);
                if popup.open.is_some() {
                    popup.opener = opener.or_else(|| popup.opener.take());
                    popup.stand_in = place;
                }
            });
        }
        let keys = enabled.then(|| MenuRow {
            focus,
            words: self.label.clone(),
            bounds,
        });
        #[cfg(feature = "test-support")]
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

fn items(
    menu: &ElementId,
    mut items: Vec<MenuItem>,
    opens_at_first: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    items.sort_by_key(|item| item.icon == Some(icons::REMOVE));
    let icon_slot = items
        .iter()
        .any(|item| item.icon.is_some() || item.checked.is_some());
    let popup = state(window, cx);
    let open = popup.open.as_ref() == Some(menu);
    let reveal = open && popup.reveal;
    let mut enabled = items.iter().enumerate().filter(|(_, item)| item.enabled());
    let first = match popup.initial_item.as_ref() {
        Some(key) => enabled.find(|(_, item)| &item.id == key),
        None => enabled.min_by_key(|(_, item)| !opens_at_first && item.checked != Some(true)),
    };
    let target = first.filter(|_| open && popup.focus_in).map(|(i, _)| i);
    let mut rows = Vec::new();
    let elements = v_flex().children(items.into_iter().enumerate().map(|(i, item)| {
        let take = target == Some(i);
        let (element, row) = item.render(menu, icon_slot, (take, reveal), window, cx);
        if let Some(row) = row {
            if take {
                give_keyboard(&row.focus, window, cx);
            }
            rows.push(row);
        }
        element
    }));
    if open {
        state(window, cx).mode = PopupMode::Menu(rows.into());
    }
    elements
}

const ROW: &str = "row-actions";

/// Marks a row whose buttons can wait for the pointer ([`super::IconButton::on_row_hover`]).
pub fn shows_on_hover<E: InteractiveElement>(row: E) -> E {
    row.group(ROW)
}

fn more_name(subject: &str) -> String {
    let subject = Some(subject).filter(|subject| !subject.trim().is_empty());
    let subject = subject.unwrap_or("the unnamed item");
    format!("More actions for {subject}")
}

impl super::IconButton {
    pub fn overflow(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self::new(id, icons::EXPAND, name)
    }

    pub fn more(id: impl Into<ElementId>, subject: &str) -> Self {
        Self::overflow(id, more_name(subject))
    }

    pub fn row_menu(self, menu: &ElementId, window: &Window, cx: &App) -> Self {
        self.expanded(is_open(menu, window, cx)).row_shortcut()
    }

    /// Shows only under the pointer on its row ([`shows_on_hover`]), and is no Tab stop.
    pub fn on_row_hover(self) -> Div {
        let slot = div().child(self.listed()).invisible();
        slot.group_hover(ROW, |slot| slot.visible())
    }

    pub fn row_shortcut(self) -> Self {
        self.hint("More actions (Shift+F10)")
    }
}

type Content = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;
/// Gets the width and height available inside the frame.
pub(super) type Fitting = Box<dyn FnOnce(Pixels, Pixels) -> AnyElement>;

#[derive(IntoElement)]
pub struct MenuButton {
    pub(super) id: ElementId,
    trigger: MenuTrigger,
    field: Option<super::TextField>,
    heading: Option<SharedString>,
    items: Vec<MenuItem>,
    made: Option<Box<dyn FnOnce() -> Vec<MenuItem>>>,
    popover: Option<Content>,
    fitting: Option<Fitting>,
    match_width: bool,
}

enum MenuTrigger {
    Link(super::Link),
    Button(super::Button),
    Status(super::status::StatusLink),
    Value(super::Value),
}

impl MenuButton {
    fn from_trigger(id: impl Into<ElementId>, trigger: MenuTrigger) -> Self {
        Self {
            id: id.into(),
            trigger,
            field: None,
            heading: None,
            items: Vec::new(),
            made: None,
            popover: None,
            fitting: None,
            match_width: false,
        }
    }

    pub fn new(id: impl Into<ElementId>, trigger: super::Button) -> Self {
        Self::from_trigger(id, MenuTrigger::Button(trigger))
    }

    /// Ask before an action without Undo. Enter cancels until the DM selects the action.
    pub fn confirm(button: super::Button, item: MenuItem) -> Self {
        let id = button.element_id().clone();
        let confirm = ElementId::NamedChild(std::sync::Arc::new(id), "confirm".into());
        Self::new(confirm, button)
            .heading("You cannot undo this.")
            .item(MenuItem::new("Cancel").on_click(|_, _, _| {}))
            .item(item)
    }

    pub fn more(id: impl Into<ElementId>, button: impl Into<ElementId>, subject: &str) -> Self {
        Self::new(id, super::IconButton::more(button, subject))
    }

    /// Keep the menu's subject while showing a short status beside the dots.
    pub fn more_labeled(
        id: impl Into<ElementId>,
        button: impl Into<ElementId>,
        subject: &str,
        label: impl Into<SharedString>,
    ) -> Self {
        let name = more_name(subject);
        let label = label.into();
        let hint = format!("{name} · {label}");
        let trigger = super::Button::quiet(button, label)
            .density(Density::Read)
            .icon_after(icons::EXPAND)
            .name(name)
            .hint(hint);
        Self::new(id, trigger)
    }

    pub(super) fn button_trigger(&self) -> Option<&super::Button> {
        match &self.trigger {
            MenuTrigger::Button(button) => Some(button),
            _ => None,
        }
    }

    pub(super) fn map_button(mut self, map: impl FnOnce(super::Button) -> super::Button) -> Self {
        if let MenuTrigger::Button(button) = self.trigger {
            self.trigger = MenuTrigger::Button(map(button));
        }
        self
    }

    /// A status shows its icon alone, with its words in the hint.
    pub(super) fn brief(mut self) -> Self {
        if let MenuTrigger::Status(link) = self.trigger {
            self.trigger = MenuTrigger::Status(link.brief());
        }
        self
    }

    pub(super) fn width(&self, window: &Window) -> Pixels {
        match &self.trigger {
            MenuTrigger::Link(link) => link.width(window),
            MenuTrigger::Button(button) => button.width(window),
            MenuTrigger::Status(link) => {
                let glyph = self.status_glyph();
                link.width(window) + XS + super::measure::icon_width(window, Type::Small, glyph)
            }
            MenuTrigger::Value(_) => px(0.0),
        }
    }

    /// The part of the width that [`Self::brief`] takes away.
    pub(super) fn words_width(&self, window: &Window) -> Pixels {
        match &self.trigger {
            MenuTrigger::Status(link) => link.words_width(window),
            _ => px(0.0),
        }
    }

    fn status_glyph(&self) -> &'static str {
        match self.popover {
            Some(_) => icons::INFO,
            None => icons::DOWN,
        }
    }

    pub fn link(id: impl Into<ElementId>, trigger: super::Link) -> Self {
        Self::from_trigger(id, MenuTrigger::Link(trigger))
    }

    /// A layer of any content, on a button.
    pub fn popover(
        id: impl Into<ElementId>,
        trigger: super::Button,
        content: impl IntoElement,
    ) -> Self {
        let content = content.into_any_element();
        let mut button = Self::new(id, trigger);
        button.popover = Some(Box::new(move |_, _| content));
        button
    }

    /// A layer that scrolls by itself. Give it the free width and height inside the frame.
    pub(super) fn fitting(id: impl Into<ElementId>, trigger: super::Button, make: Fitting) -> Self {
        let mut button = Self::new(id, trigger);
        button.fitting = Some(make);
        button
    }

    /// A menu on a line that shows a status.
    pub fn status(id: impl Into<ElementId>, trigger: super::status::StatusLink) -> Self {
        let id = id.into();
        let trigger = trigger.named((id.clone(), "trigger").into());
        Self::from_trigger(id, MenuTrigger::Status(trigger))
    }

    /// A layer of any content, on a line that shows a status.
    pub fn details(
        id: impl Into<ElementId>,
        trigger: super::status::StatusLink,
        make: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut button = Self::from_trigger(id, MenuTrigger::Status(trigger));
        button.popover = Some(Box::new(make));
        button
    }

    /// A layer of any content, on a value that the page shows.
    pub fn value(
        id: impl Into<ElementId>,
        trigger: super::Value,
        make: impl FnOnce(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut button = Self::from_trigger(id, MenuTrigger::Value(trigger));
        button.popover = Some(Box::new(make));
        button
    }

    pub fn in_field(mut self, field: super::TextField) -> Self {
        if field.has_warning()
            && let MenuTrigger::Button(button) = self.trigger
        {
            self.trigger = MenuTrigger::Button(button.warning_below());
        }
        self.field = Some(field);
        self.match_width = true;
        self
    }

    properties! { match_width, heading(text), }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items_when_open(mut self, make: impl FnOnce() -> Vec<MenuItem> + 'static) -> Self {
        self.made = Some(Box::new(make));
        self
    }

    /// For items that need the app: build them only when this is true.
    pub fn is_open(&self, window: &Window, cx: &App) -> bool {
        is_open(&self.id, window, cx)
    }
}

impl RenderOnce for MenuButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.is_open(window, cx);
        let id = self.id.clone();
        let toggle =
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| toggle(&id, window, cx);
        let glyph = self.status_glyph();
        let minimum = self.button_trigger().and_then(super::Button::minimum_width);
        let trigger = match self.trigger {
            MenuTrigger::Status(link) => {
                link.opens(open, glyph).on_click(toggle).into_any_element()
            }
            MenuTrigger::Link(link) => link.expanded(open).on_click(toggle).into_any_element(),
            MenuTrigger::Value(value) => value.expanded(open).on_click(toggle).into_any_element(),
            MenuTrigger::Button(button) => {
                button.expanded(open).on_click(toggle).into_any_element()
            }
        };
        let heading = self
            .heading
            .map(|words| super::secondary_text(words).px(S).py(XS));
        let menu = match self.field {
            Some(field) => {
                // The glyph stands where a dropdown has it.
                let glyph = super::measure::icon_width(window, Type::Heading, icons::DOWN);
                let side = (super::IconButton::SIZE - glyph) / 2.;
                let trigger = gpui::div().flex_none().mr(-side).child(trigger);
                v_flex().w_full().child(field.trailing(trigger))
            }
            None => v_flex().when_some(minimum, Div::min_w).child(trigger),
        };
        if !open {
            return menu;
        }
        if let Some(make) = self.fitting {
            return open_fitting(menu, &self.id, false, make, window, cx);
        }
        if let Some(make) = self.popover {
            return open_from(menu, &self.id, false, make(window, cx), window, cx);
        }
        let mut shown = self.items;
        shown.extend(self.made.into_iter().flat_map(|make| make()));
        let shown = items(&self.id, shown, false, window, cx);
        let shown = v_flex().children(heading).child(shown);
        open_from(menu, &self.id, self.match_width, shown, window, cx)
    }
}

pub fn side_options(sides: Vec<String>) -> impl Iterator<Item = (String, String)> {
    sides.into_iter().map(|side| {
        let words = crate::design::reader::human_label(&side);
        (side, words)
    })
}

#[derive(IntoElement)]
pub struct Dropdown<K: PartialEq + Debug + 'static> {
    frame: ChoiceFrame,
    options: Vec<(K, SharedString)>,
    chosen: Option<K>,
    extra: Vec<MenuItem>,
    group_at: Option<usize>,
    locks: Vec<(K, SharedString)>,
    letters: bool,
    on_select: Option<super::OnSelect<K>>,
}

impl<K: PartialEq + Debug + 'static> Dropdown<K> {
    pub fn keyed(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        options: impl IntoIterator<Item = (K, impl Into<SharedString>)>,
        chosen: Option<K>,
    ) -> Self {
        let options: Vec<(K, SharedString)> = options
            .into_iter()
            .map(|(key, words)| (key, words.into()))
            .collect();
        let mut frame = ChoiceFrame::new(id.into(), name.into());
        let shown = options.iter().find(|(key, _)| Some(key) == chosen.as_ref());
        frame.words = shown.map(|(_, words)| words.clone());
        Self {
            frame,
            options,
            chosen,
            extra: Vec::new(),
            group_at: None,
            locks: Vec::new(),
            letters: false,
            on_select: None,
        }
    }

    pub fn small(mut self) -> Self {
        self.frame.ty = Type::Small;
        self
    }

    properties! { in frame:
        one_line, placeholder(impl Into<SharedString>), blocked(reason), width(Pixels),
        focus(bool), density(Density),
    }

    /// The width at which the closed menu shows its words whole.
    pub(super) fn whole_width(&self, window: &Window) -> Pixels {
        let frame = &self.frame;
        let words = frame.trigger_label.as_ref().or(frame.words.as_ref());
        let words = super::measure::width(window, frame.ty, words.unwrap_or(&frame.placeholder));
        let glyph = super::measure::icon_width(window, Type::Body, icons::DOWN);
        words + S * 2. + XS + glyph + HAIRLINE_WIDTH * 2.
    }

    /// The page holds the keyboard place of the closed menu.
    pub fn track(mut self, handle: &FocusHandle) -> Self {
        self.frame.track = Some(handle.clone());
        self
    }

    /// The trigger's own words for one choice.
    pub fn trigger_label(mut self, key: K, label: impl Into<SharedString>) -> Self {
        if self.chosen.as_ref() == Some(&key) && self.frame.words.is_some() {
            self.frame.trigger_label = Some(label.into());
        }
        self
    }

    pub fn blocked_choice(mut self, key: K, reason: impl Into<SharedString>) -> Self {
        self.locks.push((key, reason.into()));
        self
    }

    properties! {
        /// A rule lies before this choice.
        group_at(usize),
        /// In a form a choice only fills the form, so a letter also chooses in the closed menu.
        letters,
    }

    pub fn command(mut self, item: MenuItem) -> Self {
        self.extra.push(item);
        self
    }

    event_handler!(on_select(&K));
}

/// A letter goes to the next of these rows that starts with it, and chooses it.
fn letter_keys<K: PartialEq + 'static>(
    column: Div,
    rows: Vec<(K, SharedString)>,
    chosen: Option<K>,
    on_select: Option<super::OnSelect<K>>,
) -> Div {
    let at = rows
        .iter()
        .position(|(key, _)| Some(key) == chosen.as_ref());
    // With no choice yet the walk starts at the first row.
    let from = at.unwrap_or((rows.len() * 2).saturating_sub(1));
    // Before the button, which a space would press.
    column.capture_key_down(move |event, window, cx| {
        let mods = event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let choose = |row: usize, window: &mut Window, cx: &mut App| {
            let to = rows.get(row).filter(|_| Some(row) != at);
            if let (Some((key, _)), Some(on_select)) = (to, &on_select) {
                on_select(key, window, cx);
            }
        };
        let words = |row: usize| &rows[row].1;
        let key = &event.keystroke;
        if super::focus::typed_row(key, from, rows.len(), words, choose, window, cx) {
            cx.stop_propagation();
        }
    })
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
    pub focus: bool,
    pub track: Option<FocusHandle>,
    pub one_line: bool,
    pub shortcut: Option<SharedString>,
    pub ty: Type,
}

impl ChoiceFrame {
    pub(super) fn new(id: ElementId, name: SharedString) -> Self {
        Self {
            id,
            name,
            words: None,
            trigger_label: None,
            placeholder: SharedString::default(),
            blocked: None,
            width: None,
            density: Density::Read,
            focus: false,
            track: None,
            one_line: false,
            shortcut: None,
            ty: Type::Body,
        }
    }

    pub(super) fn column(self, window: &mut Window, cx: &mut App) -> Div {
        let c = colors();
        let title = self.ty == Type::Title;
        let small = self.ty == Type::Small;
        let one_line = title || self.one_line;
        let clipped = one_line || small || self.trigger_label.is_some();
        let open = is_open(&self.id, window, cx);
        let enabled = self.blocked.is_none();
        let keyboard = self.track;
        let keyboard = keyboard.unwrap_or_else(|| super::focus::own_handle(&self.id, window, cx));
        if self.focus && enabled {
            window.focus(&keyboard, cx);
        }
        let (words, ink) = match self.words.clone() {
            Some(words) => (words, c.text),
            None => (self.placeholder.clone(), c.faint),
        };
        // A label that adds to the choice says it all: the hint and a screen reader have it whole.
        let adds = |label: &SharedString| label.contains(&*words);
        let whole = self.trigger_label.clone().filter(adds);
        let whole = whole.unwrap_or_else(|| words.clone());
        let value = div()
            .when(!title, |text| text.flex_1())
            .min_w_0()
            .ty(self.ty)
            .text_color(ink)
            .when(small && !one_line, |text| {
                text.line_clamp(2).text_ellipsis()
            })
            .when(one_line, |text| text.truncate());
        let value = match self.trigger_label {
            Some(label) => {
                target(value, label.clone()).child(super::markdown::select::label(label))
            }
            None => {
                #[cfg(feature = "test-support")]
                let value = super::shown_text(value, &words);
                value.child(super::markdown::select::label(words.clone()))
            }
        };
        let glyph = if enabled {
            icons::DOWN
        } else {
            icons::READ_ONLY
        };
        let muted = title || !enabled;
        let trigger = trigger(super::h_flex().id((self.id.clone(), "trigger")), open)
            .w_full()
            .gap(if title { S } else { XS })
            .min_h(self.density.control())
            // A title is no taller than the line of a page header.
            .when(!title, |trigger| trigger.px(S).py(DROPDOWN_PADDING))
            .when(title, |trigger| trigger.px(XS))
            .rounded(RADIUS_CONTROL)
            .border(HAIRLINE_WIDTH)
            .border_color(if title {
                gpui::transparent_black()
            } else {
                c.field_border
            })
            .when(self.words.is_some(), |trigger| {
                trigger.aria_value(whole.clone())
            })
            .aria_placeholder(self.placeholder)
            .child(target(value, format!("{} value", self.name)))
            .child(super::icon(
                glyph,
                Type::Body,
                if muted { c.muted } else { c.text },
            ))
            .when(enabled, |trigger| trigger.hover(|s| s.bg(c.hover)));
        let trigger = match enabled {
            true => trigger,
            false => target(trigger, format!("{} (locked)", self.name)),
        };
        let hint = match (self.blocked, self.shortcut) {
            (Some(reason), _) if clipped => Some(format!("{whole} · {reason}").into()),
            (Some(reason), _) => Some(reason),
            (None, Some(chord)) => Some(format!("{whole} ({chord})").into()),
            (None, None) => clipped.then_some(whole),
        };
        let id = self.id.clone();
        let press = super::button::Press {
            keyboard: Some(keyboard),
            hint,
            on_click: Some(Rc::new(move |_, window, cx| toggle(&id, window, cx))),
            ..super::button::Press::new(self.id, self.name, gpui::Role::ComboBox)
        };
        let trigger = press.on(trigger, window, cx);
        v_flex()
            .when_some(self.width, |column, width| column.w(width))
            .when(self.width.is_none(), |column| column.w_full())
            // The words of a title stay at the text edge, and its hover has room around them.
            .child(div().when(title, |edge| edge.mx(-XS)).child(trigger))
    }
}

impl<K: PartialEq + Debug + 'static> RenderOnce for Dropdown<K> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, blocked) = (self.frame.id.clone(), self.frame.blocked.clone());
        let small = self.frame.ty == Type::Small;
        let open = is_open(&id, window, cx);
        let column = self.frame.column(window, cx);
        if !open {
            return match self.letters && blocked.is_none() {
                true => {
                    let mut rows = self.options;
                    rows.retain(|(key, _)| self.locks.iter().all(|(locked, _)| locked != key));
                    letter_keys(column, rows, self.chosen, self.on_select)
                }
                false => column,
            };
        }
        let mut choices: Vec<MenuItem> = self
            .options
            .into_iter()
            .enumerate()
            .map(|(index, (key, words))| {
                let on_select = self.on_select.clone();
                let mut item = MenuItem::keyed(format!("choice {key:?}"), words)
                    .checked(self.chosen.as_ref() == Some(&key));
                item.rule_before = index > 0 && self.group_at == Some(index);
                let lock = self.locks.iter().find(|(locked, _)| *locked == key);
                item.blocked = lock.map(|(_, reason)| reason.clone());
                item.on_click(move |_, window, cx| {
                    if let Some(on_select) = &on_select {
                        on_select(&key, window, cx);
                    }
                })
            })
            .collect();
        let (mut above, mut below) = (blocked, None);
        if above.is_some() {
            choices.iter_mut().for_each(|item| item.held = true);
        }
        if !self.extra.is_empty() {
            // The choices keep their place when a lock comes or goes: its reason, and the commands
            // that end it, follow them.
            below = above.take();
            let (held, mut free): (Vec<_>, Vec<_>) =
                self.extra.into_iter().partition(|item| item.held);
            if let Some(first) = free.first_mut()
                && let Some(reason) = below.take()
            {
                first.rule_before = true;
                first.heading_before = Some(reason);
            }
            choices.extend(held.into_iter().chain(free));
        }
        for item in &mut choices {
            item.small = small;
        }
        let list = super::v_flex()
            .children(above.map(blocked_reason))
            .child(items(&id, choices, false, window, cx))
            .children(below.map(blocked_reason));
        open_from(column, &id, true, list, window, cx)
    }
}
