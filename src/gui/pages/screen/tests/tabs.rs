//! Tabs of several kinds in one tile, and rows: what a selection, a caret and the keyboard follow.
use super::*;
use crate::gui::harness::MouseInput::{Down, Move, Up};

const MIXED: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "mixed", "col": 0, "row": 0, "cols": 6, "rows": 8, "tabs": [
      { "id": "party", "kind": "party" }, { "id": "lookup", "kind": "lookup" } ] },
    { "id": "other", "col": 6, "row": 0, "cols": 6, "rows": 5, "tabs": [
      { "id": "fights", "kind": "encounters" }, { "id": "due", "kind": "due" } ] } ] } ] }"#;

#[test]
fn tabs_are_added_moved_and_removed_and_undo_selects_once() {
    let mut shell = world_at("tile-tabs-mixed", SIZES[0]);
    playing(&mut shell);
    write_screen(&mut shell, MIXED);
    shell.expect_index();
    shell.screen_reader();
    let file = shell.screen_file();
    // The search sits over Party. Its buttons move neither the choice nor the row behind it.
    shell.press("alt-1 down");
    shell.expect_row(0, "Down enters the Party list");
    shell.press("alt-n");
    shell.type_text("goblin");
    let first = shell.target_starting("Goblin Boss · ");
    assert_eq!(shell.accessible("Button", &first)["selected"], true);
    shell.press("tab");
    shell.expect_focus("Clear search");
    shell.press("down");
    shell.expect_focus("Clear search");
    assert_eq!(shell.accessible("Button", &first)["selected"], true);
    shell.press("space");
    shell.expect_focus("Search entries to pin");
    shell.expect_no_target(&first, "Space clears the search");
    shell.type_text("goblin");
    shell.press("down");
    let second = shell.target_starting("Goblin Minion · ");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    shell.press("tab tab");
    shell.expect_focus("Cancel");
    shell.press("up");
    shell.expect_focus("Cancel");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    shell.capture_step("screen-tile-tabs__entry-cancel");
    shell.press("enter");
    shell.expect_no_target("Search entries to pin", "Enter on Cancel closes the search");
    file.expect_bytes(MIXED.as_bytes(), "Cancel adds nothing");

    shell.press("alt-1 tab right");
    shell.expect_tab_of("mixed", "Lookup", "Right in the strip");
    shell.press("left ctrl-k");
    shell.expect_tab_of("mixed", "Lookup", "Ctrl+K shows the tab behind");
    let pin = |shell: &mut Shell| {
        click_in(shell, "mixed", "Add tab");
        shell.type_in("Entry", "gate mechanics");
        shell.press("enter");
        shell.expect_tab_of("mixed", "Gate Mechanics", "the new tab");
        shell.expect_accessible_focus("Gate Mechanics, tile 1");
    };
    pin(&mut shell);
    shell.capture("screen-tile-tabs__01-entry__960x1080");
    shell.expect_painted(
        "Pinned “Gate Mechanics” to the DM screen, with “Lookup +1” in Table, column 1, row 1.",
        "the result names the tile as it was before the pin",
    );
    shell.press("ctrl-z");
    shell.expect_tab_of("mixed", "Lookup", "Undo goes back to the tab before");
    pin(&mut shell);
    let pinned = file.read().unwrap();
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.click("tab Party");
    shell.press("ctrl-z");
    file.expect_bytes(&pinned, "the pin is behind Party");
    shell.expect_contains("Press again to undo.");
    shell.press("ctrl-z");
    file.expect_bytes(MIXED.as_bytes(), "the second press removes the hidden pin");
    shell.expect_tab_of("mixed", "Party", "the visible tab stays selected");
    pin(&mut shell);
    shell.click_through(&[
        "tab Party",
        "Undo pin “Gate Mechanics” in Table, column 1, row 1",
    ]);
    shell.expect_tab_of("mixed", "Party", "a later choice stays");
    pin(&mut shell);
    shell.click_through(&["Tab actions for Gate Mechanics", "Move left"]);
    shell.expect_tab_of("mixed", "Gate Mechanics", "the moved tab stays selected");
    shell.press("ctrl-tab");
    shell.expect_tab_of("mixed", "Lookup", "and stands before Lookup");
    shell.expect_accessible_focus("Lookup, tile 1");
    shell.click_through(&["Undo move tab “Gate Mechanics”", "tab Gate Mechanics"]);
    remove_tab(&mut shell, "Gate Mechanics");
    shell.click_through(&["tab Due", "Undo remove tab “Gate Mechanics”"]);
    shell.expect_tab_of("mixed", "Gate Mechanics", "in its own tile");
    shell.expect_tab_of("other", "Due", "the other tile keeps its choice");

    // The last tab takes its tile with it. Undo restores the whole tile.
    let one = TWO_GRIDS;
    write_screen(&mut shell, one);
    shell.press("alt-1 ctrl-w");
    file.expect_bytes(one.as_bytes(), "Ctrl+W removes no saved tab");
    remove_tab(&mut shell, "Party");
    shell.expect_no_target("Remove empty tile", "no empty tile left");
    shell.expect_contains("Removed “Party” in Table, column 1, row 1.");
    shell.expect_tile_focus("fight", "the next tile takes the keyboard");
    shell.capture("screen-tile-tabs__last-tab__960x1080");
    shell.press("ctrl-z");
    file.expect_bytes(one.as_bytes(), "Undo restores the last tab with its tile");
    // Notes has its own Party tile with the very same IDs. Neither key can
    // change Table on the first press once the named result has gone.
    remove_tab(&mut shell, "Party");
    let removed = file.read().unwrap();
    assert_ne!(removed, one.as_bytes());
    shell.click(Query::under("current-result", "Dismiss this message"));
    shell.press("ctrl-2 alt-2");
    shell.expect_tile_focus("party", "the Party on Notes");
    for (key, verb, before, after) in [
        ("ctrl-z", "undo", removed.as_slice(), one.as_bytes()),
        ("ctrl-shift-z", "redo", one.as_bytes(), removed.as_slice()),
    ] {
        shell.press(key);
        file.expect_bytes(before, "the first press only names the hidden change");
        shell.expect_contains(&format!(
            "Removed “Party” in Table, column 1, row 1. Press again to {verb}."
        ));
        shell.press(key);
        file.expect_bytes(after, "the second press changes Table alone");
        shell.expect_grid("Notes", "Play keeps the other grid");
        shell.expect_tile_focus("party", "the other Party keeps the keyboard");
    }
    let button = "Undo remove tile “Party”";
    if !shell.has_target(button) {
        shell.click("Recent actions");
    }
    shell.click(button);
    file.expect_bytes(one.as_bytes(), "the named button needs no confirmation");
    shell.press("ctrl-1");
    // An empty tile in a hand-written file can still be removed on its own.
    let old = one.replace(r#"{ "id": "view", "kind": "party" }"#, "");
    write_screen(&mut shell, &old);
    shell.expect_tile_text("party", "No tabs.", "an empty tile");
    let empty = file.read().unwrap();
    shell.click("Remove empty tile");
    assert_eq!(
        place_of(&mut shell, "party").map(|place| place.span.cols),
        Some(8)
    );
    shell.click("Undo remove tile “Empty tile”");
    file.expect_bytes(&empty, "Undo");
    shell.click_through(&["Remove empty tile", "Undo remove tile “Empty tile”"]);

    // A tab with one more button takes room from the names. They come back with the first tab.
    let mut shell = at("screen-tabs-again", crate::gui::WINDOW_SIZE);
    harbour(&mut shell);
    let five = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "many", "col": 0, "row": 0, "cols": 4, "rows": 6, "tabs": [
            { "id": "due", "kind": "due" }, { "id": "party", "kind": "party" },
            { "id": "fight", "kind": "run" }, { "id": "rolls", "kind": "rolls" },
            { "id": "log", "kind": "section", "heading": "What happened" } ] } ] } ] }"#;
    write_screen(&mut shell, five);
    let tabs = |shell: &mut Shell| {
        let names = ["Due", "Party", "Fight", "Rolls", "What happened"];
        names.map(|name| shell.expect_unclipped(&format!("tab {name}")))
    };
    let before = tabs(&mut shell);
    shell.press("alt-1 ctrl-shift-tab");
    shell.expect_tab_of("many", "What happened", "the last tab");
    assert!(shell.has_target("4 more"), "its button takes the room");
    shell.press("ctrl-tab");
    shell.expect_tab_of("many", "Due", "the first tab again");
    assert_eq!(tabs(&mut shell), before, "all names are back");
}

/// Two Section tabs on one note in one tile: each has its own caret, and a composition keeps its
/// tab in front.
#[test]
fn section_tabs_keep_their_carets_and_a_composition() {
    const WORDS: &str = "## What happened\n\nWolves.\n\n## Open threads\n\n- Who?\n";
    const FILE: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "note", "col": 0, "row": 0, "cols": 6, "rows": 6, "tabs": [
          { "id": "happened", "kind": "section", "heading": "What happened" } ] } ] } ] }"#;
    let mut shell = plain_session_screen("tile-tabs-compose", SIZES[0]);
    load_note(&mut shell, WORDS);
    write_screen(&mut shell, FILE);
    let file = shell.screen_file();
    // A heading that stands twice stops the tile, and no picker can choose it.
    let twice = format!("{WORDS}\n### What   *HAPPENED*\n\nThe tower.\n\n### Open threads\n");
    load_note(&mut shell, &twice);
    shell.expect_tile_text("note", "occurs more than once", "the tile stops");
    shell.press("alt-1 enter");
    shell.type_text("x");
    shell.expect_note(&twice, "nothing is typed into the first match");
    shell.click_through(&["Add tab", "Section"]);
    shell.click("id:screen-section-heading-choice-Open threads");
    shell.expect_unclipped("Headings");
    shell.press("escape");
    shell.click_through(&["Change section…", "Choose another note…"]);
    shell.replace_in("id:screen-section-heading", "WHAT    happened");
    shell.click("id:screen-settings-save");
    shell.expect_unclipped("id:screen-section-heading");
    shell.click("Cancel");
    file.expect_bytes(FILE.as_bytes(), "nothing is written");
    load_note(&mut shell, WORDS);

    shell.click_through(&["Add tab", "Section"]);
    shell.capture("screen-section-picker__01-add__960x1080");
    // A sync puts a heading above the chosen one: Enter still takes the chosen one.
    shell.press("down");
    load_note(&mut shell, &format!("## Rumours\n\nTwo.\n\n{WORDS}"));
    shell.press("enter");
    shell.expect_tab_of("note", "Open threads", "the new tab");
    shell.click("tab What happened");
    shell.press("alt-1 enter");
    shell.type_text("Rain");
    let edited = section_strip(&mut shell, "note", "Open threads", "Edited");
    shell.expect_unclipped(in_table("note", "Change section…"));
    let note = editor(&mut shell, "note").expect("the editor");
    super::sections::compose(&mut shell, "note", "か");
    shell.press("ctrl-tab");
    shell.expect_tab_of("note", "What happened", "a composition keeps its tab");
    super::sections::commit(&mut shell, "note", "楓");
    assert!(note_words(&mut shell).contains("Rain楓"));
    let caret = shell.inspect(|cx| note.caret(cx));
    shell.press("ctrl-tab enter");
    shell.expect_tab_of("note", "Open threads", "then the key works");
    shell.type_text("Ask.");
    shell.click("tab What happened");
    assert_eq!(
        shell.inspect(|cx| note.caret(cx)),
        caret,
        "each tab has its caret"
    );
    shell.press("alt-1 enter ctrl-s");
    let saved = section_strip(&mut shell, "note", "Open threads", "Saved");
    assert_eq!(edited, saved, "the title stays still when the note saves");
    shell.hint_at(saved.center(), "Saved");
}

const ROWS_SCREEN: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
    { "id": "narrow", "col": 0, "row": 0, "cols": 3, "rows": 4, "tabs": [{ "id": "view", "kind": "test-rows" }] },
    { "id": "wide", "col": 3, "row": 0, "cols": 7, "rows": 4, "tabs": [{ "id": "view", "kind": "test-rows" }] } ] } ] }"#;

/// The rows contract, with a test kind's rows: the keyboard follows the item, not the place.
#[test]
fn rows_follow_their_items_in_a_tile() {
    use rows::{Parts, pressed};
    let parts = |act: bool, link: bool, aside: bool| Parts { act, link, aside };
    let set = |shell: &mut Shell, rows: &[(&str, Parts)]| {
        rows::set(rows);
        shell.update(|_, _, cx| cx.notify());
    };
    let (a, b, c) = (
        parts(true, true, false),
        parts(false, true, true),
        parts(true, false, false),
    );
    let mut shell = at("screen-rows", SIZES[0]);
    playing(&mut shell);
    rows::set(&[("a", a), ("b", b), ("c", c)]);
    write_screen(&mut shell, ROWS_SCREEN);
    let link = "id:screen-row-link-table-4:wide-view-a~1of1";
    shell.click(link);
    assert_eq!(pressed(), ["link a"], "a link runs only its own act");
    shell.click("id:screen-row-act-table-4:wide-view-a~1of1");
    assert_eq!(pressed(), ["go a"]);
    let row = row_press(&mut shell, "table", "wide", 0);
    let row = shell.bounds(&row).unwrap();
    let on = shell.expect_unclipped(link).center();
    let off = gpui::point(row.left() + px(6.), row.center().y);
    for (input, at) in [(Down, on), (Move, off), (Up, off)] {
        shell.mouse(input, at, Modifiers::default());
    }
    assert!(pressed().is_empty(), "a press given up runs nothing");

    shell.press("alt-2 down down tab");
    set(
        &mut shell,
        &[("a", a), ("b", parts(false, false, true)), ("c", c)],
    );
    shell.expect_row(1, "b's link went: its row has the keyboard");
    shell.press("up");
    set(&mut shell, &[("c", c), ("b", b), ("a", a)]);
    shell.expect_row(2, "the keyboard stays on a");
    shell.press("enter");
    assert_eq!(pressed(), ["act a"]);
    set(&mut shell, &[("c", c), ("b", b)]);
    assert!(tile_has_keyboard(&mut shell, "wide"), "a went");
    set(&mut shell, &[("x", c), ("x", c)]);
    assert_eq!(row_ids(&mut shell, "table", "wide"), ["x~1of2", "x~2of2"]);
    shell.press("down down");
    set(&mut shell, &[("x", c)]);
    assert!(
        tile_has_keyboard(&mut shell, "wide"),
        "which one is left is not known"
    );
    shell.press("enter");
    assert!(pressed().is_empty());
}
