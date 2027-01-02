use super::{ScrollColumn, scroll_column};
use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::theme::SCROLL_BAR_WIDTH;
use gpui::{
    IntoElement, ParentElement, Pixels, ScrollHandle, Styled, div, prelude::FluentBuilder, px,
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Column,
    Writing,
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
    use super::super::{Message, Tone, probe::layout, results, virtual_list};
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
            Kind::Column
            | Kind::Writing
            | Kind::Fit
            | Kind::Results
            | Kind::InDialog
            | Kind::Behind => {
                let column = if kind == Kind::Writing {
                    scroll_column("foot", div().h(words + FOOT)).writing_room(|| FOOT)
                } else {
                    scroll_column("foot", div().h(words)).foot(FOOT)
                };
                let column = column.tracked(&handle).reading().ruled(true);
                let column = column.when(kind == Kind::Results, ScrollColumn::results);
                let column = column.when(kind == Kind::Fit, ScrollColumn::fit);
                column.into_any_element()
            }
            Kind::Uniform => {
                let rows = move |range: std::ops::Range<usize>, _: &mut _, _: &mut _| {
                    range.map(|_| row()).collect()
                };
                virtual_list::uniform_column("uniform", &uniform, count, rows).into_any_element()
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
    for kind in [Kind::Column, Kind::Writing, Kind::Fit] {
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
    // At the end of the note the whole foot is visible. The bar leads back to the
    // rows above. While words still extend below the view, count both ends once.
    for (words, above, shows, warns) in [
        (202., 0., false, false),
        (202., 2., false, false),
        (202., 18., true, false),
        (202., 16., true, true),
        (200., 3., true, true),
        (216., 8., true, true),
        (216., 0., true, true),
    ] {
        handles.0.set_offset(gpui::point(px(0.), px(-above)));
        let (bar, _) = look(&mut shell, Kind::Writing, words, 200., false);
        let said = format!("{words} px with {above} px above the view");
        assert_eq!(-handles.0.offset().y, px(above), "{said}");
        assert_eq!(bar, shows, "{said}");
        assert_eq!(shell.has_target("Reading area"), shows, "Tab: {said}");
        layout::begin();
        shell.update_and_notify(|_| {});
        let found = layout::faults("note", &layout::take(false), "");
        let expected = if warns {
            vec!["new: note bar foot"]
        } else {
            vec![]
        };
        assert_eq!(found, expected, "{said}");
    }
    // The room for a result is empty space too.
    for kind in [Kind::Column, Kind::Writing, Kind::Uniform, Kind::Measured] {
        for (words, shows) in [(740., false), (760., false), (780., true)] {
            for result in [false, true] {
                let (bar, _) = look(&mut shell, kind, words, 760., result);
                assert_eq!(bar, shows, "{words} px in {kind:?}, a result: {result}");
                if matches!(kind, Kind::Column | Kind::Writing) {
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
    for kind in [Kind::Column, Kind::Writing, Kind::Uniform, Kind::Measured] {
        look(&mut shell, kind, 740., 760., true);
        for (down, shows) in [(true, true), (false, false)] {
            let by = if down { px(-500.) } else { px(500.) };
            let by = gpui::ScrollDelta::Pixels(gpui::point(px(0.), by));
            let at = shell.expect_bounds(PLACE, "the column").origin;
            let at = at + gpui::point(px(200.), px(100.));
            shell.scroll(at, by, gpui::Modifiers::default());
            let (bar, _) = look(&mut shell, kind, 740., 760., false);
            assert_eq!(bar, shows, "{kind:?} scrolled down: {down}");
            if matches!(kind, Kind::Column | Kind::Writing) {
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
