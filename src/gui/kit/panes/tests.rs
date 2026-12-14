//! Contracts shared by the pages and the gallery.
use crate::fixtures::Seed;
use crate::gui::theme::{L, S, SCROLL_BAR_WIDTH};
use crate::gui::{harness, kit};
use gpui::{IntoElement, ParentElement, ScrollDelta, Styled, div, point, px};
use std::rc::Rc;

/// A short form shares its spare height with the results. On the other
/// side, a long stack of results must leave the editor usable.
#[test]
fn pane_templates_keep_results_reachable() {
    let layout = harness::layout(
        "kit-pane-results",
        Seed::Empty,
        |shell| {
            shell.show_preview(Rc::new(|_, _, _| {
                let list = kit::Pane::form("templates", &kit::UndoScope::new("templates"))
                    .header(kit::label("Templates", 2))
                    .child(kit::body_text("Session plan"))
                    .child(kit::target(kit::body_text("Travel"), "Last row"));
                let list = (1..=8).fold(list, |pane, n| {
                    pane.footer(kit::target(
                        div().child(kit::Message::new(
                            kit::Tone::Info,
                            format!("Read note {n}."),
                        )),
                        format!("Short result {n}"),
                    ))
                });
                let editor = kit::Pane::editor(
                    "plan",
                    &kit::UndoScope::new("plan"),
                    kit::label("Session plan", 0),
                    kit::target(
                        div().size_full().child(
                            kit::TextEditor::new("plan-notes", "Meet Oren at the old mill.").fill(),
                        ),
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
                kit::ListDetail::new(
                    "templates-layout",
                    kit::ListSize::new(kit::edge::TEMPLATES, px(240.), px(200.)..px(360.)),
                    kit::target(div().size_full().child(list), "List pane"),
                )
                .detail(kit::target(div().size_full().child(editor), "Editor pane"))
                .into_any_element()
            }));
        },
        |shell| {
            let splitter = shell.expect_unclipped("Resize templates column");
            let list = shell.expect_unclipped("List pane");
            let pane = shell.expect_unclipped("Editor pane");
            let body = shell.expect_unclipped("Editor body");
            let footer = shell.expect_unclipped("Pane results");
            assert!(splitter.left() - list.right() >= S - px(1.));
            assert!(pane.left() - splitter.left() >= L - px(1.));
            let last = shell.expect_unclipped("Last row");
            let first = shell.expect_unclipped("Short result 1");
            let final_line = shell.expect_unclipped("Short result 8");
            assert!((first.top() - last.bottom() - S).abs() <= px(1.));
            assert!(first.right() <= list.right() - SCROLL_BAR_WIDTH);
            assert!(final_line.bottom() <= list.bottom());
            assert!(body.bottom() <= footer.top());
            assert!((footer.bottom() - pane.bottom()).abs() <= px(1.));
            assert!((footer.size.height - pane.size.height / 3.).abs() <= px(2.));
            shell.expect_unclipped("Undo first");
            assert!(!shell.shows_text("Saved note 40."));
            let visible = shell
                .visible_words()
                .filter(|words| words.starts_with("Saved note "))
                .count();
            if shell.size().height == px(640.) {
                assert!(final_line.bottom() - first.top() > list.size.height / 3.);
                shell.click("Undo first");
                shell.press("tab");
                let last = shell.expect_unclipped("Undo last");
                assert!(
                    kit::probe::focused().is_some_and(|(focus, _)| last.contains(&focus.center()))
                );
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
            }
            check_form_menu_and_review(shell, "kit-form", 0);
            check_form_menu_and_review(shell, "kit-form-taller", 20);
            (body.size, visible)
        },
    );
    for (short, tall) in [
        (layout.minimum, layout.narrow),
        (layout.compact, layout.desktop),
        (layout.desktop, layout.tall),
    ] {
        assert!(short.0.height < tall.0.height);
        assert!(short.1 < tall.1);
    }
    assert!(layout.narrow.0.width < layout.desktop.0.width);
    assert!(layout.tall.0.width < layout.full_4k.0.width);
}

fn check_form_menu_and_review(shell: &mut harness::Shell, name: &str, stops: usize) {
    let size = shell.size();
    let [plain, saved] = [false, true].map(|saved| {
        shell.show_preview(Rc::new(move |_, _, _| {
            let menu = kit::MenuButton::new("plan-menu", kit::Button::quiet("plan-type", "Travel"))
                .item(kit::MenuItem::new("On foot"))
                .item(kit::MenuItem::new("By ship"))
                .item(kit::MenuItem::new("On horseback"));
            let mut form = kit::Pane::new("trip")
                .header(kit::label("Journey", 1))
                .children((1..=stops).map(|n| kit::body_text(format!("Stop {n}"))))
                .child(kit::body_text("The road to the old mill"))
                .child(menu);
            if saved {
                form = form.footer(kit::Message::new(kit::Tone::Success, "Journey saved."));
            }
            // At minimum height these rows leave between a third and a half
            // of the pane. The open review still gets its full half.
            let reader = kit::Pane::new("places")
                .child(kit::target(
                    kit::v_flex()
                        .children((1..=19).map(|n| kit::body_text(format!("Location {n}")))),
                    "Locations",
                ))
                .review(
                    kit::QuietSection::new("repair", "Repair duplicate entries")
                        .default_open(true)
                        .children((1..=100).map(|n| kit::body_text(format!("Duplicate {n}")))),
                );
            kit::flex_row()
                .size_full()
                .child(div().flex_1().h_full().child(form))
                .child(kit::target(
                    div().flex_1().h_full().child(reader),
                    "Places pane",
                ))
                .into_any_element()
        }));
        shell.settle();
        if saved {
            assert!(shell.shows_text("Journey saved."));
        }
        shell.click("Travel");
        let state = if saved { "saved" } else { "plain" };
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        shell.capture(&format!("{name}-{state}__layout__{w}x{h}"));
        let menu = kit::probe::layout::menu_bounds().expect("travel choices");
        shell.press("escape");
        menu
    });
    let trigger = shell.bounds("id:plan-type").unwrap();
    assert!(
        saved == plain && saved.top() >= trigger.bottom(),
        "the menu stays below Travel with the same room, {plain:?} became {saved:?}"
    );
    if size.height == px(640.) && stops == 0 {
        let pane = shell.expect_unclipped("Places pane");
        let rows = shell.expect_bounds("Locations", "the full list before scrolling");
        let spare = pane.size.height - rows.size.height;
        assert!(pane.size.height / 3. < spare && spare < pane.size.height / 2.);
        let review = shell.expect_unclipped("Pane results");
        assert!((review.size.height - pane.size.height / 2.).abs() <= px(1.));
    }
}
