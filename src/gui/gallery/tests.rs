use super::Gallery;
use crate::fixtures::Seed;
use crate::gui::harness::{self, Shell};
use crate::gui::theme::{Type, TypeFace};

#[test]
fn gallery_layouts() {
    let views = harness::layouts("gallery-controls", Seed::Campaign, |shell| {
        shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
        let controls = controls(shell);
        shell.click("Prestidigitation");
        shell.expect_unclipped("Spell reader heading");
        shell.capture_layout("gallery-reference");
        let settings = settings(shell);
        let editor = editor(shell);
        (controls, settings, editor)
    });

    // The pickers no longer use a second line on a full-width desktop.
    let sizes = views.map(|view| view.0);
    assert!(sizes.narrow.0 && sizes.compact.0 && !sizes.desktop.0 && !sizes.full_4k.0);
    assert!(sizes.minimum.1 < sizes.narrow.1);

    let sizes = views.map(|view| view.1);
    assert!(!sizes.narrow.0 && sizes.desktop.0 && sizes.full_4k.0);
    assert!(sizes.narrow.1 > sizes.desktop.1);
    assert_eq!(sizes.desktop.1, sizes.full_4k.1);

    let sizes = views.map(|view| view.2);
    assert!(sizes.minimum.0.width < sizes.compact.0.width);
    assert!(sizes.minimum.0.height < sizes.compact.0.height);
    assert!(sizes.minimum.1 < sizes.compact.1 && sizes.compact.1 < sizes.desktop.1);
    assert!(!sizes.narrow.2 && !sizes.compact.2 && sizes.desktop.2 && sizes.full_4k.2);
    assert!(sizes.narrow.0.width < sizes.desktop.0.width);
    assert!(sizes.desktop.1 < sizes.tall.1 && sizes.tall.1 == sizes.full_4k.1);
    assert!(sizes.desktop.0.height < sizes.tall.0.height);
}

fn controls(shell: &mut Shell) -> (bool, usize) {
    shell.capture_layout("gallery-controls");
    shell.expect_unclipped("Open dialog");
    let spell = shell.expect_bounds(
        "Spell name Globe of Invulnerability",
        "the sample spell name",
    );
    assert!(
        spell.size.height >= Type::Body.line_px() * 2.,
        "the fixed column fits a two-line spell name: {spell:?}"
    );
    let first = shell.expect_unclipped("id:g-name");
    let last = shell.expect_unclipped("id:g-picker-rematch");
    (first.bottom() <= last.top(), shell.whole_rows("g-"))
}

fn select_tab(shell: &mut Shell, name: &str) {
    shell.click(name);
    let tab = shell.expect_unclipped(name);
    assert!(
        crate::gui::kit::probe::focused().is_some_and(|(focus, _)| focus.contains(&tab.center())),
        "the selected tab keeps the keyboard: {name}"
    );
}

fn settings(shell: &mut Shell) -> (bool, gpui::Pixels) {
    select_tab(shell, "Sample settings");
    shell.click("Show a reminder");
    shell.capture_layout("gallery-settings");
    if shell.size().width == gpui::px(1200.) {
        shell.replace_in("Players", "8");
        shell.press("escape ctrl-a ctrl-c");
        assert_eq!(
            shell.clipboard_text().as_deref(),
            Some("4"),
            "Escape restores the saved player count"
        );
    }
    let save = shell.expect_unclipped("Save sample");
    let party = shell.expect_unclipped("Party name");
    let reminder = shell.expect_unclipped("Show a reminder");
    assert!(save.bottom() < party.top() && save.bottom() < reminder.top());
    (party.right() < reminder.left(), reminder.top())
}

fn editor(shell: &mut Shell) -> (gpui::Size<gpui::Pixels>, usize, bool) {
    select_tab(shell, "List and editor");
    shell.capture_layout("gallery-editor");
    shell.expect_unclipped("Find a session");
    shell.expect_unclipped("Find sessions at Quiet Harbor");
    shell.expect_unclipped("id:g-session-0");
    let editor = shell.expect_unclipped("Session notes");
    let rows = shell.whole_rows("g-session-");
    assert!(rows > 0);
    let preview = shell.shows_text("Preview");
    let size = shell.size();
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    shell.type_in("Find a session", "the");
    shell.capture(&format!("gallery-editor__places__{width}x{height}"));
    shell.expect_unclipped("The north road");
    shell.press("down enter");
    shell.capture(&format!("gallery-editor__place__{width}x{height}"));
    shell.expect_unclipped("Remove filter The north road");
    if preview {
        shell.click("Find in preview");
        shell.type_text("Silver");
        assert!(shell.shows_text("1 of 1"));
        shell.choose_menu("Find options", "Match case");
        assert!(shell.shows_text("No matches"));
        shell.click("Find options");
        shell.expect_unclipped("Match case (checked)");
        shell.expect_unclipped("Whole word");
        shell.expect_no_target("Edit match", "the preview is read only");
        shell.capture(&format!("gallery-editor__find__{width}x{height}"));
    }
    (editor.size, rows, preview)
}

/// Use the stand-alone host with its own link index and roll requests.
#[test]
fn standalone_samples() {
    use crate::gui::kit;
    use gpui::{AppContext, IntoElement, point, px};

    let tab_to = |shell: &mut Shell, name: &str| {
        for _ in 0..90 {
            shell.press("tab");
            if shell.has_target(&format!("Focus: {name}"))
                || kit::probe::focused().is_some_and(|(at, _)| {
                    shell.bounds(name).is_some_and(|b| b.contains(&at.center()))
                })
            {
                return;
            }
        }
        panic!("Tab did not reach {name}");
    };
    for keyboard in [false, true] {
        let mut shell = Shell::sized("gallery-samples", Seed::Empty, 1920., 1080.);
        let browser =
            shell.update(|_, window, cx| cx.new(|cx| super::native::Browser::new(window, cx)));
        shell.show_preview(std::rc::Rc::new(move |_, _, _| {
            browser.clone().into_any_element()
        }));
        for (name, result) in [
            ("Strength +3", "Last action · Scout: Strength"),
            ("Dagger +5", "Last action · Scout, Dagger:"),
        ] {
            shell.click("Edit details");
            if keyboard {
                tab_to(&mut shell, name);
                shell.press("enter");
            } else {
                shell.click(name);
            }
            assert!(
                shell.has_text(|words| words.starts_with(result) && words.contains(" = ")),
                "{name} keyboard {keyboard}: {:?}",
                shell
                    .texts()
                    .into_iter()
                    .find(|(s, _)| s.starts_with("Last action"))
            );
        }
        if keyboard {
            tab_to(&mut shell, "Prestidigitation");
            shell.press("enter");
        } else {
            shell.click("Prestidigitation");
        }
        assert!(
            shell.shows_text("Last action · Prestidigitation"),
            "spell keyboard {keyboard}"
        );
        assert!(
            shell.has_target("Spell reader heading"),
            "opened spell keyboard {keyboard}"
        );
        let split = "the spell\nFireball";
        if keyboard {
            tab_to(&mut shell, split);
            shell.press("enter tab");
            assert!(
                shell.has_target("Focus: Old Ford"),
                "one stop for the two lines"
            );
        } else {
            shell.click(split);
            assert!(shell.shows_text("Last action · Fireball"), "first line");
            shell.click("Edit details");
            let first = shell.bounds(split).unwrap();
            let left = shell
                .text_bounds(|words| words == "Ash Exposure")
                .unwrap()
                .left();
            shell.click_at(point(
                left + px(6.),
                first.center().y + Type::Prose.line_px(),
            ));
        }
        assert!(
            shell.shows_text("Last action · Fireball"),
            "split spell keyboard {keyboard}"
        );
        if keyboard {
            shell.press("enter");
        } else {
            shell.click("Old Ford");
        }
        assert!(
            shell.has_text(|words| words.contains("Create a note or choose an existing one")),
            "missing link"
        );

        shell.click("List and editor");
        let words = format!(
            "See [[#Next time|a clue]].\n\n{}\n\n## Next time\n\nBring the key.",
            "Across the river. ".repeat(400)
        );
        shell.click("Session notes");
        shell.press("ctrl-a");
        shell.insert_text(&words);
        if keyboard {
            tab_to(&mut shell, "a clue");
            shell.press("enter");
        } else {
            shell.click("a clue");
        }
        shell.settle();
        shell.capture_layout(if keyboard {
            "gallery-jump-enter"
        } else {
            "gallery-jump-click"
        });
        assert!(
            shell.shows_text("Bring the key."),
            "preview jumped by keyboard {keyboard}"
        );
        assert!(
            shell.has_target("Find sessions at Quiet Harbor"),
            "same sample"
        );
        shell.click("Session notes");
        shell.press("ctrl-a ctrl-c");
        assert_eq!(shell.clipboard_text(), Some(words), "source edit kept");
    }
}
