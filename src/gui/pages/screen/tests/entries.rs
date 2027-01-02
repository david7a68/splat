//! Entry tabs: pins, their Reader, links, the tab strip, and the search that adds a tab.
use super::*;
use crate::gui::pages::reader::entry::quiet_frame;
use crate::lookup::Place;

/// The pin of the entry named `name`, as the file keeps it.
fn pin_of(shell: &mut Shell, name: &str) -> serde_json::Value {
    shell.read_app(|app| {
        let index = app.lookup.index().expect("the index");
        let at = index.items.iter().position(|item| item.entry.name == name);
        let found = crate::screen::resolve_at(&index, at.expect("the entry"));
        let pin = crate::screen::Pin::of(&index, *found.one().expect("one file"));
        serde_json::json!({ "entry": pin.entry.as_str(), "name": pin.name })
    })
}

fn pins_of(shell: &mut Shell, names: &[&str]) -> Vec<serde_json::Value> {
    names.iter().map(|name| pin_of(shell, name)).collect()
}

/// A grid with an entry tile of `pins`, and the Lookup tile beside it.
fn entries_screen(pins: &[serde_json::Value], cols: u16, rows: u32) -> String {
    entries_at(pins, cols, 0, rows)
}

fn entries_at(pins: &[serde_json::Value], cols: u16, row: u32, rows: u32) -> String {
    let tabs = pins
        .iter()
        .map(|pin| serde_json::json!({ "id": pin["entry"], "kind": "entry", "pin": pin }));
    let tabs = tabs.collect::<Vec<_>>();
    serde_json::json!({ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "pins", "col": 0, "row": row, "cols": cols, "rows": rows, "tabs": tabs },
        { "id": "look", "col": 6, "row": 0, "cols": 6, "rows": 10,
          "tabs": [{ "id": "view", "kind": "lookup" }] } ] } ] })
    .to_string()
}

fn show(shell: &mut Shell, pins: &[serde_json::Value], cols: u16, rows: u32) {
    write_screen(shell, &entries_screen(pins, cols, rows));
    shell.expect_index();
}

fn world(name: &str, window: (f32, f32)) -> Shell {
    let mut shell = world_at(name, window);
    playing(&mut shell);
    shell.expect_index();
    shell
}

const CHANGED: &str = "DM screen.json changed outside Splat. Your last change was not saved.";

#[test]
fn entry_tabs_show_replace_and_close_their_pins() {
    let mut shell = world("screen-entries", SIZES[1]);
    let mut pins = pins_of(&mut shell, &["Gate Mechanics", "Setting", "Goblin Boss"]);
    let gone = serde_json::json!({ "entry": "gone:thing/lost-lantern", "name": "Lost Lantern" });
    pins.insert(2, gone);
    show(&mut shell, &pins, 6, 8);
    shell.expect_tab("Gate Mechanics", "the first tab shows");
    shell.expect_no_target("Tab actions for Setting", "only the shown tab has a menu");
    shell.expect_tile_text("pins", "Every forced trip rolls here.", "the Reader");
    shell.expect_unclipped("Roll 1d20");
    shell.press("alt-1 ctrl-f");
    shell.type_text("forced trip");
    shell.expect_unclipped("Find");
    shell.press("escape");
    shell.expect_no_target("Find", "Escape goes back to the pin");
    assert_eq!(quiet_frame(&mut shell, "the entry tile"), Ok(()));
    shell.capture("screen-entries__01-tabs__1920x1080");

    // Ctrl+Tab goes round. The tab shown is kept by campaign, grid and tile.
    shell.press("ctrl-shift-tab");
    shell.expect_tab("Goblin Boss", "round to the last");
    shell.press("ctrl-tab ctrl-shift-tab ctrl-shift-tab");
    shell.expect_tab("Lost Lantern", "the missing entry");
    let kept = shell.read_app(|app| {
        let campaign = app.campaigns.active_id().unwrap();
        let kept = &app.screen_kept.tabs[&campaign][0];
        format!("{} {} {}", kept.grid, kept.tile, kept.tab)
    });
    assert_eq!(kept, "table pins gone:thing/lost-lantern");

    // Replace the missing pin. The first match is another tab, so Enter refuses it.
    let words = "Splat cannot find “Lost Lantern”.";
    shell.expect_tile_text("pins", words, "a missing entry names itself");
    let file = shell.screen_file();
    let original = file.read().unwrap();
    shell.type_in("Replace entry", "goblin");
    shell.press("enter enter");
    shell.expect_focus("Search for a replacement entry");
    shell.expect_painted("Already pinned here", "the refusal");
    file.expect_bytes(&original, "a refused choice writes nothing");
    shell.right_click("grid “Table”");
    shell.expect_unclipped(Query::menu("Duplicate grid"));
    assert!(first_found(&mut shell).is_none(), "no list over the menu");
    shell.press("escape");
    shell.click("Search for a replacement entry");
    shell.expect_painted("Already pinned here", "the words and choice remain");
    shell.press("ctrl-a");
    shell.type_text("wolf");
    shell.press("tab");
    shell.expect_focus("Clear search");
    shell.press("enter");
    file.expect_bytes(&original, "Clear keeps the missing pin");
    shell.expect_focus("Search for a replacement entry");
    shell.type_text("wolf");
    shell.press("enter");
    file.expect_pins(
        &["Gate Mechanics", "Setting", "Wolf", "Goblin Boss"],
        "in its place",
    );
    shell.expect_tab("Wolf", "the same tab stays selected");
    shell.click("Undo replace “Wolf” in Table, column 1, row 1");
    file.expect_bytes(&original, "Undo gives the exact bytes back");

    shell.type_in("Replace entry", "wolf");
    let updated = entries_screen(&pins, 6, 9);
    fs::write(&file.0, &updated).unwrap();
    shell.press("enter");
    file.expect_bytes(
        updated.as_bytes(),
        "the replacement waited for the new layout",
    );
    shell.expect_focus("Search for a replacement entry");
    shell.expect_words(CHANGED);
    shell.press("enter");
    file.expect_pins(
        &["Gate Mechanics", "Setting", "Wolf", "Goblin Boss"],
        "the same replacement after sync",
    );
    shell.click("Undo replace “Wolf” in Table, column 1, row 1");
    file.expect_bytes(updated.as_bytes(), "Undo keeps the new tile height");

    shell.type_in("Replace entry", "wolf");
    let removed = entries_screen(&pins[..2], 6, 9);
    fs::write(&file.0, &removed).unwrap();
    shell.press("enter");
    shell.expect_no_target("Search for a replacement entry", "the tab is gone");
    shell.expect_words(CHANGED);
    file.expect_bytes(removed.as_bytes(), "no other tab was replaced");

    // A pin on a narrow tile: remove it, and its result stands in the page's footer.
    show(&mut shell, &pins, 3, 3);
    shell.click("tab Lost Lantern");
    shell.capture("screen-entries__02-missing-narrow__1920x1080");
    remove_tab(&mut shell, "Lost Lantern");
    file.expect_pins(&["Gate Mechanics", "Setting", "Goblin Boss"], "removed");
    let undo = undo_named(&mut shell, "Undo remove");
    result_at_footer(&mut shell, &undo);
    shell.click_through(&["tab Setting", "Open in Lookup"]);
    shell.expect_entry("Setting", "Open in Lookup");
    shell.expect_lookup(Place::Tile, "in the Lookup tile");
}

/// A new pin can be in the last two rows of the grid. Searching there must not move the grid.
#[test]
fn entry_results_stay_in_reach_at_the_bottom_of_the_grid() {
    let views = crate::gui::harness::layouts("screen-pin-search", Seed::World, |shell| {
        playing(shell);
        shell.expect_index();
        let pins = pins_of(shell, &["Setting", "Gate Mechanics"]);
        write_screen(shell, &entries_at(&pins, 4, 8, 2));
        shell.screen_reader();
        shell.press("alt-2 alt-n");
        shell.type_text("goblin");
        let field = shell.expect_unclipped("Search entries to pin");
        shell.press("down down down down down down down");
        let last = "Worg · Creature · CR 1/2";
        let row = shell.expect_unclipped(last);
        assert_eq!(shell.accessible("Button", last)["selected"], true);
        assert!(row.bottom() <= field.top() || row.top() >= field.bottom());
        shell.press("alt-1");
        shell.expect_tile_focus("look", "the other tile has the keyboard");
        assert!(first_found(shell).is_none(), "no list over the other tile");
        tab_to(shell, "alt-2", "Search entries to pin");
        assert_eq!(shell.accessible("Button", last)["selected"], true);
        assert_eq!(shell.expect_unclipped(last), row);
        assert_eq!(shell.expect_unclipped("Search entries to pin"), field);
        shell.click_at(row.center());
        shell.expect_tab_of("pins", "Worg", "the last visible result");
        shell.expect_accessible_focus("Worg, tile 2");
        shell.press("ctrl-tab");
        shell.expect_accessible_focus("Setting, tile 2");
        // A second search from another tab marks the last result as pinned.
        shell.press("ctrl-tab alt-n");
        shell.type_text("goblin");
        shell.press("down down down down down down down");
        shell.expect_unclipped("Worg · Creature · CR 1/2 · Pinned");
        shell.capture_layout("screen-pin-search");
        tab_within(shell, 3, "", "Cancel");
        shell.expect_unclipped("Worg · Creature · CR 1/2 · Pinned");
        shell.press("enter");
        shell.expect_accessible_focus("Gate Mechanics, tile 2");
        (field.size.width, tile_box(shell, "pins").size.height)
    });
    assert!(views.narrow.0 < views.desktop.0 && views.desktop.0 < views.full_4k.0);
    assert!(views.minimum.1 < views.narrow.1 && views.desktop.1 < views.tall.1);

    // At mid-height eight rows and the tip about more matches need more room than either side has.
    let mut shell = world("screen-pin-replace", crate::gui::WINDOW_MIN_SIZE);
    missing_pin(&mut shell);
    let file = shell.screen_file();
    let held = file.read().unwrap();
    shell.type_in("Replace entry", "goblin");
    let anchor = shell.expect_unclipped("Search for a replacement entry");
    shell.press("enter");
    shell.expect_painted("Already pinned here", "the first match is not available");
    shell.press("down down down down down down down");
    shell.expect_unclipped("Worg · Creature · CR 1/2");
    shell.press("ctrl-a");
    shell.type_text("g");
    let first = first_found(&mut shell).expect("the first match");
    shell.expect_painted("More entries match.", "the help stays outside the list");
    let before = shell.expect_unclipped(&first);
    let down = gpui::ScrollDelta::Lines(gpui::point(0., -10.));
    shell.scroll(before.center(), down, Modifiers::default());
    let after = shell.expect_bounds(&first, "a scrolled match");
    assert!(after.top() < before.top(), "the wheel scrolled the list");
    shell.capture_step("screen-pin-replace__01-scrolled");
    shell.press("alt-1");
    assert!(first_found(&mut shell).is_none(), "no list over Lookup");
    shell.click("Search for a replacement entry");
    assert_eq!(
        shell.expect_unclipped(&first),
        before,
        "the choice is back in view"
    );
    shell.scroll(before.center(), down, Modifiers::default());
    shell.press("down up");
    assert_eq!(shell.expect_unclipped(&first), before);
    assert_eq!(
        shell.expect_unclipped("Search for a replacement entry"),
        anchor
    );
    shell.click("Cancel");
    shell.expect_tile_focus("pins", "back from a refused replacement");
    file.expect_bytes(&held, "Cancel changed nothing");

    // A vanished choice must not make Enter take its neighbour after the next scan.
    let path = shell.campaign().path.join("Harbour light.md");
    shell.flat_note("Harbour light.md", "splat_type: location", "At the gate.");
    shell.flat_note("Harbour light keeper.md", "splat_type: npc", "At the gate.");
    let saved = fs::read(&path).unwrap();
    for replace in [true, false] {
        shell.reload_index(None);
        if replace {
            shell.click("Replace entry");
        } else {
            shell.press("alt-2 alt-n");
        }
        shell.type_text("Harbour light");
        let first = shell.target_starting("Harbour light · ");
        shell.expect_unclipped(&first);
        fs::remove_file(&path).unwrap();
        shell.press("enter");
        file.expect_bytes(&held, "a missing choice changes no tab");
        shell.expect_contains("Harbour light.md");
        shell.reload_index(None);
        shell.press("enter enter");
        file.expect_bytes(&held, "the keeper has not been chosen");
        let other = shell.target_starting("Harbour light keeper · ");
        shell.expect_unclipped(&other);
        shell.expect_contains("Harbour light.md");
        shell.click("Cancel");
        fs::write(&path, &saved).unwrap();
    }
    fs::remove_file(&path).unwrap();
    fs::remove_file(shell.campaign().path.join("Harbour light keeper.md")).unwrap();
    shell.reload_index(None);

    // The wheel leaves Gate Mechanics selected. Enter must show it before writing it.
    for replace in [true, false] {
        if replace {
            shell.click("Replace entry");
        } else {
            shell.press("alt-2 alt-n");
        }
        shell.type_text("g");
        let gate = shell.target_starting("Gate Mechanics · ");
        let full = shell.expect_unclipped(&gate);
        shell.scroll(full.center(), down, Modifiers::default());
        assert!(shell.expect_bounds(&gate, "scrolled").top() < full.top());
        shell.press("enter");
        file.expect_bytes(&held, "the first Enter only reveals the choice");
        assert_eq!(shell.expect_unclipped(&gate), full);
        shell.press("enter");
        if replace {
            file.expect_pins(&["Gate Mechanics", "Goblin Boss"], "the replacement");
            shell.click("Undo replace “Gate Mechanics” in Table, column 1, row 4");
            file.expect_bytes(&held, "Undo restores the missing entry");
        } else {
            file.expect_pins(
                &["Lost Lantern", "Goblin Boss", "Gate Mechanics"],
                "the new tab",
            );
        }
    }
}

fn missing_pin(shell: &mut Shell) {
    shell.update_app(|app| app.screen_kept.row_height = Some(56));
    let mut pins = pins_of(shell, &["Goblin Boss"]);
    pins.insert(
        0,
        serde_json::json!({ "entry": "gone:thing/lost-lantern", "name": "Lost Lantern" }),
    );
    write_screen(shell, &entries_at(&pins, 3, 3, 3));
}

#[test]
fn namesake_pins_keep_the_chosen_file_through_replace_add_and_undo() {
    let sizes = crate::gui::harness::layouts("screen-pin-hounds", Seed::Campaign, |shell| {
        let ids = crate::gui::pages::run::tests::twin_hounds(shell);
        let guards = ["East", "West"].map(|side| {
            let rule =
                crate::library::note_text("Guard", "rule", None) + &format!("\n{side} gate.\n");
            let folder = shell.campaign().path.join(side);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("Guard.md"), &rule).unwrap();
            crate::content_workspace::note_id(&rule).unwrap()
        });
        shell.reload_index(Some(guards[0]));
        playing(shell);
        let missing =
            serde_json::json!({ "entry": "gone:thing/lost-lantern", "name": "Lost Lantern" });
        show(shell, &[missing], 6, 8);
        let file = shell.screen_file();
        let before = file.read().unwrap();
        shell.screen_reader();
        shell.type_in("Replace entry", "Twin Hound");
        let names = [0, 1].map(|n| format!("Twin Hound · Twin Hound {n}.md"));
        let choices = [0, 1].map(|n| {
            let row = shell.target_starting(&format!("{} · ", names[n]));
            shell.accessible("Button", &row);
            let bounds = shell.expect_unclipped(&row);
            assert!(
                shell
                    .drawn_in(bounds)
                    .contains(&format!("Twin Hound {n}.md"))
            );
            row
        });
        let width = shell.expect_unclipped(&choices[0]).size.width;
        shell.capture_layout("screen-pin-hounds-replace");
        shell.click(&choices[0]);
        file.expect_pins(&[&names[0]], "the replacement names the chosen file");
        let replaced = file.read().unwrap();
        shell.expect_unclipped(&format!(
            "Undo replace “{}” in Table, column 1, row 1",
            names[0]
        ));
        shell.press("alt-1");
        shell.expect_accessible_focus(&format!("{}, tile 1", names[0]));
        shell.press("alt-n");
        shell.type_text("Twin Hound");
        shell.expect_unclipped(&format!("{} · Pinned", choices[0]));
        shell.click(&choices[1]);
        file.expect_pins(&[&names[0], &names[1]], "both names survive a reload");
        let saved: serde_json::Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
        let tabs = &saved["grids"][0]["tiles"][0]["tabs"];
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(tabs[n]["pin"]["entry"], id.to_string());
            let tab = shell.expect_unclipped(&format!("tab {}", names[n]));
            assert!(shell.drawn_in(tab).contains(&format!("{n}.md")));
            let spoken = shell.accessible("Tab", &choices[n]);
            assert_eq!(spoken["selected"], n == 1);
        }
        shell.expect_accessible_focus(&format!("{}, tile 1", names[1]));
        shell.expect_painted(
            &format!("Pinned “{}”", names[1]),
            "the receipt names the file",
        );
        let undo = format!("Undo pin “{}” in Table, column 1, row 1", names[1]);
        shell.expect_unclipped(&undo);
        shell.capture_layout("screen-pin-hounds-tabs");
        let height = tile_box(shell, "pins").size.height;
        shell.click(&undo);
        file.expect_bytes(&replaced, "Undo keeps the other file");
        shell.press("alt-1 ctrl-z");
        file.expect_bytes(&before, "Undo restores the missing pin");

        // Two rules share a name, kind, source and basename. Only the folder differs.
        shell.type_in("Replace entry", "Guard");
        let choices = ["East", "West"].map(|side| {
            let title = format!("Guard · {side}/");
            let row = shell.target_starting(&format!("{title} · "));
            let area = shell.expect_unclipped(&row);
            assert!(shell.drawn_in(area).contains(&format!("{side}/")));
            shell.accessible("Button", &row);
            (title, row)
        });
        shell.capture_layout("screen-pin-rules-replace");
        shell.click(&choices[1].1);
        file.expect_pins(&[&choices[1].0], "West replaced the missing pin");
        let west = file.read().unwrap();
        shell.expect_unclipped("Undo replace “Guard · West/” in Table, column 1, row 1");
        shell.press("alt-1 alt-n");
        shell.type_text("Guard");
        shell.click(&choices[0].1);
        let saved: serde_json::Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
        let tabs = &saved["grids"][0]["tiles"][0]["tabs"];
        for (n, (title, row)) in choices.iter().enumerate() {
            let pin = &tabs[1 - n]["pin"];
            assert_eq!(pin["entry"], guards[n].to_string());
            assert_eq!(pin["name"], title.as_str());
            shell.expect_unclipped(&format!("tab {title}"));
            assert_eq!(shell.accessible("Tab", row)["selected"], n == 0);
        }
        shell.expect_painted("Pinned “Guard · East/”", "the result names the chosen rule");
        shell.capture_layout("screen-pin-rules-tabs");
        shell.click("Undo pin “Guard · East/” in Table, column 1, row 1");
        file.expect_bytes(&west, "Undo keeps the rule in West");
        shell.press("alt-1 ctrl-z");
        file.expect_bytes(&before, "Undo restores the missing pin again");
        shell.click_through(&["Arrange", "Add tile", "Entry"]);
        shell.type_text("Guard");
        for (_, row) in &choices {
            shell.expect_unclipped(row);
        }
        shell.capture_layout("screen-pin-rules-arrange");
        shell.click_through(&["Cancel", "Done"]);
        shell.press("ctrl-k");
        shell.type_text("Guard");
        // At minimum height Lookup can show only the selected row.
        let west = shell.read_app(|app| {
            let lookup = &app.lookup;
            (0..lookup.result_count())
                .find(|&at| {
                    lookup
                        .result_row(at)
                        .and_then(|row| row.file)
                        .is_some_and(|file| file.id == guards[1])
                })
                .expect("the West rule in Lookup")
        });
        for _ in 0..west {
            shell.press("down");
        }
        let west = shell.target_starting("Guard · West/ · ");
        shell.right_click(&west);
        shell.accessible("MenuItem", "Pin to DM screen…. West/");
        shell.click(Query::menu("Pin to DM screen…"));
        shell.expect_words("Pin “Guard · West/” to");
        shell.capture_layout("screen-pin-rules-map");
        (width, height)
    });
    assert!(sizes.compact.0 < sizes.desktop.0 && sizes.desktop.0 < sizes.full_4k.0);
    assert!(sizes.minimum.1 < sizes.narrow.1 && sizes.desktop.1 < sizes.tall.1);
}

#[test]
fn a_refused_replacement_stays_in_view_while_the_results_scroll() {
    use std::os::unix::fs::PermissionsExt;
    let views = crate::gui::harness::layouts("screen-pin-refused", Seed::World, |shell| {
        playing(shell);
        shell.expect_index();
        missing_pin(shell);
        shell.screen_reader();
        shell.type_in("Replace entry", "g");
        shell.press("down down down down down down down");
        let first = first_found(shell).expect("the first result");
        let last = shell.target_starting("Gaseous Form · Spell");
        shell.press("up");
        shell.expect_unclipped(&last);
        let file = shell.screen_file();
        let held = file.read().unwrap();
        let folder = file.0.parent().unwrap();
        let kept = fs::metadata(folder).unwrap().permissions();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
        shell.click(&last);
        fs::set_permissions(folder, kept).unwrap();
        file.expect_bytes(&held, "the replacement could not be written");
        let why = shell.target_starting("Could not save DM screen.json.");
        let reason = shell.expect_unclipped(&why);
        shell.expect_unclipped(&last);
        assert_eq!(shell.accessible("Button", &last)["selected"], true);
        let (_, list) = Query::from(last.as_str()).control();
        shell.expect_painted("More entries match.", "the tip stays in view too");
        shell.capture_layout("screen-pin-refused");
        shell.press("up up up up up up up");
        let top = shell.expect_unclipped(&first);
        assert_eq!(shell.expect_unclipped(&why), reason, "the reason stays put");
        shell.click("Cancel");
        file.expect_bytes(&held, "Cancel kept the old pin");
        (top.size.width, reason.size.height, list.size.height)
    });
    assert!(views.minimum.0 < views.desktop.0 && views.desktop.0 < views.full_4k.0);
    assert!(views.minimum.1 > views.desktop.1);
    assert!(views.minimum.2 < views.narrow.2);
}

#[test]
fn a_tab_strip_scrolls_and_keeps_the_shown_tab_whole() {
    let mut shell = world("screen-entries-narrow", SIZES[0]);
    let names: Vec<String> = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let creatures = index
            .items
            .iter()
            .filter(|item| item.entry.kind == "creature");
        creatures
            .map(|item| item.entry.name.clone())
            .take(8)
            .collect()
    });
    let pins: Vec<_> = names.iter().map(|name| pin_of(&mut shell, name)).collect();
    show(&mut shell, &pins, 3, 4);
    // Each name that is drawn is on a tab that the strip shows whole.
    let none_cut = |shell: &mut Shell, shown: &str| {
        let strip = shell.expect_bounds("tabs pins", "the strip");
        let texts = shell.texts().into_iter();
        let row =
            texts.filter(|(_, at)| strip.top() <= at.center().y && at.center().y < strip.bottom());
        let drawn: Vec<_> = row
            .map(|(words, _)| words)
            .filter(|w| names.contains(w))
            .collect();
        assert!(
            drawn.iter().any(|name| name == shown),
            "{shown} is in {drawn:?}"
        );
        for name in drawn {
            let tab = shell.bounds(&format!("tab {name}")).expect("the tab");
            assert!(tab.left() >= strip.left() - px(0.5) && tab.right() <= strip.right() + px(0.5));
        }
    };
    none_cut(&mut shell, &names[0]);
    shell.expect_no_target("More tabs before", "no ‹ at the start");
    shell.press("alt-1 ctrl-shift-tab");
    none_cut(&mut shell, &names[7]);
    shell.expect_no_target("More tabs after", "no › at the end");
    shell.press("ctrl-shift-tab ctrl-shift-tab ctrl-shift-tab");
    none_cut(&mut shell, &names[4]);
    assert!(shell.has_target("More tabs before") && shell.has_target("More tabs after"));
    shell.click("More tabs before");
    shell.expect_unclipped(&format!("Tab actions for {}", names[4]));
    shell.capture("screen-entries-narrow__01-middle__960x1080");

    // Each tab has its own reading place. The keys page the body.
    let offset = |shell: &mut Shell| tab_state(shell, "pins", |tab| tab.body.offset().y);
    shell.press("alt-1 pagedown");
    let down = offset(&mut shell);
    assert!(down < px(0.));
    shell.press("ctrl-tab");
    assert_eq!(offset(&mut shell), px(0.), "another tab starts at its top");
    shell.press("ctrl-shift-tab");
    assert_eq!(offset(&mut shell), down, "and the first keeps its place");

    // The search at the least span.
    show(&mut shell, &pins, 3, 3);
    shell.press("alt-1 alt-n");
    shell.type_text("goblin");
    shell.expect_unclipped("Search entries to pin");
    shell.expect_unclipped("Clear search");
    first_found(&mut shell).expect("the results");
    shell.capture("screen-entries-narrow__02-search__960x1080");
    let rows: Vec<_> = crate::gui::kit::probe::names()
        .into_iter()
        .filter(|name| name.contains(" · Creature · CR "))
        .collect();
    assert_eq!(rows.len(), 8, "each result has its full spoken name");
    let drawn = shell.drawn_words();
    for name in rows {
        let row = shell.expect_unclipped(&*name);
        let cr = name
            .split(" · ")
            .find(|part| part.starts_with("CR "))
            .unwrap();
        assert!(
            drawn
                .iter()
                .any(|(text, at)| row.contains(&at.center()) && text.contains(cr)),
            "{name} shows its rating"
        );
    }
    shell.click("Cancel");
    assert!(tile_has_keyboard(&mut shell, "pins"));

    // In the narrowest strip a tab with a count is whole too.
    let rolls = r#"{ "version": 2, "grids": [ { "id": "table", "name": "Table", "tiles": [
        { "id": "pins", "col": 0, "row": 0, "cols": 3, "rows": 4, "tabs": [
            { "id": "log", "kind": "section", "heading": "What happened" },
            { "id": "rolls", "kind": "rolls" } ] } ] } ] }"#;
    write_screen(&mut shell, rolls);
    shell.press("alt-1 ctrl-tab");
    shell.click("Arrange");
    shell.press("ctrl-j");
    shell.expect_unclipped("Close Notes");
    let strip = shell.expect_bounds("tabs pins", "the strip");
    let tab = shell.expect_bounds("tab Rolls", "the shown tab");
    assert!(tab.left() >= strip.left() - px(0.5) && tab.right() <= strip.right() + px(0.5));
    let drawn = shell.text_bounds(|text| text == "Rolls").expect("Rolls");
    assert!(tab.contains(&drawn.center()), "{drawn:?} in {tab:?}");
}

#[test]
fn an_entry_search_pins_once_and_undo_gives_the_bytes_back() {
    let mut shell = world("screen-entries-search", SIZES[1]);
    show(&mut shell, &[], 4, 6);
    shell.expect_tile_text("pins", "No tabs", "an empty tile");
    shell.press("ctrl-j");
    click_in(&mut shell, "pins", "Add tab");
    shell.click("Entry");
    shell.type_text("gob");
    shell.press("f6 shift-f6 escape");
    shell.expect_no_target(
        "Clear search",
        "the search keeps the keyboard: Escape clears it",
    );
    shell.press("escape");
    shell.expect_no_target("Search entries to pin", "then closes it");
    assert!(shell.notes_open(), "and leaves the Notes panel");
    shell.press("ctrl-j");

    let pins = pins_of(&mut shell, &["Goblin Boss", "Setting"]);
    show(&mut shell, &pins, 4, 6);
    let file = shell.screen_file();
    let held = file.read().unwrap();
    shell.resize(960., 640.);
    shell.press("ctrl-k");
    shell.type_text("Verori");
    shell.press("enter");
    shell.expect_entry("Verori", "an entry in the other tile");
    shell.scroll_into_view("Pin to DM screen");
    shell.press("alt-1 alt-n");
    shell.type_text("goblin");
    first_found(&mut shell).expect("the pin search has results");
    shell.click("Pin to DM screen");
    shell.expect_unclipped("Pin here");
    shell.capture_step("screen-entries-search__02-map");
    assert!(
        first_found(&mut shell).is_none(),
        "no list over the pin map"
    );
    shell.click("Split below Lookup");
    shell.expect_words("Split below Lookup");
    shell.capture_step("screen-entries-search__03-split");
    shell.click("Add tab to Lookup");
    shell.expect_words("Add tab to Lookup");
    shell.press("escape");
    file.expect_bytes(&held, "closing the map pinned nothing");
    // Ctrl+F searches an entry when its reader has the keyboard.
    shell.press("ctrl-k enter ctrl-f");
    shell.expect_unclipped("Find");
    shell.press("escape");
    shell.click("Search entries to pin");
    first_found(&mut shell).expect("the search resumes with its words");
    shell.screen_reader();
    shell.press("down");
    let second = shell.target_starting("Goblin Minion · ");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    shell.click_through(&["Pin to DM screen", "Add tab to Lookup", "Pin here"]);
    let saved: serde_json::Value = serde_json::from_slice(&file.read().unwrap()).unwrap();
    assert_eq!(
        saved["grids"][0]["tiles"][1]["tabs"][1]["pin"]["name"],
        "Verori"
    );
    file.expect_pins(&["Goblin Boss", "Setting"], "the first tile stays put");
    let resume = |shell: &mut Shell| {
        shell.click("Search entries to pin");
        shell.expect_unclipped(&second);
        assert_eq!(shell.accessible("Button", &second)["selected"], true);
    };
    resume(&mut shell);
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    file.expect_bytes(&held, "Undo restores only the Lookup tile");
    resume(&mut shell);
    shell.click("Cancel");
    shell.resize(1920., 1080.);
    shell.press("alt-1 ctrl-tab alt-n");
    shell.type_text("goblin");
    shell.press("down up enter");
    shell.expect_tab("Goblin Boss", "an entry pinned already is shown");
    file.expect_bytes(&held, "and nothing is written");
    shell.screen_reader();
    shell.press("alt-n");
    shell.type_text("goblin");
    shell.press("down");
    let second = shell.target_starting("Goblin Minion · ");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    refuse_pin_write(&mut shell, |shell| shell.press("enter"));
    shell.expect_unclipped(&second);
    shell.capture_step("screen-entries-search__04-pin-refused");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    shell.press("enter");
    shell.expect_no_target("Search entries to pin", "the retry succeeded");
    let pinned = pins_in_file(&file);
    assert_eq!(pinned[2], "Goblin Minion");
    assert!(
        pinned.len() == 3 && pinned[2] != "Goblin Boss",
        "the second result"
    );
    shell.expect_tab(&pinned[2], "the new tab is shown");
    let undo = undo_named(&mut shell, "Undo pin");
    result_at_footer(&mut shell, &undo);
    shell.capture("screen-entries-search__01-pinned__1920x1080");
    shell.click(&undo);
    file.expect_bytes(&held, "the pin's Undo");

    // The write discovers the change before the next file poll.
    shell.press("alt-1 alt-n");
    shell.type_text("goblin");
    shell.press("down");
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    let updated = entries_screen(&pins, 4, 7);
    fs::write(&file.0, &updated).unwrap();
    shell.press("enter");
    file.expect_bytes(updated.as_bytes(), "the new layout stays");
    shell.expect_focus("Search entries to pin");
    shell.expect_words(CHANGED);
    assert_eq!(shell.accessible("Button", &second)["selected"], true);
    shell.press("enter");
    file.expect_pins(&["Goblin Boss", "Setting", "Goblin Minion"], "the retry");
    let undo = undo_named(&mut shell, "Undo pin");
    shell.click(&undo);
    file.expect_bytes(updated.as_bytes(), "Undo keeps the new tile height");

    // A later change of another object stays through the Undo of a remove.
    remove_tab(&mut shell, "Goblin Boss");
    shell.update_and_notify(|root| {
        let renamed = root.app.screen.rename_grid("table", "Night");
        super::super::taken(root, renamed);
    });
    shell.click("1 older result");
    let undo = undo_named(&mut shell, "Undo remove");
    shell.click(&undo);
    file.expect_pins(&["Goblin Boss", "Setting"], "the tab is back");
    shell.expect_grid("Night", "and the later rename stays");

    // An outside change of the pins ends the search. A new one adds to the file as it is now.
    shell.press("alt-1 alt-n");
    shell.type_text("wolf");
    let outside = pins_of(&mut shell, &["Setting", "Verori"]);
    show(&mut shell, &outside, 4, 6);
    shell.expect_no_target("Search entries to pin", "its pins changed");
    shell.press("alt-1 alt-n");
    shell.type_text("wolf");
    shell.press("enter");
    file.expect_pins(&["Setting", "Verori", "Wolf"], "the outside change is kept");

    // A creature and its sync copy have one id: neither file is pinned.
    let creature = crate::library::note_text("Wayglass", "creature", None);
    let folder = shell.campaign().path;
    fs::write(folder.join("Wayglass.md"), &creature).unwrap();
    let copy = format!("{creature}\nOther numbers.\n");
    fs::write(folder.join("Wayglass (conflict).md"), copy).unwrap();
    shell.reload_index(None);
    let before = file.read().unwrap();
    shell.press("alt-1 alt-n");
    shell.type_text("wayglass");
    let first = first_found(&mut shell).expect("a result");
    shell.click(&first);
    shell.press("enter");
    shell.expect_painted(
        "In more than one file",
        "the search says why and stays open",
    );
    file.expect_bytes(&before, "nothing is pinned");
}

#[test]
fn a_disputed_pin_names_both_folders_in_play_arrange_and_the_map() {
    disputed_pin(SIZES[1]);
    disputed_pin(crate::gui::WINDOW_MIN_SIZE);
}

fn disputed_pin(size: (f32, f32)) {
    let mut shell = world("screen-disputed-pin", size);
    let folder = shell.campaign().path;
    let creature = crate::library::note_text("Wayglass", "creature", None);
    for side in ["East", "West"] {
        fs::create_dir_all(folder.join(side)).unwrap();
    }
    fs::write(folder.join("East/Wayglass.md"), &creature).unwrap();
    shell.reload_index(None);
    let (pin, file) = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let at = index
            .items
            .iter()
            .position(|item| item.entry.path == "East/Wayglass.md")
            .unwrap();
        let one = crate::screen::resolve_at(&index, at);
        (
            crate::screen::Pin::of(&index, *one.one().unwrap()),
            index.entry_file(at).unwrap(),
        )
    });
    show(&mut shell, &[serde_json::to_value(&pin).unwrap()], 6, 8);
    shell.press("alt-1");
    shell.expect_unclipped("Open in Lookup");
    let saved = shell.screen_file().read().unwrap();
    // A second copy arrives after the DM picked a destination for the first.
    shell.screen_reader();
    shell.press("ctrl-k");
    shell.type_text("Wayglass");
    shell.right_click("id:lookup-result-0");
    shell.click(Query::menu("Pin to DM screen…"));
    shell.expect_words("Pin “Wayglass” to");
    let destination = "Add tab to Lookup";
    shell.click(destination);
    fs::write(
        folder.join("West/Wayglass.md"),
        format!("{creature}\nOther numbers.\n"),
    )
    .unwrap();
    shell.reload_index(None);
    let why = shell.read_app(|app| pin.check(&app.lookup.index().unwrap(), &file).unwrap_err());
    for path in ["East/Wayglass.md", "West/Wayglass.md"] {
        assert!(why.contains(path), "{why}");
    }
    shell.press("enter");
    shell.expect_unclipped(Query::under("pin-map", &why));
    shell.expect_unclipped("Try again");
    shell.expect_words(destination);
    let selected = shell.accessible("Button", destination);
    assert_eq!(selected["selected"], true);
    assert_eq!(selected["description"], why);
    shell.capture_step("screen-disputed-pin__map");
    shell.press("escape");
    shell.expect_unclipped("Replace entry");
    shell.expect_tile_text("pins", &why, "the same warning in Play");
    shell.capture_step("screen-disputed-pin__play");
    shell.click("Arrange");
    shell.expect_tile_text("pins", &why, "the same warning in Arrange");
    shell.capture_step("screen-disputed-pin__arrange");
    shell
        .screen_file()
        .expect_bytes(&saved, "neither file replaced the pin");
}

#[test]
fn links_in_a_pin_open_in_lookup_and_ctrl_pins_them() {
    let mut shell = world_at("screen-entries-links", SIZES[1]);
    shell.click("DM screen");
    shell.expect_index();
    let pins = pins_of(&mut shell, &["Setting", "Verori"]);
    show(&mut shell, &pins, 6, 8);
    let link = link_at(&mut shell);
    shell.click_at(link);
    shell.expect_entry("Verori", "a link works before play");
    let play = shell.update_app(|app| app.sessions.gv_explicit_play());
    assert_eq!(play, None, "and starts no session");
    playing(&mut shell);
    let file = shell.screen_file();
    let held = file.read().unwrap();
    let link = link_at(&mut shell);
    shell.click_at_with(link, Modifiers::control());
    shell.expect_tab("Verori", "Ctrl shows the tab that is there");
    file.expect_bytes(&held, "nothing is pinned twice");

    // A link to a heading, and a bold name.
    let folder = shell.campaign().path;
    let filler = "A line of the keep.\n\n".repeat(60);
    let keep = format!("# Keep\n\n{filler}## Vault\n\nThe vault is under the keep.\n");
    fs::write(folder.join("Keep.md"), keep).unwrap();
    let gate = "# Portcullis\n\nThe **Goblin Boss** waits. See [[Keep#Vault|the vault]].\n";
    fs::write(folder.join("Portcullis.md"), gate).unwrap();
    shell.reload_index(None);
    let pins = pins_of(&mut shell, &["Portcullis", "Setting"]);
    show(&mut shell, &pins, 6, 8);
    let vault = link_named(&mut shell, "pins", "the vault");
    shell.click_at(vault);
    shell.expect_entry("Keep", "the link's note");
    let look = tile(&mut shell, "Lookup");
    let mut texts = shell.texts().into_iter();
    assert!(texts.any(|(words, at)| words == "Vault" && look.contains(&at.center())));
    let bold = link_named(&mut shell, "pins", "Goblin Boss");
    shell.click_at_with(bold, Modifiers::control());
    shell.expect_tab("Goblin Boss", "Ctrl on a bold name pins its entry");
    let frame = "# Frame\n\nThe gate:\n\n![[Portcullis]]\n";
    fs::write(folder.join("Frame.md"), frame).unwrap();
    shell.reload_index(None);
    let framed = pins_of(&mut shell, &["Frame", "Setting"]);
    show(&mut shell, &framed, 6, 8);
    let vault = link_named(&mut shell, "pins", "the vault");
    let held = file.read().unwrap();
    let keep = folder.join("Keep.md");
    let saved = fs::read(&keep).unwrap();
    fs::remove_file(&keep).unwrap();
    shell.click_at_with(vault, Modifiers::control());
    file.expect_bytes(&held, "a Ctrl-click also checks the file");
    shell.expect_contains("Keep.md");
    fs::write(&keep, saved).unwrap();
    let vault = link_named(&mut shell, "pins", "the vault");
    shell.click_at_with(vault, Modifiers::control());
    shell.expect_tab("Keep", "Ctrl in an embedded note pins too");
    show(&mut shell, &framed, 6, 8);
    let caption = link_named(&mut shell, "pins", "Portcullis");
    shell.click_at_with(caption, Modifiers::control());
    shell.expect_tab("Portcullis", "and so does Ctrl on the name of that note");

    // The Lookup tab in the same tile: Back returns to the source tab and its place.
    let mut screen: serde_json::Value = serde_json::from_str(&entries_screen(&pins, 6, 8)).unwrap();
    let tiles = &mut screen["grids"][0]["tiles"];
    let look = tiles[1]["tabs"][0].take();
    tiles.as_array_mut().unwrap().truncate(1);
    tiles[0]["tabs"].as_array_mut().unwrap().push(look);
    write_screen(&mut shell, &screen.to_string());
    shell.expect_index();
    shell.update_app(|app| app.lookup.set_query("goblin"));
    shell.click("tab Setting");
    let link = link_at(&mut shell);
    shell.click_at(link);
    shell.expect_tab("Lookup", "the link opens the tab");
    let results = shell.read_app(|app| app.lookup.results_shown());
    assert!(
        !results,
        "the linked entry, not the results of the old words"
    );
    shell.press("ctrl-f");
    shell.expect_unclipped("Find");
    shell.press("escape");
    shell.click("id:lookup-tile-back");
    shell.expect_tab("Setting", "Back returns to the source tab");

    // A reader far down the grid is revealed.
    let mut far: serde_json::Value = serde_json::from_str(&entries_screen(&pins, 6, 8)).unwrap();
    far["grids"][0]["tiles"][1]["row"] = 30.into();
    write_screen(&mut shell, &far.to_string());
    shell.click("tab Setting");
    let link = link_at(&mut shell);
    shell.click_at(link);
    shell.expect_unclipped("tile Lookup");
    shell.expect_tile_text("look", "Verori", "the distant reader shows the entry");
}

/// The tile says who a person is before the words of the note. Lookup changes the note.
#[test]
fn a_pinned_person_says_who_they_are() {
    // At the smallest window the first words of the note, or the way to write them, still show.
    for (size, name) in [((960., 640.), "960x640"), (SIZES[1], "1920x1080")] {
        pinned_people(size, name);
    }
}

fn pinned_people(size: (f32, f32), name: &str) {
    let mut shell = world("screen-entries-people", size);
    shell.flat_note("Locations/North Gate.md", "splat_type: location", "");
    let facts = "splat_type: npc\nsplat_occupation: toll keeper\nsplat_status: alive\n\
                 splat_in: '[[North Gate]]'";
    shell.flat_note("NPCs/Ives.md", facts, "Counts every cart.\n");
    shell.flat_note("NPCs/Mira.md", "splat_type: npc", "\n");
    shell.reload_index(None);
    let pins = pins_of(&mut shell, &["Ives", "Mira"]);
    show(&mut shell, &pins, 6, 8);
    let shown = words_in(&mut shell, "pins");
    let at = |words: &str| {
        let at = shown.find(words);
        at.unwrap_or_else(|| panic!("missing {words:?} in {shown}"))
    };
    for words in ["NPC", "toll keeper", "Alive", "North Gate"] {
        assert!(at(words) < at("Counts every cart."), "{words}: {shown}");
    }
    assert!(!shown.contains("File and source"), "{shown}");
    shell.expect_tile_text("pins", "Counts every cart.", "the first words show");
    shell.capture(&format!("screen-entries-people__01-facts__{name}"));
    shell.press("1 enter");
    shell.expect_entry("Ives", "Enter opens the note where it can change");
    shell.click("tab Mira");
    shell.expect_tile_text("pins", "Nothing written yet.", "a blank note says so");
    shell.expect_tile_text("pins", "NPC", "and what it is");
    shell.expect_unclipped("Write here");
    shell.capture(&format!("screen-entries-people__02-blank__{name}"));
    shell.click("Write here");
    shell.expect_entry("Mira", "the note opens");
    shell.type_text("Sells rope.");
    shell.press("ctrl-s");
    let file = shell.campaign().path.join("NPCs/Mira.md");
    assert!(fs::read_to_string(file).unwrap().contains("Sells rope."));
}

/// A package creature and a member with the same name and actions share no answer.
#[test]
fn rolls_in_a_pin_follow_the_file() {
    let mut shell = at("screen-preview", SIZES[1]);
    playing(&mut shell);
    shell.expect_index();
    let wolf = crate::fixtures::module_entry_id("cinder_wolf");
    let pin = pin_of(&mut shell, "Cinder Wolf");
    let body = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        index.items[index.position(wolf).unwrap()]
            .entry
            .body
            .clone()
    });
    let form = splat_party::members::Form {
        name: "Cinder Wolf".into(),
        level: "1".into(),
        armor_class: "13".into(),
        max_hp: "22".into(),
        ..Default::default()
    };
    let (path, mut note) = splat_party::members::new_note(&form).unwrap();
    note.push_str(&body);
    let member = splat::content::Entry::parse(&path, &note).unwrap().id;
    fs::write(shell.campaign().path.join(path), note).unwrap();
    shell.reload_index(Some(member));
    let hand = serde_json::json!({ "entry": member, "name": "Cinder Wolf" });
    show(&mut shell, &[pin, hand], 6, 12);
    shell.screen_reader();
    let names = crate::gui::kit::probe::names().into_iter();
    let twins = names.filter(|name| name.starts_with("tab Cinder Wolf · "));
    let twins = twins
        .map(|name| format!("{}, tile 1", &name["tab ".len()..]))
        .collect::<Vec<_>>();
    assert_eq!(twins.len(), 2, "each twin names its source");
    assert_ne!(twins[0], twins[1]);
    shell.click("Bite");
    let original = shell
        .attack_preview("Bite")
        .expect("the package pin rolled");
    shell.press("alt-1 ctrl-tab");
    shell.expect_accessible_focus(&twins[1]);
    assert_eq!(shell.attack_preview("Bite"), None, "the member did not");
    shell.click("Bite");
    let other = shell.attack_preview("Bite").expect("the member rolled");
    assert_ne!(other, original);
    shell.update_app(|app| app.lookup.open_id(wolf));
    shell.expect_unclipped(&other);
    let shown = crate::gui::kit::probe::find_all(&other);
    assert_eq!(shown.len(), 1, "the answer has one place");
    shell.press("alt-1 ctrl-tab");
    shell.expect_accessible_focus(&twins[0]);
    assert_eq!(shell.attack_preview("Bite"), None, "the other pin has none");
    // A pinned member has the numbers of the party, also while the DM arranges the grid.
    let iselle = pin_of(&mut shell, "Iselle Marrowind");
    show(&mut shell, std::slice::from_ref(&iselle), 6, 12);
    let from = "HP from the open fight · Sheet last read 3 h ago";
    shell.expect_tile_text("pins", from, "the source of the numbers");
    let checks = |name: &str| name.starts_with("pin-") && name.ends_with("-ability-strength");
    let checks = crate::gui::kit::probe::unique_name(checks).expect("the member's checks");
    let row = shell.expect_bounds(&*checks, "the checks of the member");
    assert!(row.size.height < px(40.0), "the name has room: {row:?}");
    // The open Lookup reader distinguishes its wolf in the fixed title, once.
    shell.expect_words("Ashen Marches");
    shell.expect_words("Creature · CR 1");
    assert!(!shell.has_text(|words| words == "Creature · CR 1 · Ashen Marches"));
    shell.capture("screen-preview__01-pinned-member__1920x1080");
    shell.click("Arrange");
    shell.expect_tile_text("pins", " · from the open fight", "the arranged tile");
    let tile = tile_box(&mut shell, "pins");
    let texts = shell.texts().into_iter();
    let names =
        texts.filter(|(text, at)| text == "Iselle Marrowind" && tile.contains(&at.center()));
    assert_eq!(names.count(), 1, "the title is the name");
    shell.capture("screen-preview__02-arranged-member__1920x1080");
    shell.expect_tile_text("pins", "Summary", "the sheet is shorter in Arrange");
    shell.press("escape");
    shell.click("Open in Party");
    assert_eq!(shell.page(), crate::Page::Party);
    let shown = shell.read_app(|app| app.party.selected_sheet().map(str::to_owned));
    assert_eq!(shown.as_deref(), Some("9100002"));

    // The same member in two tiles: a fold belongs to its own tile.
    let mut two: serde_json::Value =
        serde_json::from_str(&entries_screen(&[iselle], 6, 12)).unwrap();
    let tiles = two["grids"][0]["tiles"].as_array_mut().unwrap();
    let (own, other) = (tiles[0].clone(), &mut tiles[1]);
    (other["tabs"], other["rows"]) = (own["tabs"].clone(), own["rows"].clone());
    shell.show_page(crate::Page::Screen);
    write_screen(&mut shell, &two.to_string());
    shell.expect_index();
    shell.click(in_table("pins", "Fire Bolt"));
    shell.expect_unclipped(in_table("pins", "Close Fire Bolt"));
    let open = crate::gui::kit::probe::find_all("Close Fire Bolt");
    assert_eq!(open.len(), 1, "the other tile keeps it closed");
}

#[test]
fn arrange_summarizes_the_member_and_the_creature() {
    let previews = crate::gui::harness::layouts("screen-summary", Seed::Campaign, |shell| {
        playing(shell);
        shell.expect_index();
        let member = pin_of(shell, "Iselle Marrowind");
        show(shell, &[member], 6, 8);
        let wolf = crate::fixtures::module_entry_id("cinder_wolf");
        shell.update_app(|app| app.lookup.open_id(wolf));
        shell.click("Arrange");
        shell.capture_layout("screen-arranged-summaries");
        (
            tile_box(shell, "pins").size,
            words_in(shell, "look"),
            words_in(shell, "pins"),
        )
    });
    let sizes = previews.map(|(size, wolf, member)| {
        assert!(wolf.contains("Cinder Wolf"), "{wolf}");
        for fact in ["AC 13", "HP 22", "Speed 30 ft.", "CR 1"] {
            assert_eq!(wolf.matches(fact).count(), 1, "{fact} in {wolf}");
        }
        for duplicate in ["Armor Class ·", "Hit Points ·", "Source text"] {
            assert!(
                !wolf.contains(duplicate),
                "{duplicate} repeats the facts in {wolf}"
            );
        }
        assert!(wolf.contains("Summary"), "{wolf}");
        assert!(member.contains("Summary"), "{member}");
        *size
    });
    assert!(sizes.compact.width < sizes.desktop.width && sizes.desktop.width < sizes.full_4k.width);
    assert!(sizes.minimum.height < sizes.narrow.height && sizes.desktop.height < sizes.tall.height);
}
