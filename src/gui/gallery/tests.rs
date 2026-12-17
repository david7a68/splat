use super::Gallery;
use crate::fixtures::Seed;
use crate::gui::harness::{self, Shell};
use crate::gui::theme::{Type, TypeFace};

#[test]
fn gallery_layouts() {
    let views = harness::layouts("gallery-controls", Seed::Campaign, |shell| {
        shell.update_and_notify(|root| root.gallery = Some(Gallery::default()));
        let controls = controls(shell);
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
