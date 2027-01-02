use crate::gui::theme::{S, XS};
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, Styled, Window, canvas, deferred, point, px,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

thread_local! {
    static ROOMS: RefCell<Vec<Range<Pixels>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Default)]
pub(super) struct Layers {
    pub(super) root: Option<gpui::EntityId>,
    pub(super) results: super::results::Results,
    pub(super) cards: super::link_card::Cards,
    /// The last key was Tab or Shift+Tab.
    pub(super) tabbed: bool,
    pub(super) pressed: HashSet<String>,
    pub(super) tabs: Vec<super::tabs::Row>,
    pub(super) panes: super::pane_step::Drawn,
    pub(super) typed: super::field::Typed,
    pub(super) focus: super::focus::Seen,
    pub(super) find: super::find::Drawn,
    pub(super) grid_columns: Option<(Bounds<Pixels>, Vec<super::scroll::GridColumn>)>,
    pub(super) primary: Option<ElementId>,
    pub(super) new_act: Option<super::new_key::NewAct>,
    pub(super) hint: Option<super::tooltip::Around>,
    pub(super) spelling: super::spelling::State,
    pub(super) selection: super::markdown::select::State,
    pub(super) popup: super::menu::OpenPopup,
    pub(super) rolls: super::roll_link::RollMenu,
    pub(super) dialog: Option<super::OnAct>,
    /// Only while laying out a layer over the page and its result.
    pub(super) placing_layer: bool,
    /// The whole picker at the caret, including its search and instructions.
    pub(super) line_frame: Option<Bounds<Pixels>>,
    raised: bool,
    anchors: HashMap<ElementId, Anchor>,
    keep_clear: Option<(ElementId, Bounds<Pixels>)>,
}

#[derive(Default)]
struct Windows(HashMap<gpui::WindowId, Layers>);

impl gpui::Global for Windows {}

pub(super) fn for_root<'a, V: 'static>(cx: &'a gpui::Context<V>) -> &'a Layers {
    cx.global::<Windows>()
        .0
        .values()
        .find(|layer| layer.root == Some(cx.entity_id()))
        .expect("the window drawing this page")
}

pub(super) fn of<'a>(window: &Window, cx: &'a mut App) -> &'a mut Layers {
    cx.default_global::<Windows>()
        .0
        .entry(window.window_handle().window_id())
        .or_default()
}

pub(super) fn get<'a>(window: &Window, cx: &'a App) -> Option<&'a Layers> {
    cx.try_global::<Windows>()?
        .0
        .get(&window.window_handle().window_id())
}

/// A pane that holds menus: they stay clear of its scroll bar.
pub fn scroll_room(column: impl IntoElement, inset: Pixels) -> Div {
    gpui::div()
        .relative()
        .size_full()
        .child(scroll_room_start(inset))
        .child(column)
        .child(room_end())
}

pub fn scroll_room_start(inset: Pixels) -> impl IntoElement {
    room_start(inset + crate::gui::theme::SCROLL_BAR_WIDTH)
}

/// The layers of what follows, up to `room_end`, stay between the sides of this place.
pub fn room_start(right: Pixels) -> impl IntoElement {
    super::on_prepaint(move |bounds, _, _| {
        push_room(bounds.left()..(bounds.right() - right).max(bounds.left()));
    })
}

pub fn room_end() -> impl IntoElement {
    super::on_prepaint(|_, _, _| {
        ROOMS.with_borrow_mut(|rooms| rooms.pop());
    })
}

/// Mark the object being compared with the choices in this menu. Measure it
/// after scrolling, before the deferred layer chooses its place.
pub fn keep_clear(menu: impl Into<ElementId>) -> impl IntoElement {
    let menu = menu.into();
    super::on_prepaint(move |bounds, window, cx| {
        let visible = bounds.intersect(&window.content_mask().bounds);
        if !visible.is_empty() && super::menu::is_open(&menu, window, cx) {
            of(window, cx).keep_clear = Some((menu, visible));
        }
    })
}

fn push_room(room: Range<Pixels>) {
    ROOMS.with_borrow_mut(|rooms| rooms.push(room));
}

/// The menu of a line over several columns stays in the column under its button.
pub fn column_menu(
    menu: super::MenuButton,
    columns: impl IntoIterator<Item = Range<Pixels>> + 'static,
) -> Div {
    let start = super::on_prepaint(move |trigger, window, _| {
        let left = room(window).left();
        let x = trigger.center().x - left;
        let away = |column: &Range<Pixels>| (x - x.clamp(column.start, column.end)).abs();
        let columns = columns.into_iter().filter(|column| !column.is_empty());
        let column = columns.min_by_key(away).unwrap_or_default();
        push_room(left + column.start..left + column.end);
    });
    gpui::div()
        .relative()
        .child(start)
        .child(menu)
        .child(room_end())
}

/// A menu that can lie over the whole window.
pub fn in_window(menu: impl IntoElement) -> Div {
    let start = super::on_prepaint(|_, window, _| push_room(S..window.viewport_size().width - S));
    gpui::div()
        .relative()
        .child(start)
        .child(menu)
        .child(room_end())
}

/// Where a layer can lie: the height of the window, between the sides of its pane.
fn room(window: &Window) -> Bounds<Pixels> {
    let size = window.viewport_size();
    let window = S..(size.width - S).max(S);
    let pane = ROOMS.with_borrow(|rooms| rooms.last().cloned());
    let sides = pane.unwrap_or_else(|| window.clone());
    Bounds::from_corners(
        point(sides.start.max(window.start), S),
        point(sides.end.min(window.end), (size.height - S).max(S)),
    )
}

/// The control that a layer opens from, and the room of the layer.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    trigger: Bounds<Pixels>,
    room: Bounds<Pixels>,
    line_frame: Option<Bounds<Pixels>>,
    /// The pointer opened the layer here. There is no control to keep in view.
    at_point: bool,
}

pub fn attach(
    container: Div,
    id: &ElementId,
    match_width: bool,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> Div {
    placed(
        container.relative(),
        id,
        match_width,
        Origin::Control,
        layer,
    )
}

/// Suggestions belong to a search on the page. Its owner can include a Cancel button.
pub struct Suggestions {
    width: Pixels,
}

pub fn suggestions(focused: bool, width: Pixels, window: &Window, cx: &App) -> Option<Suggestions> {
    (focused && !super::menu::any_open(window, cx)).then_some(Suggestions { width })
}

impl Suggestions {
    pub fn attach<E: IntoElement>(
        self,
        field: Div,
        id: &ElementId,
        fill: impl FnOnce(Div) -> E + 'static,
    ) -> Div {
        placed(
            field.relative(),
            id,
            true,
            Origin::Suggestions,
            move |widest, tallest| {
                let layer = super::raised()
                    .relative()
                    .occlude()
                    .w(self.width.min(widest))
                    .max_h(tallest)
                    .overflow_hidden()
                    .p(XS)
                    .capture_any_mouse_down(|_, window, _| window.prevent_default());
                fill(layer).into_any_element()
            },
        )
    }
}

/// A layer that only shows: the keys go to what is under it, and the pointer too when the layer
/// does not block it.
pub fn passive(id: &ElementId, layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static) -> Div {
    passive_at(id, Side::Below, layer)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    Below,
    Above,
    BesidePane,
    /// Leave the other choices visible when the hint fits beyond them.
    List {
        beside: bool,
        before: Option<Pixels>,
        after: Pixels,
    },
    /// Keep the start of the adjacent row clear when a move is blocked.
    Trailing,
}

pub(super) fn passive_at(
    id: &ElementId,
    side: Side,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> Div {
    let over = gpui::div().absolute().inset_0();
    placed(over, id, false, Origin::Passive(side), layer)
}

fn placed(
    container: Div,
    id: &ElementId,
    match_width: bool,
    origin: Origin,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> Div {
    let placed_id = id.clone();
    container
        .child(super::on_prepaint(move |bounds, window, cx| {
            let trigger = bounds.intersect(&window.content_mask().bounds);
            let room = room(window);
            // A menu at a point has an empty trigger; one out of view has a negative size.
            let hidden = trigger.size.width < px(0.) || trigger.size.height < px(0.);
            let anchor = if hidden {
                super::menu::stand_in(&placed_id, window, cx)
            } else {
                Some(Anchor {
                    trigger,
                    room,
                    line_frame: of(window, cx).line_frame,
                    at_point: false,
                })
            };
            let anchors = &mut of(window, cx).anchors;
            match anchor {
                Some(anchor) => anchors.insert(placed_id, anchor),
                None => anchors.remove(&placed_id),
            };
        }))
        .child(placed_layer(id, match_width, origin, layer))
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Control,
    Suggestions,
    Passive(Side),
    Line,
}

pub fn at_line(
    id: &ElementId,
    line: Option<Bounds<Pixels>>,
    column: gpui::ScrollHandle,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> AnyElement {
    let key = id.clone();
    gpui::div()
        .absolute()
        .inset_0()
        .child(super::on_prepaint(move |_, window, cx| {
            let mut view = column.bounds();
            view.size.width -= crate::gui::theme::SCROLL_BAR_WIDTH;
            if let Some((grid, _)) = &of(window, cx).grid_columns {
                view = *grid;
            }
            // The start of a long selection can be outside the viewport.
            let mut trigger = line.unwrap_or(Bounds::new(view.origin, gpui::size(px(0.), XS)));
            let last = (view.bottom() - trigger.size.height).max(view.top());
            trigger.origin.y = trigger.top().clamp(view.top(), last);
            let mut room = room(window);
            room.origin.x = view.left();
            room.size.width = view.size.width;
            of(window, cx).anchors.insert(
                key,
                Anchor {
                    trigger,
                    room,
                    line_frame: None,
                    at_point: false,
                },
            );
        }))
        .child(placed_layer(id, false, Origin::Line, layer))
        .into_any_element()
}

fn placed_layer(
    id: &ElementId,
    match_width: bool,
    origin: Origin,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> impl IntoElement {
    let id = id.clone();
    let at_line = origin == Origin::Line;
    let passive = matches!(origin, Origin::Passive(_));
    let draw = canvas(
        move |_, window, cx| {
            use gpui::AvailableSpace::MaxContent;
            // A dialog can take the keyboard after the page built its fields in this frame.
            if origin == Origin::Suggestions
                && (super::dialog::any_open(window, cx) || super::menu::any_open(window, cx))
            {
                return None;
            }
            let Anchor {
                trigger,
                room,
                line_frame,
                at_point,
            } = trigger_of(&id, window, cx)?;
            let beside = match origin {
                Origin::Passive(Side::BesidePane) => {
                    super::tooltip::beside_pane(trigger, room, window)
                }
                Origin::Passive(Side::List { beside: true, .. }) => super::tooltip::beside(trigger),
                _ => None,
            };
            let width = match origin {
                // Wrap even a long reason before it reaches the adjacent row’s title.
                Origin::Passive(Side::Trailing) => {
                    room.size.width.min((trigger.size.width / 2. - XS).max(S))
                }
                _ if beside.is_some() => crate::gui::theme::TOOLTIP_WIDTH,
                _ => room.size.width,
            };
            let below = (room.bottom() - trigger.bottom() - XS).max(px(0.));
            let above = (trigger.top() - room.top() - XS).max(px(0.));
            let tallest = match at_point {
                true => room.size.height,
                false => below.max(above),
            };
            let min = if match_width {
                trigger.size.width
            } else {
                px(0.)
            };
            let mut child = gpui::div()
                .min_w(min.min(width))
                .max_w(width)
                .child(layer(width, tallest))
                .into_any_element();
            let parent = std::mem::replace(&mut of(window, cx).placing_layer, true);
            let size = child.layout_as_root(gpui::size(MaxContent, MaxContent), window, cx);
            let right = room.right() - size.width;
            let start = match origin {
                Origin::Passive(Side::Trailing) => {
                    (trigger.right() - XS - size.width).max(trigger.left())
                }
                _ => trigger.left(),
            };
            let x = start.min(right).max(room.left());
            let down = trigger.bottom() + XS;
            let up = trigger.top() - XS - size.height;
            let y = match origin {
                Origin::Passive(Side::List { after, .. }) if after + size.height <= below => {
                    down + after
                }
                Origin::Passive(Side::List {
                    before: Some(before),
                    ..
                }) if before + size.height <= above => up - before,
                Origin::Passive(Side::Above | Side::BesidePane) if size.height <= above => up,
                _ if at_point && size.height > below.max(above) => {
                    (room.bottom() - size.height).max(room.top())
                }
                _ if size.height <= below || below >= above => down,
                _ => up,
            };
            let mut position = match beside {
                Some(beside) => beside.position(size, window),
                None if matches!(origin, Origin::Passive(Side::List { .. })) => line_frame
                    .and_then(|frame| super::tooltip::outside_picker(frame, size, x, window))
                    .unwrap_or_else(|| point(x.round(), y.round())),
                None => point(x.round(), y.round()),
            };
            if origin == Origin::Control
                && let Some((menu, subject)) = &of(window, cx).keep_clear
                && menu == &id
                && Bounds::new(position, size).intersects(subject)
            {
                // Keep the list on the same side of the trigger and inside its pane.
                let left = (subject.left() - size.width - XS).floor();
                let after = (subject.right() + XS).ceil();
                if let Some(x) = [left, after]
                    .into_iter()
                    .filter(|x| *x >= room.left() && *x <= right)
                    .min_by_key(|x| (*x - position.x).abs())
                {
                    position.x = x;
                }
            }
            if at_line {
                push_room(room.left()..room.right());
                of(window, cx).line_frame = Some(Bounds::new(position, size));
            }
            child.prepaint_at(position, window, cx);
            of(window, cx).placing_layer = parent;
            if at_line {
                of(window, cx).line_frame = None;
                ROOMS.with_borrow_mut(Vec::pop);
            }
            if !passive {
                #[cfg(feature = "test-support")]
                super::probe::layout::menu(&id, Bounds::new(position, size), room);
                super::menu::mark_drawn(&id, window, cx);
            }
            Some(child)
        },
        move |_, child, window, cx| {
            if let Some(mut child) = child {
                if !passive {
                    super::find::layer_painted(window, cx);
                }
                child.paint(window, cx);
            }
        },
    )
    .absolute()
    .size_0();
    deferred(draw).with_priority(if at_line { 1 } else { 3 })
}

pub(super) fn trigger_of(id: &ElementId, window: &Window, cx: &App) -> Option<Anchor> {
    get(window, cx)?.anchors.get(id).copied()
}

/// The layer starts at `x`, when that is over its control.
pub(super) fn start_at(id: &ElementId, x: Pixels, window: &Window, cx: &mut App) {
    if let Some(Anchor { trigger, .. }) = of(window, cx).anchors.get_mut(id)
        && trigger.left() <= x
        && x < trigger.right()
    {
        trigger.size.width = trigger.right() - x;
        trigger.origin.x = x;
    }
}

/// The layer can use the whole height of the window.
pub(super) fn at_point(id: &ElementId, window: &Window, cx: &mut App) {
    if let Some(anchor) = of(window, cx).anchors.get_mut(id) {
        anchor.at_point = true;
    }
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    let layers = of(window, cx);
    layers.primary = None;
    layers.new_act = None;
    layers.raised = false;
    layers.keep_clear = None;
    layers.dialog = None;
}

pub(super) fn raised_mark() -> impl IntoElement {
    super::on_paint(|_, window, cx| of(window, cx).raised = true)
}

pub fn open(window: &Window, cx: &mut App) -> bool {
    super::menu::any_open(window, cx)
        || super::dialog::any_open(window, cx)
        || super::find::layer_drawn(window, cx)
}

pub fn raised_drawn(window: &Window, cx: &App) -> bool {
    get(window, cx).is_some_and(|layers| layers.raised)
}

pub fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>().0.remove(&id);
    }
}
