use crate::gui::theme::{HAIRLINE_WIDTH, S, SCROLL_BAR_WIDTH, TypeFace, colors};
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::scroll::{ScrollableElement, ScrollableMask, ScrollbarHandle};
use std::{cell::Cell, rc::Rc};

/// Grow a prose field into the spare height of its scrolling form. The caller
/// chooses the rows up to the current limit and puts the probe on the entire
/// form, excluding its scroll foot. Keep the usual limit when the form scrolls.
pub(crate) fn prose_rows(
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

    pub(super) fn results(mut self) -> Self {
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
        bar.state.follow(&self.id, empty, window, cx);
        frame
            .child(after)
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
    #[cfg(test)]
    let frame = frame.child({
        let (id, bar) = (id.clone(), bar.clone());
        super::on_paint(move |bounds, window, _| {
            let view = bar.viewport_bounds();
            let mut hides = bar.content_size() - view.size;
            // The empty space at the end hides nothing.
            hides.height -= bar.state.empty.get();
            match axis {
                gpui::Axis::Vertical => hides.width = px(0.),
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

    /// The column cannot show all its content at one time.
    fn has_more(&self) -> bool {
        let hides = self.whole_size().height - self.viewport_bounds().size.height;
        hides > self.state.empty.get() + UNSEEN
    }

    /// Words are out of sight: below the column, above it, or under a result (`under`).
    fn hides_words(&self, under: bool, window: &Window, cx: &App) -> bool {
        let view = self.viewport_bounds();
        let hides = self.whole_size().height - view.size.height;
        let covered = under.then(|| super::results::over(view, window, cx));
        let covered = covered.unwrap_or_default();
        -self.offset().y > UNSEEN
            || hides > UNSEEN && hides + covered > self.state.empty.get() + UNSEEN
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
        let above = -self.offset().y;
        let view = self.viewport_bounds().size.height;
        if self.state.dragged.borrow().get() {
            // A bar that goes away does not see the release, and its list stays in the drag.
            size.height = size.height.max(view + px(1.));
        } else if above <= UNSEEN && !self.has_more() {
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

pub(crate) fn plane(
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
pub(crate) struct Gesture(std::rc::Rc<std::cell::RefCell<Option<ScrollHandle>>>);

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

pub(crate) fn pan_by(handle: &ScrollHandle, by: gpui::Point<Pixels>, window: &mut Window) {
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

pub(crate) fn takes_asks(
    handle: &ScrollHandle,
    axis: gpui::Axis,
) -> (impl IntoElement, impl IntoElement) {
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

pub(crate) fn key_step(
    handle: &ScrollHandle,
    axis: gpui::Axis,
    key: &str,
    window: &mut Window,
) -> bool {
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

pub(crate) fn row_rule() -> gpui::Div {
    div()
        .flex_none()
        .h(HAIRLINE_WIDTH)
        .mr(-SCROLL_BAR_WIDTH)
        .bg(colors().hairline)
}

#[derive(IntoElement)]
pub struct Sideways {
    id: ElementId,
    content: AnyElement,
}

pub fn sideways(id: impl Into<ElementId>, content: impl IntoElement) -> Sideways {
    Sideways {
        id: id.into(),
        content: content.into_any_element(),
    }
}

impl RenderOnce for Sideways {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = offset(&self.id, window, cx);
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
                    .child(div().flex_none().min_w_full().child(self.content)),
            )
            .child(after)
            // Takes a sideways step first, so the page never also turns it into a step down.
            .child(ScrollableMask::new(gpui::Axis::Horizontal, &handle))
            .map(|frame| barred(frame, &self.id, &Bar::new(&handle), gpui::Axis::Horizontal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Kind {
        Column,
        Fit,
        Uniform,
        Measured,
        /// The list of results, a column in a dialog and a column on the page behind it.
        Results,
        InDialog,
        Behind,
    }

    #[test]
    fn empty_space_alone_shows_no_bar() {
        use super::super::{Message, Tone, results, virtual_list};
        const FOOT: Pixels = px(16.);
        const ROW: f32 = 20.;
        const PLACE: &str = "scrolled";
        // The words, the view, and the result that stands over the end of the view.
        let shown = Rc::new(Cell::new((Kind::Column, px(0.), px(0.), None)));
        let handles = (
            ScrollHandle::new(),
            gpui::UniformListScrollHandle::new(),
            gpui::ListState::new(0, gpui::ListAlignment::Top, px(200.)),
        );
        let ((handle, uniform, measured), now) = (handles.clone(), shown.clone());
        let mut shell = Shell::new("scroll-foot", Seed::Empty);
        shell.show_preview(Rc::new(move |_, window, cx| {
            let (kind, words, view, result) = now.get();
            if let Some(order) = result {
                results::addition(window, cx, order, || Message::new(Tone::Info, "Done"));
            }
            let count = (f32::from(words) / ROW) as usize;
            let row = || div().h(px(ROW)).into_any_element();
            let list = match kind {
                Kind::Column | Kind::Fit | Kind::Results | Kind::InDialog | Kind::Behind => {
                    let column = scroll_column("foot", div().h(words)).foot(FOOT);
                    let column = column.tracked(&handle).reading().ruled(true);
                    let column = column.when(kind == Kind::Results, ScrollColumn::results);
                    let column = column.when(kind == Kind::Fit, ScrollColumn::fit);
                    column.into_any_element()
                }
                Kind::Uniform => {
                    let rows = move |range: std::ops::Range<usize>, _: &mut _, _: &mut _| {
                        range.map(|_| row()).collect()
                    };
                    virtual_list::uniform_column("uniform", &uniform, count, rows)
                        .into_any_element()
                }
                Kind::Measured => {
                    if measured.item_count() != count {
                        measured.reset(count);
                    }
                    virtual_list::measured_column("measured", &measured, move |_, _, _| row())
                        .into_any_element()
                }
            };
            let frame = div().w(px(300.)).max_h(view).flex().flex_col();
            let frame = frame.when(kind != Kind::Fit, |frame| frame.h(view));
            let list = super::super::target(frame.child(list), PLACE);
            // What a dialog holds is drawn after it.
            let mut dialog = |of| {
                let dialog = super::super::Dialog::new("dialog", "Dialog");
                (kind == of).then(|| dialog.present(window, cx))
            };
            let page = div().children(dialog(Kind::InDialog)).child(list);
            page.children(dialog(Kind::Behind)).into_any_element()
        }));
        // Whether the bar shows, and the line at the foot.
        let look = |shell: &mut Shell, kind, words, view, result: bool| {
            let order = result.then(crate::design::ResultOrder::issue);
            shown.set((kind, px(words), px(view), order));
            shell.update_and_notify(|_| {});
            shell.settle();
            let picture = shell.screenshot();
            let place = shell.expect_bounds(PLACE, "the column");
            if result {
                let over = shell.expect_bounds("Window results", "the result");
                assert!(over.intersects(&place), "{over:?} over {place:?}");
            }
            let end = match result {
                true => shell.expect_bounds("Window results", "the result").top(),
                false => place.bottom(),
            };
            let whole = |at: Pixels| f32::from(at) as u32;
            let lane = whole(place.right() - SCROLL_BAR_WIDTH)..whole(place.right());
            let empty = picture.get_pixel(lane.start - 1, whole(place.top()));
            let foot = whole(end) - 1;
            let mut rows = whole(place.top())..foot;
            let bar = rows.any(|y| lane.clone().any(|x| picture.get_pixel(x, y) != empty));
            if kind == Kind::Column && words == 203. && !result {
                use crate::design::tokens::{Color, contrast};
                use crate::gui::harness::pointer;

                // A little overflow puts the middle of the lane well inside the thumb.
                let y = whole(place.center().y);
                let visible_width = |shot: &image::RgbaImage| {
                    let color = |x| {
                        let [r, g, b, _] = shot.get_pixel(x, y).0;
                        Color(u32::from_be_bytes([0, r, g, b]))
                    };
                    let track = color(lane.start - 1);
                    lane.clone()
                        .filter(|&x| contrast(color(x), track) >= 3.)
                        .count()
                };
                let width = lane.len();
                assert_eq!(visible_width(&picture), width / 2, "resting thumb at 3:1");
                let at = gpui::point(place.right() - SCROLL_BAR_WIDTH / 2., place.center().y);
                shell.pointer_batch(vec![pointer::hover(at)]);
                shell.settle();
                assert_eq!(
                    visible_width(&shell.screenshot()),
                    width,
                    "hovered thumb at 3:1"
                );
                shell.pointer_batch(vec![pointer::hover(place.center())]);
            }
            (
                bar,
                picture.get_pixel(whole(place.left()) + 50, foot) != empty,
            )
        };
        for kind in [Kind::Column, Kind::Fit] {
            for (words, shows) in [(150., false), (200., false), (202., false), (203., true)] {
                let (bar, line) = look(&mut shell, kind, words, 200., false);
                let said = format!("{words} px in {kind:?}");
                assert_eq!(bar, shows, "{said}");
                assert_eq!(line, shows, "the line at the foot: {said}");
                assert_eq!(shell.has_target("Reading area"), shows, "Tab: {said}");
                let hides = (px(words) + FOOT - handles.0.bounds().size.height).max(px(0.));
                assert_eq!(handles.0.max_offset().y, hides, "the end keeps its space");
            }
        }
        // The room for a result is empty space too.
        for kind in [Kind::Column, Kind::Uniform, Kind::Measured] {
            for (words, shows) in [(740., false), (760., false), (780., true)] {
                for result in [false, true] {
                    let (bar, _) = look(&mut shell, kind, words, 760., result);
                    assert_eq!(bar, shows, "{words} px in {kind:?}, a result: {result}");
                    if kind == Kind::Column {
                        // The words end above the result only when they are much shorter.
                        let stop = shell.has_target("Reading area");
                        assert_eq!(stop, shows || result, "Tab: {words} px, {result}");
                    }
                }
            }
        }
        assert!(
            handles.0.max_offset().y > px(20.) + FOOT,
            "the room was there"
        );
        look(&mut shell, Kind::Column, 400., 760., true);
        assert!(!shell.has_target("Reading area"), "the DM sees all words");
        // The list of results has no result over it, and a dialog lies over the result. The page
        // behind a dialog asks for no frame after frame.
        for (kind, name, covered) in [
            (Kind::Results, "Pane results", false),
            (Kind::InDialog, "Reading area", false),
            (Kind::Behind, "Reading area", true),
        ] {
            for (words, stops) in [(750., covered), (780., true)] {
                look(&mut shell, kind, words, 760., true);
                assert_eq!(shell.has_target(name), stops, "{kind:?}: {words} px");
                let rests = !super::super::probe::layout_changed();
                assert!(rests, "{kind:?}: {words} px");
            }
        }
        // The DM scrolls into the room. The result goes, and the first rows stay out of view.
        for kind in [Kind::Column, Kind::Uniform, Kind::Measured] {
            look(&mut shell, kind, 740., 760., true);
            for (down, shows) in [(true, true), (false, false)] {
                let by = if down { px(-500.) } else { px(500.) };
                let by = gpui::ScrollDelta::Pixels(gpui::point(px(0.), by));
                let at = shell.expect_bounds(PLACE, "the column").origin;
                let at = at + gpui::point(px(200.), px(100.));
                shell.scroll(at, by, gpui::Modifiers::default());
                let (bar, _) = look(&mut shell, kind, 740., 760., false);
                assert_eq!(bar, shows, "{kind:?} scrolled down: {down}");
                if kind == Kind::Column {
                    let stop = shell.has_target("Reading area");
                    assert_eq!(stop, shows, "Tab, scrolled down: {down}");
                }
                if kind == Kind::Measured && down {
                    // The handle goes to the top, where nothing is left to scroll. The list sees
                    // the release.
                    let place = shell.expect_bounds(PLACE, "the column");
                    let x = place.right() - SCROLL_BAR_WIDTH / 2.;
                    let from = gpui::point(x, place.center().y);
                    shell.hold_and_move(from, from - gpui::point(px(0.), px(300.)));
                    assert!(handles.2.is_scrollbar_dragging(), "the DM has the handle");
                    shell.release(from - gpui::point(px(0.), px(300.)));
                    assert!(!handles.2.is_scrollbar_dragging(), "the release");
                    assert_eq!(handles.2.scroll_px_offset_for_scrollbar().y, px(0.));
                }
            }
        }
    }
}
