use super::{addition, keep_clear, keep_messages_clear, keep_tools_clear, report};
use crate::design::ResultOrder;
use crate::gui::SplatRoot;
use crate::gui::kit::{Button, Message};
use crate::gui::theme::S;
use gpui::{App, IntoElement, Pixels, Window, div, point, prelude::*, px};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

#[test]
fn each_failed_redo_names_and_copies_its_own_text() {
    use crate::design::acts::RedoPreview;
    use crate::fixtures::Seed;
    use crate::gui::{harness::Shell, kit};

    let mut shell = Shell::new("redo-copy-names", Seed::Campaign);
    let cards = ["Watch the ford.", "Guard the gate."].map(|text| (ResultOrder::issue(), text));
    shell.show_preview(Rc::new(move |_, _, cx| {
        for (order, text) in cards {
            let row = || {
                kit::acts::redo_copy(
                    order,
                    "Added text card.",
                    text.into(),
                    RedoPreview::Excerpt,
                )
            };
            report(cx, order, row, true);
        }
        div().into_any_element()
    }));
    shell.settle();
    shell.click("Recent actions");
    for (_, text) in cards {
        let name = format!("Copy text · Redo failed · Added text card. {text}");
        shell.expect_target(&name, "the button identifies its card without the row");
        shell.click(&name);
        shell.expect_clipboard(text, "the card named by this button");
    }
}

#[derive(Clone, Copy)]
enum Under {
    Empty,
    Tile(Pixels),
    Tools(Pixels),
    Message(Pixels),
}

#[test]
fn the_bar_stands_still_until_a_message_comes_under_it() {
    use crate::fixtures::Seed;
    use crate::gui::harness::{Shell, pointer};
    use crate::gui::kit;
    let under = Rc::new(Cell::new(Under::Empty));
    let tools_top = Rc::new(Cell::new(None));
    let placed = tools_top.clone();
    // Each act, and whether it has an Undo.
    let acts = Rc::new(RefCell::new(Vec::<(ResultOrder, bool)>::new()));
    let (now, done) = (under.clone(), acts.clone());
    let mut shell = Shell::new("result-bar-stands", Seed::Empty);
    shell.show_preview(Rc::new(move |_, window, cx| {
        for (order, undo) in done.borrow().iter().copied() {
            let done = done.clone();
            addition(window, cx, order, || {
                let message = Message::new(crate::design::Tone::Info, "Done.");
                let undone = move |window: &mut Window, cx: &mut App| {
                    done.borrow_mut().retain(|(other, _)| *other != order);
                    window.blur(cx);
                };
                match undo {
                    true => message.action(kit::undo_button(Button::quiet("undo", "Undo"), undone)),
                    false => message,
                }
            });
        }
        let done = done.clone();
        let act = Button::quiet("act", "Act").on_click(move |_, window, _| {
            done.borrow_mut().push((ResultOrder::issue(), false));
            window.refresh();
        });
        let thing = |top: Pixels| div().absolute().left_0().top(top).w_full().h(px(40.));
        let row = match now.get() {
            Under::Empty => None,
            Under::Tile(top) => Some(thing(top).child(keep_clear())),
            Under::Tools(top) => {
                let placed = placed.clone();
                Some(thing(top).child(keep_tools_clear()).child(kit::on_prepaint(
                    move |row, _, _| placed.set(Some(row.top())),
                )))
            }
            Under::Message(top) => Some(thing(top).child(keep_messages_clear())),
        };
        div()
            .relative()
            .size_full()
            .child(act)
            .children(row)
            .into_any_element()
    }));
    let put = |shell: &mut Shell, now| {
        under.set(now);
        shell.update_and_notify(|_| {});
        shell.settle();
    };
    let top = shell.expect_unclipped("Act").top();
    // The wheel turns where the pointer pressed, and moves the foot of a tile past under the bar.
    let page = shell.expect_unclipped("Act").center();
    shell.click("Act");
    let bar = shell.expect_unclipped("Window results");
    let step = gpui::ScrollDelta::Pixels(point(px(0.), px(-20.)));
    for up in [30., 0., -30.] {
        shell.scroll(page, step, Default::default());
        put(&mut shell, Under::Tile(bar.top() - top + px(up)));
        assert_eq!(shell.expect_unclipped("Window results"), bar, "{up}");
    }
    // A key can bring a control under it, so then it goes above the tile.
    put(&mut shell, Under::Tile(bar.top() - top));
    shell.press("f15");
    put(&mut shell, Under::Tile(bar.top() - top));
    let above = shell.expect_unclipped("Window results");
    assert!(above.bottom() <= bar.top(), "{above:?} over {bar:?}");
    put(&mut shell, Under::Empty);
    // The pointer rests on the bar. A message comes close below it, or under it after the Undo
    // of an older result: the bar closes, and does not go away from the pointer.
    for older in [false, true] {
        if older {
            acts.borrow_mut().push((ResultOrder::issue(), true));
        }
        shell.click("Act");
        shell.expect_unclipped("Window results");
        if older {
            shell.click("id:older-results");
            shell.click("id:undo");
            assert!(acts.borrow().iter().all(|(_, undo)| !undo), "the Undo");
        }
        let bar = shell.expect_unclipped("Window results");
        shell.pointer_batch(vec![pointer::hover(bar.center())]);
        let below = if older { px(-10.) } else { px(4.) };
        let message = Under::Message(bar.bottom() - top + below);
        put(&mut shell, message);
        if older {
            shell.expect_no_target("Window results", "a message after the Undo");
        } else {
            shell.expect_no_target("Window results", "a message in its gap");
        }
        put(&mut shell, Under::Empty);
    }
    // An Undo by key takes the keyboard away, and the next older result still comes.
    acts.borrow_mut().push((ResultOrder::issue(), true));
    shell.update_and_notify(|_| {});
    let at = shell.expect_unclipped("id:undo");
    let reached = (0..40).any(|_| {
        shell.press("tab");
        kit::probe::focused().is_some_and(|(focus, _)| focus == at)
    });
    assert!(reached, "Tab reaches the Undo");
    shell.press("enter");
    assert!(
        acts.borrow().iter().all(|(_, undo)| !undo),
        "the Undo by key"
    );
    let bar = shell.expect_unclipped("Window results");

    // After a wheel turn, a fixed tool row can still rise with its footer.
    shell.scroll(page, step, Default::default());
    let tools = bar.bottom() - S;
    put(&mut shell, Under::Tools(tools - top));
    let clear = shell.expect_unclipped("Window results");
    assert_eq!(
        clear.bottom() + S,
        tools_top.get().unwrap(),
        "leave the fixed row clear"
    );
    shell.pointer_batch(vec![pointer::hover(clear.center())]);
    put(&mut shell, Under::Tile(clear.top() - top));
    assert_eq!(shell.expect_unclipped("Window results"), clear);
}

#[test]
fn a_picker_needs_no_scroll_room_for_a_result_behind_it() {
    use crate::fixtures::Seed;
    use crate::gui::{harness, kit};
    use splat_content::matching::choices::ChoiceList;
    use std::sync::LazyLock;

    static CHOICES: LazyLock<ChoiceList<String>> = LazyLock::new(|| {
        ChoiceList::new((0..100).map(|n| (format!("key-{n}"), format!("Ford {n:02}"), None)))
    });
    let views = harness::layouts("picker-over-result", Seed::Empty, |shell| {
        let order = ResultOrder::issue();
        shell.show_preview(Rc::new(move |_, window, cx| {
            addition(window, cx, order, || {
                Message::new(crate::design::Tone::Info, "Added a journey.")
            });
            let source = kit::picker::Indexed::new(|_: &SplatRoot| Some(((), &*CHOICES)));
            let picker = kit::Picker::new("ford", "Ford", source, cx)
                .placeholder("Choose a ford")
                .stacked_rows(crate::gui::theme::FORM_WIDTH);
            div().size_full().child(picker).into_any_element()
        }));
        shell.settle();
        let bar = shell.expect_unclipped("Window results");
        shell.click("id:ford");
        shell.expect_focus("Find in Ford");
        let list = shell.expect_unclipped("Ford choices");
        assert!(list.intersects(&bar), "{list:?} must cross {bar:?}");
        shell.capture_layout("picker-over-result");
        shell.fixture_text("Ford 99");
        shell.settle();
        shell.capture_layout("picker-one-match");
        shell.expect_unclipped("Ford 99");
        shell.press("escape");
        shell.turn_wheel(list.center(), -5000.);
        shell.settle();
        let last = shell.expect_unclipped("Ford 99");
        assert!(last.bottom() >= list.bottom() - S, "{last:?} in {list:?}");
        shell.press("escape");
        shell.expect_unclipped("Window results");
        list.size.height
    });
    assert!(views.minimum < views.compact && views.compact < views.desktop);
    assert!(views.desktop < views.tall && views.tall == views.full_4k);
}

/// The DM presses a row or a button, and the list shows the row that the act asks for.
#[test]
fn a_row_that_the_dm_did_not_press_comes_into_view() {
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use crate::gui::kit;
    const ROW: f32 = 30.;
    let handle = gpui::UniformListScrollHandle::new();
    let height = Rc::new(Cell::new(px(780.)));
    let asks = Rc::new(Cell::new(None::<usize>));
    let undo = Rc::new(Cell::new(None::<ResultOrder>));
    let (list, high, ask, act) = (handle.clone(), height.clone(), asks.clone(), undo.clone());
    let mut shell = Shell::new("list-row-asked", Seed::Empty);
    shell.show_preview(Rc::new(move |_, window, cx| {
        let older = ResultOrder::default();
        for order in act.get().into_iter().chain([older]) {
            let (ask, act, list) = (ask.clone(), act.clone(), list.clone());
            addition(window, cx, order, || {
                let message = Message::new(crate::design::Tone::Info, "Done.");
                let press = move |_: &mut Window, _: &mut App| {
                    act.set(None);
                    let row = ask.get().expect("the row");
                    list.scroll_to_item(row, gpui::ScrollStrategy::Nearest);
                };
                let button = Button::quiet("undo", "Undo");
                message.action(kit::undo_button(button, press))
            });
        }
        let (rows, high_now) = (list.clone(), high.clone());
        let rows = move |range: Range<usize>, _: &mut Window, _: &mut App| {
            let row = |at: usize| {
                let (rows, high) = (rows.clone(), high_now.clone());
                let press = move |_: &gpui::ClickEvent, window: &mut Window, _: &mut App| {
                    high.set(px(400.));
                    rows.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
                    window.refresh();
                };
                let row = Button::quiet(("row", at), format!("Row {at}")).on_click(press);
                div().h(px(ROW)).child(row)
            };
            range.map(row).collect()
        };
        let list = kit::virtual_list::uniform_column("rows", &list, 100, rows);
        div().h(high.get()).child(list).into_any_element()
    }));
    let row_of = |at: Pixels| {
        let offset = handle.0.borrow().base_handle.offset().y;
        let top = handle.0.borrow().base_handle.bounds().top();
        (f32::from(at - top - offset) / ROW) as usize
    };
    // The row behind the Undo comes clear of the older result that takes its place.
    undo.set(Some(ResultOrder::issue()));
    shell.update_and_notify(|_| {});
    let button = shell.expect_unclipped("id:undo").center();
    let row = row_of(button.y);
    asks.set(Some(row));
    shell.click_at(button);
    assert_eq!(undo.get(), None, "the Undo");
    let bar = shell.expect_unclipped("Window results");
    let shown = shell.expect_unclipped(&format!("Row {row}"));
    assert!(shown.bottom() <= bar.top(), "{shown:?} behind {bar:?}");
    // The press makes the list lower than the row.
    shell.wait(Duration::from_secs(9));
    shell.pointer_batch(vec![crate::gui::harness::pointer::hover(point(
        px(700.),
        px(20.),
    ))]);
    shell.wait(Duration::from_secs(9));
    let row = format!("Row {}", row_of(px(600.)));
    shell.click(&row);
    assert_eq!(height.get(), px(400.), "the press");
    shell.expect_unclipped(&row);
}
