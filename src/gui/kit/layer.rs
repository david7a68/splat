use crate::gui::theme::{S, XS};
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, IntoElement, ParentElement, Pixels, Styled, Window,
    canvas, deferred, point, px,
};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static ROOMS: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Default)]
pub(super) struct Layers {
    pub(super) filters: HashMap<ElementId, super::creature_filter::Open>,
    pub(super) cards: super::link_card::Owner,
    pub(super) tab_out: Option<gpui::FocusHandle>,
    pub(super) tabs: Vec<super::tabs::Row>,
    pub(super) panes: super::pane_step::Drawn,
    pub(super) focus: super::focus::Seen,
    pub(super) undo: super::undo_key::Drawn,
    pub(super) splitter: Option<ElementId>,
    pub(super) grid_columns: Option<(Bounds<Pixels>, Vec<gpui::ScrollHandle>)>,
    pub(super) primary: super::button::Primary,
    pub(super) spelling: super::spelling::State,
    pub(super) selection: super::markdown::select::State,
    pub(super) popup: super::menu::OpenPopup,
    pub(super) dialog: Option<super::OnAct>,
    raised: bool,
    anchors: HashMap<ElementId, Anchor>,
}

#[derive(Default)]
struct Windows(HashMap<gpui::WindowId, Layers>);

impl gpui::Global for Windows {}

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

pub fn column_menu<const N: usize>(
    menu: super::MenuButton,
    columns: [std::ops::Range<Pixels>; N],
) -> Div {
    gpui::div()
        .relative()
        .child(super::on_prepaint(move |trigger, window, _| {
            ROOMS.with(|rooms| {
                let mut rooms = rooms.borrow_mut();
                let mut room = rooms.last().copied().unwrap_or_else(|| window_room(window));
                let x = trigger.center().x - room.left();
                if let Some(column) = columns
                    .into_iter()
                    .filter(|column| !column.is_empty())
                    .min_by_key(|column| (x - x.clamp(column.start, column.end)).abs())
                {
                    room.origin.x += column.start;
                    room.size.width = column.end - column.start;
                }
                rooms.push(room);
            });
        }))
        .child(menu)
        .child(room_end())
}

pub fn room_start(right: Pixels) -> impl IntoElement {
    body_room_start(right, px(0.))
}

pub(super) fn body_room_start(right: Pixels, below: Pixels) -> impl IntoElement {
    super::on_prepaint(move |bounds, _, _| {
        let mut room = bounds;
        room.size.width = (room.size.width - right).max(px(0.0));
        room.size.height += below;
        ROOMS.with(|rooms| rooms.borrow_mut().push(room));
    })
}

pub fn body_height_start(gap: Pixels) -> impl IntoElement {
    body_height_start_inset(gap, px(0.))
}

pub fn body_height_start_inset(gap: Pixels, right: Pixels) -> impl IntoElement {
    super::on_prepaint(move |trigger, window, _| {
        ROOMS.with(|rooms| {
            let mut rooms = rooms.borrow_mut();
            let mut room = rooms.last().copied().unwrap_or_else(|| window_room(window));
            if let [.., body, _] = rooms.as_slice()
                && trigger.top() < room.bottom()
                && trigger.bottom() > room.top()
            {
                room.origin.y = body.origin.y;
                room.size.height = body.size.height;
                if trigger.left() >= body.right() + gap {
                    let left = body.right() + gap;
                    room.size.width = (room.right() - left - right).max(px(0.));
                    room.origin.x = left;
                } else {
                    room = room.intersect(body);
                }
            }
            rooms.push(room);
        });
    })
}

pub fn in_window(menu: impl IntoElement) -> Div {
    gpui::div()
        .relative()
        .child(super::on_prepaint(|_, window, _| {
            ROOMS.with(|rooms| rooms.borrow_mut().push(window_room(window)));
        }))
        .child(menu)
        .child(room_end())
}

pub fn room_end() -> impl IntoElement {
    super::on_prepaint(|_, _, _| {
        ROOMS.with_borrow_mut(|rooms| rooms.pop());
    })
}

#[derive(Clone, Copy)]
struct Anchor {
    trigger: Bounds<Pixels>,
    room: Bounds<Pixels>,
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

pub fn passive(id: &ElementId, layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static) -> Div {
    let over = gpui::div().absolute().top_0().left_0().size_full();
    placed(over, id, false, Origin::Passive, layer)
}

pub(super) fn focus_tip(layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static) -> Div {
    const ID: &str = "focused-row-hint";
    gpui::div()
        .absolute()
        .inset_0()
        .child(super::on_prepaint(|bounds, window, cx| {
            let mask = window.content_mask().bounds;
            let room = window_room(window);
            let anchors = &mut of(window, cx).anchors;
            if bounds.intersects(&mask) {
                anchors.insert(
                    ID.into(),
                    Anchor {
                        trigger: bounds.intersect(&mask),
                        room,
                    },
                );
            } else {
                anchors.remove(&ElementId::from(ID));
            }
        }))
        .child(placed_layer(&ID.into(), false, Origin::Passive, layer))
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
        .child(super::on_prepaint(move |trigger, window, cx| {
            let viewport = window_room(window);
            let room = ROOMS
                .with_borrow(|rooms| rooms.last().copied())
                .unwrap_or(viewport)
                .intersect(&viewport);
            let mut anchor = Anchor { trigger, room };
            if out_of_view(&anchor)
                && let Some((trigger, room)) = super::menu::stand_in(&placed_id, window, cx)
            {
                anchor = Anchor { trigger, room };
            }
            of(window, cx).anchors.insert(placed_id, anchor);
        }))
        .child(placed_layer(id, match_width, origin, layer))
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Control,
    Passive,
    Line,
}

pub(super) fn at_line(
    id: &ElementId,
    line: Option<Bounds<Pixels>>,
    column: gpui::ScrollHandle,
    short: bool,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> AnyElement {
    let key = id.clone();
    gpui::div()
        .absolute()
        .inset_0()
        .child(super::on_prepaint(move |_, window, cx| {
            let mut room = column.bounds();
            room.size.width -= crate::gui::theme::SCROLL_BAR_WIDTH;
            if let Some((grid, _)) = &of(window, cx).grid_columns {
                room = *grid;
            } else if short && let Some(form) = ROOMS.with(|rooms| rooms.borrow().last().copied()) {
                room.origin.y = form.top();
                room.size.height = form.size.height;
            }
            let room = room.intersect(&window_room(window));
            // The start of a long selection can be outside the viewport.
            let mut trigger = line.unwrap_or(Bounds::new(room.origin, gpui::size(px(0.), XS)));
            trigger.origin.y = trigger.top().clamp(
                room.top(),
                (room.bottom() - trigger.size.height).max(room.top()),
            );
            of(window, cx).anchors.insert(key, Anchor { trigger, room });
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
    let draw = canvas(
        move |_, window, cx| {
            use gpui::AvailableSpace::MaxContent;
            let anchor = anchor(&id, window, cx)?;
            if out_of_view(&anchor) {
                return None;
            }
            let Anchor { trigger, room } = anchor;
            let width = room.size.width;
            let (below, above) = spaces(&anchor);
            let min = if match_width {
                trigger.size.width.min(width)
            } else {
                px(0.)
            };
            let mut child = gpui::div()
                .min_w(min)
                .max_w(width)
                .child(layer(width, below.max(above)))
                .into_any_element();
            let size = child.layout_as_root(gpui::size(MaxContent, MaxContent), window, cx);
            let x = trigger
                .left()
                .min(room.right() - size.width)
                .max(room.left());
            let y = if size.height <= below || below >= above {
                trigger.bottom() + XS
            } else {
                trigger.top() - XS - size.height
            };
            let position = point(x.round(), y.round());
            if at_line {
                ROOMS.with_borrow_mut(|rooms| rooms.push(room));
            }
            child.prepaint_at(position, window, cx);
            if at_line {
                ROOMS.with_borrow_mut(Vec::pop);
            }
            if origin != Origin::Passive {
                #[cfg(test)]
                super::probe::layout::menu(&id, Bounds::new(position, size), room);
                super::menu::mark_drawn(&id, window, cx);
            }
            Some(child)
        },
        move |_, child, window, cx| {
            if let Some(mut child) = child {
                if origin != Origin::Passive {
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

fn window_room(window: &Window) -> Bounds<Pixels> {
    let size = window.viewport_size();
    Bounds::new(
        point(S, S),
        gpui::size(
            (size.width - S * 2.0).max(px(0.0)),
            (size.height - S * 2.0).max(px(0.0)),
        ),
    )
}

fn spaces(anchor: &Anchor) -> (Pixels, Pixels) {
    let below = anchor.room.bottom() - anchor.trigger.bottom() - XS;
    let above = anchor.trigger.top() - anchor.room.top() - XS;
    (below.max(px(0.0)), above.max(px(0.0)))
}

pub(super) fn trigger_of(
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let anchor = anchor(id, window, cx)?;
    Some((anchor.trigger, anchor.room))
}

fn anchor(id: &ElementId, window: &Window, cx: &App) -> Option<Anchor> {
    get(window, cx)?.anchors.get(id).copied()
}

fn out_of_view(anchor: &Anchor) -> bool {
    anchor.trigger.top() >= anchor.room.bottom() || anchor.trigger.bottom() <= anchor.room.top()
}

pub fn begin_frame(window: &Window, cx: &mut App) {
    let layers = of(window, cx);
    layers.primary = super::button::Primary::default();
    layers.raised = false;
    layers.dialog = None;
}

pub(super) fn raised_mark() -> impl IntoElement {
    super::on_paint(|_, window, cx| of(window, cx).raised = true)
}

pub fn raised_drawn(window: &Window, cx: &App) -> bool {
    get(window, cx).is_some_and(|layers| layers.raised)
}

pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>().0.remove(&id);
    }
}

#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.contains_key(&id))
}
