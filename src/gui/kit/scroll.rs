//! A vertical scroll column (`design::ScrollColumn`): it keeps the scroll bar's lane whether or not
//! the bar shows, so nothing moves when the bar comes. The bar is gpui-component's, coloured and
//! sized by the theme (`theme::install`): its track and thumb are `SCROLL_BAR_WIDTH` wide, the
//! lane's width, so the bar never paints over the content beside it. No scroll the app makes is animated (R43).
//!
//! Use `scroll_column` for a pane's body; give it a `ScrollHandle` you keep (in the page's GPUI
//! state) with `scroll_column_with` when the page scrolls it itself (a reveal, a jump to a row).
//! A column with nothing under it that draws a line of its own (a footer's) is `ruled_column`:
//! a hairline at its foot says there is more below (`kit::Pane::scroll_ruled` for a pane).
use crate::gui::theme::{HAIRLINE_WIDTH, SCROLL_BAR_WIDTH, colors};
use gpui::{
    Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};
use gpui_component::scroll::ScrollableElement;

/// A column that fills its parent and scrolls its `content` up and down.
pub fn scroll_column(id: impl Into<ElementId>, content: impl IntoElement) -> impl IntoElement {
    div()
        .id(id.into())
        .size_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(lane(content))
}

/// A scroll column whose offset the page keeps and moves (`handle.scroll_to_item`,
/// `handle.set_offset`).
pub fn scroll_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    div()
        .id(id.into())
        .size_full()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(handle)
        .child(lane(content))
        .vertical_scrollbar(handle)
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

/// The content, one bar's lane narrower than the column.
fn lane(content: impl IntoElement) -> impl IntoElement {
    div().w_full().pr(SCROLL_BAR_WIDTH).child(content)
}

/// A strip that scrolls sideways (a wide table in a reader).
pub fn sideways(id: impl Into<ElementId>, content: impl IntoElement) -> impl IntoElement {
    div()
        .id(id.into())
        .w_full()
        .overflow_x_scrollbar()
        .child(content)
}
