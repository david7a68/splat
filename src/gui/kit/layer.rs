//! Where a raised layer opens: under its trigger, or
//! above it when it does not fit below and there is more room above, `XS` from the trigger, and
//! always inside the room that owns the trigger: a pane's body above its pinned footer and clear of its
//! scroll bar's lane (`kit::Pane`), a side column (`kit::EdgeColumn`: the rail, Lookup, the notes
//! panel), else the window one `S` inside its edges. A layer taller than its room scrolls; one
//! wider than its room is as wide as the room. While the trigger is scrolled out of its room, the
//! layer is not drawn, and it closes (`menu::begin_frame`), except a layer that a menu item
//! opened: it opens from that menu's trigger in place of its own (`menu::stand_in`), so a picker
//! that the `⋯` menu opens shows even while its own field is scrolled away.
//!
//! **One owner per window** ([`Layers`], reached only through the window: [`of`], [`get`]) holds
//! what is raised in that window: its open menu, drop-down, popover or picker (`menu::OpenPopup`),
//! its dialog's Escape (`kit::dialog`), whether its last frame drew a raised layer, and where each
//! layer's trigger was. No layer keeps its state for the whole app, so a layer open in one window
//! is not open in another, takes no key there, and no press there closes it.
//!
//! **A raised layer is open** in a window while one was drawn in its last frame: every raised
//! layer starts from `kit::menu::raised`, which marks the window ([`raised_mark`]); F6 asks
//! [`raised_drawn`].
//!
//! The room: each owner pushes its bounds as it lays out its children and pops them after
//! (`room_start`, `room_end`), so a trigger finds the innermost owner's room. The layer is drawn
//! after the whole window (`deferred`) and placed from what its trigger recorded in this frame.
use crate::gui::theme::{S, XS};
use gpui::{
    AlignItems, AnyElement, App, Bounds, Display, Div, Element, ElementId, FlexDirection,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Position,
    Style, Styled, Window, canvas, deferred, point, px,
};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// The rooms of the owners being laid out now, innermost last: a stack inside one window's
    /// layout, empty between layouts.
    static ROOMS: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
}

/// What is raised in one window. Only [`of`] and [`get`] reach it, through the window.
#[derive(Default)]
pub(super) struct Layers {
    /// During layout of a scrollable grid, collect the columns inside it.
    pub(super) grid_columns: Option<(Bounds<Pixels>, Vec<gpui::ScrollHandle>)>,
    pub(super) primary: super::button::Primary,
    pub(super) spelling: super::spelling::State,
    pub(super) selection: super::markdown::select::State,
    /// Its open menu, drop-down, popover or picker, and that layer's keys (`kit::menu`).
    pub(super) popup: super::menu::OpenPopup,
    /// The Escape of the dialog or full-window layer drawn in this frame (`kit::dialog`).
    pub(super) dialog: Option<super::OnAct>,
    /// Its last frame drew a raised layer ([`raised_drawn`]).
    raised: bool,
    /// Where each layer's trigger was, by the layer's id, kept from frame to frame (one per layer
    /// id the DM opened, so a handful).
    anchors: HashMap<ElementId, Anchor>,
}

/// Each window's [`Layers`], by its handle.
#[derive(Default)]
struct Windows(HashMap<gpui::AnyWindowHandle, Layers>);

impl gpui::Global for Windows {}

/// The layers of `window`, made empty the first time.
pub(super) fn of<'a>(window: &Window, cx: &'a mut App) -> &'a mut Layers {
    cx.default_global::<Windows>()
        .0
        .entry(window.window_handle())
        .or_default()
}

/// The layers of `window`, if it has any yet.
pub(super) fn get<'a>(window: &Window, cx: &'a App) -> Option<&'a Layers> {
    cx.try_global::<Windows>()?.0.get(&window.window_handle())
}

/// A header can open a menu over its scrolling column. Reserve the bar even
/// when the trigger sits outside the scroll view. Its frame may have an inset.
pub fn scroll_room(column: impl IntoElement, inset: Pixels) -> Div {
    gpui::div()
        .relative()
        .size_full()
        .child(scroll_room_start(inset))
        .child(column)
        .child(room_end())
}

/// For a column with its own layout, end the room after the last trigger.
pub fn scroll_room_start(inset: Pixels) -> impl IntoElement {
    room_start(inset + crate::gui::theme::SCROLL_BAR_WIDTH)
}

/// A header that spans several columns can move a menu button between them.
/// Use the column under the button after wrapping, clear of the gutters.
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

/// Starts an owner's room: an invisible first child as large as the owner (which must be
/// `relative`), less `right` at its right edge (a scroll bar's lane).
pub fn room_start(right: Pixels) -> impl IntoElement {
    body_room_start(right, px(0.))
}

/// Include the spare height a short form lends to results.
pub(super) fn body_room_start(right: Pixels, below: Pixels) -> impl IntoElement {
    super::on_prepaint(move |bounds, _, _| {
        let mut room = bounds;
        room.size.width = (room.size.width - right).max(px(0.0));
        room.size.height += below;
        ROOMS.with(|rooms| rooms.borrow_mut().push(room));
    })
}

/// A visible row inside a short scroll view may open its menu over the body
/// below. When the body has two columns, its first room ends before the
/// splitter and the second starts after `gap`. Keep clear of both scroll bars.
pub fn body_height_start(gap: Pixels) -> impl IntoElement {
    body_height_start_inset(gap, px(0.))
}

/// If the second column's scroll bar sits farther inside its frame than the
/// row's scroll bar, reserve that extra space at the right edge.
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

/// A window command in a narrow column can open its menu across the column
/// boundary. Keep the menu anchored to the control as the column resizes.
pub fn in_window(menu: impl IntoElement) -> Div {
    gpui::div()
        .relative()
        .child(super::on_prepaint(|_, window, _| {
            ROOMS.with(|rooms| rooms.borrow_mut().push(window_room(window)));
        }))
        .child(menu)
        .child(room_end())
}

/// Ends the owner's room: its last child.
pub fn room_end() -> impl IntoElement {
    canvas(
        |_, _, _| {
            ROOMS.with(|rooms| rooms.borrow_mut().pop());
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// What the trigger recorded in this frame: its bounds and its room.
#[derive(Clone, Copy)]
struct Anchor {
    trigger: Bounds<Pixels>,
    room: Bounds<Pixels>,
}

/// Builds the layer once its room is known, with the widest and tallest it may be.
type Build = Box<dyn FnOnce(Pixels, Pixels) -> AnyElement>;

/// Open `layer` from `container`, the trigger's own box (made `relative`): the layer's room and
/// place come from the container's bounds. `match_width` makes the layer at least as wide as the
/// trigger (a drop-down's list). `layer(max_width, max_height)` builds the layer's element.
///
/// A deferred layer is laid out before its trigger is placed, so the layer is sized from the room
/// its trigger had in the last frame (kept under `id`) and placed from this frame's; when the two
/// differ (the frame it opens, a resize), it asks for one more frame.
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

/// A layer that only shows words (a link's card, `kit::link_card`), placed as `attach` places
/// one, from its parent's box: add it as a child of the trigger. It can scroll, keeps focus on
/// its trigger and does not take part in Ctrl+F.
pub fn passive(id: &ElementId, layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static) -> Div {
    let over = gpui::div().absolute().top_0().left_0().size_full();
    placed(over, id, false, Origin::Passive, layer)
}

/// Keyboard focus can stay on a selected row outside its scroll plane.
/// Record only the part that can still anchor a hint. The window holds one focus.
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

/// `container` with the canvas that records the trigger's box and the deferred layer.
fn placed(
    container: Div,
    id: &ElementId,
    match_width: bool,
    origin: Origin,
    layer: impl FnOnce(Pixels, Pixels) -> AnyElement + 'static,
) -> Div {
    let placed_id = id.clone();
    container
        .child(
            canvas(
                move |trigger, window, cx| {
                    let room = ROOMS
                        .with(|rooms| rooms.borrow().last().copied())
                        .unwrap_or_else(|| window_room(window));
                    let room = room.intersect(&window_room(window));
                    let mut anchor = Anchor { trigger, room };
                    if out_of_view(&anchor)
                        && let Some((trigger, room)) = super::menu::stand_in(&placed_id, window, cx)
                    {
                        anchor = Anchor { trigger, room };
                    }
                    of(window, cx).anchors.insert(placed_id.clone(), anchor);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .child(placed_layer(id, match_width, origin, layer))
}

#[derive(Clone, Copy, PartialEq)]
enum Origin {
    Control,
    Passive,
    Line,
}

/// A picker at a line of text. The editor owns the column, including its
/// scroll bar. A short field borrows height from the form around it.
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
            // A section tile can be only two lines high. Use the visible grid
            // inside its scroll bars. A short form keeps the editor's width.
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
    deferred(Placed {
        id: id.clone(),
        match_width,
        build: Some(Box::new(layer)),
        child: None,
        shown: false,
        origin,
    })
    // An editor picker stays below dialogs (2) and its own Place menu (3).
    .with_priority(if origin == Origin::Line { 1 } else { 3 })
}

/// The window, one `S` inside its edges.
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

/// The room below and above the trigger, less the gap.
fn spaces(anchor: &Anchor) -> (Pixels, Pixels) {
    let below = anchor.room.bottom() - anchor.trigger.bottom() - XS;
    let above = anchor.trigger.top() - anchor.room.top() - XS;
    (below.max(px(0.0)), above.max(px(0.0)))
}

/// The widest, tallest and narrowest the layer may be from `anchor`.
fn limits(anchor: &Anchor, match_width: bool) -> (Pixels, Pixels, Pixels) {
    let (below, above) = spaces(anchor);
    let narrowest = if match_width {
        anchor.trigger.size.width.min(anchor.room.size.width)
    } else {
        px(0.0)
    };
    (anchor.room.size.width, below.max(above), narrowest)
}

/// Where the trigger of layer `id` was in the last frame, and its room: a menu item that opens
/// another layer gives that layer its menu's place (`menu::stand_in`).
pub(super) fn trigger_of(
    id: &ElementId,
    window: &Window,
    cx: &App,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let anchor = anchor(id, window, cx)?;
    Some((anchor.trigger, anchor.room))
}

/// Where the trigger of layer `id` was last recorded in `window`.
fn anchor(id: &ElementId, window: &Window, cx: &App) -> Option<Anchor> {
    get(window, cx)?.anchors.get(id).copied()
}

/// Whether the trigger is out of its room's view (scrolled away).
fn out_of_view(anchor: &Anchor) -> bool {
    anchor.trigger.top() >= anchor.room.bottom() || anchor.trigger.bottom() <= anchor.room.top()
}

/// The layer, sized in layout from the last frame's anchor and placed in prepaint from this
/// frame's.
struct Placed {
    /// The layer's id: its anchor's key, and drawn in view, it tells the menu state so
    /// (`menu::mark_drawn`).
    id: ElementId,
    match_width: bool,
    build: Option<Build>,
    child: Option<AnyElement>,
    /// Placed in this frame (its trigger is in view).
    shown: bool,
    origin: Origin,
}

/// The child's layout and the limits it was laid out with.
pub struct PlacedLayout(Option<(LayoutId, (Pixels, Pixels, Pixels))>);

impl Element for Placed {
    type RequestLayoutState = PlacedLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, PlacedLayout) {
        let Some(build) = self.build.take() else {
            let style = Style {
                position: Position::Absolute,
                ..Style::default()
            };
            return (window.request_layout(style, None, cx), PlacedLayout(None));
        };
        let sized = match anchor(&self.id, window, cx) {
            Some(anchor) => limits(&anchor, self.match_width),
            None => {
                let room = window_room(window);
                (room.size.width, room.size.height, px(0.0))
            }
        };
        let (widest, tallest, narrowest) = sized;
        // The layer is laid out inside its trigger's box, which would wrap its words to the
        // trigger's width: its own node is as wide as the room, a row in which the layer takes its
        // natural width, at most the room's.
        let style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            align_items: Some(AlignItems::FlexStart),
            size: gpui::Size {
                width: widest.into(),
                height: gpui::Length::Auto,
            },
            ..Style::default()
        };
        let mut child = gpui::div()
            .min_w(narrowest)
            .child(build(widest, tallest))
            .into_any_element();
        let id = child.request_layout(window, cx);
        self.child = Some(child);
        (
            window.request_layout(style, Some(id), cx),
            PlacedLayout(Some((id, sized))),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut PlacedLayout,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (Some((id, sized)), Some(anchor), Some(child)) =
            (layout.0, anchor(&self.id, window, cx), self.child.as_mut())
        else {
            return;
        };
        if limits(&anchor, self.match_width) != sized {
            // Laid out for another room: lay it out again in the next frame. GPUI drops a
            // `refresh` asked for while it draws; a next-frame callback it keeps.
            crate::gui::kit::refresh_next_frame(window);
        }
        if out_of_view(&anchor) {
            return;
        }
        let size = window.layout_bounds(id).size;
        let (below, above) = spaces(&anchor);
        let room = anchor.room;
        // Under the trigger when it fits there, or when there is no more room above
        // (`below >= whole_row && (natural <= below || below >= above)`).
        let y = if size.height <= below || below >= above {
            anchor.trigger.bottom() + XS
        } else {
            anchor.trigger.top() - XS - size.height
        };
        let x = anchor
            .trigger
            .left()
            .min(room.right() - size.width)
            .max(room.left());
        let offset = point(x, y) - bounds.origin;
        window.with_element_offset(point(offset.x.round(), offset.y.round()), |window| {
            // A Place menu opened inside the picker shares its pane.
            let at_line = self.origin == Origin::Line;
            if at_line {
                ROOMS.with(|rooms| rooms.borrow_mut().push(room));
            }
            child.prepaint(window, cx);
            if at_line {
                ROOMS.with(|rooms| rooms.borrow_mut().pop());
            }
        });
        self.shown = true;
        if self.origin != Origin::Passive {
            #[cfg(test)]
            super::probe::layout::menu(
                &self.id,
                Bounds::new(
                    bounds.origin + point(offset.x.round(), offset.y.round()),
                    size,
                ),
                room,
            );
            super::menu::mark_drawn(&self.id, window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut PlacedLayout,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shown
            && let Some(child) = self.child.as_mut()
        {
            // Ctrl+F finds only in the open layer (`kit::find`).
            if self.origin != Origin::Passive {
                super::find::layer_painted(window, cx);
            }
            child.paint(window, cx);
        }
    }
}

/// The window starts a frame (the root calls it first): no raised layer and no dialog is drawn
/// yet.
pub fn begin_frame(window: &Window, cx: &mut App) {
    let layers = of(window, cx);
    layers.primary = super::button::Primary::default();
    layers.raised = false;
    layers.dialog = None;
}

/// A raised layer was drawn (a child of `menu::raised`, the one start of every raised layer).
pub(super) fn raised_mark() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, cx| of(window, cx).raised = true,
    )
    .absolute()
    .size_0()
}

/// Whether the window's last frame drew a raised layer: a menu, a popover, a picker's results, a
/// dialog or the close prompt.
pub fn raised_drawn(window: &Window, cx: &App) -> bool {
    get(window, cx).is_some_and(|layers| layers.raised)
}

/// The window closed (`kit::window_closed`): its entry goes.
pub(super) fn forget(id: gpui::WindowId, cx: &mut App) {
    if cx.has_global::<Windows>() {
        cx.global_mut::<Windows>()
            .0
            .retain(|handle, _| handle.window_id() != id);
    }
}

/// Whether the app keeps an entry for the window `id`: for tests.
#[cfg(test)]
pub(super) fn keeps(id: gpui::WindowId, cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|map| map.0.keys().any(|handle| handle.window_id() == id))
}
