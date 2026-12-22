//! `Pin to DM screen`: the map of places, from any page.
use super::*;
use crate::screen::{Section, Target};

const FILE: &str = r#"{"version":2,"grids":[{"id":"table","name":"Table","tiles":[
    {"id":"left","col":0,"row":0,"cols":6,"rows":6,"tabs":[{"id":"party","kind":"party"}]},
    {"id":"right","col":6,"row":0,"cols":6,"rows":6,"tabs":[{"id":"due","kind":"due"},{"id":"run","kind":"run"}]},
    {"id":"lower","col":0,"row":6,"cols":6,"rows":3,"tabs":[{"id":"fight","kind":"run"},{"id":"other","kind":"party"}]}
]},{"id":"other","name":"Table","tiles":[]}]}"#;

fn open(shell: &mut Shell, target: Target) {
    let heading = "Market".into();
    let kind = Kind::Section(Section { target, heading });
    shell.update(|root, window, cx| super::super::placement::open(root, kind, window, cx));
    shell.settle();
}

fn market(shell: &mut Shell) {
    open(shell, Target::ThisSession);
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
    assert!(
        says(&mut shell, "New tile,"),
        "the first choice is a free place"
    );
    shell.expect_no_target("Split left of Party", "Play splits no tile");
    shell.press("home pagedown");
    assert!(says(&mut shell, "New tab in Due"));
    shell.press("enter");
    let pinned = file.read().unwrap();
    market(&mut shell);
    shell.press("enter");
    file.expect_bytes(&pinned, "the same section is not pinned twice");
    open(&mut shell, Target::Note("Other.md".into()));
    assert!(
        says(&mut shell, "New tile,"),
        "another note may have that heading"
    );
    shell.press("escape");
    let undo = undo_named(&mut shell, "Undo add");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "Undo gives the exact bytes back");

    shell.click("Arrange");
    market(&mut shell);
    shell.press("home right");
    shell.capture("screen-map__01-split__960x640");
    shell.press("enter");
    assert_eq!(
        place_of(&mut shell, "left").unwrap().span.cols,
        3,
        "a split"
    );
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    file.expect_bytes(FILE.as_bytes(), "both changes go back");

    // The file changes under the open map.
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
