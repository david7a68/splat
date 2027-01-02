//! Arrange: tiles, tabs and grids by the pointer and by the keys, each with its Undo.
use super::*;
use crate::gui::harness::MouseInput::{Down, Move, Up};

const PLACES: &str = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
  { "id": "party", "col": 0, "row": 0, "cols": 4, "rows": 3, "tabs": [{ "id": "view", "kind": "party" }] },
  { "id": "fight", "col": 4, "row": 0, "cols": 3, "rows": 2, "tabs": [{ "id": "view", "kind": "run" }] },
  { "id": "what-happened", "col": 7, "row": 0, "cols": 4, "rows": 5, "tabs": [{ "id": "view", "kind": "section",
    "heading": "What happened" }] } ] } ] }"#;

fn arranged(name: &str, window: (f32, f32), file: &str) -> Shell {
    let mut shell = playing_screen(name, window, file);
    shell.click("Arrange");
    shell
}

/// The form has the name of the new grid.
pub(super) fn add_grid(shell: &mut Shell) {
    shell.click("Add grid");
    shell.press("enter");
}

#[track_caller]
fn expect_place(shell: &mut Shell, tile: &str, place: crate::screen::Place, why: &str) {
    assert_eq!(place_of(shell, tile), Some(place), "{why}");
}

/// The size of one column and of one row, each with its gap, from tiles of `PLACES`.
fn cell(shell: &mut Shell) -> (Pixels, Pixels) {
    let (party, fight) = (tile(shell, "Party").size, tile(shell, "Fight").size);
    (party.width - fight.width, party.height - fight.height)
}

#[test]
fn the_pointer_moves_swaps_and_resizes_tiles() {
    let mut shell = arranged("screen-arrange", SIZES[1], PLACES);
    let none = Modifiers::default();
    let file = shell.screen_file();
    let from = place_of(&mut shell, "fight").unwrap();
    let fight = shell.expect_unclipped("move Fight").center();
    let party = shell.expect_unclipped("move Party").center();
    let (column, row) = cell(&mut shell);
    shell.expect_no_target("id:screen-table-5:fight-view-open-fight", "a preview only");

    let free = gpui::point(fight.x + column, fight.y + row * 5.);
    shell.mouse(Down, fight, none);
    shell.mouse(Move, free, none);
    shell.expect_unclipped("drag outline");
    shell.capture("screen-arrange__01-drag__1920x1080");
    shell.mouse(Up, free, none);
    let moved = place_of(&mut shell, "fight").unwrap();
    assert_eq!((moved.col, moved.row), (from.col + 1, from.row + 5));
    assert!(footer_words(&mut shell).contains("Moved “Fight” in Table, column 6, row 6."));
    shell.click("Undo move “Fight”");
    file.expect_bytes(PLACES.as_bytes(), "Undo gives the exact bytes back");

    shell.mouse(Down, fight, none);
    shell.mouse(Move, party, none);
    shell.expect_unclipped("drag outline swap");
    shell.mouse(Up, party, none);
    expect_place(&mut shell, "party", from, "over one tile, a swap");
    shell.press("ctrl-z");
    expect_place(&mut shell, "fight", from, "Ctrl+Z puts both back");

    let handle = shell.expect_bounds("resize Fight", "the handle").center();
    let lower = gpui::point(handle.x, handle.y + row * 2.);
    shell.mouse(Down, handle, none);
    shell.mouse(Move, lower, none);
    shell.press("escape");
    shell.mouse(Up, lower, none);
    file.expect_bytes(PLACES.as_bytes(), "Escape drops the drag");
    assert!(arranging(&mut shell), "and Arrange stays");
    shell.mouse(Down, handle, none);
    shell.mouse(Move, lower, none);
    shell.mouse(Up, lower, none);
    assert_eq!(
        place_of(&mut shell, "fight").unwrap().span.rows,
        from.span.rows + 2
    );
    shell.press("ctrl-z");

    // The tile beside it stops the handle. The edge between them moves both.
    let wider = gpui::point(handle.x + column * 2., handle.y);
    shell.mouse(Down, handle, none);
    shell.mouse(Move, wider, none);
    shell.expect_unclipped("drag outline stopped");
    shell.expect_painted("Stops at “What happened”", "why it does not follow");
    shell.capture("screen-arrange__02-stopped__1920x1080");
    shell.mouse(Up, wider, none);
    file.expect_bytes(PLACES.as_bytes(), "nothing changed");
    shell.expect_painted("Drag the edge between them.", "the way on");
    let edge = "edge of “Fight” and “What happened”";
    let edge = shell.expect_bounds(edge, "the edge").center();
    let to = gpui::point(edge.x + column, edge.y);
    shell.mouse(Down, edge, none);
    shell.mouse(Move, to, none);
    shell.capture("screen-arrange__03-edge__1920x1080");
    shell.mouse(Up, to, none);
    let places = ["fight", "what-happened"].map(|tile| place_of(&mut shell, tile).unwrap());
    let places = places.map(|place| (place.col, place.span.cols));
    assert_eq!(places, [(4, 4), (8, 3)]);
    shell.click("Undo resize “Fight” and “What happened”");
    file.expect_bytes(PLACES.as_bytes(), "one Undo for both");

    // A free cell takes a new tile.
    shell.mouse(Move, free, none);
    shell.capture("screen-arrange__04-free__1920x1080");
    shell.click_through(&["Add tile here", "Empty tile"]);
    let new = focused_tile(&mut shell).expect("the new tile");
    let new = place_of(&mut shell, &new).unwrap();
    let cell = (from.col + 2, from.row + 6);
    assert!(
        (new.col..new.col + new.span.cols).contains(&cell.0),
        "{new:?}"
    );
    assert!((new.row..new.end_row()).contains(&cell.1), "{new:?}");
    shell.press("ctrl-z");
    file.expect_bytes(PLACES.as_bytes(), "Undo of the tile");
}

/// A change of one tile leaves the others as they are, and `Done` gives back the view.
#[test]
fn arrange_holds_the_rows_and_gives_the_view_back() {
    let mut shell = at("screen-arrange-view", crate::gui::WINDOW_SIZE);
    harbour(&mut shell);
    let party = tile_box(&mut shell, "party");
    shell.click_through(&["Arrange", "Done"]);
    assert_eq!(tile_box(&mut shell, "party"), party);
    shell.expect_tile_focus("party", "with nothing moved, the first tile in view");
    shell.click_through(&["Arrange", "Remove tile “Fights and groups”"]);
    assert_eq!(tile_box(&mut shell, "party"), party, "one tile less");
    shell.expect_tile_focus("lookup", "the next tile");
    shell.press("down down down");
    let rows = tile_box(&mut shell, "lookup").size.height;
    assert!(
        tile_box(&mut shell, "party").top() < party.top(),
        "it scrolled"
    );
    shell.click("Done");
    let fitted = tile_box(&mut shell, "party");
    assert_eq!(fitted.top(), party.top(), "the view from before");
    assert!(tile_box(&mut shell, "lookup").size.height < rows);
    for tile in ["party", "current-scene", "what-happened", "lookup"] {
        shell.expect_unclipped(&*format!("id:screen-tile-table-{tile}-box"));
    }
    shell.expect_tile_focus("lookup", "the tile that had it in Arrange");
    shell.capture("screen-arrange-view__01-done__1200x800");
    shell.click_through(&["Arrange", "Remove tile “What happened +1”"]);
    shell.click_through(&["Remove tile “Lookup”", "Remove tile “Current section”"]);
    shell.click("Done");
    let grown = tile_box(&mut shell, "party").size.height;
    assert!(grown > party.size.height, "fewer rows grow into the room");

    // No tile: the button that opened Arrange has the keyboard.
    shell.click("Arrange");
    add_grid(&mut shell);
    shell.click("Done");
    shell.press("enter");
    assert!(arranging(&mut shell));

    // A grid that scrolls stays between its two pages of tiles, where no tile is whole.
    let mut shell = at("screen-arrange-scroll", crate::gui::WINDOW_MIN_SIZE);
    harbour(&mut shell);
    write_screen(&mut shell, super::placement::TALL);
    let top = tile_box(&mut shell, "party").top();
    let between = gpui::point(px(0.), px(-230.));
    shell.update_and_notify(move |root| {
        root.pages.screen.grid("table").scroll.set_offset(between);
    });
    shell.click("Arrange");
    shell.press("alt-down");
    assert_ne!(tile_box(&mut shell, "party").top(), top + between.y);
    shell.press("escape");
    assert_eq!(tile_box(&mut shell, "party").top(), top + between.y);
    shell.expect_tile_focus("clues", "the first title in view");
    shell.click_through(&["Arrange", "Done"]);
    assert_eq!(tile_box(&mut shell, "party").top(), top + between.y);
    shell.expect_tile_focus("clues", "the tile that had it in play");

    // The view from before shows a strip of the new tile. It moves to show the title. A tile of
    // three rows is too small to take Lookup as a tab.
    shell.update_app(|app| app.screen_kept.row_height = Some(164));
    let low = super::play::THREE.replace("\"rows\": 4", "\"rows\": 3");
    for ends in ["Done", "escape"] {
        write_screen(&mut shell, &low);
        shell.click("Arrange");
        shell.choose_menu("Add tile", "Lookup");
        match ends {
            "Done" => shell.click(ends),
            _ => shell.press(ends),
        }
        assert!(!arranging(&mut shell), "{ends}");
        let new = focused_tile(&mut shell).expect("the new tile");
        let (seen, scrolls) = super::placement::in_view(&mut shell);
        let titled = seen.iter().any(|(tile, _)| *tile == new);
        assert!(scrolls && titled, "{ends}: {new} in {seen:?}");
        let scroll = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.clone());
        let top = tile_box(&mut shell, &new).top() - scroll.offset().y;
        let strip = scroll.bounds().bottom() - top;
        assert!(strip > px(0.) && strip < px(28.), "{ends}: {strip:?}");
    }

    // A title is in view although no whole row of its tile is.
    write_screen(&mut shell, FAR);
    shell.update_and_notify(|root| {
        root.app.screen_kept.row_height = Some(112);
        root.pages
            .screen
            .grid("table")
            .scroll
            .set_offset(gpui::point(px(0.), px(-300.)));
    });
    let fight = tile_box(&mut shell, "fight");
    shell.click_through(&["Arrange", "Done"]);
    assert_eq!(tile_box(&mut shell, "fight"), fight, "the view stays");
    shell.expect_tile_focus("fight", "its title is in view");
}

/// Two short tiles with four free rows between them.
const FAR: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":4,"rows":2,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"fight","col":0,"row":6,"cols":4,"rows":2,"tabs":[{"id":"view","kind":"run"}]}]}]}"#;

/// A tile that has the entry cannot take it again: the second copy goes in another one.
#[test]
fn an_entry_can_be_added_a_second_time() {
    let mut shell = world_at("screen-arrange-twice", crate::gui::WINDOW_SIZE);
    playing(&mut shell);
    shell.expect_index();
    shell.screen_reader();
    shell.click("Arrange");
    shell.click_through(&["Add tile", "Entry"]);
    shell.type_text("goblin");
    let first = shell.target_starting("Goblin Boss · ");
    shell.expect_accessible_toggle("Button", &first, "True");
    shell.press("tab");
    shell.expect_focus("Clear search");
    shell.press("down");
    shell.expect_focus("Clear search");
    shell.expect_accessible_toggle("Button", &first, "True");
    shell.capture_step("screen-arrange-twice__entry-clear");
    shell.press("shift-tab up down");
    shell.expect_focus("Search entries to pin");
    let second = shell.target_starting("Goblin Minion · ");
    shell.expect_accessible_toggle("Button", &second, "True");
    shell.press("up");
    shell.expect_accessible_toggle("Button", &first, "True");
    tab_within(&mut shell, 12, "", "Cancel");
    shell.press("down");
    shell.expect_focus("Cancel");
    shell.expect_accessible_toggle("Button", &first, "True");
    shell.press("enter");

    for name in ["Verori", "Cinder Wolf", "Verori"] {
        shell.click_through(&["Add tile", "Entry"]);
        shell.type_text(name);
        shell.press("enter");
    }
    let file = shell.screen_file().read_to_string().unwrap();
    assert_eq!(file.matches("\"name\":\"Verori\"").count(), 2, "{file}");

    let pins = shell.read_app(|app| {
        let grid = &app.screen.screen().unwrap().grids[0];
        grid.tiles
            .iter()
            .filter(|tile| tile.title() == "Verori")
            .map(|tile| (tile.id.clone(), tile.place))
            .collect::<Vec<_>>()
    });
    assert_eq!(pins.len(), 2);
    let undo = |place: crate::screen::Place| {
        let address = format!("in Table, column {}, row {}", place.col + 1, place.row + 1);
        (
            format!("Pinned “Verori” to the DM screen, {address}."),
            format!("Undo pin “Verori” {address}"),
        )
    };
    let older = undo(pins[0].1);
    let newer = undo(pins[1].1);
    assert_ne!(older, newer);
    shell.click("Recent actions");
    for (words, action) in [&older, &newer] {
        shell.expect_painted(words, "the result identifies the tile");
        shell.expect_unclipped(action);
    }
    shell.click(&older.1);
    assert_eq!(
        place_of(&mut shell, &pins[0].0),
        None,
        "only the older pin was undone"
    );
    assert_eq!(place_of(&mut shell, &pins[1].0), Some(pins[1].1));
    shell.press("ctrl-shift-z");
    // Keep the same three pins. Automatic placement depends on the window size.
    let tile = format!("id:screen-tile-table-{}-box", pins[0].0);
    let check = |shell: &mut Shell| {
        shell.expect_tile_focus(&pins[0].0, "Redo returns to the older pin");
        let restored = shell.expect_unclipped(&tile);
        let bar = shell.expect_unclipped("Window results");
        assert!(!bar.intersects(&restored), "{bar:?} covers {restored:?}");
        shell.capture_layout("screen-arrange-twice__redo");
        restored.size
    };
    let compact = check(&mut shell);
    let [minimum, desktop, narrow, full, tall] = [
        crate::gui::WINDOW_MIN_SIZE,
        SIZES[1],
        SIZES[0],
        (3840., 2160.),
        (1920., 2160.),
    ]
    .map(|(width, height)| {
        shell.resize(width, height);
        check(&mut shell)
    });
    assert!(narrow.width < desktop.width && desktop.width < full.width);
    assert!(minimum.height < narrow.height && desktop.height < tall.height);
    assert!(compact.width < desktop.width && compact.height < desktop.height);
    let (width, height) = crate::gui::WINDOW_SIZE;
    shell.resize(width, height);
    shell
        .screen_file()
        .expect_bytes(file.as_bytes(), "Redo restores both distinct pins");

    shell.flat_note("Watch post.md", "splat_type: location", "A black flag.");
    shell.reload_index(None);
    shell.click_through(&["Add tile", "Entry"]);
    shell.type_text("Watch post");
    let row = shell.target_starting("Watch post · ");
    shell.expect_unclipped(&row);
    fs::remove_file(shell.campaign().path.join("Watch post.md")).unwrap();
    shell.press("enter");
    shell
        .screen_file()
        .expect_bytes(file.as_bytes(), "no empty tile or missing pin");
    shell.expect_focus("Search entries to pin");
    shell.expect_contains("Watch post.md");
    shell.capture_step("screen-arrange-entry-missing");
}

/// Events that arrive with no frame between them act on the grid shown at that moment.
#[test]
fn a_drag_ends_with_its_grid_and_its_measures() {
    let mut shell = arranged("screen-arrange-events", SIZES[1], PLACES);
    let none = Modifiers::default();
    let from = place_of(&mut shell, "fight").unwrap();
    let fight = shell.expect_bounds("move Fight", "the cover").center();
    let (_, row) = cell(&mut shell);
    let free = gpui::point(fight.x, fight.y + row * 4.);
    shell.pointer_batch(vec![button(true, fight), button(false, fight)]);
    shell.mouse(Move, free, none);
    shell.mouse(Up, free, none);
    expect_place(&mut shell, "fight", from, "a tap is no drag");
    // Lookup opens beside the page and changes the columns under the drag.
    shell.mouse(Down, fight, none);
    shell.mouse(Move, free, none);
    shell.pointer_batch(vec![keystroke("ctrl-k"), moved(free), button(false, free)]);
    assert!(side_panel(&mut shell) && arranging(&mut shell));
    expect_place(&mut shell, "fight", from, "its cells are gone");
    shell.click("Close Lookup");
    add_grid(&mut shell);
    shell.press("ctrl-1");
    shell.mouse(Down, fight, none);
    shell.mouse(Move, free, none);
    shell.pointer_batch(vec![keystroke("ctrl-2"), button(false, free)]);
    shell.expect_grid("Grid 2", "the key");
    expect_place(&mut shell, "fight", from, "the drag ended with its grid");
    shell.press("ctrl-1");
    let remove = shell.expect_unclipped("Remove tile “Fight”").center();
    shell.pointer_batch(vec![
        keystroke("ctrl-2"),
        button(true, remove),
        button(false, remove),
    ]);
    expect_place(&mut shell, "fight", from, "its grid is hidden");

    // The pointer held at the edge pans the grid until Escape.
    let tall = PLACES.replace(r#""col": 7, "row": 0"#, r#""col": 7, "row": 30"#);
    write_screen(&mut shell, &tall);
    let scroll = shell.read(|root| root.pages.screen.arrange.scroll.clone());
    let edge = gpui::point(fight.x, scroll.bounds().bottom() - XS);
    shell.mouse(Down, fight, none);
    shell.mouse(Move, edge, none);
    let start = scroll.offset().y;
    shell.asked_frames();
    assert!(scroll.offset().y < start);
    shell.press("escape");
    let stopped = scroll.offset();
    shell.asked_frames();
    assert_eq!(scroll.offset(), stopped);

    // A sync takes away the tile that stops a resize.
    write_screen(&mut shell, PLACES);
    let grip = shell.expect_bounds("resize Party", "the grip").center();
    let past = gpui::point(tile(&mut shell, "Fight").center().x, grip.y - row * 1.5);
    shell.mouse(Down, grip, none);
    shell.mouse(Move, past, none);
    shell.expect_bounds("drag outline stopped", "Fight is in the way");
    let lines = PLACES.lines().filter(|line| !line.contains("fight"));
    let outside = lines.collect::<Vec<_>>().join("\n");
    write_screen(&mut shell, &outside);
    shell.expect_no_target("drag outline stopped", "the resize ends");
    shell.mouse(Up, past, none);
    let file = shell.screen_file();
    file.expect_bytes(outside.as_bytes(), "and writes nothing");
}

#[test]
fn the_keys_move_resize_and_remove_a_tile() {
    let mut shell = arranged("screen-arrange-keys", crate::gui::WINDOW_MIN_SIZE, PLACES);
    let from = place_of(&mut shell, "party").unwrap();
    // The first tile has the keyboard from the start.
    shell.press("right");
    expect_place(&mut shell, "party", from, "taken cells");
    shell.expect_painted("Taken by “Fight”.", "why");
    shell.press("shift-right");
    let places = ["party", "fight"].map(|tile| place_of(&mut shell, tile).unwrap().span.cols);
    assert_eq!(places, [5, 2], "the tile beside it gives a column");
    shell.press("ctrl-z");
    expect_place(&mut shell, "party", from, "one Undo for both");
    shell.press("up down");
    assert_eq!(place_of(&mut shell, "party").unwrap().row, 1);
    shell.press("shift-down shift-left shift-left shift-left");
    let place = place_of(&mut shell, "party").unwrap();
    assert_eq!((place.span.cols, place.span.rows), (2, from.span.rows + 1));
    shell.expect_painted("This tile needs at least 2 columns", "the least span");
    shell.press("down down down down down down down down");
    shell.expect_unclipped("tile Party");
    shell.expect_tile_focus("party", "the page follows the tile");
    shell.press("delete");
    assert_eq!(place_of(&mut shell, "party"), None);
    shell.press("ctrl-z");
    assert_eq!(place_of(&mut shell, "party").unwrap().row, 9, "Undo");
    // The results of other tiles stay behind the newest one.
    shell.click("Remove tile “Fight”");
    shell.press("alt-2 up");
    shell.expect_no_target("Undo remove tile “Fight”", "only the newest shows");
    shell.click("1 older result");
    shell.click("Undo remove tile “Fight”");
    let row = place_of(&mut shell, "party").unwrap().row;
    assert_eq!(row, 8, "the move stays");
    assert!(place_of(&mut shell, "fight").is_some());
    shell.press("escape");
    assert!(!arranging(&mut shell), "Escape is Done");
}

/// The DM tries a layout and dislikes it. Ctrl+Z goes back one act at a time to the layout at the
/// start, and `Put the layout back` goes there in one press.
#[test]
fn one_history_leads_back_to_the_layout_at_the_start() {
    const BACK: &str = "Put the layout back";
    for (width, height) in [(960., 640.), (1200., 800.), (1920., 1080.)] {
        let mut shell = arranged("screen-arrange-history", (width, height), PLACES);
        let file = shell.screen_file();
        let places = |shell: &mut Shell| {
            ["party", "fight", "what-happened"].map(|tile| place_of(shell, tile))
        };
        let mut layouts = vec![places(&mut shell)];
        shell.click("Remove tile “Fight”");
        layouts.push(places(&mut shell));
        shell.press("alt-1 down down down");
        layouts.push(places(&mut shell));
        assert_eq!(layouts[2][0].unwrap().row, 3);
        shell.press("shift-down shift-down");
        layouts.push(places(&mut shell));
        shell.click("Tile actions for “Party”");
        shell.click(Query::menu("Swap with “What happened”"));
        layouts.push(places(&mut shell));
        add_grid(&mut shell);
        shell.expect_grid("Grid 2", "the new grid shows");
        shell.click("Add tile here");
        shell.click(Query::menu("Party"));
        shell.press("ctrl-1");
        shell.expect_grid("Table", "the key");
        let second = |shell: &mut Shell| {
            shell.read_app(|app| app.screen.screen().unwrap().grids[1].tiles.len())
        };
        assert_eq!(second(&mut shell), 1);
        shell.press("ctrl-z");
        assert_eq!(second(&mut shell), 0);
        shell.expect_grid("Grid 2", "the grid that changed");
        shell.expect_focus("Done");

        // The new grid goes, then each act on the tiles.
        for (at, layout) in layouts.iter().enumerate().rev() {
            shell.press("ctrl-z");
            assert_eq!(places(&mut shell), *layout, "back to {at}");
        }
        file.expect_bytes(PLACES.as_bytes(), "the DM's own file");
        shell.expect_tile_focus("fight", "the tile that came back");
        for layout in &layouts[1..] {
            shell.press("ctrl-shift-z");
            assert_eq!(places(&mut shell), *layout, "forward");
        }

        shell.expect_unclipped(BACK);
        shell.capture_step("screen-arrange-history__01-changed");
        shell.click(BACK);
        file.expect_bytes(PLACES.as_bytes(), "all at once");
        assert!(focused_tile(&mut shell).is_some(), "the arrows still act");
        shell.expect_unclipped("Undo put back the layout");
        shell.capture_step("screen-arrange-history__02-put-back");
        shell.press("ctrl-z");
        assert_eq!(places(&mut shell), layouts[4], "the changes are back");

        // A sync changes the file: the older steps stay as they are, and say why.
        let outside = PLACES.replace("Table", "Night");
        write_screen(&mut shell, &outside);
        shell.click(BACK);
        file.expect_bytes(outside.as_bytes(), "not over the outside change");
        shell.press("ctrl-z");
        shell.expect_painted("Nothing was put back. DM screen.json changed since.", "why");
        file.expect_bytes(outside.as_bytes(), "the outside change stays");
    }

    let mut shell = arranged("screen-hidden-layout", crate::gui::WINDOW_SIZE, TWO_GRIDS);
    let file = shell.screen_file();
    shell.press("down");
    let moved = file.read().unwrap();
    assert_ne!(moved, TWO_GRIDS.as_bytes());
    shell.click(BACK);
    file.expect_bytes(TWO_GRIDS.as_bytes(), "both grids are back");
    shell.press("ctrl-2");
    shell.click("Done");
    shell.expect_grid("Notes", "Table is hidden");
    for (key, verb, before, after) in [
        ("ctrl-z", "undo", TWO_GRIDS.as_bytes(), moved.as_slice()),
        (
            "ctrl-shift-z",
            "redo",
            moved.as_slice(),
            TWO_GRIDS.as_bytes(),
        ),
    ] {
        shell.press(key);
        file.expect_bytes(before, "the first press must not move a hidden tile");
        shell.expect_contains(&format!("Put back the layout. Press again to {verb}."));
        shell.press(key);
        file.expect_bytes(after, "the second press changes the layout");
        shell.expect_grid("Notes", "Play stays on Notes");
    }
}

/// `Split below` gives a half of the tile to an empty one, and Delete on a tab leaves the others.
#[test]
fn a_tile_splits_and_loses_one_tab() {
    const TABS: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"party","col":0,"row":0,"cols":5,"rows":6,"tabs":[
            {"id":"view","kind":"party"},{"id":"due","kind":"due"},{"id":"rolls","kind":"rolls"}]},
        {"id":"small","col":6,"row":0,"cols":3,"rows":2,"tabs":[{"id":"view","kind":"run"}]}]}]}"#;
    let mut shell = arranged("screen-arrange-split", crate::gui::WINDOW_SIZE, TABS);
    let file = shell.screen_file();
    shell.click("Tile actions for “Party +2”");
    shell.capture("screen-arrange-split__01-menu__1200x800");
    shell.expect_unclipped(Query::menu("Move tab left"));
    shell.expect_unclipped(Query::menu("Move tab right"));
    shell.click(Query::menu("Split below"));
    assert_eq!(place_of(&mut shell, "party").unwrap().span.rows, 3);
    let new = focused_tile(&mut shell).expect("the new tile");
    let place = place_of(&mut shell, &new).unwrap();
    assert_eq!((place.col, place.row, place.span.rows), (0, 3, 3));
    shell.press("ctrl-z");
    file.expect_bytes(TABS.as_bytes(), "Undo gives the room back");
    shell.click("Tile actions for “Fight”");
    shell.click(Query::menu("Split right"));
    file.expect_bytes(TABS.as_bytes(), "a small tile is not split");
    shell.press("escape alt-1");
    tab_to(&mut shell, "alt-1", "tab Party");
    shell.press("right");
    shell.key_down("delete");
    shell.repeat_key("delete");
    shell.key_down("delete");
    shell.key_up("delete");
    let tabs = |shell: &mut Shell| {
        shell.read_app(|app| {
            app.screen.screen().unwrap().grids[0]
                .tile("party")
                .map(|tile| tile.tabs.len())
        })
    };
    assert_eq!(tabs(&mut shell), Some(2), "one tab goes");
    shell.click("Undo remove tab “Due”");
    file.expect_bytes(TABS.as_bytes(), "Undo of a tab");
    shell.press("alt-1 delete");
    assert_eq!(tabs(&mut shell), None, "on the tile, the whole tile goes");
    shell.expect_painted("Removed “Party” with 3 tabs.", "the count");
    shell.press("ctrl-z");
    file.expect_bytes(TABS.as_bytes(), "Undo of a tile");
}

/// The words of a rename stay through a fault of the file, and are never written on another grid.
#[test]
fn a_rename_waits_for_a_file_that_cannot_be_read() {
    let mut shell = arranged("screen-arrange-fault", SIZES[1], PLACES);
    let file = shell.screen_file();
    let broken = b"{ broken";
    let rename = |shell: &mut Shell, words: &str| {
        shell.press("f2");
        shell.type_text(words);
        shell.update(|root, window, cx| {
            Shell::unread_screen_change(root, broken);
            super::super::settings::save(root, window, cx);
        });
        assert_eq!(renamed_to(shell).as_deref(), Some(words), "the form waits");
    };
    rename(&mut shell, "Dawn");
    shell.expect_painted("Splat cannot read line 1 of DM screen.json.", "the fault");
    shell.expect_painted("Your last change was not saved.", "and the answer");
    shell.capture("screen-arrange-fault__01-waiting__1920x1080");
    shell.expect_focus("Open folder");
    shell.press("enter");
    assert_eq!(shell.page(), Page::Screen);
    file.expect_bytes(broken, "nothing is written over the fault");
    shell.outside_change(PLACES.as_bytes());
    shell.expect_unclipped("id:screen-rename-name");
    shell.press("enter");
    shell.expect_grid("Dawn", "the words, not typed again");
    rename(&mut shell, "Dusk");
    let other = PLACES.replace(r#""id": "table""#, r#""id": "other""#);
    shell.outside_change(other.as_bytes());
    shell.expect_no_target("id:screen-rename-name", "the form's grid is gone");
    shell.press("enter");
    file.expect_bytes(other.as_bytes(), "its words go nowhere");
}

#[test]
fn grids_tiles_and_tabs_are_added_named_and_removed() {
    let mut shell = at("screen-arrange-band", SIZES[1]);
    playing(&mut shell);
    new_session(&mut shell);
    load_note(&mut shell, "## What happened\n\nWolves.\n");
    shell.expect_index();
    shell.click("Arrange");
    let file = shell.screen_file();
    shell.click("Add grid");
    shell.capture("screen-arrange-band__00-add-grid__1920x1080");
    shell.press("escape");
    assert_eq!(
        shell.read_app(|app| app.screen.screen().unwrap().grids.len()),
        1
    );
    // The name of one new grid does not come back in the form of the next one.
    shell.click("Add grid");
    shell.type_text("Shop");
    shell.press("enter");
    shell.expect_grid("Shop", "the new grid shows");
    shell.press("ctrl-1");
    shell.click("Add grid");
    shell.expect_no_target("Keep editing", "no edit waits");
    shell.press("enter");
    shell.expect_grid("Grid 3", "its own name");
    for name in ["Grid 3", "Shop"] {
        shell.press(&format!("ctrl-{}", if name == "Shop" { 2 } else { 3 }));
        shell.choose_menu(&format!("More actions for grid “{name}”"), "Remove grid");
    }
    add_grid(&mut shell);
    shell.expect_grid("Grid 2", "the new grid shows");
    shell.capture("screen-arrange-band__03-empty-grid__1920x1080");
    shell.click("Add tile here");
    shell.expect_unclipped(Query::menu("Party"));
    shell.press("escape");
    let tiles = |shell: &mut Shell| {
        shell.read_app(|app| {
            let tiles = app.screen.screen().unwrap().grids[1].tiles.iter();
            tiles
                .map(|tile| tile.title().to_string())
                .collect::<Vec<_>>()
        })
    };
    shell.click("Add tile");
    let words = painted(&mut shell);
    for kind in super::super::arrange::addable() {
        assert!(words.contains(kind.spec().about), "{}", kind.spec().about);
    }
    shell.capture("screen-arrange-band__01-add-tile__1920x1080");
    shell.click(Query::menu("Party"));
    assert!(
        focused_tile(&mut shell).is_some(),
        "the new tile has the keyboard"
    );
    let before = file.read().unwrap();
    shell.click_through(&["Add tab", "Fight"]);
    shell.expect_unclipped("Tile actions for “Fight +1”");
    shell.click("Undo add “Fight”");
    file.expect_bytes(&before, "Undo of a tab");
    for kind in ["Section", "Quick actions"] {
        shell.click_through(&["Add tile", kind, "Cancel"]);
        file.expect_bytes(&before, "Cancel adds nothing");
    }
    // Two entries of one name: each row names its source.
    let npc = shell.world_entry("NPCs/Cinder Wolf.md", "npc", "");
    shell.reload_index(Some(npc));
    shell.screen_reader();
    for add in ["Add tile", "Add tab"] {
        shell.click_through(&[add, "Entry"]);
        shell.type_text("cinder wolf");
        let row = crate::gui::kit::probe::unique_name(|name| {
            name.starts_with("Cinder Wolf · ") && name.contains("Campaign")
        });
        let row = row.expect("the campaign's own");
        refuse_pin_write(&mut shell, |shell| shell.click(&row));
        shell.expect_accessible_toggle("Button", &row, "True");
        shell.expect_unclipped(&row);
        shell.capture_step(if add == "Add tile" {
            "screen-arrange-pin__01-tile-refused"
        } else {
            "screen-arrange-pin__02-tab-refused"
        });
        shell.press("enter");
        shell.expect_no_target("Search entries to pin", "the retry succeeded");
        assert!(
            file.read_to_string().unwrap().contains(&npc.to_string()),
            "{add}"
        );
        shell.press("ctrl-z");
        file.expect_bytes(&before, add);
    }
    shell.click_through(&["Add tile", "Section", "What happened"]);
    for kind in ["Lookup", "Empty tile"] {
        shell.choose_menu("Add tile", kind);
    }
    let four = ["Party", "What happened", "Lookup", "Empty tile"];
    assert_eq!(tiles(&mut shell), four);
    shell.click("Add tile");
    shell.expect_painted("This grid has the Lookup tile.", "one Lookup in a grid");
    shell.click(Query::menu("Lookup"));
    assert_eq!(tiles(&mut shell), four);
    shell.press("escape f2");
    shell.type_text(" ");
    shell.press("enter");
    shell.expect_painted("Give it a name.", "a blank name is refused");
    shell.press("backspace");
    shell.type_text("Table");
    shell.press("enter");
    shell.expect_grid("Table", "renamed");
    shell.capture("screen-arrange-band__02-two-grids__1920x1080");
    shell.click_through(&["More actions for grid “2 · Table”", "Remove grid"]);
    assert_eq!(
        shell.read_app(|app| app.screen.screen().unwrap().grids.len()),
        1
    );

    // The row height is this computer's own.
    let height = |shell: &mut Shell| shell.read_app(|app| app.screen_kept.row_height);
    for (words, stored) in [
        ("Compact", Some(60)),
        ("Large", Some(112)),
        ("Automatic", None),
    ] {
        shell.click("Row height");
        if stored.is_none() {
            shell.capture("screen-arrange-band__04-row-height__1920x1080");
        }
        shell.click(Query::menu(words));
        assert_eq!(height(&mut shell), stored);
    }

    // A sync takes the tile away under an open search.
    write_screen(&mut shell, NO_LOOKUP);
    shell.press("alt-1");
    click_in(&mut shell, "party", "Add tab");
    shell.click("Entry");
    let outside = NO_LOOKUP.replace(r#""id": "party", "col""#, r#""id": "crew", "col""#);
    write_screen(&mut shell, &outside);
    shell.expect_no_target("id:arrange-entry-search", "the search ends");
    file.expect_bytes(outside.as_bytes(), "and adds nothing");

    // A submitted write can discover the missing destination before the file poll.
    let other_grid = NO_LOOKUP.replace(r#""id": "table""#, r#""id": "other""#);
    let answers = [("Add tab", &outside), ("Add tile", &other_grid)].map(|(add, changed)| {
        write_screen(&mut shell, NO_LOOKUP);
        shell.press("alt-1");
        if add == "Add tab" {
            click_in(&mut shell, "party", add);
        } else {
            shell.click(add);
        }
        shell.click("Entry");
        shell.type_text("cinder wolf");
        shell.expect_focus("Search entries to pin");
        let entry = shell.target_starting("Cinder Wolf · NPC · Campaign");
        shell.expect_unclipped(&entry);
        let message = "DM screen.json changed outside Splat. Your last change was not saved.";
        shell.expect_absent(message, "no previous refusal");
        fs::write(&file.0, changed).unwrap();
        shell.press("enter");
        file.expect_bytes(changed.as_bytes(), add);
        shell.expect_no_target("Search entries to pin", "the destination is gone");
        painted(&mut shell).contains(message)
    });
    assert_eq!(answers, [true, true], "explain both Add tab and Add tile");

    // A tile goes into the gap under the pointer or nowhere: a sync makes the gap too small.
    let gap = |party: u16| {
        format!(
            r#"{{"version":2,"grids":[{{"id":"table","name":"Table","tiles":[
            {{"id":"party","col":0,"row":0,"cols":{party},"rows":8,"tabs":[{{"id":"view","kind":"party"}}]}},
            {{"id":"fight","col":8,"row":0,"cols":4,"rows":8,"tabs":[{{"id":"view","kind":"run"}}]}}]}}]}}"#
        )
    };
    let narrow = gap(6);
    let point = |shell: &mut Shell| {
        let (left, right) = (tile(shell, "Party"), tile(shell, "Fight"));
        let at = gpui::point((left.right() + right.left()) / 2., left.center().y);
        shell.mouse(Move, at, Modifiers::default());
    };
    write_screen(&mut shell, &gap(5));
    point(&mut shell);
    shell.click_through(&["Add tile here", "Section"]);
    write_screen(&mut shell, &narrow);
    shell.click("What happened");
    let small = "This tile needs at least 3 columns and 2 rows.";
    shell.expect_painted(small, "why");
    file.expect_bytes(narrow.as_bytes(), "it goes to no other place");
    // Escape parks the refused heading. Reopening it must still check the gap.
    shell.press("escape");
    shell.update_and_notify(SplatRoot::checkpoint);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Table · New section tile");
    shell.click("Save section");
    file.expect_bytes(
        narrow.as_bytes(),
        "a resumed section cannot move to a free row",
    );
    shell.expect_painted(small, "the same placement rule applies after recovery");
    shell.click("Cancel");
    point(&mut shell);
    shell.click("Add tile here");
    shell.expect_painted(small, "a kind that does not fit says so first");
    shell.capture("screen-arrange-band__05-small-gap__1920x1080");
    for kind in ["Entry", "Section", "Due", "Empty tile"] {
        shell.click(Query::menu(kind));
        file.expect_bytes(narrow.as_bytes(), kind);
    }
    shell.click(Query::menu("Quick actions"));
    shell.click("Cancel");
    point(&mut shell);
    shell.click("Add tile here");
    shell.click(Query::menu("Party"));
    let new = focused_tile(&mut shell).expect("the new tile");
    let new = place_of(&mut shell, &new).unwrap();
    assert_eq!((new.col, new.span.cols), (6, 2), "in the gap");
}

/// A grid that is copied has the same tiles. A place in the row of grids is changed and put back.
#[test]
fn a_grid_is_copied_and_moved() {
    let mut shell = arranged("screen-arrange-copy", crate::gui::WINDOW_SIZE, PLACES);
    let file = shell.screen_file();
    let names = |shell: &mut Shell| {
        let names = shell.read_app(|app| {
            let grids = app.screen.screen().unwrap().grids.clone();
            grids
                .iter()
                .map(|grid| grid.name.clone())
                .collect::<Vec<_>>()
        });
        names.join(", ")
    };
    shell.click("More actions for grid “Table”");
    shell.capture("screen-arrange-copy__01-menu__1200x800");
    shell.click(Query::menu("Duplicate grid"));
    shell.expect_grid("Table copy", "the copy shows");
    let same = shell.read_app(|app| {
        let grids = &app.screen.screen().unwrap().grids;
        grids[0].tiles == grids[1].tiles
    });
    assert!(same, "each tile has its place and its tabs");
    // A change of the copy leaves the first grid as it is.
    shell.press("alt-1 delete");
    let tiles = shell.read_app(|app| {
        let grids = &app.screen.screen().unwrap().grids;
        [grids[0].tiles.len(), grids[1].tiles.len()]
    });
    assert_eq!(tiles, [3, 2]);
    shell.press("ctrl-z");
    let before = file.read().unwrap();
    shell.choose_menu("More actions for grid “Table copy”", "Move left");
    assert_eq!(names(&mut shell), "Table copy, Table");
    shell.expect_grid("Table copy", "it still shows");
    shell.click("Undo move grid “Table copy”");
    file.expect_bytes(&before, "Undo gives the order back");
    // A removed grid goes back to the place that it had after a move.
    shell.choose_menu("More actions for grid “Table copy”", "Move left");
    shell.choose_menu("More actions for grid “Table copy”", "Remove grid");
    assert_eq!(names(&mut shell), "Table");
    shell.press("ctrl-z");
    assert_eq!(names(&mut shell), "Table copy, Table");

    // The name of a grid opens the same commands for that grid, in Arrange and in play.
    for name in ["Table", "Show grid “Table”"] {
        shell.right_click(name);
        shell.click(Query::menu("Move left"));
        assert_eq!(names(&mut shell), "Table, Table copy", "{name}");
        shell.expect_grid("Table copy", "the page stays");
        shell.press("ctrl-z");
        assert_eq!(names(&mut shell), "Table copy, Table");
        if arranging(&mut shell) {
            shell.click("Done");
        }
    }
    shell.right_click("Show grid “Table”");
    shell.expect_no_target("preview Table", "its place is the menu's");
    shell.capture("screen-arrange-copy__02-name-menu-in-play__1200x800");
    shell.click(Query::menu("Rename…"));
    shell.expect_grid("Table", "the form is of the grid that shows");
    shell.type_text("Quay");
    shell.press("enter");
    assert_eq!(names(&mut shell), "Table copy, Quay");
    shell.press("f2");
    assert_eq!(renamed_to(&mut shell).as_deref(), Some("Quay"), "in play");
    shell.press("escape");
    shell.update(|root, window, cx| {
        let first = root.pages.screen.dots[0].clone();
        window.focus(&first, cx);
    });
    shell.press("shift-f10");
    shell.click(Query::menu("Remove grid"));
    assert_eq!(names(&mut shell), "Quay", "the name with the keyboard");
    shell.click("Arrange");
    let name = shell.expect_bounds("Quay", "its name").center();
    for count in [1, 2] {
        shell.click_at_count(name, count);
    }
    assert_eq!(
        renamed_to(&mut shell).as_deref(),
        Some("Quay"),
        "a double click"
    );

    // Only the name of Table fits in Play. The other names and their order are hidden.
    let grids = TWO_GRIDS.replace("Notes", "The crossing of the long northern river");
    let mut shell = arranged("screen-hidden-grid-copy", SIZES[0], &grids);
    let file = shell.screen_file();
    shell.choose_menu("More actions for grid “Table”", "Duplicate grid");
    let copy = file.read().unwrap();
    assert_ne!(copy, grids.as_bytes());
    for change in ["Added “Table copy”", "Moved grid “Table copy”"] {
        let before = if change.starts_with("Moved") {
            shell.click("Arrange");
            shell.press("ctrl-3");
            shell.choose_menu("More actions for grid “Table copy”", "Move left");
            copy.as_slice()
        } else {
            grids.as_bytes()
        };
        let after = file.read().unwrap();
        assert_ne!(before, after);
        shell.press("ctrl-1");
        shell.click("Done");
        shell.expect_unclipped("Switch grid");
        for (key, verb, start, end) in [
            ("ctrl-z", "undo", after.as_slice(), before),
            ("ctrl-shift-z", "redo", before, after.as_slice()),
        ] {
            shell.press(key);
            file.expect_bytes(start, "the first press must leave the hidden grid alone");
            shell.expect_contains(&format!("{change}. Press again to {verb}."));
            shell.press(key);
            file.expect_bytes(end, "the second press changes only the named grid step");
            shell.expect_grid("Table", "Play stays on Table");
        }
    }
}

/// `Move to grid` is one step over two grids. The page and the keyboard stay with the other tiles.
#[test]
fn a_tile_goes_to_another_grid() {
    for (width, height) in [crate::gui::WINDOW_SIZE, (960., 640.)] {
        let mut shell = playing_screen("screen-send", (width, height), PLACES);
        let file = shell.screen_file();
        shell.screen_reader();
        tab_within(&mut shell, 16, "alt-3", "grid “Table”");
        for key in ["shift-f10", "menu", "enter"] {
            shell.press(key);
            shell.expect_unclipped(Query::menu("Duplicate grid"));
            shell.press("escape");
            shell.expect_accessible_focus("grid “Table”");
        }
        shell.right_click("grid “Table”");
        shell.capture_step("screen-send__01-one-grid");
        shell.click(Query::menu("Duplicate grid"));
        shell.expect_grid("Table copy", "a copy made in play shows");
        let after_menu = shell.expect_unclipped("Window results").bottom();
        shell.click("Arrange");
        shell.press("alt-1 delete");
        let which = "Removed “Party” in Table copy, column 1, row 1.";
        shell.expect_painted(which, "Table has this tile too");
        shell.press("ctrl-1");
        let usual = shell.expect_unclipped("Window results").bottom();
        assert_eq!(after_menu, usual, "the pressed row went with its menu");
        shell.expect_grid("Table", "the first grid");
        let before = file.read().unwrap();
        shell.click("Tile actions for “Party”");
        shell.capture_step("screen-send__02-tile-menu");
        shell.click(Query::menu("Move to grid “Table copy”"));
        shell.expect_painted("Moved “Party” to Table copy, column 1, row 1.", "the words");
        shell.expect_grid("Table", "the page stays");
        shell.expect_tile_focus("fight", "the next tile has the keyboard");
        shell.capture_step("screen-send__03-moved");
        shell.click("Show");
        shell.expect_grid("Table copy", "Show goes to the tile");
        let sent = shell.read_app(|app| {
            let copy = &app.screen.screen().unwrap().grids[1];
            let mut tiles = copy.tiles.iter();
            let party = tiles.find(|tile| tile.title() == "Party").unwrap();
            party.id.clone()
        });
        assert_ne!(sent, "party", "the removed Party keeps its own key");
        shell.expect_tile_focus(&sent, "with the keyboard");
        shell.press("ctrl-z");
        file.expect_bytes(&before, "one Undo for both grids");
        shell.expect_grid("Table", "Undo shows where the tile is again");
        shell.expect_tile_focus("party", "with the keyboard");
        shell.press("ctrl-shift-z");
        shell.expect_grid("Table copy", "and so does Redo");
        shell.expect_tile_focus(&sent, "with the keyboard");
        shell.click("Add tile");
        shell.click(Query::menu("Empty tile"));
        shell.click("Tile actions for “Empty tile”");
        shell.click(Query::menu("Move to grid “Table”"));
        shell.expect_grid("Table copy", "the page stays");
        shell.click("Show");
        shell.expect_grid("Table", "Show goes to a tile without tabs too");
    }
}

/// The words in Arrange are the words in play, at the same place, also in a note that is scrolled.
#[test]
fn a_section_looks_the_same_in_arrange() {
    use crate::text_size::TextSize::{Large, Larger, Largest, Usual};
    let full_4k = (3840., 2160.);
    section_in_each_state(SIZES[1], Usual, 24.);
    // The words of a wide tile are larger. At 150% the tile is no wider than their lines, so they
    // have their usual size again. Each larger text of the app still makes them larger.
    let cases = [(Usual, 27.), (Large, 27.), (Larger, 27.), (Largest, 24.)];
    let seen = cases.map(|(text, line)| section_in_each_state(full_4k, text, line));
    assert!(seen.is_sorted_by(|a, b| a < b), "on the screen: {seen:?}");
}

/// Each state of a section with lines of `line`. Returns the height of a line in pixels of the screen.
fn section_in_each_state(
    window: (f32, f32),
    text: crate::text_size::TextSize,
    line: f32,
) -> Pixels {
    let line = px(line);
    let named = |step: &str| {
        let percent = text.factor() * 100.;
        format!(
            "screen-arrange-same__{step}-{percent:.0}__{}x{}",
            window.0, window.1
        )
    };
    let mut shell = plain_session_screen("screen-arrange-same", window);
    shell.update_and_notify(|root| root.app.text_size = text);
    shell.settle();
    let zoom = shell.read_window(|window, _| window.content_zoom());
    assert_eq!(zoom, text.factor());
    let scene = PLACES.replace(r#""kind": "run""#, r#""kind": "current-scene""#);
    write_screen(&mut shell, &scene);
    // Lines of each length, so that some of them wrap at another word when the width differs.
    let lines = (1..60).map(|n| {
        let more = " past the old gate".repeat(n % 7);
        format!("- [ ] Step {n} of the *watch*{more}\n\n")
    });
    let lines: String = lines.collect();
    let folder = shell.campaign().path;
    let inside = "The ferry takes two silver.";
    std::fs::write(folder.join("Toll.md"), format!("# Toll\n\n{inside}\n")).unwrap();
    shell.reload_index(None);
    // At a larger text size a line can end between two pixels of the screen.
    let one_line = |height: Pixels| (height - line).abs() < px(1.);
    load_note(&mut shell, "## What happened\n\n![[Toll]]\n");
    let embedded = shell.text_bounds(|text| text == inside);
    let embedded = embedded.expect("a note inside this one").size.height;
    assert!(one_line(embedded), "{embedded:?} for {line:?}");
    let note = format!("## The north wall\n\n{lines}## What happened\n\n{lines}");
    load_note(&mut shell, &note);
    let name = "The north wall";
    // The file has other sections now, so the tile asks for one.
    shell.choose_menu("Choose section", name);
    let scroll = shell.update(|root, _, cx| {
        let key = super::super::shown(root)
            .unwrap()
            .key("what-happened")
            .with("view");
        root.pages.screen.tab(&key, cx).body.clone()
    });
    scroll.set_offset(gpui::point(px(0.), px(-400.)));
    shell.update_and_notify(|_| {});
    let seen = |shell: &mut Shell, tile: &str| {
        let tile = tile_box(shell, tile);
        let texts = shell.texts().into_iter();
        let steps = texts.filter(|(words, at)| {
            words.starts_with("Step ") && tile.contains(&at.origin) && at.bottom() < tile.bottom()
        });
        steps.collect::<Vec<_>>()
    };
    // At 100% each place is exact. At a larger text size an edge can go to the next pixel of the
    // screen.
    let pixel = match text {
        crate::text_size::TextSize::Usual => 0.,
        _ => 1.,
    };
    // The same words, with each edge at most `pixel` from its place.
    let same = |now: &(String, gpui::Bounds<Pixels>), was: &(String, gpui::Bounds<Pixels>)| {
        let ((now, at), (was, before)) = (now, was);
        let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(pixel);
        let start = near(at.left(), before.left()) && near(at.top(), before.top());
        let end = near(at.right(), before.right()) && near(at.bottom(), before.bottom());
        now == was && start && end
    };
    let tiles = ["what-happened", "fight"];
    let play = tiles.map(|tile| seen(&mut shell, tile));
    assert!(words_in(&mut shell, "fight").contains(name), "in play");
    shell.capture(&named("01-play"));
    shell.click("Arrange");
    let arranged = tiles.map(|tile| seen(&mut shell, tile));
    shell.capture(&named("02-arrange"));
    assert!(play[0].len() > 3 && !play[1].is_empty(), "{play:?}");
    for (now, was) in arranged.iter().zip(&play) {
        assert_eq!(now.len(), was.len(), "{now:?} {was:?}");
        let stay = now.iter().zip(was).all(|(now, was)| same(now, was));
        assert!(stay, "{now:?} {was:?}");
    }
    assert!(words_in(&mut shell, "fight").contains(name), "in Arrange");
    // The top edge of the tile can cut the first step.
    let heights = play[0][1..].iter().map(|(_, at)| at.size.height);
    let least = heights.reduce(Pixels::min).expect("a whole step");
    assert!(one_line(least), "{least:?} for {line:?}");

    // The words that are open for writing move no other words.
    shell.click("Done");
    let (_, step) = play[0][1].clone();
    shell.click_at(step.origin + gpui::point(px(4.), line / 2.));
    let writing = seen(&mut shell, "what-happened");
    assert_eq!(writing.len() + 1, play[0].len(), "one step is open");
    assert!(
        writing
            .iter()
            .all(|row| play[0].iter().any(|was| same(row, was))),
        "{writing:?}"
    );
    shell.capture(&named("03-writing"));
    line * zoom
}

/// The band in half a window beside Lookup, with more grids than fit as tabs.
#[test]
fn the_arrange_band_fits_a_narrow_page() {
    let mut shell = arranged("screen-arrange-compact", SIZES[0], NO_LOOKUP);
    let names = [
        "Merchants and their wares",
        "Questions at the watchtower",
        "Chase through the old city",
    ];
    for name in names {
        shell.click("Add grid");
        shell.type_text(name);
        shell.press("enter");
    }
    let more = format!("More actions for grid “{}”", names[2]);
    let mut right = px(0.);
    let controls = ["Switch grid", "Add grid", &more, "Add tile"];
    for control in controls.into_iter().chain(["Put the layout back", "Done"]) {
        let bounds = shell.expect_unclipped(control);
        assert!(
            bounds.left() >= right,
            "{control} is clear of its neighbour"
        );
        right = bounds.right();
    }
    shell.press("ctrl-k");
    assert!(side_panel(&mut shell) && arranging(&mut shell));
    shell.expect_unclipped("Done");
    shell.expect_unclipped("Put the layout back");
    shell.capture("screen-arrange-compact__01-band__960x1080");
    let drawn = shell.drawn_words();
    assert!(
        drawn
            .iter()
            .any(|(words, _)| words.contains("Shift+arrows resize")),
        "the resize instruction fits beside Lookup"
    );
    shell.click("Switch grid");
    shell.click(Query::menu("Table"));
    shell.expect_grid("Table", "the list of grids");
    shell.press("f2");
    shell.type_text("Camp");
    shell.update_app(|app| app.search_lookup());
    assert_eq!(
        renamed_to(&mut shell).as_deref(),
        Some("Camp"),
        "a panel ends no form"
    );
    shell.press("enter");
    shell.expect_grid("Camp", "written");
    shell.press("ctrl-2");
    shell.click("Done");
    shell.expect_painted("This grid has no tiles.", "an empty grid in Play");
    shell.click("id:screen-empty-arrange");
    assert!(arranging(&mut shell), "the way on");
}
