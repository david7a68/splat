//! Drafts of tile settings after a restart: each belongs to its grid, tile, tab and kind.
use super::super::settings::{Field, SettingsKind, Value};
use super::*;
use crate::screen::{Section, Target};

const FILE: &str = r#"{"version":2,"grids":[
    {"id":"table","name":"Table","tiles":[
        {"id":"right","col":6,"row":0,"cols":6,"rows":5,"tabs":[
            {"id":"first","kind":"section","heading":"Recap"},
            {"id":"second","kind":"section","heading":"Log"}]},
        {"id":"left","col":0,"row":0,"cols":6,"rows":5,"tabs":[
            {"id":"keys","kind":"quick-actions"}]}]},
    {"id":"other","name":"Table","tiles":[]}]}"#;

fn section(heading: &str) -> Value {
    let target = Target::ThisSession;
    let heading = heading.to_owned();
    Value::Section(super::super::tiles::section::Settings::of(&Section {
        target,
        heading,
    }))
}

#[test]
fn a_draft_names_its_tab_and_outlives_it() {
    let name = "saved-screen-settings";
    let mut shell = Shell::small(name, Seed::Campaign);
    shell.click("DM screen");
    write_screen(&mut shell, FILE);
    shell.update_and_notify(|root| {
        let edits = &mut root.pages.screen.loaded.as_mut().unwrap().edits;
        let of = |tab: &str| {
            Field::Tab(
                "table".into(),
                "right".into(),
                tab.into(),
                SettingsKind::Section,
            )
        };
        edits.insert(of("first"), (section("Recap"), section("Recap draft")));
        edits.insert(of("second"), (section("Log"), section("Log draft")));
        edits.insert(
            Field::NewSection("table".into()),
            (section(""), section("A new tile")),
        );
    });
    // The tile goes to another grid and back. Its drafts go with it.
    for (from, to) in [("table", "other"), ("other", "table")] {
        let key = crate::screen::TileKey {
            grid: from.into(),
            tile: "right".into(),
        };
        shell.update_app(|app| app.screen.send_tile(&key, to).unwrap());
        shell.settle();
        let drafts = shell.update(|root, _, _| {
            let edits = &root.pages.screen.loaded.as_ref().unwrap().edits;
            edits.keys().filter(|field| field.grid() == to).count()
        });
        assert_eq!(drafts, if to == "table" { 3 } else { 2 });
    }
    let mut shell = shell.reopen(name);
    shell.expect_index();
    let menu = "id:rail-saved-drafts-trigger";
    shell.click(menu);
    // Tiles are counted as they stand on the screen, not in the file.
    let log = "Log · 1 · Table · Tile 2 · Tab 2 · Section settings · DM screen";
    shell.expect_unclipped("1 · Table · New section tile · DM screen");
    shell.expect_unclipped("Recap · 1 · Table · Tile 2 · Tab 1 · Section settings · DM screen");
    shell.expect_unclipped(log);
    shell.capture("screen-draft-menu__settings__960x640");
    shell.press("escape");

    let mut reordered: serde_json::Value = serde_json::from_str(FILE).unwrap();
    let tabs = &mut reordered["grids"][0]["tiles"][0]["tabs"];
    tabs.as_array_mut().unwrap().reverse();
    write_screen(&mut shell, &reordered.to_string());
    shell.click(menu);
    shell.expect_unclipped("Log · 1 · Table · Tile 2 · Tab 1 · Section settings · DM screen");
    shell.expect_unclipped("Recap · 1 · Table · Tile 2 · Tab 2 · Section settings · DM screen");
    shell.press("escape");

    // A sync changes the kind of one tab and removes the other.
    write_screen(
        &mut shell,
        r#"{"version":2,"grids":[
        {"id":"table","name":"Table","tiles":[{"id":"right","col":6,"row":0,"cols":6,"rows":5,
            "tabs":[{"id":"first","kind":"quick-actions"}]}]},
        {"id":"other","name":"Table","tiles":[]}]}"#,
    );
    shell.click(menu);
    assert!(shell.shows_text("Restore the original tab in DM screen.json to open the draft."));
    shell.expect_unclipped(
        "Review Log · 1 · Table · Tile 1 · Tab second · Section settings · DM screen",
    );
    shell.click("Review Recap · 1 · Table · Tile 1 · Section settings · DM screen");
    shell.click("Copy draft");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Recap draft"));
    shell.click_through(&["Discard draft", "id:close-draft-review"]);

    // The file comes back: the other draft still has its words.
    write_screen(&mut shell, FILE);
    shell.click_through(&[menu, log]);
    shell.click("id:screen-section-heading");
    shell.press("ctrl-a ctrl-c");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Log draft"));
    shell.click("Save");
    let words = shell.screen_file().read_to_string().unwrap();
    assert!(
        words.contains("Log draft") && words.contains("Recap") && !words.contains("Recap draft")
    );
}
