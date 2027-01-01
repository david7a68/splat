//! `Pin to DM screen`: the map of places, from any page.
use super::super::arrange;
use super::super::placement::{Outcome, Side, Zone, best, outcome, zones};
use super::super::viewport::{Drawn, Scene};
use super::*;
use crate::gui::theme::S;
use crate::screen::{Place, Rect, Section, Target};
use serde_json::{Value, json};

const FILE: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"left","col":0,"row":0,"cols":6,"rows":6,"tabs":[{"id":"party","kind":"party"}]},
    {"id":"right","col":6,"row":0,"cols":6,"rows":6,"tabs":[{"id":"due","kind":"due"},{"id":"run","kind":"run"}]},
    {"id":"lower","col":0,"row":6,"cols":6,"rows":3,"tabs":[{"id":"fight","kind":"run"},{"id":"other","kind":"party"}]}
]},{"id":"other","name":"Table","tiles":[]}]}"#;

fn open(shell: &mut Shell, target: Target, heading: &str) {
    let heading = heading.into();
    let kind = Kind::Section(Section { target, heading });
    shell.update(|root, window, cx| super::super::placement::open(root, kind, window, cx));
    shell.settle();
}

fn market(shell: &mut Shell) {
    open(shell, Target::ThisSession, "Market");
}

#[test]
fn the_map_adds_a_tab_a_tile_or_a_split() {
    let mut shell = playing_screen("map", crate::gui::WINDOW_MIN_SIZE, FILE);
    shell.screen_reader();
    let file = shell.screen_file();
    market(&mut shell);
    shell.expect_unclipped("Pin here");
    shell.click("id:pin-grid");
    shell.press("down enter");
    shell.expect_unclipped("2 · Table");
    shell.expect_accessible_focus("New tile at column 1, row 1");
    shell.expect_words("New tile, top left");
    shell.press("escape");
    market(&mut shell);
    shell.press("home right");
    shell.expect_accessible_focus("Split right of Party");
    shell.expect_words("Split right of Party");
    let split = shell.accessible("Button", "Split right of Party");
    assert_eq!(split["selected"], true);
    shell.press("pagedown");
    shell.expect_words("Split above Party");
    let split = shell.accessible("Button", "Split right of Party");
    assert_eq!(split["selected"], false);
    shell.press("pageup");
    shell.expect_accessible_focus("Split right of Party");
    shell.press("tab");
    shell.expect_accessible_focus("Cancel");
    shell.press("shift-tab");
    shell.expect_accessible_focus("Split right of Party");
    shell.capture("screen-map__01-split__960x640");
    shell.press("enter");
    assert_eq!(
        place_of(&mut shell, "left").unwrap().span.cols,
        3,
        "a split"
    );
    let undo = undo_named(&mut shell, "Undo pin");
    assert_eq!(undo, "Undo pin “Market” in 1 · Table, column 4, row 1");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "both tiles go back");
    market(&mut shell);
    shell.click("Add tab to Due +1");
    shell.expect_accessible_focus("Add tab to Due +1");
    shell.expect_words("Add tab to Due +1");
    shell.press("enter");
    let pinned = file.read().unwrap();
    market(&mut shell);
    shell.press("enter");
    file.expect_bytes(&pinned, "the same section is not pinned twice");
    open(&mut shell, Target::Note("Other.md".into()), "Market");
    shell.expect_target("Pin here", "another note may have that heading");
    shell.press("escape");
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "Undo gives the exact bytes back");

    // The file changes under the open map.
    shell.click("Arrange");
    market(&mut shell);
    let outside = FILE.replace("Table", "Elsewhere");
    write_screen(&mut shell, &outside);
    shell.press("right enter");
    shell.expect_accessible_focus("The grid changed. Refresh the map and choose again.");
    file.expect_bytes(outside.as_bytes(), "an old map places nothing");
    shell.click("Refresh map");
    shell.press("escape");
    shell.click("Tile actions for “Party”");
    shell.click("Swap with “Due +1”");
    assert_eq!(place_of(&mut shell, "left").unwrap().col, 6);
    shell.press("ctrl-z");
    file.expect_bytes(outside.as_bytes(), "Undo of a swap");

    // Keep Table in play while the map points to a different grid.
    shell.press("ctrl-2 ctrl-1");
    market(&mut shell);
    shell.click("id:pin-grid");
    shell.press("down enter");
    shell.expect_words("New tile, top left");
    let mut reordered: Value = serde_json::from_str(FILE).unwrap();
    reordered["grids"][1]["name"] = json!("Notes");
    reordered["grids"].as_array_mut().unwrap().reverse();
    let changed = reordered.to_string();
    write_screen(&mut shell, &changed);
    shell.expect_unclipped("Refresh map");
    shell.click("id:pin-grid");
    let open = shell
        .read_window(|window, cx| crate::gui::kit::menu::is_open(&"pin-grids".into(), window, cx));
    assert!(!open, "the stale grid menu must wait for Refresh");
    shell.click("Refresh map");
    shell.expect_words("New tile, top left");
    shell.expect_accessible_focus("New tile at column 1, row 1");
    shell.press("enter");
    let pinned: Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
    assert_eq!(pinned["grids"][0]["id"], "other");
    assert_eq!(
        pinned["grids"][0]["tiles"][0]["tabs"][0]["heading"],
        "Market"
    );
    assert_eq!(
        pinned["grids"][1], reordered["grids"][1],
        "Table stayed as it was"
    );
    shell.press("ctrl-z");
    file.expect_bytes(changed.as_bytes(), "only the pin went back");

    // Removing Notes must not make Table the destination of a second Enter.
    shell.press("ctrl-1");
    market(&mut shell);
    reordered["grids"].as_array_mut().unwrap().remove(0);
    let remaining = reordered.to_string();
    write_screen(&mut shell, &remaining);
    shell.click("Refresh map");
    shell.press("enter");
    file.expect_bytes(remaining.as_bytes(), "the missing grid needs a new choice");
    shell.expect_accessible_focus("That grid is gone. Choose another grid.");
    shell.expect_unclipped("id:pin-grid");
    shell.capture_step("screen-pin__grid-removed");
    shell.choose_menu("id:pin-grid", "Table");
    shell.expect_unclipped("Add tab to Party");
    shell.press("escape");
}

/// From Lookup and from a session's outline. The heading is checked in the file at the press.
#[test]
fn a_pin_checks_its_heading_when_it_is_placed() {
    let mut shell = world_at("screen-pin-section", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    write_screen(&mut shell, LOOKUP_GRIDS);
    let file = shell.screen_file();
    let note = shell.campaign().path.join("Keep.md");
    let words =
        "# Keep\n\n## Vault\n\nThe vault is under the keep.\n\n> ## Crypt\n>\n> Old bones.\n";
    fs::write(&note, words).unwrap();
    shell.reload_index(None);
    let empty = file.read().unwrap();
    shell.press("ctrl-k");
    // A whole entry must still exist at confirmation, even before Lookup's next scan.
    shell.type_text("Keep");
    shell.right_click("id:lookup-result-0");
    shell.click(Query::menu("Pin to DM screen…"));
    shell.expect_words("Pin “Keep” to");
    shell.press("end");
    shell.expect_contains("New tile,");
    fs::remove_file(&note).unwrap();
    shell.press("enter");
    file.expect_bytes(&empty, "the map never saves a pin for a missing file");
    shell.expect_unclipped("Try again");
    shell.expect_contains("New tile,");
    shell.expect_contains("Keep.md");
    shell.capture_step("screen-pin-entry-missing");
    shell.reload_index(None);
    shell.click("Try again");
    file.expect_bytes(&empty, "the map remembers the original file after a scan");
    shell.expect_contains("Keep.md");
    fs::write(&note, words).unwrap();
    shell.reload_index(None);
    shell.click("Try again");
    let undo = undo_named(&mut shell, "Undo pin “Keep” in Table, column ");
    shell.expect_unclipped(&undo);
    shell.click(&undo);
    file.expect_bytes(&empty, "Undo restores the grid after a successful retry");
    shell.press("ctrl-k ctrl-a");
    // A tile shows no heading that stands in a quote. The menu says so before the map opens.
    shell.type_text("Crypt");
    shell.right_click("id:lookup-result-0");
    shell.expect_unclipped(Query::menu("Pin section…"));
    shell.expect_contains("This heading is gone. Choose another section.");
    shell.press("escape ctrl-k ctrl-a");
    shell.type_text("Vault");
    // The menu of the row pins the section that the row names, not the whole note.
    shell.right_click("id:lookup-result-0");
    shell.click(Query::menu("Pin section…"));
    shell.press("enter");
    let saved = file.read_to_string().unwrap();
    assert!(saved.contains(r#""heading":"Vault""#), "{saved}");
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    file.expect_bytes(&empty, "Undo takes the pin of the row");
    shell.screen_reader();
    shell.click("Pin section…");
    let place = "Add tab to Lookup";
    shell.click(place);
    let before = file.read().unwrap();
    for changed in [
        format!("{words}\n## Vault\n\nAnother.\n"),
        words.replace("Vault", "Cellar"),
    ] {
        fs::write(&note, changed).unwrap();
        shell.press("enter");
        shell.expect_accessible_focus(place);
        file.expect_bytes(&before, "a heading that is twice or gone");
    }
    shell.expect_words(place);
    let gone = "This heading is gone. Choose another section.";
    shell.expect_painted(gone, "why");
    let selected = shell.accessible("Button", place);
    assert_eq!(selected["selected"], true);
    assert_eq!(selected["description"], gone);
    fs::write(&note, words).unwrap();
    shell.click("Try again");
    shell.expect_painted("The vault is under the keep.", "the pin shows the section");

    // A heading that only the draft has.
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The keep");
    let session = session_file(&mut shell);
    let saved = fs::read(&session).unwrap();
    shell.update_and_notify(|root| {
        root.app
            .sessions
            .gv_note_set("## Ramparts\n\nTwo guards.\n")
    });
    shell.choose_menu("Left panel view", "Outline");
    shell.click_through(&["Ramparts", "id:outline-pin"]);
    shell.press("enter");
    assert!(file.read_to_string().unwrap().contains("Ramparts"));
    assert_eq!(fs::read(&session).unwrap(), saved, "a pin saves no note");
}

/// An entry that has a tab already: the map selects it, and the first pin keeps its Undo.
#[test]
fn an_entry_that_is_pinned_is_selected() {
    let mut shell = world_at("screen-pin-existing", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    const TILES: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
        {"id":"look","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"lookup","kind":"lookup"}]},
        {"id":"other","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"due","kind":"due"}]}]}]}"#;
    write_screen(&mut shell, TILES);
    let file = shell.screen_file();
    // The words of a World note are open for writing. Those of a creature are only read.
    shell.press("ctrl-k");
    shell.type_text("Cinder Wolf");
    let to = tile(&mut shell, "Due").center();
    let selected = || !crate::gui::kit::probe::find_all("Selected words").is_empty();
    let line = shell.text_bounds(|text| text.contains("Melee Attack Roll"));
    let line = line.expect("the words of the creature");
    let at = |x| gpui::point(x, line.top() + px(8.));
    shell.drag(at(line.left() + px(2.)), at(line.center().x));
    assert!(selected(), "a drag over words selects them");
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.hold_and_move(pin, to);
    assert!(!selected(), "a drag of the pin selects no words");
    shell.release(to);
    shell.settle();
    assert!(!selected(), "and the drop selects none");
    shell.expect_tab_of("other", "Cinder Wolf", "a drop on a tile adds a tab");
    shell.press("ctrl-z");
    file.expect_bytes(TILES.as_bytes(), "Undo of the drop");
    shell.press("ctrl-k ctrl-a");
    shell.type_text("Verori");
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.drag(pin, to);
    shell.settle();
    shell.expect_tab_of("other", "Verori", "a second drop");
    let held = file.read().unwrap();
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click("tab Due");
    let verori = shell.read_app(|app| app.lookup.current_id().unwrap());
    shell.show_page(Page::Library);
    shell.update_app(|app| app.lookup.open_id(verori));
    shell.screen_reader();
    shell.scroll_into_view("Pin to DM screen");
    shell.click_through(&["Pin to DM screen", "Select existing tab in Due +1"]);
    shell.expect_accessible_focus("Select existing tab in Due +1");
    shell.capture("screen-pin-existing__01-existing__1920x1080");
    shell.press("enter");
    let answer = "“Verori” is on the DM screen, with “Due +1” in Table.";
    shell.capture_step("screen-pin-existing__02-result");
    shell.expect_painted(answer, "the answer");
    assert_eq!(shell.page(), Page::Library);
    file.expect_bytes(&held, "nothing is written");
    shell.click("Show");
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_tab_of("other", "Verori", "it is in front");
    shell.expect_tile_focus("other", "Show gives the tile the keyboard");
    shell.click_through(&["Recent actions", &undo]);
    file.expect_bytes(TILES.as_bytes(), "the pin's own Undo");

    // At the edge of a tile a drop takes a half of it.
    let other = tile_box(&mut shell, "other");
    let edge = gpui::point(other.center().x, other.bottom() - px(12.));
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.drag(pin, edge);
    shell.settle();
    let new = focused_tile(&mut shell).expect("the new tile");
    let place = place_of(&mut shell, &new).unwrap();
    assert_eq!((place.col, place.row, place.span.rows), (6, 4, 4));
    shell.press("ctrl-z");
    file.expect_bytes(TILES.as_bytes(), "Undo of a split");
}

/// Each list of entries, and the outline of a session, pins from the menu of a row. The result
/// names the DM screen and goes there.
#[test]
fn a_row_pins_from_its_menu() {
    let mut shell = world_at("screen-pin-row", crate::gui::WINDOW_SIZE);
    shell.expect_index();
    const PIN: &str = "Pin to DM screen…";
    let pin = |shell: &mut Shell, row: &str, page: &str| {
        shell.right_click(row);
        shell.expect_unclipped(Query::menu(PIN));
        shell.capture(&format!("screen-pin-row__{page}__1200x800"));
        shell.click(Query::menu(PIN));
        shell.expect_target("Pin here", page);
    };
    shell.press("ctrl-k");
    shell.type_text("Verori");
    shell.wait_until("Lookup finds the note", |root| {
        root.app.lookup.result_row(0).is_some()
    });
    pin(&mut shell, "id:lookup-result-0", "01-lookup");
    shell.press("escape");
    let verori = shell.read_app(|app| app.lookup.result_row(0).unwrap().file.unwrap().id);
    shell.press("escape");
    shell.show_page(Page::World);
    shell.type_in("Search the world", "Verori");
    pin(
        &mut shell,
        &format!("id:world-note-{}", verori.as_u128() as u64),
        "02-world",
    );
    shell.click("Add tab to Lookup");
    shell.press("enter");
    let done = "Pinned “Verori” to the DM screen, with “Lookup” in Table, column 9, row 4.";
    shell.expect_painted(done, "the result says where it is");
    shell.capture("screen-pin-row__03-result__1200x800");
    // The button shows the press, and the keyboard stays with the DM.
    let keyboard = |shell: &mut Shell| shell.read_window(|window, cx| window.focused(cx));
    let show = shell.expect_unclipped("Show");
    let (before, ground) = (
        keyboard(&mut shell),
        show.origin + gpui::point(px(8.), px(2.)),
    );
    shell.mouse(
        crate::gui::harness::MouseInput::Down,
        show.center(),
        Default::default(),
    );
    let picture = shell.capture_pixels("screen-pin-row__04-pressed__1200x800");
    let pressed = crate::gui::theme::colors().selected;
    assert!(
        shell.has_ink(&picture, ground, pressed),
        "the pressed button"
    );
    assert_eq!(keyboard(&mut shell), before);
    shell.release(show.center());
    assert_eq!(shell.page(), Page::Screen);
    shell.expect_tab_of("lookup", "Verori", "the page opens at the pin");
    let tile = tile_box(&mut shell, "lookup");
    let bar = shell.expect_unclipped("Window results");
    assert!(!bar.intersects(&tile), "{bar:?} lies on {tile:?}");
    shell.capture("screen-pin-row__05-shown__1200x800");
    // Another tab came in front, and `Show` brings that of the pin.
    shell.click("tab Lookup");
    shell.click_through(&["Recent actions", "Show"]);
    shell.expect_tab_of("lookup", "Verori", "the tab of the pin");
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    assert!(
        !shell
            .screen_file()
            .read_to_string()
            .unwrap_or_default()
            .contains("Verori")
    );

    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "The keep");
    shell.update_and_notify(|root| {
        let words = "## Ramparts\n\nTwo guards.\n\n## Vault\n\nCoins.\n";
        root.app.sessions.gv_note_set(words)
    });
    shell.choose_menu("Left panel view", "Outline");
    pin(&mut shell, "Vault", "04-outline");
    shell.press("enter");
    let file = shell.screen_file().read_to_string().unwrap();
    assert!(
        file.contains("Vault") && !file.contains("Ramparts"),
        "{file}"
    );

    shell.show_page(Page::Party);
    let card = shell.target_starting("Iselle Marrowind · ");
    pin(&mut shell, &card, "05-member");
    shell.press("enter");
    shell.show_page(Page::Encounters);
    shell.click("New encounter");
    shell.type_in("Find a creature or party member", "Cinder Wolf");
    let row = Query::child("encounter-results", "row-0", "id:add:");
    let wolf = shell.target_starting(row);
    pin(&mut shell, &wolf, "06-creature");
    shell.press("enter");
    let file = shell.screen_file().read_to_string().unwrap();
    for name in ["Iselle Marrowind", "Cinder Wolf"] {
        assert!(file.contains(&format!(r#""name":"{name}""#)), "{file}");
    }
}

/// Two pages of tiles, one over the other: a grid that scrolls at the least window.
pub(super) const TALL: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"fights","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"encounters"}]},
    {"id":"party","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"clues","col":0,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Clues"}]},
    {"id":"names","col":6,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Names"}]}
]}]}"#;

#[test]
fn a_pin_refusal_keeps_its_destination_in_view() {
    let views = crate::gui::harness::layouts("screen-map-refusal", Seed::Campaign, |shell| {
        playing(shell);
        shell.expect_index();
        write_screen(shell, TALL);
        open(shell, Target::Note("Missing note.md".into()), "Market");
        shell.press("home");
        let destination = "Add tab to Party";
        shell.click(destination);
        shell.press("enter");
        shell
            .screen_file()
            .expect_bytes(TALL.as_bytes(), "the missing section was refused");
        shell.expect_unclipped("Try again");
        shell.expect_words(destination);
        shell.expect_unclipped("Open the note again before pinning this section.");
        shell.capture_layout("screen-map-refusal");
        shell.update(|root, _, _| {
            root.pages
                .screen
                .placement
                .as_ref()
                .unwrap()
                .scroll
                .bounds()
                .size
        })
    });
    assert!(views.minimum.height < views.desktop.height);
    assert_eq!(
        views.desktop.width, views.full_4k.width,
        "the dialog stops at its reading measure"
    );
}

/// Only what the DM watches during play, each at its usual size.
const WATCHED: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"scene","col":4,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"current-scene"}]},
    {"id":"lookup","col":8,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"lookup"}]},
    {"id":"fight","col":0,"row":3,"cols":4,"rows":4,"tabs":[{"id":"view","kind":"run"}]}]}]}"#;

/// The tiles that the DM sees, each with its shown tab, and if the grid scrolls. A tile is in view
/// whole. In a grid that scrolls, its title is.
pub(super) fn in_view(shell: &mut Shell) -> (Vec<(String, String)>, bool) {
    let (tiles, area, scrolls) = shell.update(|root, _, _| {
        let Some(View::Grid(shown)) = super::super::view(root) else {
            panic!("a grid")
        };
        let scroll = &root.pages.screen.grid("table").scroll;
        let (area, scrolls) = (scroll.bounds(), scroll.max_offset().y > px(0.5));
        let tiles = shown.grid.tiles.iter().map(|tile| {
            let tab = super::super::selected(root, &shown.key(&tile.id), tile);
            (tile.id.clone(), tab.expect("a tab").id.clone())
        });
        (Vec::from_iter(tiles), area, scrolls)
    });
    let tiles = tiles.into_iter().filter(|(tile, _)| {
        let mut at = tile_box(shell, tile);
        if scrolls {
            at.size.height = MIN_TARGET;
        }
        area.contains(&at.origin) && at.right() <= area.right() && at.bottom() <= area.bottom()
    });
    (tiles.collect(), scrolls)
}

/// The place that Pin and Add tile choose, in each layout and window. Each tile that the DM saw
/// stays in view with the tab it showed, and the new one is there with them.
#[test]
fn a_new_tile_is_seen_and_puts_nothing_out_of_view() {
    type At = (u16, u32, u16, u32);
    let (least, usual) = (crate::gui::WINDOW_MIN_SIZE, crate::gui::WINDOW_SIZE);
    let full = WATCHED.replace("\"rows\":3", "\"rows\":4");
    let full = full.replace(
        "\"row\":3,\"cols\":4,\"rows\":4",
        "\"row\":4,\"cols\":4,\"rows\":3",
    );
    let (full, watched, tall, gap) = (Some(&*full), Some(WATCHED), Some(TALL), Some(TWO_GRIDS));
    // The log as a file can name it, under a short section. The editor finds it by this name too.
    let named = layout(&[
        tile_of("party", (0, 0, 4, 3), &["party"]),
        tile_of("scene", (4, 0, 4, 3), &["current-scene"]),
        tile_of("log", (4, 3, 4, 4), &["# What Happened", "rolls"]),
        tile_of("fights", (0, 3, 4, 4), &["encounters"]),
        tile_of("lookup", (8, 0, 4, 7), &["lookup"]),
    ]);
    // Two short tiles over a tall one: a part of the tall one is taller than the view.
    let over = layout(&[
        tile_of("party", (0, 0, 4, 2), &["party"]),
        tile_of("rolls", (4, 0, 4, 2), &["rolls"]),
        tile_of("fights", (0, 2, 8, 8), &["encounters"]),
        tile_of("lookup", (8, 0, 4, 10), &["lookup"]),
    ]);
    // Scrolled to the party, with free room beside it.
    let middle = layout(&[
        tile_of("party", (0, 4, 4, 3), &["party"]),
        tile_of("fight", (0, 7, 4, 2), &["run"]),
        tile_of("lookup", (8, 0, 4, 9), &["lookup"]),
    ]);
    let (named, over, middle) = (Some(&*named), Some(&*over), Some(&*middle));
    // In the starter: new rows under the columns. In the least window they do not fit, so a part
    // of the tall section, then a tab on that pin.
    let under: &[At] = &[(0, 7, 4, 2), (4, 7, 4, 2)];
    let part: &[At] = &[(4, 4, 4, 3), (4, 4, 4, 3)];
    // Beside the list of fights, beside the log, then a tab on the first pin.
    let short: &[At] = &[(0, 5, 4, 2), (4, 5, 4, 2), (0, 5, 4, 2)];
    // The pins, then `Due` from Add tile: free room, a part of a tile, height from each tile, or
    // a tab on the list of fights when no more rows fit.
    let cases: [(&str, Option<&str>, _, &[At], At); 15] = [
        ("minimum", None, least, part, (0, 2, 4, 2)),
        ("narrow", None, SIZES[0], under, (8, 7, 3, 2)),
        ("compact", None, usual, under, (8, 7, 3, 2)),
        ("desktop", None, SIZES[1], under, (8, 7, 3, 2)),
        ("tall", None, (1920., 2160.), under, (8, 7, 3, 2)),
        ("full_4k", None, (3840., 2160.), under, (8, 7, 3, 2)),
        ("fight", None, usual, under, (8, 7, 3, 2)),
        ("gap", gap, usual, &[(8, 0, 4, 5)], (5, 2, 3, 3)),
        ("watched", watched, SIZES[1], &[(0, 5, 4, 2)], (0, 7, 3, 2)),
        ("full", full, usual, &[(0, 7, 4, 2)], (4, 7, 3, 2)),
        ("scrolled", tall, least, &[(3, 8, 3, 7)], (9, 8, 3, 7)),
        ("chosen", tall, least, &[(3, 0, 3, 8)], (9, 0, 3, 8)),
        ("named", named, usual, short, (0, 7, 3, 2)),
        ("over", over, least, &[(4, 0, 4, 2)], (4, 2, 4, 8)),
        ("middle", middle, least, &[(4, 4, 4, 4)], (4, 6, 4, 2)),
    ];
    let mut pins = Vec::new();
    let wrong = std::cell::RefCell::new(Vec::new());
    for (name, file, size, places, due) in cases {
        let mut shell = at(&format!("screen-in-view-{name}"), size);
        harbour(&mut shell);
        if let Some(file) = file {
            write_screen(&mut shell, file);
        }
        match name {
            "scrolled" => shell.press("alt-3"),
            "over" => shell.update_app(|app| app.screen_kept.row_height = Some(112)),
            // Under four of these rows a title is out of view.
            "chosen" => shell.update_app(|app| app.screen_kept.row_height = Some(120)),
            "middle" => shell.update_and_notify(|root| {
                root.app.screen_kept.row_height = Some(120);
                let to = gpui::point(px(0.), px(-544.));
                root.pages.screen.grid("table").scroll.set_offset(to);
            }),
            // The strip of a fight takes room too.
            "fight" | "watched" | "full" => playing(&mut shell),
            _ => {}
        }
        let look = |shell: &mut Shell, how: &str| {
            let (tiles, scrolls) = in_view(shell);
            let long = [tall, over, middle].contains(&file);
            let scroll = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.clone());
            let most = scroll.max_offset().y;
            if scrolls != long {
                let words = format!("{name}, {how}: scrolls {most:?}. {tiles:?}");
                wrong.borrow_mut().push(words);
            }
            tiles
        };
        let check = |shell: &mut Shell, before: &[(String, String)], place, words: &str| {
            let now = look(shell, words);
            let new: Vec<_> = now.iter().filter(|tile| !before.contains(tile)).collect();
            let [(new, _)] = &new[..] else {
                let words = format!("{name}, {words}: one new tab in view, not {new:?}");
                wrong.borrow_mut().push(words);
                return now;
            };
            let at = place_of(shell, new).unwrap();
            let at = (at.col, at.row, at.span.cols, at.span.rows);
            if at != place {
                let words = format!("{name}, {words}: {at:?}, not {place:?}");
                wrong.borrow_mut().push(words);
            }
            let others = |all: &[(String, String)]| {
                let others = all.iter().filter(|(tile, _)| tile != new);
                Vec::from_iter(others.cloned())
            };
            assert_eq!(others(&now), others(before), "{name}, {words}: the others");
            shell.expect_tile_focus(new, words);
            shell.expect_tile_text(new, words, name);
            now
        };
        let start = look(&mut shell, "the start");
        assert!(start.len() > 1, "{name}: {start:?}");
        shell.click("Arrange");
        shell.click_through(&["Add tile", "Section", "What happened", "Done"]);
        // `Done` does not move the view, so the part of the tall tile can have it.
        let added = if name == "over" { due } else { places[0] };
        check(&mut shell, &start, added, "The ferryman");
        shell.expect_no_target("Window results", "Done closes the layout message");
        shell.click("Recent actions");
        let (col, row, ..) = added;
        let undo = format!(
            "Undo pin “What happened” in Table, column {}, row {}",
            col + 1,
            row + 1
        );
        shell.click(&undo);
        let mut before = look(&mut shell, "Undo");
        assert_eq!(before, start, "{name}: Undo");
        for (at, place) in places.iter().enumerate() {
            open(&mut shell, Target::ThisSession, &format!("Market {at}"));
            shell.press("enter");
            let words = format!("No “Market {at}” heading");
            before = check(&mut shell, &before, *place, &words);
            // The message about the pin leaves it in sight.
            let pin = focused_tile(&mut shell).expect("the pin");
            let (pin, bar) = (tile_box(&mut shell, &pin), shell.bounds("Window results"));
            let bar = bar.expect("what the pin did");
            // Above the tile the bar needs its height, its border and its gap.
            let room = pin.top() > bar.size.height + S * 2.;
            if room && bar.intersects(&pin) {
                let words = format!("{name}, {words}: {bar:?} lies on {pin:?}");
                wrong.borrow_mut().push(words);
            }
        }
        let pin = focused_tile(&mut shell).expect("the pin");
        pins.push(tile_box(&mut shell, &pin).size);
        let (width, height) = size;
        if ["compact", "desktop"].contains(&name) {
            shell.capture(&format!("screen-pinned__{name}__{width}x{height}"));
        }
        shell.click_through(&["Arrange", "Add tile", "Due", "Done"]);
        check(&mut shell, &before, due, "Nothing is due.");
        shell.capture(&format!("screen-in-view__{name}__{width}x{height}"));
    }
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let [_, narrow, compact, desktop, tall, full_4k, ..] = pins[..] else {
        unreachable!()
    };
    assert!(compact.height < narrow.height && compact.height < desktop.height);
    assert!(compact.width < desktop.width && desktop.height < tall.height);
    assert!(tall.width < full_4k.width);
}

/// A tile at (column, row, columns, rows). A tab is a kind, or `# ` and the heading of a section.
fn tile_of(id: &str, (col, row, cols, rows): (u32, u32, u32, u32), tabs: &[&str]) -> Value {
    let tabs = tabs.iter().enumerate().map(|(at, tab)| {
        let id = format!("tab{at}");
        match tab.strip_prefix("# ") {
            Some(heading) => json!({"id": id, "kind": "section", "heading": heading}),
            None => json!({"id": id, "kind": tab}),
        }
    });
    let tabs: Vec<_> = tabs.collect();
    json!({"id": id, "col": col, "row": row, "cols": cols, "rows": rows, "tabs": tabs})
}

fn layout(tiles: &[Value]) -> String {
    let grid = json!({"id": "table", "name": "Table", "tiles": tiles});
    json!({"version": 2, "grids": [grid]}).to_string()
}

/// Cut an area of 12 columns in parts. Most of them get a tile, with one tab or two.
fn random_layout(random: &mut impl FnMut(u32) -> u32) -> String {
    let kinds = [
        "party",
        "encounters",
        "run",
        "due",
        "rolls",
        "quick-actions",
        "current-scene",
        "# What Happened",
        "# Clues",
        "# Names",
    ];
    let (mut parts, mut tiles) = (vec![(0, 0, 12, 4 + random(14))], Vec::new());
    let mut lookup = random(2) == 0;
    while let Some((col, row, cols, rows)) = parts.pop() {
        let whole = tiles.is_empty() && parts.is_empty();
        match random(5) {
            0 | 1 if cols >= 6 => {
                let left = 3 + random(cols - 5);
                parts.push((col, row, left, rows));
                parts.push((col + left, row, cols - left, rows));
            }
            2 if rows >= 4 => {
                let top = 2 + random(rows - 3);
                parts.push((col, row, cols, top));
                parts.push((col, row + top, cols, rows - top));
            }
            3 if !whole => {}
            _ => {
                let mut tabs = vec![kinds[random(10) as usize]];
                if lookup && cols >= 4 && rows >= 6 {
                    (lookup, tabs[0]) = (false, "lookup");
                }
                if random(4) == 0 {
                    tabs.push(kinds[random(10) as usize]);
                }
                let id = format!("tile{}", tiles.len());
                tiles.push(tile_of(&id, (col, row, cols, rows), &tabs));
            }
        }
    }
    layout(&tiles)
}

/// The result that the app expects of a new tab in place `at`, or in the one that it chooses. No
/// other place, and no free cells of the grid, hide less: a covered tile that the DM watches, then
/// the titles that go and a covered tab that is no pin.
fn expected(shell: &mut Shell, kind: &Kind, at: Option<u32>) -> (usize, Outcome) {
    shell.update(|root, window, cx| {
        let grid = root.app.screen.screen().unwrap().grid("table").unwrap();
        let scene = Scene::of(root, grid, window, cx);
        let (zones, kind) = (zones(&scene, Some(kind)), Some(kind));
        let titles = |drawn: &Drawn| {
            let (width, height) = drawn.view;
            let tiles = drawn.tiles.iter().filter(move |(_, Rect { x, y, .. })| {
                *x > -1. && x + 24. < width && *y > -1. && y + 27. < height
            });
            tiles.map(|(id, _)| id.clone()).collect::<Vec<_>>()
        };
        let before = titles(&scene.now);
        let is_pin = |kind: &Kind| match kind {
            Kind::Section(section) => section.heading != "What Happened",
            _ => false,
        };
        let hides = |zone: &Zone| {
            let result = outcome(&scene, zone, kind)?;
            let after = titles(&result.after);
            let gone = before.iter().chain([&result.tile]);
            let gone = gone.filter(|id| !after.contains(id)).count();
            let tile = grid.tile(&result.tile).filter(|_| zone.side == Side::Tab);
            let watched = tile.is_some_and(|tile| {
                tile.tabs.iter().any(|tab| match &tab.kind {
                    Kind::Party | Kind::CurrentScene | Kind::Run | Kind::Lookup => true,
                    Kind::Section(section) => section.heading == "What Happened",
                    _ => false,
                })
            });
            let front = tile.and_then(|tile| scene.front(tile));
            let covers = front.is_some_and(|front| !is_pin(front) || !kind.is_some_and(is_pin));
            Some((watched, gone + usize::from(covers)))
        };
        let chosen = best(&scene, &zones, kind);
        let cells = (0..=grid.end_row()).flat_map(|row| (0..12).map(move |col| (col, row)));
        let least = kind.map(|kind| kind.spec().least).expect("a kind");
        let free = cells.filter_map(|(col, row)| Place::new(col, row, least));
        let free = free.filter(|place| grid.is_free(*place, None));
        let all = zones.iter().cloned().chain(free.map(Zone::free));
        let hidden = hides(&zones[chosen]).expect("a place for it");
        for zone in all {
            let less = hides(&zone).is_some_and(|other| other < hidden);
            assert!(
                !less,
                "{hidden:?} of {:?}, not {:?}",
                zones[chosen].place, zone.place
            );
        }
        // Lookup opens beside the page when a tab covers it. That place is never chosen.
        let covers_lookup = |at: usize| {
            let zone = &zones[at];
            let tile = outcome(&scene, zone, kind).and_then(|result| grid.tile(&result.tile));
            zone.side == Side::Tab && tile.is_some_and(crate::screen::Tile::has_lookup)
        };
        let at = at.map(|at| at as usize % zones.len());
        let at = at.filter(|at| !covers_lookup(*at)).unwrap_or(chosen);
        let result = outcome(&scene, &zones[at], kind).expect("a place for it");
        assert!(titles(&result.after).contains(&result.tile), "its title");
        (at, result)
    })
}

/// The page draws each tile where the outcome has it.
#[track_caller]
fn draws(shell: &mut Shell, result: &Outcome, before: &[String], why: &str) {
    let view = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.bounds());
    let ids = ids_of(shell);
    let near = |a: Pixels, b: f32| (f32::from(a) - b).abs() <= 1.;
    let (width, height) = result.after.view;
    let sizes = (view.size.width, view.size.height);
    assert!(
        near(sizes.0, width) && near(sizes.1, height),
        "{why}: the view {sizes:?}, not {:?}",
        result.after.view
    );
    assert_eq!(ids.len(), result.after.tiles.len(), "{why}");
    let mut scrolled = None;
    for (id, rect) in &result.after.tiles {
        let id = ids.iter().find(|other| match before.contains(id) {
            true => *other == id,
            false => !before.contains(other),
        });
        let at = tile_box(shell, id.expect("the tile"));
        // A column scrolls the new tile clear of its result.
        let bar = shell.bounds("Window results");
        let bar = bar.map_or(0., |bar| f32::from(view.bottom() - bar.top()) + 8.);
        let above = rect.y - f32::from(at.top() - view.top());
        let all = *scrolled.get_or_insert(above);
        let same = near(at.left() - view.left(), rect.x)
            && (-1. ..=bar + 1.).contains(&above)
            && (above - all).abs() <= 1.
            && near(at.size.width, rect.width)
            && near(at.size.height, rect.height);
        assert!(same, "{why}: {id:?} in {view:?} is at {at:?}, not {rect:?}");
    }
}

fn ids_of(shell: &mut Shell) -> Vec<String> {
    shell.read_app(|app| {
        let tiles = &app.screen.screen().unwrap().grids[0].tiles;
        tiles.iter().map(|tile| tile.id.clone()).collect()
    })
}

/// The place of a new tab is chosen by its result. The result is what the page then draws.
#[test]
fn the_expected_result_of_a_place_is_what_the_page_draws() {
    let mut seed = 0x5eed_u32;
    let mut random = |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % below
    };
    for (name, size) in [
        ("least", crate::gui::WINDOW_MIN_SIZE),
        ("usual", crate::gui::WINDOW_SIZE),
        ("wide", SIZES[1]),
    ] {
        let mut shell = at(&format!("screen-expected-{name}"), size);
        harbour(&mut shell);
        for count in 0..16 {
            let file = random_layout(&mut random);
            write_screen(&mut shell, &file);
            // Beside a panel in the least window, a result wraps and takes a line more.
            if name != "least" && random(3) == 0 {
                shell.press("ctrl-k");
            }
            let height = (random(3) == 0).then(|| 48 + 4 * random(19) as u16);
            let mut steps = |most| px(-120. * random(most) as f32);
            let from = gpui::point(steps(3), steps(6));
            let tracker = random(3) == 0;
            shell.update_and_notify(|root| {
                root.app.trackers.acts.clear();
                if tracker {
                    root.app.trackers.acts.say("torch", "The torch is out.");
                }
                root.app.screen_kept.row_height = height;
                root.pages.screen.grid("table").scroll.set_offset(from);
            });
            shell.settle();
            let why = |act: &str| format!("{name} {count}, {act}, {height:?}, {from:?}: {file}");
            for (heading, zone) in [("Market", None), ("Harbour", Some(random(40)))] {
                let kind = Kind::Section(Section {
                    target: Target::ThisSession,
                    heading: heading.to_owned(),
                });
                let before = ids_of(&mut shell);
                let (at, result) = expected(&mut shell, &kind, zone);
                open(&mut shell, Target::ThisSession, heading);
                // The first pin goes where the map has it.
                if zone.is_some() {
                    shell.update(|root, _, _| {
                        root.pages.screen.placement.as_mut().unwrap().at = at;
                    });
                }
                shell.press("enter");
                draws(&mut shell, &result, &before, &why(heading));
            }
            shell.click("Arrange");
            shell.update_and_notify(|root| {
                root.pages
                    .screen
                    .grid("table")
                    .scroll
                    .set_offset(Default::default());
            });
            let before = ids_of(&mut shell);
            // A tile for the Lookup in the panel closes the panel: the page then gets wider.
            let kind = match shell.read_app(|app| app.lookup.place()) {
                crate::lookup::Place::Closed => Kind::Lookup,
                _ => Kind::Rolls,
            };
            let (_, result) = expected(&mut shell, &kind, None);
            shell.update(|root, window, cx| {
                arrange::add(root, "table", Some(kind), None, window, cx);
            });
            shell.settle();
            shell.click("Done");
            draws(&mut shell, &result, &before, &why("Add tile"));
        }
    }
}
