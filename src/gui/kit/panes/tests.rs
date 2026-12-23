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
            &kit::UndoScope::new("plan"),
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
