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
        shell.update(|root, _, _| super::super::arrange::send_tile(root, &key, to).unwrap());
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

    // The file comes back. The tile moves while Undo still holds the first draft.
    write_screen(&mut shell, FILE);
    let right = crate::screen::TileKey {
        grid: "table".into(),
        tile: "right".into(),
    };
    let sent = shell.update(|root, _, cx| {
        let sent = super::super::arrange::send_tile(root, &right, "other").unwrap();
        cx.notify();
        sent
    });
    shell.settle();
    shell.click_through(&[menu, "Discarded drafts"]);
    shell.click_starting("Undo discard of Recap");
    shell.settle();
    shell.read(|root| {
        let field = Field::tab(&sent.with("first"), SettingsKind::Section);
        let edits = &root.pages.screen.loaded.as_ref().unwrap().edits;
        assert!(
            edits.get(&field) == Some(&(section("Recap"), section("Recap draft"))),
            "Undo restored the held draft to its tile"
        );
    });
    shell.update_and_notify(|root| super::super::arrange::send_tile(root, &sent, "table").unwrap());
    shell.settle();
    // The other draft still has its words.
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

/// A removed copy and a tile moved into its space have the same tab ids.
#[test]
fn moving_into_a_copy_keeps_both_settings_drafts() {
    move_into_copy("screen-drafts-copy", CopyDrafts::BeforeMove);
    move_into_copy("screen-drafts-after-reset", CopyDrafts::AfterReset);
    move_into_copy(
        "screen-drafts-reformatted",
        CopyDrafts::AfterReformatAndReset,
    );
}

enum CopyDrafts {
    BeforeMove,
    AfterReset,
    AfterReformatAndReset,
}

fn move_into_copy(name: &str, when: CopyDrafts) {
    use crate::screen::TileKey;
    let mut shell = Shell::small(name, Seed::Campaign);
    shell.click("DM screen");
    write_screen(&mut shell, FILE);
    let copy = shell.update_app(|app| app.screen.copy_grid("table").unwrap());
    let key = |grid: &str, tile: &str| TileKey {
        grid: grid.into(),
        tile: tile.into(),
    };
    let original = key("table", "right");
    let removed = key(&copy, "right");
    let tab = |tile: &TileKey| Field::tab(&tile.with("first"), SettingsKind::Section);
    let add = |tile: &TileKey| Field::AddSection(tile.grid.clone(), tile.tile.clone());
    let drafts = |tile: &TileKey, words: &str| {
        [
            (tab(tile), (section("Recap"), section(words))),
            (add(tile), (section(""), section(&format!("{words} next")))),
        ]
    };
    let park = |shell: &mut Shell, tile, words| {
        shell.update_and_notify(|root| {
            root.pages.screen.loaded().edits.extend(drafts(tile, words));
        });
    };
    if matches!(when, CopyDrafts::BeforeMove) {
        for (tile, words) in [(&original, "  First  "), (&removed, "  Second  ")] {
            park(&mut shell, tile, words);
            shell = shell.reopen(name);
            shell.expect_index();
        }
    }
    if shell.page() != Page::Screen {
        shell.click("DM screen");
    }
    shell.click("Arrange");
    let check = |shell: &mut Shell, at: &TileKey, missing: bool| {
        shell.settle();
        shell.read(|root| {
            let screen = &root.app.screen;
            let state = &root.pages.screen;
            let edits = &state.loaded.as_ref().unwrap().edits;
            assert_eq!(edits.len(), 4, "each tile still owns both drafts");
            assert!(screen.tile(at).is_some());
            assert_eq!(screen.tile(&removed).is_none(), missing);
            let campaign = root.app.campaigns.active_id().unwrap();
            for (tile, words, blocked) in
                [(at, "  First  ", false), (&removed, "  Second  ", missing)]
            {
                for (field, edit) in drafts(tile, words) {
                    assert!(edits.get(&field) == Some(&edit), "{field:?} lost {words:?}");
                    let mut rows = state.draft_fields(campaign, screen);
                    let (_, _, why) = rows
                        .find(|(owner, ..)| owner == &field)
                        .expect("recovery row");
                    assert_eq!(why.is_some(), blocked, "{field:?}");
                }
            }
        });
    };
    let send = |shell: &mut Shell, from: &TileKey, to: &str| {
        shell.update(|root, _, cx| {
            let sent = super::super::arrange::send_tile(root, from, to).unwrap();
            cx.notify();
            sent
        })
    };
    if !matches!(when, CopyDrafts::BeforeMove) {
        // Neither tile has a draft when the move chooses its destination key.
        shell.update_and_notify(|root| root.app.screen.remove_tile(&removed).unwrap());
        if matches!(when, CopyDrafts::AfterReformatAndReset) {
            // An editor saves the same layout without the final newline.
            let text = shell.screen_file().read_to_string().unwrap();
            write_screen(&mut shell, text.strip_suffix('\n').unwrap());
        }
        let sent = send(&mut shell, &original, &copy);
        shell.settle();
        shell.click("Put the layout back");
        park(&mut shell, &original, "  First  ");
        park(&mut shell, &removed, "  Second  ");
        check(&mut shell, &original, false);
        shell.press("ctrl-z");
        check(&mut shell, &sent, true);
        shell.press("ctrl-shift-z");
        check(&mut shell, &original, false);
        return;
    }
    check(&mut shell, &original, false);
    shell.update_and_notify(|root| root.app.screen.remove_tile(&removed).unwrap());
    check(&mut shell, &original, true);
    let sent = send(&mut shell, &original, &copy);
    check(&mut shell, &sent, true);
    shell.press("ctrl-z");
    check(&mut shell, &original, true);
    shell.press("ctrl-z");
    check(&mut shell, &original, false);
    shell.press("ctrl-shift-z ctrl-shift-z");
    check(&mut shell, &sent, true);

    // The second move and the removal leave no tabs to match when the layout returns.
    let last = send(&mut shell, &sent, "other");
    check(&mut shell, &last, true);
    shell.update_and_notify(|root| root.app.screen.remove_tile(&last).unwrap());
    shell.settle();
    shell.click("Put the layout back");
    check(&mut shell, &original, false);
    shell.press("ctrl-z ctrl-z");
    check(&mut shell, &last, true);
    shell.press("ctrl-shift-z ctrl-shift-z");
    check(&mut shell, &original, false);
    shell.press("ctrl-z ctrl-z ctrl-z");
    check(&mut shell, &sent, true);
    let mut shell = shell.reopen(name);
    shell.expect_index();
    check(&mut shell, &sent, true);
}
