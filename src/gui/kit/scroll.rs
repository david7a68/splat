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
        id: id.into(),
        content: content.into_any_element(),
    }
}

/// The column `scroll_column` makes.
#[derive(IntoElement)]
pub struct ScrollColumn {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for ScrollColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "offset".into());
        let handle = window
            .use_keyed_state(key, cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        scroll_column_with(self.id, &handle, self.content).into_any_element()
    }
}

/// A scroll column whose offset the page keeps and moves (`handle.scroll_to_item`,
/// `handle.set_offset`).
///
/// The bar is on a frame around the scroll, not on the scroll: GPUI moves every child of a scroll
/// by its offset, so a bar inside it would move up with the words and leave the view.
///
/// It is the one place that keeps a control with the keyboard in view: a control that gains the
/// keyboard by a key asks for it (`kit::reveal::on_focus`), and the column scrolls the least that
/// shows it whole (`keep_focus_in_view`). It takes only its own content's ask.
pub fn scroll_column_with(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    let id = id.into();
    let (before, after) = keep_focus_in_view(handle);
    div()
        .id(ElementId::NamedChild(
            std::sync::Arc::new(id.clone()),
            "frame".into(),
        ))
        .relative()
        .size_full()
        .min_h_0()
        .child(before)
        // Its view, less the bar's lane, is the room of the layers its content opens.
        .child(super::layer::room_start(SCROLL_BAR_WIDTH))
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(lane(content)),
        )
        .child(super::layer::room_end())
        .child(after)
        .vertical_scrollbar(handle)
}

/// The two halves of a column's part in keeping the control with the keyboard in view: the
/// first goes before the scroll in its frame and the second after it. An ask made before the
/// scroll (a control outside it) is kept aside while the scroll lays out its content and given
/// back after, so the column takes only an ask that its own content made (`kit::reveal::on_focus`,
/// or a text field as it takes the keyboard): by a key, it scrolls the least that shows it whole.
fn keep_focus_in_view(handle: &ScrollHandle) -> (impl IntoElement, impl IntoElement) {
    let aside = std::rc::Rc::new(std::cell::Cell::new(None));
    let before = {
        let aside = aside.clone();
        canvas(
            move |_, window: &mut Window, _| aside.set(window.take_autoscroll()),
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    };
    let handle = handle.clone();
    let after = canvas(
        move |_, window: &mut Window, _| {
            let target = window.take_autoscroll();
            if let Some(outside) = aside.take() {
                window.request_autoscroll(outside);
            }
            // A press that gives the keyboard moves nothing (a field asks too as it takes it).
            let Some(target) = target.filter(|_| window.last_input_was_keyboard()) else {
                return;
            };
            let view = handle.bounds();
            let offset = handle.offset();
            let y = super::reveal::offset_for(
                target,
                view,
                offset.y,
                handle.max_offset().y,
                super::reveal::Align::Least,
            );
            if y != offset.y {
                handle.set_offset(gpui::point(offset.x, y));
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0();
    (before, after)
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
        // The bar and the mask are on a frame around the strip: inside it they would move with
        // the content (`scroll_column_with`).
        div()
            .id(child("frame"))
            .relative()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .child(
                div()
                    .id(self.id)
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_x_scroll()
                    // A step with no sideways part is the page's: GPUI would else turn it sideways.
                    .restrict_scroll_to_axis()
                    .track_scroll(&handle)
                    .child(div().flex_none().min_w_full().child(self.content)),
            )
            // Takes a sideways step first, so the page never also turns it into a step down.
            .child(ScrollableMask::new(gpui::Axis::Horizontal, &handle))
            .horizontal_scrollbar(&handle)
    }
}
