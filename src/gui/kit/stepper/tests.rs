use super::Stepper;
use gpui::{IntoElement, px};
use std::rc::Rc;

#[test]
fn digits_and_typed_numbers() {
    let mut shell = crate::gui::harness::Shell::new("cancel-step", crate::fixtures::Seed::Empty);
    let changes = Rc::new(std::cell::Cell::new(None));
    let saved = changes.clone();
    let model = Rc::new(std::cell::Cell::new(("players", 4)));
    let shown = model.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let saved = saved.clone();
        let (id, value) = shown.get();
        Stepper::new(id, "Players", value, 1..=12)
            .on_enter_or_leave(move |n, _, _| saved.set(Some(*n)))
            .into_any_element()
    }));
    let at = shell.expect_unclipped("Players").center();
    let [mut down, up] = crate::gui::harness::pointer::click(
        at,
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
        1,
    );
    if let gpui::PlatformInput::MouseDown(press) = &mut down {
        press.first_mouse = true;
    }
    shell.pointer_batch(vec![down, up]);
    shell.settle();
    shell.press("ctrl-c");
    shell.expect_clipboard("4", "a first click selects the count");
    shell.type_text("1");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("1", "one digit replaces the count");
    shell.click_at(at);
    shell.type_text("1");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("11", "a second click places the caret");
    shell.replace_in("Players", "x");
    assert!(shell.shows_text("Enter a whole number."));
    shell.press("escape");
    assert_eq!(changes.get(), None);
    shell.replace_in("Players", "5");
    shell.press("enter");
    assert_eq!(changes.get(), Some(5));
    shell.replace_in("Players", "-");
    shell.update_and_notify(|_| model.set(("players", 6)));
    assert!(shell.shows_text("Enter a whole number."));
    shell.update_and_notify(|_| model.set(("monsters", 6)));
    assert!(!shell.shows_text("Enter a whole number."));
    let mut end = at;
    end.x += px(8.);
    shell.drag(at, end);
    shell.type_text("1");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("61", "a drag past the number keeps the caret there");
}

/// Enter closes the layer, unless the number is wrong. With a press outside, the layer goes
/// before its field can say that the DM left it.
#[test]
fn enter_and_a_press_outside_a_layer_leave_its_number() {
    let mut shell = crate::gui::harness::Shell::new("leave-step", crate::fixtures::Seed::Empty);
    let changes = Rc::new(std::cell::Cell::new(None));
    let saved = changes.clone();
    let read = Rc::new(std::cell::Cell::new(4));
    let shown = read.clone();
    shell.show_preview(Rc::new(move |_, _, _| {
        let saved = saved.clone();
        let players = Stepper::new("players", "Players", shown.get(), 1..=12)
            .in_layer()
            .on_enter_or_leave(move |n, _, _| saved.set(Some(*n)));
        let open = crate::gui::kit::Button::quiet("open-players", "Players…");
        crate::gui::kit::MenuButton::popover("players-layer", open, players).into_any_element()
    }));
    for (typed, closes, sent) in [("x", false, None), ("7", true, Some(7)), ("", true, None)] {
        changes.set(None);
        if !shell.has_target("Increase Players") {
            shell.click("Players…");
        }
        match typed {
            "" => shell.click("Players"),
            _ => shell.replace_in("Players", typed),
        }
        shell.press("enter");
        assert_eq!(!shell.has_target("Increase Players"), closes, "{typed}");
        assert_eq!(changes.get(), sent, "{typed}");
    }
    // A read replaces the typed number: the DM sees it before Enter closes the layer.
    shell.click("Players…");
    shell.replace_in("Players", "5");
    shell.update_and_notify(|_| read.set(8));
    for closes in [false, true] {
        shell.press("enter");
        assert_eq!(!shell.has_target("Increase Players"), closes);
        assert_eq!(changes.get(), None, "the typed number is gone");
    }
    shell.click("Players…");
    shell.replace_in("Players", "5");
    let layer = shell.expect_bounds("Increase Players", "in the layer");
    shell.click_at(layer.bottom_right() + gpui::point(gpui::px(200.), gpui::px(200.)));
    shell.expect_no_target("Increase Players", "the press closes the layer");
    assert_eq!(changes.get(), Some(5));
}
