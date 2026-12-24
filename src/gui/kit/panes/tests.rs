//! Contracts shared by the pages and the gallery.
use crate::fixtures::Seed;

use crate::gui::{harness, kit};
use gpui::{IntoElement, ParentElement, ScrollDelta, Styled, div, point};
use std::rc::Rc;

#[test]
fn pane_templates_keep_results_reachable() {
    let mut shell = harness::Shell::new("kit-pane-results", Seed::Empty);
    shell.show_preview(Rc::new(|_, _, _| {
        let editor = kit::Pane::editor(
            "plan",
            kit::label("Session plan", 0),
            kit::target(
                div()
                    .size_full()
                    .child(kit::TextEditor::new("plan-notes", "Meet Oren at the old mill.").fill()),
                "Editor body",
            ),
        );
        let editor = (1..=40).fold(editor, |pane, n| {
            let message = kit::Message::new(kit::Tone::Success, format!("Saved note {n}."));
            pane.footer(match n {
                1 => message.action(kit::Button::quiet("undo-first", "Undo first")),
                40 => message.action(kit::Button::quiet("undo-last", "Undo last")),
                _ => message,
            })
        });
        editor.into_any_element()
    }));
    let footer = shell.expect_unclipped("Pane results");
    let body = shell.expect_unclipped("Editor body");
    shell.click("Undo first");
    shell.press("tab");
    let last = shell.expect_unclipped("Undo last");
    assert!(kit::probe::focused().is_some_and(|(focus, _)| last.contains(&focus.center())));
    shell.press("tab home");
    assert!(kit::probe::focused().is_some_and(|(focus, _)| focus == footer));
    shell.expect_unclipped("Undo first");
    shell.press("pagedown");
    assert!(!shell.shows_text("Saved note 1."));
    shell.press("end");
    shell.expect_unclipped("Undo last");
    shell.scroll(
        footer.center(),
        ScrollDelta::Lines(point(0., 1000.)),
        Default::default(),
    );
    shell.expect_unclipped("Undo first");
    assert_eq!(body, shell.expect_unclipped("Editor body"));

    // A pane with messages: its last line goes clear of a result, and the result moves nothing.
    let shown = Rc::new(std::cell::Cell::new((0, None)));
    let now = shown.clone();
    let mut shell = harness::Shell::new("kit-pane-result-room", Seed::Empty);
    shell.show_preview(Rc::new(move |_, window, cx| {
        let (count, result) = now.get();
        if let Some(order) = result {
            let done = || kit::Message::new(kit::Tone::Info, "Done");
            kit::results::addition(window, cx, order, done);
        }
        let pane = kit::Pane::new("words");
        let pane = pane.footer(kit::Message::new(
            kit::Tone::Warning,
            "The bell is cracked.",
        ));
        let lines = (1..=count).map(|n| kit::body_text(format!("Line {n}.")));
        pane.children(lines).into_any_element()
    }));
    for count in [3, 60] {
        shown.set((count, None));
        shell.update_and_notify(|_| {});
        shell.settle();
        let footer = shell.expect_unclipped("The bell is cracked.");
        shown.set((count, Some(crate::design::ResultOrder::issue())));
        shell.update_and_notify(|_| {});
        shell.settle();
        let bar = shell.expect_unclipped("Window results");
        assert_eq!(shell.expect_unclipped("The bell is cracked."), footer);
        let end = ScrollDelta::Pixels(point(gpui::px(0.), gpui::px(-1e6)));
        shell.scroll(
            point(gpui::px(500.), gpui::px(300.)),
            end,
            Default::default(),
        );
        let last = shell.text_bounds(|words| words == format!("Line {count}."));
        let last = last.expect("the last line");
        shell.capture(&format!("kit-pane-result-room__{count}-lines"));
        assert!(last.bottom() <= bar.top(), "{last:?} under {bar:?}");
        assert_eq!(shell.expect_unclipped("The bell is cracked."), footer);
    }

    let mut shell = harness::Shell::sized("wide-world-list", Seed::Campaign, 960., 640.);
    let id = shell.world_entry("NPCs/Reed.md", "npc", "  status: awake\n");
    shell.show_page(crate::Page::World);
    shell.reload_index(Some(id));
    shell.update_app(|app| app.world_page.press_note(id));
    let list = "column world_list_panel";
    let edge = shell.expect_unclipped("Resize World notes column").center();
    shell.drag(edge, point(edge.x + gpui::px(220.), edge.y));
    let wide = shell.expect_unclipped(list).size.width;
    assert_eq!(wide, gpui::px(480.));
    shell.press("ctrl-k");
    assert_eq!(shell.expect_unclipped(list).size.width, gpui::px(190.));
    shell.expect_unclipped("Change Status");
    shell.press("escape");
    assert_eq!(shell.expect_unclipped(list).size.width, wide);
}
