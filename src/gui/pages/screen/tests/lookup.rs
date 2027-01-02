//! The Lookup tile: the window's one Lookup, in the grid in place of the side panel.
use super::*;
use crate::gui::pages::reader::entry::quiet_frame;
use crate::gui::pages::world::tests::{compare_stopped_save, whole_line_that_differs};
use crate::lookup::{Place, SEARCH_NAME};

#[test]
fn the_lookup_tile_is_the_windows_lookup() {
    let mut shell = at("screen-lookup", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    let look = tile(&mut shell, "Lookup");
    shell.expect_lookup(Place::Tile, "the built-in grid has it");
    shell.press("ctrl-k");
    shell.expect_tile_focus("lookup", "Ctrl+K gives the tile the keyboard");
    assert!(
        !side_panel(&mut shell) && !shell.lookup_open(),
        "no panel opens"
    );
    shell.type_text("goblin");
    let goblin = shell.lookup_entry_name().expect("the best match opens");
    assert_eq!(quiet_frame(&mut shell, "the Lookup tile"), Ok(()));
    shell.capture("screen-lookup__01-entry__1920x1080");
    shell.press("f6 ctrl-k");
    shell.type_text("minion");
    assert_eq!(shell.lookup_query(), "minion", "Ctrl+K selects the search");
    let minion = shell.lookup_entry_name().unwrap();
    // Escape goes back to the place of the last Ctrl+K, and not of an older one.
    for tile in ["alt-1", "alt-2"] {
        shell.press(tile);
        let from = crate::gui::kit::probe::focused();
        assert!(from.is_some(), "{tile}");
        shell.press("ctrl-k");
        shell.expect_tile_focus("lookup", "Ctrl+K");
        // The first one closes the list of results.
        shell.press("escape escape");
        assert_eq!(crate::gui::kit::probe::focused(), from, "{tile}");
    }

    // Back and Forward: the tile's own buttons, Alt+Left, and the mouse over the tile.
    let other = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let mut entries = index.items.iter().map(|item| &item.entry);
        entries.find(|entry| entry.name == "Ashfall").unwrap().id
    });
    shell.update_app(|app| app.lookup.open_id(other));
    shell.click("id:lookup-tile-back");
    shell.expect_entry(&minion, "the tile's Back");
    shell.click("id:lookup-tile-forward");
    shell.expect_entry("Ashfall", "the tile's Forward");
    shell.press("alt-4 alt-left");
    shell.expect_entry(&minion, "Alt+Left is Lookup's Back in the tile");
    let title = gpui::point(look.left() + px(40.), look.top() + px(12.));
    let forward = gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward);
    shell.button_at(title, forward, Modifiers::default());
    shell.expect_entry("Ashfall", "the side button over the tile steps Lookup");
    assert_eq!(shell.page(), Page::Screen, "not the window");

    // Trackers show in the same tile, and Lookup comes back with its entry.
    shell.press("ctrl-t");
    assert!(shell.trackers_open() && !side_panel(&mut shell));
    shell.press("ctrl-t escape");
    shell.expect_entry(
        "Ashfall",
        "Ctrl+T again goes back, and Escape closes nothing",
    );
    shell.click("id:nav-trackers");
    shell.click("id:nav-lookup");
    assert!(!shell.trackers_open() && !side_panel(&mut shell));
    shell.expect_lookup(Place::Tile, "the rail's Lookup is the tile");

    // Arrange shows the entry only. The shortcuts offer a way back to Play.
    shell.click("Arrange");
    shell.expect_lookup(Place::Arranged, "a preview");
    shell.expect_tile_text("lookup", "Ashfall", "the preview");
    shell.expect_no_target("id:lookup-tile-back", "the preview has no Back");
    shell.press("ctrl-k");
    shell.expect_unclipped("Done and open Lookup");
    shell.press("ctrl-t");
    assert!(!shell.trackers_open() && !side_panel(&mut shell));
    shell.click("Done and open Trackers");
    assert!(shell.trackers_open() && !arranging(&mut shell));
    assert_ne!(goblin, minion);
}

#[test]
fn arranging_lookup_keeps_the_same_creatures_count_and_result() {
    use crate::gui::pages::lookup::tests::read;
    let mut shell = plain_session_screen("screen-lookup-count", SIZES[1]);
    shell.expect_index();
    read(&mut shell, "Aboleth");
    shell.replace_in("How many to fight", "3");
    shell.click("Add 3 × Aboleth to an encounter…");
    shell.click("Add to Shrine of Cinders");
    shell.expect_unclipped("Undo add Aboleth");
    shell.click("Arrange");
    shell.expect_lookup(Place::Arranged, "the preview still has the creature");
    shell.click("Done");
    shell.expect_entry("Aboleth", "back in the same tile");
    shell.capture_step("screen-lookup-count__01-after-arrange");
    shell.expect_unclipped("Start a fight with 3 × Aboleth");
    // A return to the reader never replays a timed message.
    shell.click("Recent actions");
    shell.expect_unclipped("Undo add Aboleth");
    shell.click("Undo add Aboleth");
    shell.expect_no_target("Undo add Aboleth", "the addition was undone");
    read(&mut shell, "Guard");
    read(&mut shell, "Aboleth");
    shell.expect_unclipped("Start a fight with Aboleth");
}

#[test]
fn lookup_follows_the_grid_and_the_page() {
    let mut shell = playing_screen("screen-lookup-grids", SIZES[1], LOOKUP_GRIDS);
    shell.expect_index();
    shell.press("ctrl-k");
    shell.type_text("goblin");
    let goblin = shell.lookup_entry_name().expect("an entry");
    shell.press("ctrl-2");
    shell.expect_lookup(Place::Closed, "no tile, no panel");
    shell.press("ctrl-k");
    shell.expect_lookup(Place::Panel, "Ctrl+K opens the panel");
    assert_eq!(shell.lookup_query(), "goblin", "with the tile's search");
    shell.expect_entry(&goblin, "and its entry");
    shell.press("ctrl-1");
    shell.expect_lookup(Place::Tile, "the tile's grid");
    assert!(!side_panel(&mut shell), "has no panel");
    shell.press("ctrl-2");
    shell.expect_lookup(Place::Panel, "the panel comes back as the DM left it");
    shell.press("ctrl-k escape");
    shell.expect_lookup(Place::Closed, "Escape closes it");
    shell.press("ctrl-1");
    shell.click("Session");
    shell.expect_lookup(Place::Closed, "no panel on another page");
    shell.click("DM screen");
    assert_eq!(shell.lookup_query(), "goblin");
    shell.expect_entry(&goblin, "the search and the entry stay");

    // A found session note keeps its reading place when Lookup changes its host.
    new_session(&mut shell);
    let line = |at| format!("Line {at}: the ferry waits at the Quillback ford.\n\n");
    let long: String = (1..=80).map(line).collect();
    load_note(&mut shell, &format!("# Session\n\n{long}"));
    shell.press("ctrl-2 ctrl-1");
    shell.update_and_notify(|root| root.app.lookup.set_query("quillback"));
    let scroll = |shell: &mut Shell| {
        shell.read(|root| root.pages.lookup.written.as_ref().unwrap().scroll.clone())
    };
    scroll(&mut shell).set_offset(gpui::point(px(0.), px(-240.)));
    shell.update_and_notify(|_| {});
    shell.press("ctrl-2 ctrl-k");
    shell.expect_lookup(Place::Panel, "the found note is in the panel");
    assert_eq!(scroll(&mut shell).offset().y, px(-240.));
    shell.capture("screen-lookup-grids__01-panel__1920x1080");

    // The first grid has a place for Lookup and no log to take the session's words.
    shell.press("ctrl-w ctrl-1");
    shell.click("Encounters");
    shell.press("ctrl-j");
    shell.expect_unclipped("Note text");
    shell.press("ctrl-k");
    shell.expect_unclipped("Notes (waiting)");
    shell.click("DM screen");
    shell.expect_lookup(Place::Tile, "the grid takes Lookup");
    shell.settle();
    shell.capture("screen-lookup-grids__02-notes__1920x1080");
    shell.expect_unclipped("Close Notes");
    shell.click("Encounters");
    shell.expect_lookup(Place::Panel, "the panel takes Lookup again");
    shell.expect_unclipped("Notes (waiting)");
    shell.press("ctrl-w");
    shell.expect_unclipped("Close Notes");
}

#[test]
fn image_import_in_lookup_can_restart_in_the_panel() {
    image_import("lookup-image-to-panel", Place::Tile, Place::Panel);
}

#[test]
fn image_import_in_lookup_can_restart_in_the_tile() {
    image_import("lookup-image-to-tile", Place::Panel, Place::Tile);
}

#[test]
fn image_import_in_lookup_keeps_the_first_drop_in_the_same_panel() {
    image_import("lookup-image-stays", Place::Panel, Place::Panel);
}

fn image_import(name: &str, from: Place, to: Place) {
    let mut shell = playing_screen(name, SIZES[1], LOOKUP_GRIDS);
    let file = "Locations/Quay.md";
    let body = "By the ford.\n";
    let quay = shell.flat_note(file, "splat_type: location", body);
    shell.reload_index(Some(quay));
    let campaign = shell.campaign();
    let path = campaign.path.join(file);
    let before = fs::read(&path).unwrap();
    let retry = campaign.path.parent().unwrap().join("Bridge.png");
    image::RgbImage::from_pixel(24, 24, image::Rgb([120, 80, 10]))
        .save(&retry)
        .unwrap();
    // Open the panel first so it returns when the DM leaves the tile.
    shell.click("Timeline");
    shell.press("ctrl-k");
    shell.insert_text("Quay");
    shell.press("enter");
    shell.click(if from == Place::Tile {
        "DM screen"
    } else {
        "Library"
    });
    shell.expect_lookup(from, "the first drop");
    let editor = |root: &SplatRoot| root.pages.lookup.jump.editor(campaign.id, quay);
    let note = shell.read(editor);
    let visit = shell.read_app(|app| app.lookup.here.seen.passage);
    let destination = |place| {
        if place == Place::Tile {
            ("ctrl-alt-1", Page::Screen)
        } else {
            ("ctrl-alt-5", Page::World)
        }
    };
    let (key, page) = destination(to);
    let first = shell.change_page_during_drop(&note, &path, key, Some(&retry));
    assert_eq!(shell.page(), page);
    shell.expect_lookup(to, "the retry");
    assert!(shell.read(editor) == note);
    assert_eq!(shell.read_app(|app| app.lookup.here.seen.passage), visit);
    assert!(!shell.read_window(|window, cx| note.focused(window, cx)));
    let moved = "Lookup moved between its tile and the side panel.";
    let busy = "The previous import was still in progress. Try again.";
    let (added, skipped, source, why) = if from == to {
        ("Ford.png", "Bridge.png", first, busy)
    } else {
        ("Bridge.png", "Ford.png", retry, moved)
    };
    let expected = format!("By the ![[Locations/{added}]]ford.\n");
    assert_eq!(
        shell.inspect(|cx| note.read(cx).words.to_string()),
        expected
    );
    let copy = path.with_file_name(added);
    assert_eq!(fs::read(&copy).unwrap(), fs::read(source).unwrap());
    assert!(!path.with_file_name(skipped).exists());
    shell.expect_words(&format!(
        "Splat skipped 1 image (“{skipped}”) for “{file}”. {why}"
    ));
    shell.expect_absent(if from == to { moved } else { busy }, "the correct reason");
    shell.expect_unclipped("Window results");
    shell.capture_step(name);
    shell.click("id:older-results");
    shell.click(&format!("Undo add “{added}”"));
    assert_eq!(shell.inspect(|cx| note.read(cx).words.to_string()), body);
    assert!(!copy.exists());
    shell.update(|_, window, cx| note.focus(window, cx));
    shell.press("ctrl-s");
    assert_eq!(fs::read(&path).unwrap(), before);

    if from != to {
        // Go back without a retry. The first drop must stop even if no second drop displaces it.
        shell.press("f6");
        let (key, page) = destination(from);
        shell.change_page_during_drop(&note, &path, key, None);
        assert_eq!(shell.page(), page);
        shell.expect_lookup(from, "back where the first drop started");
        shell.expect_words(&format!(
            "Splat skipped 1 image (“Ford.png”) for “{file}”. {moved} Try again."
        ));
        shell.expect_unclipped("Window results");
        shell.capture_step(&format!("{name}-return"));
        assert!(!path.with_file_name("Ford.png").exists());
        assert_eq!(shell.inspect(|cx| note.read(cx).words.to_string()), body);
    }
}

#[test]
fn a_second_lookup_tile_says_so_and_can_go() {
    const TWO: &str = r#"{ "version": 2, "grids": [ { "id": "t", "name": "Table", "tiles": [
        { "id": "look", "col": 0, "row": 0, "cols": 4, "rows": 6, "tabs": [{ "id": "view", "kind": "lookup" }] },
        { "id": "more", "col": 4, "row": 0, "cols": 8, "rows": 8, "tabs": [
            { "id": "second", "kind": "lookup" }, { "id": "other", "kind": "party" }] } ] } ] }"#;
    let small = crate::gui::WINDOW_MIN_SIZE;
    let mut shell = playing_screen("screen-lookup-second", small, TWO);
    shell.expect_index();
    shell.press("ctrl-k");
    shell.type_text("goblin");
    shell.expect_tile_focus("look", "the first tile is the live one");
    shell.press("down down down");
    shell.expect_unclipped("id:lookup-result-3");
    let words = "This grid has another Lookup tile. A grid shows one.";
    shell.expect_painted(words, "the second says so");
    let chosen = shell.lookup_entry_name().unwrap();
    let file = shell.screen_file();
    shell.click("Remove this tab");
    shell.expect_unclipped("Tab actions for Party");
    shell.click("Undo remove tab “Lookup”");
    file.expect_bytes(TWO.as_bytes(), "Undo gives the exact bytes back");

    let alone = TWO.replace(r#", { "id": "other", "kind": "party" }"#, "");
    write_screen(&mut shell, &alone);
    shell.click("Remove this tile");
    shell.expect_absent(words, "the second tile is gone");
    shell.click("Undo remove tile “Lookup”");
    file.expect_bytes(alone.as_bytes(), "its Undo");
    shell.expect_entry(&chosen, "the live tile keeps its entry");
    assert!(shell.lookup_query() == "goblin" && shell.has_target(SEARCH_NAME));
    shell.press("ctrl-k");
    shell.type_text("Guard");
    shell.press("enter");
    shell.expect_entry("Guard", "the creature in the narrow tile");
    // This tile has less room than the panel. Pin stays available in the menu.
    shell.expect_no_target("Pin to DM screen", "it would take a line of its own");
    let name = shell.lookup_entry_name().unwrap();
    shell.click(&format!("More actions for {name}"));
    shell.expect_unclipped(Query::menu("Pin to DM screen…"));
    shell.capture_step("screen-lookup-second-pin-menu");
    shell.press("escape");
    shell.expect_no_target("Pin to DM screen…", "Escape closes the menu");
}

/// The starter grid's tile in the smallest window: the message and a comparison scroll together.
#[test]
fn a_stopped_save_keeps_its_choices_in_the_tile() {
    let mut shell = at("screen-lookup-stopped", (960., 640.));
    shell.flat_note("NPCs/Iselle.md", "splat_type: npc", "She rows the ferry.\n");
    shell.reload_index(None);
    new_session(&mut shell);
    crate::gui::pages::lookup::tests::read(&mut shell, "Iselle");
    shell.expect_lookup(Place::Tile, "the starter grid has it");
    shell.click("Text");
    shell.press("ctrl-end");
    shell.type_text("Mine.");
    let path = shell.campaign().path.join("NPCs/Iselle.md");
    let words = fs::read_to_string(&path).unwrap();
    fs::write(&path, words + "Theirs.\n").unwrap();
    shell.press("ctrl-s");
    shell.settle();
    let choice = compare_stopped_save(&mut shell);
    shell.capture("screen-lookup-stopped__01-compared__960x640");
    let down = gpui::ScrollDelta::Lines(gpui::point(0., -1000.));
    shell.scroll(choice.center(), down, Default::default());
    whole_line_that_differs(&mut shell);
    shell.capture("screen-lookup-stopped__02-scrolled__960x640");
}
