//! A vertical scroll column (`design::ScrollColumn`): it keeps the scroll bar's lane whether or not
//! the bar shows, so nothing moves when the bar comes. The bar is gpui-component's, coloured and
//! sized by the theme (`theme::install`): its track and thumb are `SCROLL_BAR_WIDTH` wide, the
//! lane's width, so the bar never paints over the content beside it. No scroll the app makes is animated (R43).
//!
//! Use `scroll_column` for a pane's body; give it a `ScrollHandle` you keep (in the page's GPUI
//! state) with `scroll_column_with` when the page scrolls it itself (a reveal, a jump to a row).
//! A column with nothing under it that draws a line of its own (a footer's) is `ruled_column`:
//! a hairline at its foot says there is more below (`kit::Pane::scroll_ruled` for a pane).
use crate::gui::theme::{HAIRLINE_WIDTH, SCROLL_BAR_WIDTH, TypeFace, colors};
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder, px,
};
use gpui_component::scroll::{ScrollableElement, ScrollableMask};

/// A column that fills its parent and scrolls its `content` up and down. Its offset is kept
/// under its id; a control in it that gains the keyboard comes into view, and its view, less the
/// bar's lane, is the room of the layers its content opens (`scroll_column_with`).
pub fn scroll_column(id: impl Into<ElementId>, content: impl IntoElement) -> ScrollColumn {
    ScrollColumn {
        fill: true,
        id: id.into(),
        content: content.into_any_element(),
    }
}

/// The column `scroll_column` makes.
#[derive(IntoElement)]
pub struct ScrollColumn {
    fill: bool,
    id: ElementId,
    content: AnyElement,
}

impl ScrollColumn {
    /// A bounded passage of text gets the reader's keys when it overflows.
    pub fn reading(self) -> impl IntoElement {
        ReadingColumn(self)
    }

    /// Let a short column end after its content. In a bounded flex column, only
    /// overflow scrolls and receives the usual keyboard focus requests.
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

/// A scroll column whose offset the page keeps and moves (`handle.scroll_to_item`,
/// `handle.set_offset`).
///
/// The bar is on a frame around the scroll, not on the scroll: GPUI moves every child of a scroll
/// by its offset, so a bar inside it would move up with the words and leave the view.
///
/// It shows what its own content asks for (`takes_asks`): a control that a key gave the keyboard,
/// a page's reveal.
pub fn scroll_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    column(id.into(), handle, content, true).vertical_scrollbar(handle)
}

/// A bounded column with a caller-owned position. Like `ScrollColumn::fit`, it uses
/// only as much of the available height as its children need.
pub fn fitting_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    column(id.into(), handle, content, false).vertical_scrollbar(handle)
}

/// A pane fills its parent. A short dialog only uses the height of its text.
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

/// Long reader text and a dialog's review get the same keys and bar.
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

/// A results group shares the reader's scroll keys. Its own actions come first.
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

/// A stop only for overflow. A field, list or link inside keeps its own keys.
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

/// A two-dimensional layout with one offset. Clip before both scrollbar tracks so
/// passing tiles, including their own controls and scrollbars, stay out of the lanes.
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
    // A bar measures its own frame to compute how far a drag can go. Exclude the
    // other lane from that length, or a drag to the end misses the last few pixels.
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

/// A precise scroll stays in the view where it started, even at a boundary. Each
/// wheel notch and each new swipe gets a fresh choice. The grid owns this state.
#[derive(Clone, Default)]
pub(crate) struct Gesture(std::rc::Rc<std::cell::RefCell<Option<ScrollHandle>>>);

pub(super) fn grid_column(handle: &ScrollHandle, window: &Window, cx: &mut App) {
    if let Some((_, columns)) = &mut super::layer::of(window, cx).grid_columns {
        columns.push(handle.clone());
    }
}

/// GPUI moves every scroll view under the pointer. Pick the deepest vertical
/// column with room in this direction, or the grid. Sideways strips own their
/// own horizontal gestures. Alt always pans the grid, even over a column.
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

/// A wheel pan and a keyboard pan both stop at the last edge of the content.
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

/// The two halves of a scroll's part in showing what is asked (`kit::reveal`): the first goes
/// before the scroll in its frame and the second after it. Every kit scroll takes asks through
/// them (a column, a kept column, a layer's frame, a sideways strip, the screen's tab strip).
///
/// An ask made before the scroll (a part outside it) is kept aside while the scroll places its
/// content and given back after, so the scroll takes only an ask that its own content made: once
/// per frame, the last one made, from the bounds of that same layout (`show`). A control's ask
/// (`kit::focus`, or a text field's as it takes the keyboard) counts only after a key; a page's
/// ask (`reveal::ask`) counts after any input, with its own align. Each scroll then passes the
/// ask on, where its move put the part, so the scroll around it shows the rest: a strip across
/// in a column, a column that grows with its content in a column that scrolls.
pub(crate) fn takes_asks(
    handle: &ScrollHandle,
    axis: gpui::Axis,
) -> (impl IntoElement, impl IntoElement) {
    takes_asks_with_margin(handle, axis, px(0.0))
}

/// Keep space around an item that paints its frame outside the target, such as
/// a tile in Arrange. Only use the margin for this scroll's own move.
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
            // The scroll moves what it can, and passes the ask on, where its move put the part,
            // so a scroll around it shows the rest (a column in a column that does not scroll,
            // a strip across in a column).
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

/// `scroll` (an element that scrolls by `handle`, in a frame of its own size) with its part in
/// showing what is asked (`takes_asks`), for a scroll that is no kit column (a test's).
pub(crate) fn taking_asks(handle: &ScrollHandle, scroll: impl IntoElement) -> impl IntoElement {
    let (before, after) = takes_asks(handle, gpui::Axis::Vertical);
    div()
        .relative()
        .h_full()
        .child(before)
        .child(scroll)
        .child(after)
}

/// The one place a scroll moves to show `target` (bounds from this frame's layout): the least
/// that shows it whole, or its top at the view's top (`reveal::offset_for`), along `axis`. It
/// returns how far the content moved.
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

/// A scroll key on a vertical scroll that holds no Tab stop for it to move to (a popover of
/// words, `kit::menu`): Down and Up move it by a line of body text, Page Down and Page Up by its
/// view less that line, Home and End to its ends. True when `key` is one of them and the scroll's
/// content is taller than its view, so the key is the scroll's, also at an end. False for another
/// key, and for a scroll with nothing to scroll.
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

/// `scroll_column_with`, with the hairline at its foot while it can scroll further down
/// (`foot_rule`): a scroll with nothing under it that draws its own line, such as a footer's.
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

/// A hairline at the foot of the scroll `handle` follows, while it can scroll further down; none
/// once the content ends there. Its parent is `relative` and ends where the scroll ends. It reads
/// the handle's last layout, and asks for one more frame when a layout changed the answer, so a
/// frame where nothing changed costs nothing more.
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

/// Whether the scroll's last layout left content below its view.
fn more_below(handle: &ScrollHandle) -> bool {
    let most = handle.max_offset().y;
    most > px(0.5) && -handle.offset().y < most - px(0.5)
}

/// A full-width divider in a vertical scroll column. Only the rule crosses
/// the bar lane. Controls and text keep the same edge when the bar appears.
pub(crate) fn row_rule() -> gpui::Div {
    div()
        .flex_none()
        .h(HAIRLINE_WIDTH)
        .mr(-SCROLL_BAR_WIDTH)
        .bg(colors().hairline)
}

/// The content, one bar's lane narrower than the column.
fn lane(content: impl IntoElement) -> impl IntoElement {
    div().w_full().pr(SCROLL_BAR_WIDTH).child(content)
}

/// A strip that scrolls sideways (a wide table in a reader). A plain wheel scrolls the page
/// around it, as over any other words; Shift+wheel (which the platform sends as a sideways step)
/// and a sideways swipe scroll the strip. A sideways step at the strip's end stops there: it does
/// not scroll the page down.
pub fn sideways(id: impl Into<ElementId>, content: impl IntoElement) -> Sideways {
    Sideways {
        id: id.into(),
        content: content.into_any_element(),
    }
}

/// The strip `sideways` makes.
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
        // The bar and the mask are on a frame around the strip: inside it they would move with
        // the content (`scroll_column_with`).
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
