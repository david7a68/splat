//! Long lists that build only the rows in view (`design::BlockRegion`), in a
//! column that keeps its scroll bar's lane as `scroll_column` does. Two forms, one per row shape:
//!
//! - `uniform_column`: every row has one height (Library's entries, Timeline's events). GPUI's
//!   `uniform_list`; keep its `UniformListScrollHandle` in the page's GPUI state to move the list
//!   from code (`handle.scroll_to_item(row, ScrollStrategy::Nearest)`).
//! - `measured_column`: rows of their own heights (World's headings and two-line notes). GPUI's
//!   `list`; keep its `ListState` in the page's GPUI state, and `splice` it when the rows change
//!   (it measures each row once, as it comes into view). A row out of view is not made, so its
//!   controls are not Tab stops: Tab and Shift+Tab carry the list on to them (`carry`).
//! - `placed_rows`: rows whose heights the page has already worked out (the Run roster, which
//!   fits every row to its room before it draws). The content of a `scroll_column_with`: the
//!   page keeps its `ScrollHandle` and the rows' places, so it scrolls to a row and says what is
//!   out of view from them, as for a list that builds every row.
use crate::gui::theme::SCROLL_BAR_WIDTH;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, KeyContext, ListState,
    ParentElement, ScrollHandle, SharedString, Styled, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use gpui_component::scroll::ScrollableElement;
use std::ops::Range;

/// `count` rows of one height, each made by `rows` for the rows in view (`cx.processor(|root,
/// range, window, cx| …)` reads the page's state). The list's element id is `id`.
pub fn uniform_column<R: IntoElement + 'static>(
    id: impl Into<ElementId>,
    handle: &UniformListScrollHandle,
    count: usize,
    rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
) -> impl IntoElement {
    let id = id.into();
    div()
        .id(column_id(&id))
        .size_full()
        .min_h_0()
        .child(
            uniform_list(id, count, rows)
                .track_scroll(handle)
                .size_full()
                .pr(SCROLL_BAR_WIDTH),
        )
        .vertical_scrollbar(handle)
}

gpui::actions!(measured_column, [NextStop, LastStop]);

/// The key context of a measured column, with the column's id as its `column` value.
const CARRY: &str = "MeasuredColumn";

/// Tab and Shift+Tab in a measured column (`carry`). A column is deeper than the window's root,
/// so these win over the root's own Tab.
pub fn bindings() -> [gpui::KeyBinding; 2] {
    [
        gpui::KeyBinding::new("tab", NextStop, Some(CARRY)),
        gpui::KeyBinding::new("shift-tab", LastStop, Some(CARRY)),
    ]
}

/// The rows of `state` (its item count), each made by `row` when it comes into view, at its own
/// height. A frame makes and lays out only the rows in view, once each: the column takes its
/// parent's height (`ListSizingBehavior::Auto`), so GPUI does not lay the rows out a second time
/// to learn a height of its own. Tab and Shift+Tab reach the rows out of view (`carry`).
pub fn measured_column(
    id: impl Into<ElementId>,
    state: &ListState,
    row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> impl IntoElement {
    let id = column_id(&id.into());
    carries(&id, state, measured(id.clone(), state, row)).vertical_scrollbar(state)
}

/// `measured_column` for a key list (`kit::key_list`), whose rows the arrows walk: Tab leaves the
/// list, so the column does not carry it on (a fold heading in it would scroll the list away).
pub(super) fn measured_rows(
    id: impl Into<ElementId>,
    state: &ListState,
    row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> impl IntoElement {
    measured(column_id(&id.into()), state, row).vertical_scrollbar(state)
}

/// The column `id` of the rows of `state` (`measured_column`), before its scroll bar.
fn measured(
    id: ElementId,
    state: &ListState,
    row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> gpui::Stateful<gpui::Div> {
    div().id(id).size_full().min_h_0().child(
        gpui::list(state.clone(), row)
            .with_sizing_behavior(gpui::ListSizingBehavior::Auto)
            .size_full()
            .pr(SCROLL_BAR_WIDTH),
    )
}

/// `column` (the column `id` of `state`'s rows) with its own Tab and Shift+Tab (`carry`).
fn carries(
    id: &ElementId,
    state: &ListState,
    column: gpui::Stateful<gpui::Div>,
) -> gpui::Stateful<gpui::Div> {
    let name = SharedString::from(id.to_string());
    let mut context = KeyContext::default();
    context.add(CARRY);
    context.set("column", name.clone());
    let on = |forward: bool| {
        let (state, name) = (state.clone(), name.clone());
        move |window: &mut Window, cx: &mut App| {
            // A trap (a dialog, a menu) keeps the keyboard by the root's own Tab.
            if gpui_base::active_focus_trap(window, cx).is_some() {
                cx.propagate();
                return;
            }
            carry(&state, &name, forward, 0, window, cx);
        }
    };
    let (next, last) = (on(true), on(false));
    column
        .key_context(context)
        .on_action(move |_: &NextStop, window, cx| next(window, cx))
        .on_action(move |_: &LastStop, window, cx| last(window, cx))
}

/// The rows of a `scroll_column_with` on `handle` whose tops and bottoms are `spans` (in order,
/// from 0): only those within one view's height of the view are made, by `row` with their place
/// in `spans`; the rest are blank space of their heights, so the column keeps its whole height
/// and every row its place. `view` is the column's height until it has been laid out once.
pub fn placed_rows(
    spans: &[(f32, f32)],
    handle: &ScrollHandle,
    view: f32,
    mut row: impl FnMut(usize) -> AnyElement,
) -> AnyElement {
    let shown = f32::from(handle.bounds().size.height);
    let shown = if shown > 1.0 { shown } else { view };
    let top = -f32::from(handle.offset().y);
    let range = in_view(spans, top - shown, top + 2.0 * shown);
    let above = range.clone().next().map_or(0.0, |first| spans[first].0);
    let end = spans.last().map_or(0.0, |last| last.1);
    let below = range
        .clone()
        .last()
        .map_or(end - above, |last| end - spans[last].1);
    div()
        .flex()
        .flex_col()
        .w_full()
        .child(div().flex_none().h(px(above)))
        .children(range.map(&mut row))
        .child(div().flex_none().h(px(below)))
        .into_any_element()
}

/// The rows of `spans` that reach into `from..to`.
fn in_view(spans: &[(f32, f32)], from: f32, to: f32) -> Range<usize> {
    let first = spans.partition_point(|(_, bottom)| *bottom <= from);
    let last = spans.partition_point(|(top, _)| *top < to);
    first..last.max(first)
}

/// The most half views that one Tab carries a column on: past them, the keyboard leaves it.
const MOST_STEPS: usize = 8;

/// Tab (`forward`) or Shift+Tab from a control in the measured column `column`: the next or the
/// last Tab stop, as anywhere. When that stop is out of the column while rows are left past the
/// view on that side, the keyboard stays, the list moves half a view that way, and once the
/// frame after it has made those rows (two frames on: a next-frame call runs before its frame
/// is drawn), the keyboard moves again from where it was. A stop in the column ends the walk, as
/// does the column's end or `MOST_STEPS`.
fn carry(
    state: &ListState,
    column: &SharedString,
    forward: bool,
    steps: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let was = window.focused(cx);
    if forward {
        window.focus_next(cx);
    } else {
        window.focus_prev(cx);
    }
    let inside = window
        .context_stack()
        .iter()
        .any(|context| context.get("column") == Some(column));
    if inside || steps >= MOST_STEPS || !rows_past_view(state, forward) {
        return;
    }
    let Some(was) = was else {
        return;
    };
    window.focus(&was, cx);
    let half = state.viewport_bounds().size.height / 2.0;
    state.scroll_by(if forward { half } else { -half });
    window.refresh();
    let (state, column) = (state.clone(), column.clone());
    window.on_next_frame(move |window, _| {
        window.refresh();
        window.on_next_frame(move |window, cx| {
            if window.focused(cx).as_ref() == Some(&was) {
                carry(&state, &column, forward, steps + 1, window, cx);
            }
        });
    });
}

/// Whether rows of `state` are left past the view, below it (`forward`) or above it. A row not
/// measured yet has not been in view.
fn rows_past_view(state: &ListState, forward: bool) -> bool {
    if forward {
        let Some(last) = state.item_count().checked_sub(1) else {
            return false;
        };
        state
            .bounds_for_item(last)
            .is_none_or(|bounds| bounds.bottom() > state.viewport_bounds().bottom() + px(0.5))
    } else {
        let top = state.logical_scroll_top();
        top.item_ix > 0 || top.offset_in_item > px(0.0)
    }
}

/// The column's own id, under the list's.
fn column_id(id: &ElementId) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), "column".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_rows_that_reach_into_the_range_are_in_view() {
        let spans: Vec<(f32, f32)> = (0..100)
            .map(|at| (at as f32 * 10.0, at as f32 * 10.0 + 10.0))
            .collect();
        assert_eq!(super::in_view(&spans, -50.0, 25.0), 0..3);
        assert_eq!(super::in_view(&spans, 100.0, 130.0), 10..13);
        assert_eq!(super::in_view(&spans, 995.0, 2000.0), 99..100);
        assert_eq!(super::in_view(&spans, 2000.0, 3000.0), 100..100);
        assert_eq!(super::in_view(&[], 0.0, 10.0), 0..0);
    }
}
