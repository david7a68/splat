//! The Current section tile: its name, and each way to another section and to the note.
use super::*;
use crate::gui::pages::sessions::planner;
use crate::gui::pages::sessions::tests::{new_session_on_page, set_note};

/// A wide tile, a narrow one and a tab behind another one.
pub(super) const TILES: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "wide", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [{ "id": "live", "kind": "current-scene" }] },
    { "id": "slim", "col": 6, "row": 0, "cols": 3, "rows": 6, "tabs": [{ "id": "live", "kind": "current-scene" }] },
    { "id": "party", "col": 9, "row": 0, "cols": 3, "rows": 6, "tabs": [{ "id": "view", "kind": "party" }] } ] } ] }"#;

/// The party in view, and the section behind a tab under the first screen.
const HIDDEN: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "party", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [{ "id": "view", "kind": "party" }] },
    { "id": "pins", "col": 0, "row": 40, "cols": 6, "rows": 6, "tabs": [
        { "id": "log", "kind": "section", "heading": "Open threads" }, { "id": "live", "kind": "current-scene" }] } ] } ] }"#;

const NOTE: &str = "# The crossing\n\nTwo boats.\n\n## Pier\n\nRowan waits.\n\n### Rowan\n\nTall.\n\n## Tower\n\nWatch the hill.\n\n## Open threads\n";

/// Each section, and where Previous and Next go from it.
const WAYS: [(&str, Option<&str>, Option<&str>); 5] = [
    ("The crossing", None, Some("Pier")),
    ("Pier", Some("The crossing"), Some("Tower")),
    ("Rowan", Some("Pier"), Some("Tower")),
    ("Tower", Some("Pier"), Some("Open threads")),
    ("Open threads", Some("Tower"), None),
];
/// The name of a step, its key and its reason at the end of the note.
const STEPS: [(&str, &str, &str); 2] = [
    (
        "Previous section",
        "ctrl-shift-pageup",
        "This is the first section.",
    ),
    (
        "Next section",
        "ctrl-shift-pagedown",
        "This is the last section.",
    ),
];

fn section(shell: &mut Shell) -> Option<String> {
    shell.update(|root, _, _| planner::section_name(root))
}

/// Both tiles have the name `at` in the title, and no other section.
#[track_caller]
fn expect_section(shell: &mut Shell, at: &str, why: &str) {
    assert_eq!(section(shell).as_deref(), Some(at), "{why}");
    for tile in ["wide", "slim"] {
        let title = shell.expect_bounds(in_table(tile, "tab Current section"), why);
        assert_eq!(words_in_box(shell, title), at, "{why}: {tile}");
    }
}

pub(super) fn take(shell: &mut Shell, tile: &str, name: &str) {
    click_in(shell, tile, "Sections");
    shell.click(Query::menu(name));
}

/// Each way gives the answer of `planner::section_act`, before play and in play.
#[test]
fn each_way_to_a_section_gives_one_answer() {
    let mut shell = at("section-tile", crate::gui::WINDOW_SIZE);
    let shell = &mut shell;
    shell.click("DM screen");
    write_screen(shell, TILES);
    refused(shell, "No session yet");
    new_session_on_page(shell, "The ferry");
    set_note(shell, "Only words.\n");
    shell.click("DM screen");
    refused(shell, "Add a section to the session note");
    shell.update_app(|app| app.sessions.gv_note_set(NOTE));
    expect_section(shell, "The crossing", "the first section");
    shell.expect_tile_text("wide", "Two boats.", "its words");
    shell.capture("section-tile__01-first__1200x800");

    for play in ["before play", "in play"] {
        if play == "in play" {
            shell.click("Play session");
        }
        for (at, before, after) in WAYS {
            for ((name, key, why), to) in STEPS.into_iter().zip([before, after]) {
                for way in ["the button", "the menu", "the key"] {
                    let told = format!("{play}, {way}: {name} from {at}");
                    take(shell, if way == "the menu" { "wide" } else { "slim" }, at);
                    expect_section(shell, at, &told);
                    match way {
                        "the button" => {
                            let button = in_table("wide", name);
                            let button = shell.expect_unclipped(button);
                            shell.hint_at(button.center(), to.unwrap_or(why));
                            shell.click_at(button.center());
                        }
                        "the menu" => {
                            click_in(shell, "slim", "Sections");
                            let item = shell.expect_unclipped(Query::menu(name));
                            if to.is_none() {
                                shell.expect_contains(why);
                            }
                            shell.click_at(item.center());
                            shell.press("escape");
                        }
                        _ => {
                            shell.press(key);
                            if to.is_none() {
                                assert!(footer_words(shell).contains(why), "{told}");
                            }
                        }
                    }
                    expect_section(shell, to.unwrap_or(at), &told);
                }
            }
        }
        // The button keeps the keyboard, also where it can go no further.
        take(shell, "slim", "Tower");
        tab_to(shell, "alt-1", "Next section");
        shell.press("enter enter");
        expect_section(shell, "Open threads", play);
        shell.expect_tile_text("wide", "Nothing under “Open threads” yet.", "no words");
        shell.press("shift-tab enter");
        expect_section(shell, "Tower", "the keyboard is still in the title line");
    }
    shell.capture("section-tile__02-in-play__1200x800");
}

/// A step refuses with the words that the tiles show, and moves nothing.
#[track_caller]
fn refused(shell: &mut Shell, why: &str) {
    for (_, key, _) in STEPS {
        shell.press(key);
        assert!(footer_words(shell).contains(why), "{why}");
        shell.update_and_notify(|root| _ = root.app.screen.acts.take_refusal());
    }
    for tile in ["wide", "slim"] {
        shell.expect_tile_text(tile, why, "the tile says the same");
        shell.expect_bounds(in_table(tile, "tab Current section"), "its own name");
    }
    assert_eq!(section(shell), None);
}

/// A step by key shows the tile that it moves, and takes the keyboard from no other tile. Enter
/// opens the note at the section.
#[test]
fn a_step_shows_its_tile_and_enter_opens_the_note() {
    let mut shell = at("section-keys", SIZES[1]);
    let shell = &mut shell;
    new_session_on_page(shell, "The ferry");
    set_note(shell, NOTE);
    let session = shell.selected_session();
    shell.click("Play session");
    write_screen(shell, HIDDEN);
    let (previous, next) = (STEPS[0].1, STEPS[1].1);
    shell.press("alt-1");
    shell.expect_tab_of("pins", "Open threads", "another tab is in front");
    shell.press(next);
    assert_eq!(section(shell).as_deref(), Some("Pier"));
    shell.expect_tab_of("pins", "Current section", "the tab comes in front");
    shell.expect_unclipped("tile Current section");
    shell.expect_tile_text("pins", "Rowan waits.", "with the new section");
    shell.expect_tile_focus("party", "the keyboard stays");

    // A word that an input method composes holds its tab, and the section with it.
    shell.click("tab Open threads");
    shell.press("enter");
    super::sections::compose(shell, "pins", "に");
    shell.press(next);
    shell.expect_tab_of("pins", "Open threads", "the word is not finished");
    assert_eq!(section(shell).as_deref(), Some("Pier"));
    super::sections::commit(shell, "pins", "日");
    shell.press(next);
    shell.expect_tab_of("pins", "Current section", "the word is written");
    assert_eq!(section(shell).as_deref(), Some("Tower"));
    assert!(tile_has_keyboard(shell, "pins"), "not in the tab that went");
    shell.expect_in_note("## Open threads\n日", "the word is in the note");

    shell.press("enter");
    let now = (shell.page(), shell.selected_session());
    assert_eq!(now, (Page::Sessions, session), "Enter opens the note");
    shell.type_text("Fog. ");
    shell.expect_in_note("\n\nFog. Watch the hill.", "at the section");

    // With no tile the keys say so. The section does not move where the DM cannot see it.
    shell.click("Return to play");
    write_screen(shell, TWO_GRIDS);
    shell.press(previous);
    let none = "This grid has no Current section tile.";
    assert!(footer_words(shell).contains(none));
    assert_eq!(section(shell).as_deref(), Some("Tower"));

    // The note lost the section: the tile and the keys say so, and the list takes another one.
    write_screen(shell, TILES);
    set_note(shell, "## Pier\n\nRowan waits.\n");
    refused(
        shell,
        "The last section is missing or its name is repeated.",
    );
    shell.capture("section-tile__03-lost__1920x1080");
    click_in(shell, "slim", "Choose section");
    shell.click(Query::menu("Pier"));
    expect_section(shell, "Pier", "the only section");
    shell.press("alt-1 enter");
    assert_eq!(shell.page(), Page::Sessions);
}
