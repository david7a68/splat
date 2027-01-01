use crate::fixtures::Seed;
use crate::gui::harness::Shell;
use crate::gui::kit::{self, WithTooltip as _};
use crate::gui::theme::{Type, colors};
use gpui::{App, ClickEvent, InteractiveElement as _, IntoElement, ParentElement as _};
use gpui::{Styled as _, Window, div, point, px};
use std::cell::Cell;
use std::rc::Rc;

/// `Label` gives the hint, so no page has to. It takes nothing from the control under it, and
/// tells nothing of a control that the pointer has left.
#[test]
fn cut_words_show_whole_in_one_hint() {
    const WHOLE: &str = "The lantern keeper of the northern harbour";
    let mut shell = Shell::new("cut-words", Seed::Empty);
    let presses = Rc::new(Cell::new(0));
    let count = presses.clone();
    let days = Rc::new(Cell::new(12));
    let left = days.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let press = || {
            let count = count.clone();
            move |_: &ClickEvent, _: &mut Window, _: &mut App| count.set(count.get() + 1)
        };
        let line = || kit::body_text(WHOLE).truncate();
        let place = |id: &'static str, hint: String| div().id(id).with_tooltip(hint);
        let muted = colors().muted;
        let more = |id| kit::IconButton::more(id, id);
        let pair = |id, line: gpui::Div| {
            let line = line.flex_1().min_w_0();
            kit::flex_row().child(line).child(more(id))
        };
        let icon = crate::gui::icons::OK;
        kit::v_flex()
            .relative()
            .child(kit::markdown::select::entry("entry", None))
            .w(px(160.))
            .child(kit::Row::new("row", "row").on_click(press()).child(line()))
            .child({
                let button = kit::Button::secondary("button", WHOLE).fit();
                kit::flex_row().child(button.on_click(press()))
            })
            .child(kit::Dropdown::keyed("menu", "Menu", [(WHOLE, WHOLE)], Some(WHOLE)).one_line())
            .child(kit::nav::NavItem::new("page", icon, WHOLE))
            .child(kit::Checkbox::new("box", WHOLE, false).counted(3, px(160.)))
            .child(kit::status(&kit::Status::new(icon, WHOLE, muted)).truncate())
            .child(kit::Link::new("link", WHOLE).cut())
            .child(kit::text::path_line(Type::Small, muted, WHOLE))
            .child(pair("beside", line()))
            .child(place("has-it", format!("{WHOLE} · 12 days")).child(line()))
            .child(place("adds", format!("{} days", left.get())).child(pair("inside", line())))
            .child(
                kit::flex_row().child(
                    kit::Button::secondary("fits", WHOLE)
                        .fit()
                        .hint("Go to the harbour"),
                ),
            )
            .child(kit::body_text("Short").truncate())
            .child(kit::markdown::select::end())
            .into_any_element()
    }));
    let mut cut = shell.drawn_words();
    cut.retain(|(words, _)| words.contains('…'));
    let whole = || WHOLE.to_owned();
    let hints = [
        whole(),
        whole(),
        whole(),
        whole(),
        format!("{WHOLE} (3)"),
        whole(),
        whole(),
        whole(),
        whole(),
        format!("{WHOLE} · 12 days"),
        format!("{WHOLE}\n12 days"),
        format!("{WHOLE}\nGo to the harbour"),
    ];
    assert_eq!(cut.len(), hints.len(), "{cut:?}");
    let before = shell.texts().len();
    let places: Vec<_> = cut.iter().map(|(_, at)| at.center()).zip(hints).collect();
    let rest = |shell: &mut Shell, at, hint: &str| {
        shell.hint_at(at, hint);
        let new = shell.texts().split_off(before).into_iter();
        let new: Vec<_> = new.map(|(words, _)| words).collect();
        assert_eq!(new, [hint], "one hint, and it is whole");
    };
    // Down and up, so that each place comes after one with a hint of its own.
    for (at, hint) in places.iter().chain(places.iter().rev()) {
        rest(&mut shell, *at, hint);
    }
    let button = shell.expect_unclipped("id:fits");
    let hint = format!("{WHOLE}\nGo to the harbour");
    rest(&mut shell, button.center(), &hint);
    let tip = shell.expect_text(hint.as_str().into());
    assert!(!tip.intersects(&button), "{tip:?} over {button:?}");
    for (name, line) in [("beside", 8), ("inside", 10)] {
        let button = shell.expect_unclipped(&format!("id:{name}")).center();
        for _ in 0..2 {
            shell.hint_at(button, "More");
            rest(&mut shell, places[line].0, &places[line].1);
        }
    }
    // The row under a pointer that stands still changes, and the pointer moves to the same place.
    days.set(30);
    shell.update_and_notify(|_| {});
    rest(&mut shell, places[10].0, &format!("{WHOLE}\n30 days"));
    for (at, _) in &places[..2] {
        shell.click_at(*at);
    }
    assert_eq!(presses.get(), 2, "the row and the button took their press");
    let short = shell.expect_text("Short".into()).center();
    shell.hint_at(short, "");
    assert_eq!(shell.texts().len(), before, "whole words have no hint");
    // A selection that rests on cut words stays free. The hint comes with the next pointer.
    let at = places[8].0;
    shell.hold_and_move(at - point(px(30.), px(0.)), at);
    for held in [true, false] {
        if !held {
            shell.release(at);
        }
        shell.wait(std::time::Duration::from_millis(600));
        assert_eq!(shell.texts().len(), before, "no hint, held: {held}");
    }
    shell.hint_at(short, "");
    shell.hint_at(at, WHOLE);
}
