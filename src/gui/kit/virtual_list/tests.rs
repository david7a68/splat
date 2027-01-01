#[test]
fn a_measured_list_shares_only_its_unmeasured_rows() {
    use super::measured_column;
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use gpui::{
        IntoElement, ListAlignment, ListOffset, ListState, ParentElement, Styled,
        UNMEASURED_LIST_ITEMS, div, px,
    };
    use std::{cell::Cell, rc::Rc};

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
