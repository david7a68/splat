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

/// Each section of a note, and where Previous and Next go from it. Only a title leads into itself.
type Way = (&'static str, Option<&'static str>, Option<&'static str>);
const WAYS: [(&str, &[Way]); 3] = [
    (
        NOTE,
        &[
            ("The crossing", None, Some("Pier")),
            ("Pier", Some("The crossing"), Some("Tower")),
            ("Rowan", Some("Pier"), Some("Tower")),
            ("Tower", Some("Pier"), Some("Open threads")),
            ("Open threads", Some("Tower"), None),
        ],
    ),
    (
        "## Pier\n\nRowan waits.\n\n#### Rowan\n\nTall.\n",
        &[("Pier", None, None), ("Rowan", Some("Pier"), None)],
    ),
    (
        "# Session 8\n\n## Pier\n\n## Tower\n\n# Appendix\n",
        &[
            ("Session 8", None, Some("Pier")),
            ("Pier", Some("Session 8"), Some("Tower")),
            ("Tower", Some("Pier"), Some("Appendix")),
            ("Appendix", Some("Session 8"), None),
        ],
    ),
];
const AGAIN: &str = "The note changed. Open the list again.";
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

#[test]
fn the_market_scene_keeps_the_last_task_whole() {
    const SCENE: &str = "# The Last Ferry

## Market at low tide

The last ferry leaves before dusk. A coil of blue rope hangs from a brass hook. The bell rings twice.

- [ ] Ask the ferryman about the sealed crate
- [ ] Find the owner of the brass key
- [x] Get the ledger from the clerk

### What the clerk knows

The silver went missing two days before the storm. The pilot kept the only dry copy of the manifest.

## Plan for tonight

- [ ] Visit the old market
- [ ] Question the harbour guard
- [[Shrine of Cinders]]

## What happened

Iselle paid the toll. Brannoch kept the key.

## Open threads

- [ ] Who cut the line?
";
    let views = crate::gui::harness::layouts("screen-market", Seed::World, |shell| {
        new_session_on_page(shell, "The Last Ferry");
        set_note(shell, SCENE);
        shell.press("ctrl-s");
        shell.click("DM screen");
        let last = "Open task: Who cut the line?";
        let scene = tile_box(shell, "current-scene");
        let first = shell.expect_unclipped("Open task: Ask the ferryman about the sealed crate");
        let whole = crate::gui::kit::probe::whole_targets("Open task: ", scene);
        if shell.size().width >= px(crate::gui::WINDOW_SIZE.0) {
            shell.expect_unclipped(last);
        }
        shell.capture_layout("screen-market");
        let heading = Query::from("Market at low tide");
        let start = heading.text().top() - scene.top();
        shell.click("Arrange");
        shell.capture_layout("screen-market-arrange");
        let preview = tile_box(shell, "current-scene");
        assert_eq!(heading.text().top() - preview.top(), start);
        shell.click("Done");

        shell.click("Play session");
        tab_within(shell, 20, "alt-2", last);
        shell.expect_focus(last);
        let target = shell.expect_unclipped(last);
        assert!(target.size.width >= MIN_TARGET && target.size.height >= MIN_TARGET);
        shell.capture_layout("screen-market-last-task");
        shell.press("enter");
        shell.expect_in_note("[x] Who cut the line?", "the focused task changes");
        (whole, first.top() - scene.top())
    });
    assert!(
        views.minimum.0 < views.narrow.0,
        "more tasks fit: {views:?}"
    );
    assert!(
        views.desktop.1 < views.narrow.1,
        "the introduction wraps less: {views:?}"
    );
    for (whole, _) in [views.compact, views.desktop, views.tall, views.full_4k] {
        assert_eq!(whole, 5, "all open tasks fit without scrolling");
    }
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

    // A sync brings a newer session under an open list. No act of the list goes to its note.
    shell.update_app(|app| app.sessions.flush());
    for act in ["Previous section", "Next section", "Open note", "Tower"] {
        take(shell, "slim", "Pier");
        click_in(shell, "slim", "Sections");
        // The chosen section has the keyboard, below other commands.
        shell.expect_focus(Query::menu("Pier"));
        let (_, newer) = synced_session(shell);
        shell.click(Query::menu(act));
        assert_eq!(shell.page(), Page::Screen, "{act}");
        assert!(footer_words(shell).contains(AGAIN), "{act}");
        expect_section(shell, "The crossing", "the newer session");
        fs::remove_file(newer).unwrap();
        shell.refresh_sessions();
        expect_section(shell, "Pier", "the list moved nothing");
    }

    for play in ["before play", "in play"] {
        if play == "in play" {
            shell.click("Play session");
        }
        let ways = WAYS
            .iter()
            .flat_map(|(note, ways)| ways.iter().map(move |way| (note, way)));
        for (note, &(at, before, after)) in ways {
            if note_words(shell) != *note {
                take(shell, "slim", "Pier");
                set_note(shell, note);
            }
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
        take(shell, "slim", "Pier");
        set_note(shell, NOTE);
        // The button keeps the keyboard, also where it can go no further.
        take(shell, "slim", "Tower");
        tab_to(shell, "alt-1", "Next section");
        shell.press("enter enter");
        expect_section(shell, "Open threads", play);
        shell.expect_tile_text("wide", "Nothing under “Open threads” yet.", "no words");
        shell.press("shift-tab enter");
        expect_section(shell, "Tower", "the keyboard is still in the title line");
        shell.press(STEPS[0].1);
        shell.press("enter");
        expect_section(shell, "The crossing", "also after a step by its key");
        take(shell, "slim", "Open threads");
        shell.click("Arrange");
        shell.expect_tile_text("wide", "Nothing under “Open threads” yet.", "in Arrange");
        shell.click("Done");
    }

    // A sync puts two sections before the marked row of an open list. The row takes nothing else.
    take(shell, "slim", "Tower");
    click_in(shell, "wide", "Sections");
    shell.press("down");
    load_note(
        shell,
        &NOTE.replace("## Pier", "## Quay\n\n## Crane\n\n## Pier"),
    );
    shell.press("enter");
    expect_section(shell, "Tower", "the marked row was Open threads");
    assert!(footer_words(shell).contains(AGAIN));
    click_in(shell, "wide", "Sections");
    shell.expect_unclipped(Query::menu("Quay"));
    shell.press("down enter");
    expect_section(shell, "Open threads", "the list has the new words");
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
    let (back, on) = (STEPS[0].1, STEPS[1].1);
    shell.press("alt-1");
    shell.expect_tab_of("pins", "Open threads", "another tab is in front");
    shell.press(on);
    assert_eq!(section(shell).as_deref(), Some("Pier"));
    shell.expect_tab_of("pins", "Current section", "the tab comes in front");
    shell.expect_unclipped("tile Current section");
    shell.expect_tile_text("pins", "Rowan waits.", "with the new section");
    shell.expect_tile_focus("party", "the keyboard stays");

    // A word that an input method composes holds its tab, and the section with it.
    shell.click("tab Open threads");
    shell.press("enter");
    super::sections::compose(shell, "pins", "に");
    shell.press(on);
    shell.expect_tab_of("pins", "Open threads", "the word is not finished");
    assert_eq!(section(shell).as_deref(), Some("Pier"));
    super::sections::commit(shell, "pins", "日");
    shell.press(on);
    shell.expect_tab_of("pins", "Current section", "the word is written");
    assert_eq!(section(shell).as_deref(), Some("Tower"));
    assert!(tile_has_keyboard(shell, "pins"), "not in the tab that went");
    shell.expect_in_note("## Open threads\n日", "the word is in the note");

    shell.press("enter");
    let now = (shell.page(), shell.selected_session());
    assert_eq!(now, (Page::Sessions, session), "Enter opens the note");
    shell.type_text("Fog. ");
    shell.expect_in_note("\n\nFog. Watch the hill.", "at the section");

    // A section with no words gets a line for them. The words never go into the next heading.
    let (own, pinned) = (
        ("Current section", "Open threads"),
        ("Open threads", "Tower"),
    );
    let nested = (
        "## Open threads\n### Rope\n\n## Tower\n",
        "## Open threads\n\nFog.\n\n### Rope\n\n## Tower\n",
    );
    let next = (
        "## Open threads\n## Tower\n",
        "## Open threads\n\nFog.\n\n## Tower\n",
    );
    let last = (
        "## Tower\n\n## Open threads",
        "## Tower\n\n## Open threads\n\nFog.",
    );
    for ((tab, live), (note, written)) in
        [(own, next), (own, nested), (own, last), (pinned, nested)]
    {
        shell.click("Return to play");
        set_note(shell, NOTE);
        shell.click("tab Current section");
        take(shell, "pins", live);
        shell.click(&*format!("tab {tab}"));
        set_note(shell, note);
        click_in(shell, "pins", "Open note");
        assert_eq!(shell.page(), Page::Sessions, "{tab}");
        shell.type_text("Fog.");
        assert_eq!(note_words(shell), written, "{tab}");
    }
    // The same after Write here, before a word is typed.
    shell.click("Return to play");
    set_note(shell, next.0);
    shell.click("tab Open threads");
    click_in(shell, "pins", "Write here");
    let before = note_words(shell);
    click_in(shell, "pins", "Open note");
    shell.type_text("Fog.");
    assert_eq!(note_words(shell), next.1, "the first word");
    shell.press("ctrl-z");
    assert_eq!(note_words(shell), before, "Undo takes only the word");
    set_note(shell, NOTE);

    // Behind another tab the band has the way to it, and Show in play brings it in front.
    let show = "Show current section";
    shell.click("Return to play");
    shell.click("tab Open threads");
    shell.expect_unclipped(show);
    shell.capture("section-tile__04-hidden__1920x1080");
    shell.click(show);
    shell.expect_tab_of("pins", "Current section", "the band shows it");
    assert!(tile_has_keyboard(shell, "pins"), "the button went");
    shell.expect_no_target(show, "it is in front");

    // The list by keys: the keyboard comes back to its button.
    tab_to(shell, "alt-2", "Sections");
    shell.press("enter end enter");
    assert_eq!(section(shell).as_deref(), Some("Open threads"));
    shell.expect_focus("Sections");

    // A sync takes the section behind the other tab. The band still has the way to the list.
    take(shell, "pins", "Tower");
    shell.click("tab Open threads");
    load_note(shell, &NOTE.replace("## Tower\n\nWatch the hill.\n\n", ""));
    assert_eq!(section(shell), None);
    shell.click(show);
    click_in(shell, "pins", "Choose section");
    shell.click(Query::menu("Pier"));
    shell.expect_tile_text("pins", "Rowan waits.", "another section");

    // A task goes with its section, and the keyboard goes to its tile.
    set_note(shell, &NOTE.replace("Rowan waits.", "- [ ] Ring the bell"));
    take(shell, "pins", "Pier");
    tab_to(shell, "alt-2", "Open task: Ring the bell");
    shell.press(on);
    shell.expect_tile_text("pins", "Watch the hill.", "the step from the task");
    assert!(tile_has_keyboard(shell, "pins"), "not the page");
    shell.click("tab Open threads");
    shell.click("Prep");
    shell.choose_menu("Left panel view", "Outline");
    shell.click_through(&["Pier", "Show in play"]);
    shell.expect_tab_of("pins", "Current section", "Show in play shows it");
    shell.expect_tile_text("pins", "Ring the bell", "the section of the act");
    shell.expect_unclipped("tile Current section");
    let none = "This grid has no Current section tile. Choose Arrange to add one.";
    write_screen(shell, TWO_GRIDS);
    shell.expect_no_target(show, "the grid has no tile to show");
    shell.click_through(&["Prep", "Tower", "Show in play"]);
    assert!(footer_words(shell).contains(none), "how to see it");
    shell.capture("section-tile__05-no-tile__1920x1080");
    shell.update_and_notify(|root| _ = root.app.screen.acts.take_refusal());

    // With no tile the keys say so. The section does not move where the DM cannot see it.
    shell.press(back);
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

/// Five tabs in the least width, where the strip scrolls.
const STRIP: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "pins", "col": 0, "row": 0, "cols": 3, "rows": 6, "tabs": [
        { "id": "party", "kind": "party" }, { "id": "due", "kind": "due" }, { "id": "live", "kind": "current-scene" },
        { "id": "fights", "kind": "encounters" }, { "id": "log", "kind": "section", "heading": "Open threads" }] } ] } ] }"#;

#[test]
fn a_longer_name_of_the_section_keeps_its_tab_in_view() {
    let mut shell = at("section-strip", crate::gui::WINDOW_MIN_SIZE);
    let shell = &mut shell;
    new_session_on_page(shell, "The ferry");
    let label =
        |shell: &mut Shell| shell.read_app(|app| app.sessions.gv_selected_note().unwrap().label());
    let old = label(shell);
    let rest = "## Pier\n\n## The storehouse of the harbour guild\n";
    set_note(shell, &format!("# {old}\n\n{rest}"));
    shell.click("Play session");
    write_screen(shell, STRIP);

    // The whole note is in play. It stays so when the DM renames the session, and after the Undo.
    shell.click_through(&["Prep", "id:session-actions-button", "Rename…"]);
    shell.replace_in("Session title", "The crossing");
    shell.press("enter");
    let new = label(shell);
    assert!(new.ends_with("The crossing"), "{new}");
    shell.click("Return to play");
    assert_eq!(section(shell).as_ref(), Some(&new), "the renamed heading");
    shell.press("ctrl-z");
    shell.expect_contains(&format!("to “{new}”. Press again to undo."));
    shell.press("ctrl-z");
    assert_eq!(section(shell), Some(old), "the old name again");
    for name in ["Pier", "The storehouse of the harbour guild"] {
        shell.press(STEPS[1].1);
        assert_eq!(section(shell).as_deref(), Some(name));
        shell.expect_unclipped("tab Current section");
    }
    shell.capture("section-tile__06-strip__960x640");
}
