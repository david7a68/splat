use crate::gui::theme::{HAIRLINE_WIDTH, S, SCROLL_BAR_WIDTH, TypeFace, colors};
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::scroll::{ScrollableElement, ScrollableMask, ScrollbarHandle};
use std::{cell::Cell, rc::Rc};

/// Grow a prose field into the spare height of its scrolling form. Put the probe
/// on the entire form, excluding its scroll foot. Pass zero for `usual` to let
/// the caller choose its own limit when too few rows fit.
pub fn prose_rows(
    id: impl Into<ElementId>,
    usual: usize,
    count: impl FnOnce(usize) -> usize,
    (view, foot): (&ScrollHandle, Pixels),
    window: &mut Window,
    cx: &mut App,
) -> (usize, gpui::Canvas<()>) {
    let capacity = window.use_keyed_state(id.into(), cx, |_, _| Cell::new(usual));
    let rows = count(capacity.read(cx).get().max(usual));
    let view = view.clone();
    let fit = super::on_prepaint(move |bounds, window, cx| {
        let spare = view.bounds().size.height - bounds.size.height - foot;
        let extra = (spare / crate::gui::theme::Type::Prose.line_px()).floor() as isize;
        let limit = rows.saturating_add_signed(extra).max(usual);
        if capacity.read(cx).replace(limit) != limit {
            super::refresh_next_frame(window);
        }
    });
    (rows, fit)
}

/// A column and a list cut what goes past their edge. So they start this far before the text edge:
/// a quiet button starts `S` before its words, and a link `XS`.
pub(super) const EDGE_ROOM: Pixels = S;

/// A column that scrolls. It fills its box unless it is `fit`, and keeps its own place unless
/// `tracked`.
#[derive(IntoElement)]
pub struct ScrollColumn {
    id: ElementId,
    content: AnyElement,
    tail: Option<gpui::Div>,
    foot: Pixels,
    writing_room: Option<Box<dyn Fn() -> Pixels>>,
    reveal_foot: Pixels,
    fit: bool,
    on_page: bool,
    ruled: bool,
    area: Option<Area>,
    handle: Option<ScrollHandle>,
}

pub fn scroll_column(id: impl Into<ElementId>, content: impl IntoElement) -> ScrollColumn {
    ScrollColumn {
        id: id.into(),
        content: content.into_any_element(),
        tail: None,
        foot: px(0.),
        writing_room: None,
        reveal_foot: px(0.),
        fit: false,
        on_page: false,
        ruled: false,
        area: None,
        handle: None,
    }
}

impl ScrollColumn {
    properties! {
        fit,
        /// A `fit` column that is a part of a page, where a result can stand over its last lines. They
        /// can scroll clear of it, and the box keeps its height.
        on_page,
        /// A line at the foot shows that more is below.
        ruled(bool),
        handle(ScrollHandle),
        /// Stands under the content, and gives its spare height before the column scrolls.
        tail(gpui::Div),
        /// Empty space under the content, as the room of a result is. No bar shows for that alone
        /// until the DM scrolls into it.
        foot(Pixels),
    }

    /// The editor already includes this space in its click and drop target.
    /// Keep it scrollable without telling the DM that it hides words.
    pub fn writing_room(mut self, room: impl Fn() -> Pixels + 'static) -> Self {
        self.writing_room = Some(Box::new(room));
        self
    }

    /// Leave this much room below a control on the frame when the keyboard reveals it.
    pub(super) fn reveal_foot(mut self, room: Pixels) -> Self {
        self.reveal_foot = room;
        self
    }

    pub fn tracked(self, handle: &ScrollHandle) -> Self {
        self.handle(handle.clone())
    }

    /// The keyboard can stop on the column and scroll it.
    pub fn reading(mut self) -> Self {
        self.area = Some(Area::Reading);
        self
    }

    pub fn results(mut self) -> Self {
        self.area = Some(Area::Results);
        self
    }
}

impl RenderOnce for ScrollColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.handle;
        let handle = handle.unwrap_or_else(|| offset(&self.id, window, cx));
        let (before, after) =
            takes_asks_with_margin(&handle, gpui::Axis::Vertical, px(0.), self.reveal_foot);
        let room = match self.fit && !self.on_page {
            true => px(0.),
            false => super::results::room(
                &self.id,
                super::results::scrolled(&handle),
                self.reveal_foot,
                window,
                cx,
            ),
        };
        let content = div()
            .flex_none()
            .w_full()
            .pl(EDGE_ROOM)
            .pr(SCROLL_BAR_WIDTH);
        let empty = self.foot.max(room);
        let content = content.pb(empty).child(self.content);
        // The room is no part of the height that a `fit` column asks for.
        let content = content.when(self.fit, |content| content.mb(self.foot - empty));
        let column = div()
            .id(self.id.clone())
            .ml(-EDGE_ROOM)
            .overflow_y_scroll()
            .track_scroll(&handle)
            .child(content)
            .when_some(self.tail, |column, tail| {
                let column = column.flex().flex_col();
                column.child(tail.ml(EDGE_ROOM).mr(SCROLL_BAR_WIDTH))
            });
        let frame = div()
            .id((self.id.clone(), "frame"))
            .relative()
            .w_full()
            .min_h_0()
            .child(before);
        let frame = if self.fit {
            let frame = frame.flex().flex_col().flex_shrink(1.);
            frame.child(column.min_h_0().flex_shrink(1.))
        } else {
            // A short dialog lets its menus extend into the surrounding window.
            frame
                .h_full()
                .child(super::layer::scroll_room_start(px(0.)))
                .child(column.h_full())
                .child(super::layer::room_end())
        };
        let bar = Bar::new(&handle);
        // Tab uses the last layout. The bar reads the new one after its content.
        let writing = self.writing_room.as_ref().map_or(px(0.), |room| room());
        bar.state.follow(&self.id, empty + writing, window, cx);
        frame
            .child(after)
            .when_some(self.writing_room, |frame, room| {
                let state = bar.state.clone();
                frame.child(super::on_prepaint(move |_, _, _| {
                    state.empty.set(empty + room())
                }))
            })
            .when(self.ruled, |frame| frame.child(foot_rule(bar.clone())))
            .when_some(self.area, |frame, area| {
                let bar = bar.clone();
                // The results have no result over them, and a dialog lies over it. A dialog draws its
                // parts after itself, and the page behind it before.
                let under = area == Area::Reading && !super::dialog::any_open(window, cx);
                keys(
                    frame,
                    &self.id,
                    &handle,
                    area,
                    move |window, cx| bar.hides_words(under, window, cx),
                    window,
                    cx,
                )
            })
            .map(|frame| barred(frame, &self.id, &bar, gpui::Axis::Vertical))
    }
}

/// Each scroll bar of the app. The layout check reads how much it hides.
pub(super) fn barred<E: ScrollableElement>(
    frame: E,
    id: &ElementId,
    bar: &Bar<impl ScrollbarHandle + Clone + 'static>,
    axis: gpui::Axis,
) -> E {
    #[cfg(feature = "test-support")]
    let frame = frame.child({
        let (id, bar) = (id.clone(), bar.clone());
        super::on_paint(move |bounds, window, _| {
            let view = bar.viewport_bounds();
            let mut hides = bar.content_size() - view.size;
            match axis {
                gpui::Axis::Vertical => {
                    hides.width = px(0.);
                    if hides.height > px(0.) {
                        hides.height = bar.hidden_height(hides.height);
                    }
                }
                gpui::Axis::Horizontal => hides.height = px(0.),
            }
            if bounds.intersects(&window.content_mask().bounds) {
                super::probe::layout::bar(&id, hides, view);
            }
        })
    });
    let _ = id;
    match axis {
        gpui::Axis::Vertical => frame.vertical_scrollbar(bar),
        gpui::Axis::Horizontal => frame.horizontal_scrollbar(bar),
    }
}

/// A column can hide this much with no bar: it is less than the space under the letters of a line.
const UNSEEN: Pixels = px(2.);

/// What the scroll bar of a column or a list reads. No bar shows for the empty space at its end
/// alone. The DM can scroll into that space, and then the bar says that rows are hidden above.
#[derive(Clone)]
pub(super) struct Bar<H> {
    handle: H,
    pub(super) state: Rc<BarState>,
    apart: bool,
}

#[derive(Default)]
pub(super) struct BarState {
    pub(super) empty: Cell<Pixels>,
    /// The DM has the handle of the bar. It is kept from frame to frame.
    dragged: std::cell::RefCell<Rc<Cell<bool>>>,
}

impl BarState {
    pub(super) fn follow(&self, id: &ElementId, empty: Pixels, window: &mut Window, cx: &mut App) {
        self.empty.set(empty);
        let kept = window.use_keyed_state((id.clone(), "bar-drag"), cx, |_, _| {
            Rc::new(Cell::new(false))
        });
        self.dragged.replace(kept.read(cx).clone());
    }
}

impl<H: ScrollbarHandle + Clone> Bar<H> {
    pub(super) fn new(handle: &H) -> Self {
        Self {
            handle: handle.clone(),
            state: Rc::default(),
            apart: false,
        }
    }

    /// The handle leaves the empty space out of its height.
    pub(super) fn apart(mut self) -> Self {
        self.apart = true;
        self
    }
}

impl<H: ScrollbarHandle> Bar<H> {
    fn whole_size(&self) -> gpui::Size<Pixels> {
        let mut size = self.handle.content_size();
        if self.apart {
            size.height += self.state.empty.get();
        }
        size
    }

    /// Only the part of the empty end still below the view can be left out.
    /// Once the end scrolls into view, all the hidden rows are above it.
    fn hidden_height(&self, overflow: Pixels) -> Pixels {
        let above = -self.offset().y;
        (overflow - self.state.empty.get()).max(above).max(px(0.))
    }

    /// Words are out of sight: below the column, above it, or under a result (`under`).
    fn hides_words(&self, under: bool, window: &Window, cx: &App) -> bool {
        let view = self.viewport_bounds();
        let mut overflow = self.whole_size().height - view.size.height;
        if under && overflow > UNSEEN {
            overflow += super::results::over(view, window, cx);
        }
        self.hidden_height(overflow) > UNSEEN
    }
}

impl<H: ScrollbarHandle> ScrollbarHandle for Bar<H> {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.handle.viewport_bounds()
    }

    fn offset(&self) -> gpui::Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: gpui::Point<Pixels>) {
        self.handle.set_offset(offset);
    }

    fn content_size(&self) -> gpui::Size<Pixels> {
        let mut size = self.whole_size();
        let view = self.viewport_bounds().size.height;
        if self.state.dragged.borrow().get() {
            // A bar that goes away does not see the release, and its list stays in the drag.
            size.height = size.height.max(view + px(1.));
        } else if self.hidden_height(size.height - view) <= UNSEEN {
            size.height = view;
        }
        size
    }

    fn start_drag(&self) {
        self.state.dragged.borrow().set(true);
        self.handle.start_drag();
    }

    fn end_drag(&self) {
        self.state.dragged.borrow().set(false);
        self.handle.end_drag();
    }
}

pub(super) fn offset(id: &ElementId, window: &mut Window, cx: &mut App) -> ScrollHandle {
    let key = (id.clone(), "offset");
    window
        .use_keyed_state(key, cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone()
}

#[derive(Clone, Copy, PartialEq)]
enum Area {
    Table,
    Reading,
    Results,
}

fn keys(
    frame: gpui::Stateful<gpui::Div>,
    id: &ElementId,
    handle: &ScrollHandle,
    area: Area,
    overflows: impl Fn(&Window, &App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    use super::focus::Ring;
    use gpui::Axis;
    let (axis, ring) = match area {
        Area::Table => (Axis::Horizontal, Ring::Border),
        Area::Reading => (Axis::Vertical, Ring::Reading),
        Area::Results => (Axis::Vertical, Ring::Border),
    };
    let needed = overflows(window, cx);
    let frame = frame.child(super::on_paint(move |_, window, cx| {
        if needed != overflows(window, cx) {
            super::refresh_next_frame(window);
        }
    }));
    let focus = super::focus::own_stop(id, window, cx);
    let entered = area == Area::Reading
        && (focus.is_focused(window) || super::pane_step::entering(window, cx));
    if !needed && !entered {
        return frame;
    }
    let handle = handle.clone();
    let (frame, focus, name) = match area {
        Area::Table => (frame, focus, "Table columns"),
        Area::Reading => (frame, focus, "Reading area"),
        Area::Results => (frame.tab_group(), focus.tab_index(1), "Pane results"),
    };
    let frame = super::focus::tab_stop(frame, &focus, ring, window, cx)
        .role(gpui::Role::Group)
        .aria_label(name)
        .on_key_down(move |event, window, cx| {
            let modified = event.keystroke.modifiers.modified();
            if focus.is_focused(window)
                && !modified
                && key_step(&handle, axis, &event.keystroke.key, window)
            {
                cx.stop_propagation();
            }
        });
    super::target(frame, name)
}

pub fn plane(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    gesture: &Gesture,
    horizontal: bool,
    pan_hint: &'static str,
    margin: Pixels,
    content: impl IntoElement,
) -> impl IntoElement {
    use super::WithTooltip as _;
    let (before_x, after_x) =
        takes_asks_with_margin(handle, gpui::Axis::Horizontal, margin, px(0.));
    let (before_y, after_y) = takes_asks_with_margin(handle, gpui::Axis::Vertical, margin, px(0.));
    let bottom = if horizontal {
        SCROLL_BAR_WIDTH
    } else {
        px(0.0)
    };
    let cover = || div().absolute().inset_0();
    let id = id.into();
    let viewport = cover()
        .right(SCROLL_BAR_WIDTH)
        .bottom(bottom)
        .child(before_x)
        .child(before_y)
        .child(super::layer::room_start(px(0.0)))
        .child(super::on_prepaint(|bounds, window, cx| {
            super::layer::of(window, cx).grid_columns = Some((bounds, Vec::new()));
        }))
        .child(
            div()
                .id(id.clone())
                .size_full()
                .overflow_scroll()
                .track_scroll(handle)
                .child(content),
        )
        .child(pan_gesture(handle.clone(), gesture.clone()))
        .child(super::layer::room_end())
        .child(after_y)
        .child(after_x);
    div()
        .relative()
        .size_full()
        .child(viewport)
        .child(barred(
            cover().bottom(bottom),
            &id,
            &Bar::new(handle),
            gpui::Axis::Vertical,
        ))
        .when(horizontal, |frame| {
            let hint = div().id("plane-pan-hint").absolute().bottom_0();
            let hint = hint.w_full().h(SCROLL_BAR_WIDTH).with_tooltip(pan_hint);
            let bar = cover().right(SCROLL_BAR_WIDTH).child(hint);
            frame.child(barred(bar, &id, &Bar::new(handle), gpui::Axis::Horizontal))
        })
}

#[derive(Clone, Default)]
pub struct Gesture(std::rc::Rc<std::cell::RefCell<Option<ScrollHandle>>>);

/// A column on a plane. It takes the wheel only where nothing covers it.
pub(super) struct GridColumn {
    handle: ScrollHandle,
    /// Placed after the content of the column, so only what is drawn over the column hides it.
    hitbox: Rc<Cell<Option<gpui::HitboxId>>>,
}

impl GridColumn {
    fn under(&self, at: gpui::Point<Pixels>, window: &Window) -> bool {
        let clear = self
            .hitbox
            .get()
            .is_some_and(|id| id.should_handle_scroll(window));
        clear && self.handle.bounds().contains(&at)
    }
}

fn pan_gesture(grid: ScrollHandle, gesture: Gesture) -> impl IntoElement {
    super::covering_canvas(canvas(
        |bounds, window, cx| {
            let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
            let (_, columns) = super::layer::of(window, cx)
                .grid_columns
                .take()
                .unwrap_or_default();
            (hitbox, columns)
        },
        move |_, (hitbox, columns), window, _| {
            window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                use gpui::TouchPhase;
                if phase != gpui::DispatchPhase::Capture {
                    return;
                }
                let mut held = gesture.0.borrow_mut();
                let active = match event.touch_phase {
                    TouchPhase::Started | TouchPhase::Cancelled => {
                        *held = None;
                        None
                    }
                    TouchPhase::Ended => held.take(),
                    TouchPhase::Moved if event.delta.precise() => held.clone(),
                    TouchPhase::Moved => None,
                };
                if !hitbox.should_handle_scroll(window) {
                    return;
                }
                let mut by = event.delta.pixel_delta(window.line_height());
                if event.modifiers.alt && event.modifiers.shift && by.x == px(0.0) {
                    by = gpui::point(by.y, px(0.0));
                }
                let sideways = by.y.abs() <= by.x.abs();
                let axis = match sideways {
                    true => gpui::Axis::Horizontal,
                    false => gpui::Axis::Vertical,
                };
                let moves = |area: &ScrollHandle| {
                    use gpui::Along as _;
                    let (offset, most) = (area.offset().along(axis), area.max_offset().along(axis));
                    (offset + by.along(axis)).clamp(-most, px(0.0)) != offset
                };
                let inner = || {
                    let areas = columns.iter().rev();
                    let mut free = areas.filter(|area| area.under(event.position, window));
                    free.find(|area| moves(&area.handle))
                        .map(|area| &area.handle)
                };
                let target = if event.modifiers.alt {
                    &grid
                } else if let Some(owner) = &active {
                    owner
                } else if sideways {
                    // A card takes the pointer, so GPUI does not move the grid under it.
                    let Some(target) = inner().or(moves(&grid).then_some(&grid)) else {
                        return;
                    };
                    by.y = px(0.0);
                    target
                } else {
                    inner().unwrap_or(&grid)
                };
                // A hand that starts a step down can first go a little to the side.
                if event.touch_phase == TouchPhase::Started && !sideways {
                    *held = Some(target.clone());
                }
                pan_by(target, by, window);
                cx.stop_propagation();
            });
        },
    ))
}

pub fn pan_by(handle: &ScrollHandle, by: gpui::Point<Pixels>, window: &mut Window) {
    let next = handle.offset() + by;
    let limit = handle.max_offset();
    let clamped = gpui::point(
        next.x.clamp(-limit.x, px(0.)),
        next.y.clamp(-limit.y, px(0.)),
    );
    if handle.offset() != clamped {
        handle.set_offset(clamped);
        window.refresh();
    }
}

pub fn takes_asks(handle: &ScrollHandle, axis: gpui::Axis) -> (impl IntoElement, impl IntoElement) {
    takes_asks_with_margin(handle, axis, px(0.0), px(0.))
}

fn takes_asks_with_margin(
    handle: &ScrollHandle,
    axis: gpui::Axis,
    margin: Pixels,
    foot: Pixels,
) -> (impl IntoElement, impl IntoElement) {
    let aside = std::rc::Rc::new(std::cell::Cell::new(None));
    let (column, outer) = (handle.clone(), aside.clone());
    let hitbox = Rc::new(Cell::new(None));
    let place = hitbox.clone();
    let before = super::on_prepaint(move |_, window, cx| {
        if let Some((_, columns)) = &mut super::layer::of(window, cx).grid_columns {
            columns.push(GridColumn {
                handle: column,
                hitbox: place,
            });
        }
        outer.set(window.take_autoscroll());
    });
    let handle = handle.clone();
    let after = super::on_prepaint(move |_, window, cx| {
        if super::layer::of(window, cx).grid_columns.is_some() {
            // A column extends EDGE_ROOM to the left of the frame that holds this probe.
            let over = window.insert_hitbox(handle.bounds(), gpui::HitboxBehavior::Normal);
            hitbox.set(Some(over.id));
        }
        use super::reveal::Align;
        use gpui::Along as _;
        let target = window.take_autoscroll();
        if let Some(outside) = aside.take() {
            window.request_autoscroll(outside);
        }
        let Some(target) = target else { return };
        let page = super::focus::take_page_ask(target, window, cx);
        if page.is_none() && !window.last_input_was_keyboard() {
            return;
        }
        let align = page.unwrap_or(Align::Least);
        let (offset, most) = (handle.offset(), handle.max_offset().along(axis));
        let shown = target.dilate(margin);
        let mut view = handle.bounds();
        let clear = view.size.height - super::results::over(view, window, cx).max(foot);
        view.size.height = clear.max(px(0.));
        let next = offset.apply_along(axis, |old| {
            super::reveal::along(shown, view, old, most, align, axis)
        });
        pan_by(&handle, next - offset, window);
        let moved = handle.offset() - offset;
        let still = moved == gpui::Point::default();
        if !still {
            // A refresh while drawing is lost.
            super::refresh_next_frame(window);
        }
        let target = Bounds::new(target.origin + moved, target.size);
        if page.is_some() {
            let align = if still { align } else { Align::Least };
            super::reveal::ask(target, align, window, cx)
        } else {
            window.request_autoscroll(target);
        }
    });
    (before, after)
}

pub fn key_step(handle: &ScrollHandle, axis: gpui::Axis, key: &str, window: &mut Window) -> bool {
    use gpui::Along as _;
    let most = handle.max_offset().along(axis);
    if most <= px(0.0) {
        return false;
    }
    let line = crate::gui::theme::Type::Body.line_px();
    let page = (handle.bounds().size.along(axis) - line).max(line);
    let down = axis == gpui::Axis::Vertical;
    // GPUI's offset is the content's move: 0 at the top, `-most` at the end.
    let by = match key {
        "down" if down => -line,
        "up" if down => line,
        "right" if !down => -line,
        "left" if !down => line,
        "pagedown" if down => -page,
        "pageup" if down => page,
        "home" => most,
        "end" => -most,
        _ => return false,
    };
    pan_by(
        handle,
        gpui::Point::default().apply_along(axis, |_| by),
        window,
    );
    true
}

fn foot_rule(Bar { handle, state, .. }: Bar<ScrollHandle>) -> gpui::AnyElement {
    super::on_paint(move |bounds, window, _| {
        if handle.max_offset().y + handle.offset().y > state.empty.get() + UNSEEN {
            window.paint_quad(gpui::fill(bounds, colors().hairline));
        }
    })
    .top(gpui::relative(1.))
    .mt(-HAIRLINE_WIDTH)
    .h(HAIRLINE_WIDTH)
    .into_any_element()
}

pub fn row_rule() -> gpui::Div {
    div()
        .flex_none()
        .h(HAIRLINE_WIDTH)
        .mr(-SCROLL_BAR_WIDTH)
        .bg(colors().hairline)
}

/// A table keeps the first column fixed. Its moving columns and the bar
/// under the visible rows share this handle.
pub(super) struct Sideways {
    id: ElementId,
    handle: ScrollHandle,
}

pub(super) fn sideways(id: ElementId, window: &mut Window, cx: &mut App) -> Sideways {
    let handle = offset(&id, window, cx);
    Sideways { id, handle }
}

impl Sideways {
    pub(super) fn columns(
        &self,
        content: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Stateful<gpui::Div> {
        let handle = self.handle.clone();
        let (before, after) = takes_asks(&handle, gpui::Axis::Horizontal);
        div()
            .id((self.id.clone(), "frame"))
            .relative()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .map(|frame| {
                let area = handle.clone();
                let overflows = move |_: &Window, _: &App| area.max_offset().x > px(0.5);
                keys(frame, &self.id, &handle, Area::Table, overflows, window, cx)
            })
            .child(before)
            .child(
                super::flex_row()
                    .id(self.id.clone())
                    .w_full()
                    .overflow_x_scroll()
                    // A step with no sideways part is the page's: GPUI would else turn it sideways.
                    .restrict_scroll_to_axis()
                    .track_scroll(&handle)
                    .child(div().flex_none().min_w_full().child(content)),
            )
            .child(after)
            // Takes a sideways step first, so the page never also turns it into a step down.
            .child(ScrollableMask::new(gpui::Axis::Horizontal, &handle))
    }

    /// Only the moving columns take a drag, even when the lane spans the table.
    pub(super) fn bar(&self, left: Pixels) -> impl IntoElement + use<> {
        let view = self.handle.bounds();
        let area = div()
            .id((self.id.clone(), "bar"))
            .absolute()
            .left(view.left() - left)
            .top_0()
            .h_full()
            .w(view.size.width);
        barred(
            area,
            &self.id,
            &Bar::new(&self.handle),
            gpui::Axis::Horizontal,
        )
    }
}
