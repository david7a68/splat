//! `Pin to DM screen`: the map of places, from any page.
use super::*;
use crate::screen::{Section, Target};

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

fn says(shell: &mut Shell, start: &str) -> bool {
    shell.has_text(|text| text.starts_with(start))
}

#[test]
fn the_map_adds_a_tab_a_tile_or_a_split() {
    let mut shell = playing_screen("map", crate::gui::WINDOW_MIN_SIZE, FILE);
    let file = shell.screen_file();
    market(&mut shell);
    shell.expect_unclipped("Pin here");
    shell.click("id:pin-grid");
    shell.press("down enter");
    shell.expect_unclipped("2 · Table");
    shell.press("escape");
    market(&mut shell);
    shell.press("home right");
    shell.capture("screen-map__01-split__960x640");
    shell.press("enter");
    assert_eq!(
        place_of(&mut shell, "left").unwrap().span.cols,
        3,
        "a split"
    );
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "both tiles go back");
    market(&mut shell);
    shell.click("Add tab to Due +1");
    assert!(says(&mut shell, "New tab in Due"));
    shell.press("enter");
    let pinned = file.read().unwrap();
    market(&mut shell);
    shell.press("enter");
    file.expect_bytes(&pinned, "the same section is not pinned twice");
    open(&mut shell, Target::Note("Other.md".into()), "Market");
    shell.expect_target("Pin here", "another note may have that heading");
    shell.press("escape");
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "Undo gives the exact bytes back");

    // The file changes under the open map.
    shell.click("Arrange");
    market(&mut shell);
    let outside = FILE.replace("Table", "Elsewhere");
    write_screen(&mut shell, &outside);
    shell.press("right enter");
    file.expect_bytes(outside.as_bytes(), "an old map places nothing");
    shell.click("Refresh map");
    shell.press("escape");
    shell.click("Tile actions for “Party”");
    shell.click("Swap with “Due +1”");
    assert_eq!(place_of(&mut shell, "left").unwrap().col, 6);
    shell.press("ctrl-z");
    file.expect_bytes(outside.as_bytes(), "Undo of a swap");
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
    let words = "# Keep\n\n## Vault\n\nThe vault is under the keep.\n";
    fs::write(&note, words).unwrap();
    shell.reload_index(None);
    shell.press("ctrl-k");
    shell.type_text("Vault");
    shell.click("Pin section…");
    let before = file.read().unwrap();
    for changed in [
        format!("{words}\n## Vault\n\nAnother.\n"),
        words.replace("Vault", "Cellar"),
    ] {
        fs::write(&note, changed).unwrap();
        shell.press("enter");
        file.expect_bytes(&before, "a heading that is twice or gone");
    }
    shell.expect_painted("This heading is gone. Choose another section.", "why");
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
    shell.press("ctrl-k");
    shell.type_text("Verori");
    let to = tile(&mut shell, "Due").center();
    let pin = shell.scroll_into_view("Pin to DM screen");
    shell.drag(pin, to);
    shell.settle();
    shell.expect_tab_of("other", "Verori", "a drop on a tile adds a tab");
    let held = file.read().unwrap();
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click("tab Due");
    let verori = shell.read_app(|app| app.lookup.current_id().unwrap());
    shell.show_page(Page::Library);
    shell.update_app(|app| app.lookup.open_id(verori));
    shell.scroll_into_view("Pin to DM screen");
    shell.click_through(&["Pin to DM screen", "Select existing tab in Due +1"]);
    shell.capture("screen-pin-existing__01-existing__1920x1080");
    shell.press("enter");
    shell.expect_painted("Selected “Verori” in Table, with “Due”.", "the answer");
    assert_eq!(shell.page(), Page::Library);
    file.expect_bytes(&held, "nothing is written");
    shell.show_page(Page::Screen);
    shell.expect_tab_of("other", "Verori", "it is in front");
    shell.click(&undo);
    file.expect_bytes(TILES.as_bytes(), "the pin's own Undo");
}

/// Two pages of tiles, one over the other: a grid that scrolls at the least window.
const TALL: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"fights","col":0,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"encounters"}]},
    {"id":"party","col":6,"row":0,"cols":6,"rows":8,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"clues","col":0,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Clues"}]},
    {"id":"names","col":6,"row":8,"cols":6,"rows":7,"tabs":[{"id":"view","kind":"section","heading":"Names"}]}
]}]}"#;

/// Only what the DM watches during play, each at its usual size.
const WATCHED: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"party","col":0,"row":0,"cols":4,"rows":3,"tabs":[{"id":"view","kind":"party"}]},
    {"id":"scene","col":4,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"current-scene"}]},
    {"id":"lookup","col":8,"row":0,"cols":4,"rows":7,"tabs":[{"id":"view","kind":"lookup"}]},
    {"id":"fight","col":0,"row":3,"cols":4,"rows":4,"tabs":[{"id":"view","kind":"run"}]}]}]}"#;

/// The tiles that the DM sees whole, with the count of their tabs. In a grid that scrolls, a result
/// covers the foot of the last ones.
fn in_view(shell: &mut Shell) -> Vec<(String, usize)> {
    let tiles = shell.read_app(|app| app.screen.screen().unwrap().grids[0].tiles.clone());
    let area = shell.expect_bounds("screen-grid", "the grid");
    let tiles = tiles.into_iter().filter(|tile| {
        let at = tile_box(shell, &tile.id);
        at.top() >= area.top() && at.bottom() <= area.bottom() + crate::gui::theme::XXL
    });
    tiles.map(|tile| (tile.id, tile.tabs.len())).collect()
}

/// The place that Pin and Add tile choose, in each layout and window. The tiles that the DM saw
/// stay in view, and the new one is there with them.
#[test]
fn a_new_tile_is_seen_and_puts_nothing_out_of_view() {
    let (least, usual) = (crate::gui::WINDOW_MIN_SIZE, crate::gui::WINDOW_SIZE);
    // In the full starter: beside the list of fights, beside the log, then a tab on the first pin.
    let starter: &[_] = &[(0, 5, 4, 2), (4, 5, 4, 2), (0, 5, 4, 2)];
    let cases = [
        ("least", None, least, starter),
        ("usual", None, usual, starter),
        ("large", None, (3840., 2160.), &[(0, 7, 4, 5), (4, 7, 4, 5)]),
        ("gap", Some(TWO_GRIDS), usual, &[(8, 0, 4, 5)]),
        ("watched", Some(WATCHED), SIZES[1], &[(0, 5, 4, 2)]),
        ("scrolled", Some(TALL), least, &[(0, 8, 6, 3)]),
    ];
    for (name, file, size, places) in cases {
        let mut shell = at(&format!("screen-in-view-{name}"), size);
        harbour(&mut shell);
        if let Some(file) = file {
            write_screen(&mut shell, file);
        }
        match name {
            "scrolled" => shell.press("alt-3"),
            // The strip of a fight takes room too.
            "usual" | "watched" => playing(&mut shell),
            _ => {}
        }
        let start = in_view(&mut shell);
        assert!(start.len() > 1, "{name}: {start:?}");
        let check = |shell: &mut Shell, before: &[(String, usize)], place, how: &str| {
            let now = in_view(shell);
            let scroll = shell.update(|root, _, _| root.pages.screen.grid("table").scroll.clone());
            let scrolls = scroll.max_offset().y > px(0.5);
            assert_eq!(scrolls, name == "scrolled", "{name}, {how}: a scroll bar");
            let new: Vec<_> = now.iter().filter(|tile| !before.contains(tile)).collect();
            let [(new, _)] = &new[..] else {
                panic!("{name}, {how}: one new tab in view, not {new:?}")
            };
            let at = place_of(shell, new).unwrap();
            let at = (at.col, at.row, at.span.cols, at.span.rows);
            assert_eq!(at, place, "{name}, {how}");
            for (tile, _) in before {
                let stays = now.iter().any(|(id, _)| id == tile);
                assert!(stays, "{name}, {how}: {tile} left the view");
            }
            shell.expect_tile_focus(new, how);
            now
        };
        shell.click("Arrange");
        shell.click_through(&["Add tile", "Section", "What happened", "Done"]);
        check(&mut shell, &start, places[0], "Add tile, then Done");
        shell.click("Undo add “What happened”");
        let mut before = in_view(&mut shell);
        assert_eq!(before, start, "{name}: Undo");
        for (at, place) in places.iter().enumerate() {
            open(&mut shell, Target::ThisSession, &format!("Market {at}"));
            shell.press("enter");
            before = check(&mut shell, &before, *place, &format!("pin {at}"));
        }
        let (width, height) = size;
        shell.capture(&format!("screen-in-view__{name}__{width}x{height}"));
    }
}
