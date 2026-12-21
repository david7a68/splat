use crate::gui::theme::{HAIRLINE_WIDTH, SCROLL_BAR_WIDTH, TypeFace, colors};
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::scroll::{ScrollableElement, ScrollableMask};

pub fn scroll_column(id: impl Into<ElementId>, content: impl IntoElement) -> ScrollColumn {
    ScrollColumn {
        fill: true,
        id: id.into(),
        content: content.into_any_element(),
    }
}

#[derive(IntoElement)]
pub struct ScrollColumn {
    fill: bool,
    id: ElementId,
    content: AnyElement,
}

impl ScrollColumn {
    pub fn reading(self) -> impl IntoElement {
        ReadingColumn(self)
    }

    pub fn fit(mut self) -> Self {
        self.fill = false;
        self
    }
}

#[derive(IntoElement)]
struct ReadingColumn(ScrollColumn);

impl RenderOnce for ReadingColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let column = self.0;
        let handle = offset(&column.id, window, cx);
        reading(column.id, &handle, column.content, column.fill, window, cx).into_any_element()
    }
}

impl RenderOnce for ScrollColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = offset(&self.id, window, cx);
        column(self.id, &handle, self.content, self.fill)
            .vertical_scrollbar(&handle)
            .into_any_element()
    }
}

pub(super) fn offset(id: &ElementId, window: &mut Window, cx: &mut App) -> ScrollHandle {
    let key = ElementId::NamedChild(std::sync::Arc::new(id.clone()), "offset".into());
    window
        .use_keyed_state(key, cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone()
}

pub fn scroll_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    column(id.into(), handle, content, true).vertical_scrollbar(handle)
}

pub fn fitting_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    column(id.into(), handle, content, false).vertical_scrollbar(handle)
}

fn column(
    id: ElementId,
    handle: &ScrollHandle,
    content: impl IntoElement,
    fill: bool,
) -> gpui::Stateful<gpui::Div> {
    let (before, after) = takes_asks(handle, gpui::Axis::Vertical);
    div()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            "frame".into(),
        ))
        .relative()
        .w_full()
        .when(fill, |frame| frame.h_full())
        .when(!fill, |frame| frame.flex().flex_col().flex_shrink(1.))
        .min_h_0()
        .child(before)
        // A short dialog lets its menus extend into the surrounding window.
        .when(fill, |frame| {
            frame.child(super::layer::scroll_room_start(px(0.)))
        })
        .child(
            div()
                .id(id)
                .w_full()
                .when(fill, |scroll| scroll.h_full())
                .when(!fill, |scroll| scroll.min_h_0().flex_shrink(1.))
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(lane(content)),
        )
        .when(fill, |frame| frame.child(super::layer::room_end()))
        .child(after)
}

pub(super) fn reading(
    id: ElementId,
    handle: &ScrollHandle,
    content: impl IntoElement,
    fill: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let frame = column(id.clone(), handle, content, fill);
    keys(frame, &id, handle, Area::Reading, window, cx).vertical_scrollbar(handle)
}

pub(super) fn results(
    id: ElementId,
    content: impl IntoElement,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let handle = offset(&id, window, cx);
    let frame = column(id.clone(), &handle, content, false);
    keys(frame, &id, &handle, Area::Results, window, cx).vertical_scrollbar(&handle)
}

#[derive(PartialEq)]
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
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let sideways = area == Area::Table;
    let overflows = move |handle: &ScrollHandle| {
        let most = handle.max_offset();
        (if sideways { most.x } else { most.y }) > px(0.5)
    };
    let needed = overflows(handle);
    let check = handle.clone();
    let frame = frame.child(super::on_paint(move |_, window, _| {
        if needed != overflows(&check) {
            super::refresh_next_frame(window);
        }
    }));
    if !needed {
        return frame.when(area == Area::Results, |frame| {
            frame.role(gpui::Role::Group).aria_label("Results")
        });
    }
    let focus = super::focus::own_stop(id, window, cx);
    let handle = handle.clone();
    let (frame, focus, name) = match area {
        Area::Table => (frame, focus, "Table columns"),
        Area::Reading => (frame, focus, "Reading area"),
        Area::Results => (frame.tab_group(), focus.tab_index(1), "Results"),
    };
    let frame = super::focus::tab_stop(frame, &focus, super::focus::Ring::Border, window, cx)
        .role(gpui::Role::Group)
        .aria_label(name)
        .on_key_down(move |event, window, cx| {
            if !focus.is_focused(window) || event.keystroke.modifiers.modified() {
                return;
            }
            let key = event.keystroke.key.as_str();
            if sideways {
                let line = crate::gui::theme::Type::Body.line_px();
                let by = match key {
                    "left" => line,
                    "right" => -line,
                    "home" => handle.max_offset().x,
                    "end" => -handle.max_offset().x,
                    _ => return,
                };
                pan_by(&handle, gpui::point(by, px(0.)), window);
            } else if !key_step(&handle, key, window) {
                return;
            }
            cx.stop_propagation();
        });
    // Lookup and Encounters have a separate list called Results.
    super::target(
        frame,
        if area == Area::Results {
            "Pane results"
        } else {
            name
        },
    )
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
    let (before_x, after_x) = takes_asks_with_margin(handle, gpui::Axis::Horizontal, margin);
    let (before_y, after_y) = takes_asks_with_margin(handle, gpui::Axis::Vertical, margin);
    let bottom = if horizontal {
        SCROLL_BAR_WIDTH
    } else {
        px(0.0)
    };
    let viewport = div()
        .absolute()
        .top_0()
        .left_0()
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
                .id(id)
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
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom(bottom)
                .vertical_scrollbar(handle),
        )
        .when(horizontal, |frame| {
            frame.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(SCROLL_BAR_WIDTH)
                    .bottom_0()
                    .child(
                        div()
                            .id("plane-pan-hint")
                            .absolute()
                            .bottom_0()
                            .w_full()
                            .h(SCROLL_BAR_WIDTH)
                            .with_tooltip(pan_hint),
                    )
                    .horizontal_scrollbar(handle),
            )
        })
}

#[derive(Clone, Default)]
pub(crate) struct Gesture(std::rc::Rc<std::cell::RefCell<Option<ScrollHandle>>>);

pub(super) fn grid_column(handle: &ScrollHandle, window: &Window, cx: &mut App) {
    if let Some((_, columns)) = &mut super::layer::of(window, cx).grid_columns {
        columns.push(handle.clone());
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
                let target = if event.modifiers.alt {
                    &grid
                } else if let Some(owner) = &active {
                    owner
                } else if by.y.abs() <= by.x.abs() {
                    return;
                } else {
                    columns
                        .iter()
                        .rev()
                        .find(|column| {
                            let offset = column.offset().y;
                            let next = (offset + by.y).clamp(-column.max_offset().y, px(0.0));
                            column.bounds().contains(&event.position) && next != offset
                        })
                        .unwrap_or(&grid)
                };
                if event.touch_phase == TouchPhase::Started {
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
        next.x.clamp(-limit.x, px(0.0)),
        next.y.clamp(-limit.y, px(0.0)),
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
    takes_asks_with_margin(handle, axis, px(0.0))
}

fn takes_asks_with_margin(
    handle: &ScrollHandle,
    axis: gpui::Axis,
    margin: Pixels,
) -> (impl IntoElement, impl IntoElement) {
    let aside = std::rc::Rc::new(std::cell::Cell::new(None));
    let before = {
        let aside = aside.clone();
        let handle = handle.clone();
        canvas(
            move |_, window: &mut Window, cx| {
                if axis == gpui::Axis::Vertical {
                    grid_column(&handle, window, cx);
                }
                aside.set(window.take_autoscroll());
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    };
    let handle = handle.clone();
    let after = canvas(
        move |_, window: &mut Window, cx: &mut App| {
            let target = window.take_autoscroll();
            if let Some(outside) = aside.take() {
                window.request_autoscroll(outside);
            }
            let Some(target) = target else {
                return;
            };
            let page = super::focus::take_page_ask(target, window, cx);
            // A press that gives the keyboard moves nothing (a field asks too as it takes it).
            let Some(align) = page.or(window
                .last_input_was_keyboard()
                .then_some(super::reveal::Align::Least))
            else {
                return;
            };
            let moved = show(&handle, target.dilate(margin), align, axis, window);
            let target = Bounds::new(target.origin + moved, target.size);
            match page {
                // A scroll that moved placed the part: the next one only shows it whole.
                Some(align) => {
                    let align = if moved == gpui::Point::default() {
                        align
                    } else {
                        super::reveal::Align::Least
                    };
                    super::reveal::ask(target, align, window, cx);
                }
                None => window.request_autoscroll(target),
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0();
    (before, after)
}

pub(crate) fn taking_asks(handle: &ScrollHandle, scroll: impl IntoElement) -> impl IntoElement {
    let (before, after) = takes_asks(handle, gpui::Axis::Vertical);
    div()
        .relative()
        .h_full()
        .child(before)
        .child(scroll)
        .child(after)
}

fn show(
    handle: &ScrollHandle,
    target: Bounds<Pixels>,
    align: super::reveal::Align,
    axis: gpui::Axis,
    window: &mut Window,
) -> gpui::Point<Pixels> {
    let view = handle.bounds();
    let offset = handle.offset();
    let most = handle.max_offset();
    let moved = match axis {
        gpui::Axis::Vertical => {
            let y = super::reveal::offset_for(target, view, offset.y, most.y, align);
            gpui::point(offset.x, y)
        }
        gpui::Axis::Horizontal => {
            // Across, as `offset_for` works up and down: the axes swapped.
            let swap = |b: Bounds<Pixels>| {
                Bounds::new(
                    gpui::point(b.origin.y, b.origin.x),
                    gpui::size(b.size.height, b.size.width),
                )
            };
            let x = super::reveal::offset_for(swap(target), swap(view), offset.x, most.x, align);
            gpui::point(x, offset.y)
        }
    };
    if moved != offset {
        #[cfg(test)]
        super::probe::note_scroll_move();
        handle.set_offset(moved);
        window.refresh();
    }
    moved - offset
}

pub(crate) fn key_step(handle: &ScrollHandle, key: &str, window: &mut Window) -> bool {
    let most = handle.max_offset().y;
    if most <= px(0.0) {
        return false;
    }
    let line = crate::gui::theme::Type::Body.line_px();
    let page = (handle.bounds().size.height - line).max(line);
    // GPUI's offset is the content's move: 0 at the top, `-most` at the end.
    let offset = handle.offset();
    let y = match key {
        "down" => offset.y - line,
        "up" => offset.y + line,
        "pagedown" => offset.y - page,
        "pageup" => offset.y + page,
        "home" => px(0.0),
        "end" => -most,
        _ => return false,
    };
    let y = y.min(px(0.0)).max(-most);
    if y != offset.y {
        handle.set_offset(gpui::point(offset.x, y));
        window.refresh();
    }
    true
}

pub fn ruled_column(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    div()
        .relative()
        .size_full()
        .min_h_0()
        .child(scroll_column_with(id, handle, content))
        .child(foot_rule(handle))
}

pub fn foot_rule(handle: &ScrollHandle) -> gpui::AnyElement {
    let shown = more_below(handle);
    let check = handle.clone();
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(HAIRLINE_WIDTH)
        .when(shown, |rule| rule.bg(colors().hairline))
        .child(
            canvas(
                |_, _, _| (),
                move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut gpui::App| {
                    if more_below(&check) != shown {
                        window.request_animation_frame();
                    }
                },
            )
            .size_0(),
        )
        .into_any_element()
}

fn more_below(handle: &ScrollHandle) -> bool {
    let most = handle.max_offset().y;
    most > px(0.5) && -handle.offset().y < most - px(0.5)
}

pub(crate) fn row_rule() -> gpui::Div {
    div()
        .flex_none()
        .h(HAIRLINE_WIDTH)
        .mr(-SCROLL_BAR_WIDTH)
        .bg(colors().hairline)
}

fn lane(content: impl IntoElement) -> impl IntoElement {
    div().w_full().pr(SCROLL_BAR_WIDTH).child(content)
}

pub fn sideways(id: impl Into<ElementId>, content: impl IntoElement) -> Sideways {
    Sideways {
        id: id.into(),
        content: content.into_any_element(),
    }
}

#[derive(IntoElement)]
pub struct Sideways {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for Sideways {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let child = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), name.into())
        };
        // The strip's offset, kept across frames by its id.
        let handle = window
            .use_keyed_state(child("offset"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let (before, after) = takes_asks(&handle, gpui::Axis::Horizontal);
        div()
            .id(child("frame"))
            .relative()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .map(|frame| keys(frame, &self.id, &handle, Area::Table, window, cx))
            .child(before)
            .child(
                super::flex_row()
                    .id(self.id)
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
            .horizontal_scrollbar(&handle)
    }
}
