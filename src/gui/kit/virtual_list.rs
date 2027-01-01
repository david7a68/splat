use super::scroll::EDGE_ROOM;
use crate::gui::kit::results::{self, Roomy};
use crate::gui::kit::scroll::{Bar, barred};
use crate::gui::kit::v_flex;
use crate::gui::theme::SCROLL_BAR_WIDTH;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, Context, ElementId, InteractiveElement, IntoElement, ListState,
    ParentElement, Pixels, ScrollHandle, Styled, UniformListScrollHandle, Window, div, px,
    uniform_list,
};
use std::{cell::Cell, ops::Range, rc::Rc};

pub fn visible_rows<V: 'static, R: 'static>(
    cx: &Context<V>,
    row: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> Option<R> + 'static,
) -> impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static {
    cx.processor(move |view, range: Range<usize>, window, cx| {
        range.filter_map(|at| row(view, at, window, cx)).collect()
    })
}

pub fn uniform_column<R: IntoElement + 'static>(
    id: impl Into<ElementId>,
    handle: &UniformListScrollHandle,
    count: usize,
    rows: impl Fn(Range<usize>, &mut Window, &mut App) -> Vec<R> + 'static,
) -> impl IntoElement {
    let id = id.into();
    let base = handle.0.borrow().base_handle.clone();
    let (before, after) = super::scroll::takes_asks(&base, gpui::Axis::Vertical);
    let bar = Bar::new(handle);
    let (scrolled, list) = (base.clone(), uniform_list(id.clone(), count, rows));
    let (asked, key) = (handle.clone(), (id.clone(), "count"));
    let list = list.track_scroll(handle);
    let list = list.size_full().pl(EDGE_ROOM).pr(SCROLL_BAR_WIDTH);
    let list = Roomy {
        id: id.clone(),
        scrolled: move || results::scrolled(&scrolled),
        bar: bar.state.clone(),
        list: move |room| list.pb(room).into_any_element(),
    };
    div()
        .id(column_id(&id))
        .size_full()
        .min_h_0()
        .child(super::on_prepaint(move |bounds, window, cx| {
            let last = window.use_keyed_state(key.clone(), cx, |_, _| Rc::new(Cell::new(count)));
            let last = last.read(cx).replace(count);
            if !results::pressed_over_page(window, cx) {
                stay_under_pointer(&asked, last, bounds, window);
            }
        }))
        .child(before)
        .child(ring_room(list))
        .child(after)
        .map(|frame| barred(frame, &id, &bar, gpui::Axis::Vertical))
}

/// The list gives [`EDGE_ROOM`] back as padding.
fn ring_room(list: impl IntoElement) -> impl IntoElement {
    let room = div().absolute().inset_0().left(-EDGE_ROOM);
    div().relative().size_full().child(room.child(list))
}

/// A press chooses the row under the pointer, and the next press can be for the same row. So the
/// row stays there, also when the column or the bar of a result covers a part of it. In a list that
/// moved or got another height the row comes into view.
/// `count`: the rows of the last layout.
fn stay_under_pointer(
    list: &UniformListScrollHandle,
    count: usize,
    now: Bounds<Pixels>,
    window: &Window,
) {
    let mut list = list.0.borrow_mut();
    let asked = list.deferred_scroll_to_item.zip(list.last_item_size);
    let Some((asked, size)) = asked.filter(|_| count > 0 && !window.last_input_was_keyboard())
    else {
        return;
    };
    let (view, offset) = (list.base_handle.bounds(), list.base_handle.offset());
    let same = |was: Pixels, now: Pixels| (was - now).abs() < px(1.);
    if !same(view.top(), now.top()) || !same(view.bottom(), now.bottom()) {
        return;
    }
    let row = size.contents.height / count as f32;
    let top = row * asked.item_index as f32;
    let pointer = window.mouse_position();
    let at = pointer.y - view.top() - offset.y;
    if view.contains(&pointer) && (top..top + row).contains(&at) {
        list.deferred_scroll_to_item = None;
    }
}

/// Bring a row into view. GPUI counts unmeasured rows as zero pixels, even
/// above a measured row. To put a row at the bottom it needs known heights
/// for one screen above it, or back to the first row in view.
pub fn reveal(list: &ListState, row: usize) {
    let top = list.logical_scroll_top().item_ix;
    let view = list.viewport_bounds();
    let measured = list.bounds_for_item(row).filter(|target| {
        // GPUI can report the end only when it knows all the heights.
        if list.is_scrolled_to_end().is_some() {
            return true;
        }
        let first = target.bottom() - view.size.height;
        for before in (top..row).rev() {
            let Some(line) = list.bounds_for_item(before) else {
                return false;
            };
            if line.top() < first {
                break;
            }
        }
        true
    });
    match measured {
        Some(bounds) if bounds.top() >= view.top() && bounds.bottom() <= view.bottom() => {}
        None if row > top => list.scroll_to(gpui::ListOffset {
            item_ix: row,
            offset_in_item: Pixels::ZERO,
        }),
        _ => list.scroll_to_reveal_item(row),
    }
}

pub fn measured_column(
    id: impl Into<ElementId>,
    state: &ListState,
    mut row: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
) -> impl IntoElement {
    let requested = std::rc::Rc::new(std::cell::Cell::new(None));
    let collect = requested.clone();
    let rows = gpui::list(state.clone(), move |at, window, cx| {
        let collect = collect.clone();
        div()
            .relative()
            .w_full()
            .child(row(at, window, cx))
            .child(super::on_prepaint(move |_, window, cx| {
                if let Some(target) = window.take_autoscroll() {
                    let align = super::focus::take_page_ask(target, window, cx)
                        .unwrap_or(super::reveal::Align::Least);
                    collect.set(Some((target, align)));
                }
            }))
            .into_any_element()
    });
    let (measured, bar) = (state.clone(), Bar::new(state).apart());
    let padding = bar.state.clone();
    let (id, scrolled) = (id.into(), state.clone());
    let rows = rows.size_full().pl(EDGE_ROOM).pr(SCROLL_BAR_WIDTH);
    let list = Roomy {
        id: id.clone(),
        scrolled: move || {
            let from = -scrolled.scroll_px_offset_for_scrollbar().y;
            let most = scrolled.max_offset_for_scrollbar().y;
            (scrolled.viewport_bounds(), from, most)
        },
        bar: bar.state.clone(),
        list: move |room| rows.pb(room).into_any_element(),
    };
    div()
        .id(column_id(&id))
        .size_full()
        .min_h_0()
        .child(ring_room(list))
        .child(super::on_prepaint(move |_, window, cx| {
            let Some((target, align)) = requested.take() else {
                return;
            };
            let from = measured.scroll_px_offset_for_scrollbar().y;
            let mut view = measured.viewport_bounds();
            view.size.height = (view.size.height - results::over(view, window, cx)).max(px(0.));
            // GPUI's scrollbar counts the rows only. The list can also scroll
            // into the bottom padding that Roomy left for the result.
            let most = measured.max_offset_for_scrollbar().y + padding.empty.get();
            let to = super::reveal::offset_for(target, view, from, most, align);
            if from != to {
                measured.scroll_by(from - to);
                super::refresh_next_frame(window);
            }
        }))
        .map(|frame| barred(frame, &id, &bar, gpui::Axis::Vertical))
}

pub fn placed_rows(
    spans: &[(f32, f32)],
    handle: &ScrollHandle,
    view: f32,
    mut row: impl FnMut(usize) -> AnyElement,
) -> AnyElement {
    let shown = f32::from(handle.bounds().size.height).max(view);
    let end = spans.last().map_or(0.0, |last| last.1);
    // Fewer rows can leave the handle below their end until the next layout.
    let top = f32::from(-handle.offset().y).min(end - shown).max(0.0);
    let range = in_view(spans, top, top + shown);
    // The row on each side is there for the Tab key.
    let range = range.start.saturating_sub(1)..spans.len().min(range.end + 1);
    let above = spans.get(range.start).map_or(0.0, |first| first.0);
    let below = end - range.end.checked_sub(1).map_or(0.0, |last| spans[last].1);
    v_flex()
        .w_full()
        .child(div().flex_none().h(px(above)))
        .children(range.map(&mut row))
        .child(div().flex_none().h(px(below)))
        .into_any_element()
}

fn in_view(spans: &[(f32, f32)], from: f32, to: f32) -> Range<usize> {
    let first = spans.partition_point(|(_, bottom)| *bottom <= from);
    let last = spans.partition_point(|(top, _)| *top < to);
    first..last.max(first)
}

fn column_id(id: &ElementId) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.clone()), "column".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_measured_list_shares_only_its_unmeasured_rows() {
        use super::*;
        use crate::fixtures::Seed;
        use crate::gui::harness::Shell;
        use gpui::{ListAlignment, ListOffset, UNMEASURED_LIST_ITEMS};

        let top = |item_ix, offset| ListOffset {
            item_ix,
            offset_in_item: px(offset),
        };
        let state = ListState::new(0, ListAlignment::Top, px(0.));
        let splices = [1, 12, 13, 255, 256, 257, 20_000].map(|count| {
            let before = UNMEASURED_LIST_ITEMS.get();
            state.splice(0..state.item_count(), count);
            assert_eq!(state.item_count(), count);
            UNMEASURED_LIST_ITEMS.get() - before
        });
        let mut shell = Shell::new("measured-heights", Seed::Empty);
        let width = Rc::new(Cell::new(px(360.)));
        let (list, shown) = (state.clone(), width.clone());
        shell.show_preview(Rc::new(move |_, _, _| {
            let rows = measured_column("rows", &list, |at, _, _| {
                let height = if at == 0 { 43. } else { 32. };
                div().h(px(height)).into_any_element()
            });
            div()
                .w(shown.get())
                .h(px(320.))
                .child(rows)
                .into_any_element()
        }));
        shell.settle();
        let first = state.bounds_for_item(0).unwrap();
        assert_eq!(first.size.height, px(43.));
        assert!(state.bounds_for_item(10_000).is_none());
        state.scroll_to(top(10_000, 5.));
        shell.settle();
        assert_eq!(state.bounds_for_item(10_000).unwrap().size.height, px(32.));
        state.splice(1..4, 17);
        assert_eq!(state.logical_scroll_top(), top(10_014, 5.));
        assert_eq!(state.bounds_for_item(10_014).unwrap().size.height, px(32.));
        state.splice(10_011..10_016, 0);
        assert_eq!(state.logical_scroll_top(), top(10_011, 0.));
        state.scroll_to(top(0, 0.));
        assert_eq!(state.bounds_for_item(0), Some(first));

        let resize = |shell: &mut Shell, to| {
            let old = state.viewport_bounds().size.width;
            width.set(px(to));
            shell.update_and_notify(|_| {});
            shell.settle();
            assert_ne!(state.viewport_bounds().size.width, old);
        };
        let before = UNMEASURED_LIST_ITEMS.get();
        resize(&mut shell, 420.);
        let resized = UNMEASURED_LIST_ITEMS.get() - before;
        assert_eq!(state.bounds_for_item(0).unwrap().size.height, px(43.));
        state.reset_with_uniform_height(1_000, px(32.));
        assert_eq!(state.logical_scroll_top(), top(0, 0.));
        assert_eq!(
            state.max_offset_for_scrollbar().y + state.viewport_bounds().size.height,
            px(32_000.)
        );
        let focus = shell.inspect(|cx| cx.focus_handle());
        let weak = focus.downgrade();
        state.splice_focusable(3..7, [Some(focus), None]);
        assert_eq!(state.item_count(), 998);
        assert_eq!(
            state.max_offset_for_scrollbar().y + state.viewport_bounds().size.height,
            px(996. * 32.)
        );
        state.splice(0..0, 300);
        resize(&mut shell, 360.);
        assert!(
            weak.upgrade().is_some(),
            "the off-screen row keeps its handle"
        );
        state.splice(303..304, 0);
        assert!(weak.upgrade().is_none(), "removing the row releases it");
        assert!(
            splices
                .into_iter()
                .chain([resized])
                .all(|n| (1..=16).contains(&n)),
            "individual unmeasured rows for each splice {splices:?} and on resize {resized}",
        );
    }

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
