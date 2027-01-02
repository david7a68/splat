//! Rolls and references in a fight, the page's layouts at each size, and its scale.
use super::measure;
use super::tests::*;
use super::tests_open::{open_saved, start};
use crate::Page;
use crate::combat_sync::SyncState;
use crate::encounter_run::attack::Enter;
use crate::encounter_run::effect::Move;
use crate::encounter_run::{Command, Field, Panel, Phase, Run};
use crate::fixtures::{RUN, RUN_12, RUN_20, RUN_ARENA, Seed};
use crate::gui::harness::{Query, Shell, layouts};
use crate::gui::icons;
use crate::gui::kit::{self, probe};
use crate::gui::pages::screen::tests::rests::rolls_of;
use crate::gui::theme::{self, Type};
use crate::rolls::Mode;
use gpui::{Bounds, Modifiers, Pixels, ScrollDelta, point, px};
use splat::content::dice_text::{D20, RollLink};
use splat::content::inspiration::Inspiration;
use splat::dice::Random;
use splat_campaign::file_batch::outside;
use splat_combat::encounter_run::NOBODY_ACTS;
use std::sync::Arc;

fn armed(shell: &mut Shell) -> Option<Mode> {
    shell.read_run(|run| run.armed().map(|armed| armed.mode))
}

fn dice(shell: &mut Shell, faces: &[u32]) {
    let faces = faces.to_vec();
    on_run(shell, |run| {
        run.fixture_state().random = Random::controlled(faces)
    });
}

/// The button that does the next step is the only one that shows its key.
#[track_caller]
fn enter_is_on(shell: &mut Shell, name: &str) {
    let button = shell.expect_unclipped(name);
    let key = shell.expect_text(Query::from("Enter"));
    assert!(button.contains(&key.center()), "Enter is not on {name}");
}

fn any_dice(shell: &mut Shell) {
    on_run(shell, |run| run.fixture_state().random = Random::seeded(1));
}

fn library_entry(shell: &mut Shell, name: &str) {
    shell.show_page(Page::Library);
    crate::gui::pages::library::tests::loaded(shell);
    crate::gui::pages::library::tests::scope(shell, "Ashen Marches");
    shell.click_starting(&format!("{name} · "));
}

/// A fresh sheet goes through the same reader as combat sync, including its content hash.
fn change_roll(shell: &mut Shell, roll: &str, change: impl FnOnce(&mut serde_json::Value)) {
    shell.right_click(roll);
    shell.expect_unclipped("Roll with advantage");
    let mut source = shell.read_app(|app| app.party.sheet("9100001").unwrap().source.clone());
    change(&mut source.computed);
    let sheet = splat::character::EntitySnapshot::from_beyond(
        source.raw,
        source.computed,
        &source.campaign_id,
        &source.character_id,
        source.raw_fetched_at + 1,
        source.fetched_at + 1,
    )
    .unwrap();
    shell.update_app(|app| app.party.take_read(sheet));
    shell.settle();
}

fn raise_strength(sheet: &mut serde_json::Value) {
    let strength = &mut sheet["abilities"][0];
    assert_eq!(strength["name"], "str");
    strength["score"] = 20.into();
    strength["modifier"] = 5.into();
    strength["save"] = 8.into();
}

fn remove_sword(shell: &mut Shell) {
    let sword = shell.target_starting(Query::under("run-beside", "Longsword"));
    change_roll(shell, &sword, |sheet| {
        let attacks = sheet["attacks"].as_array_mut().unwrap();
        assert_eq!(attacks.remove(0)["name"], "Longsword");
    });
    shell.expect_no_target(&sword, "the sword left the sheet");
}

#[test]
fn lookup_keeps_the_keyboard_when_a_roll_changes() {
    let cases = [
        "setup",
        "running",
        "ended",
        "find",
        "card-find",
        "card-search",
        "choose-find",
        "choose-search",
    ];
    let searches = cases.map(|stage| {
        let choose = stage.starts_with("choose-");
        let card = choose || stage.starts_with("card-");
        let find = stage.ends_with("find");
        let mut shell = Shell::new("run-lookup-roll", Seed::Campaign);
        connected(&mut shell);
        if stage == "setup" {
            start(&mut shell, SHRINE);
            assert_eq!(phase(&mut shell), Phase::Setup);
        } else {
            open_saved(&mut shell, RUN);
            if stage == "ended" {
                shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
                assert!(matches!(phase(&mut shell), Phase::Ended { .. }));
            } else {
                assert_eq!(phase(&mut shell), Phase::Running);
                if card {
                    shell.click(HERO);
                }
                shell.replace_in("Amount", "9");
            }
        }
        shell.press("ctrl-k");
        shell.expect_index();
        shell.type_text(HERO);
        shell.press("enter");
        shell.expect_entry(HERO, "the linked player in Lookup");
        if find {
            shell.press("ctrl-f");
            shell.expect_focus("Find");
            shell.type_text("str");
        } else {
            shell.click(crate::lookup::SEARCH_NAME);
            shell.press("end");
            shell.expect_focus(crate::lookup::SEARCH_NAME);
        }
        if choose {
            choose_sword(&mut shell, false);
            shell.press("down enter");
            expect_aimed(&mut shell);
            assert_eq!(shell.lookup_query(), HERO);
            if find {
                shell.click("Find");
                shell.press("ctrl-a ctrl-c");
                shell.expect_clipboard("str", "the query is still there");
                shell.press("escape");
            }
            shell.click(crate::lookup::SEARCH_NAME);
            shell.press("end backspace");
            return shell.lookup_query();
        }
        if card {
            remove_sword(&mut shell);
        } else {
            change_roll(&mut shell, "Strength +4", raise_strength);
            shell.expect_unclipped("Strength +5");
        }
        shell.expect_no_target("Roll with advantage", "the roll changed");
        shell.capture(&format!("run-lookup-roll__{stage}__1200x800"));
        if find {
            shell.type_text("c");
            assert_eq!(
                shell.read_run(|run| run.page.panel),
                Panel::Reference,
                "typing in Find must keep Conditions closed"
            );
            shell.expect_focus("Find");
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("strc", "the letter continues the same Find query");
            assert_eq!(amount(&mut shell), "9");
            shell.press("escape");
            shell.click(crate::lookup::SEARCH_NAME);
            shell.press("end");
        } else if stage == "running" || card {
            shell.type_text("c");
            assert_eq!(
                (shell.lookup_query(), shell.read_run(|run| run.page.panel)),
                (format!("{HERO}c"), Panel::Reference),
                "the letter edits the search instead of opening Conditions"
            );
            assert_eq!(amount(&mut shell), "9");
            shell.press("backspace");
            assert_eq!(shell.lookup_query(), HERO);
        }
        shell.press("backspace");
        shell.lookup_query()
    });
    assert_eq!(searches, ["Brannoch Val"; 8], "Backspace edits the search");
}

fn roll_and_note(name: &str, notes: bool) -> Shell {
    let mut shell = Shell::new(name, Seed::Campaign);
    connected(&mut shell);
    if notes {
        crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Bridge");
    } else {
        let rook = shell.world_entry("NPCs/Rook Ambry.md", "npc", "");
        shell.reload_index(Some(rook));
    }
    shell
}

fn open_ambry(shell: &mut Shell) {
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Rook Ambry");
    shell.press("enter");
    shell.expect_entry("Rook Ambry", "an editable note in Lookup");
}

fn prepare_replace(shell: &mut Shell, notes: bool) -> Option<String> {
    let before = if notes {
        shell.press("ctrl-j ctrl-end");
        shell.type_text("A note for tonight.");
        Some(crate::gui::pages::sessions::tests::note_words(shell))
    } else {
        open_ambry(shell);
        None
    };
    shell.press("ctrl-h");
    shell.expect_focus("Find");
    shell.type_text("note");
    shell.type_in("Replace with", "reli");
    shell.expect_focus("Replace with");
    before
}

fn select_hero(shell: &mut Shell) {
    open_saved(shell, RUN);
    shell.click(HERO);
    shell.replace_in("Amount", "9");
}

fn hero_life(shell: &mut Shell) -> i64 {
    let hero = row(shell, HERO);
    hero.hp().unwrap() + hero.temporary_hp
}

fn expect_original_note(shell: &mut Shell, before: Option<&str>) {
    if let Some(before) = before {
        shell.expect_note(before, "Enter was for the roll");
    } else {
        shell.expect_contains("A note for tonight.");
    }
}

#[test]
fn replace_keeps_the_keyboard_when_a_roll_goes_away() {
    for case in [
        "enter",
        "arrow",
        "blur",
        "notes",
        "lookup",
        "lookup-arrow",
        "cancel",
        "lookup-cancel",
    ] {
        let notes = !case.starts_with("lookup");
        let mut shell = roll_and_note("run-roll-replace", notes);
        select_hero(&mut shell);
        let hp = hero_life(&mut shell);
        let before = prepare_replace(&mut shell, notes);
        let cancelled = case.ends_with("cancel");
        if cancelled {
            let sword = shell.target_starting(Query::under("run-beside", "Longsword"));
            shell.right_click(&sword);
            shell.expect_unclipped("Roll with advantage");
            shell.press("escape");
        } else {
            remove_sword(&mut shell);
        }
        shell.expect_no_target("Roll with advantage", "the menu closed");
        assert_eq!(armed(&mut shell), None);
        let replacement = if !matches!(case, "notes" | "lookup") {
            shell.expect_focus("Replace with");
            if case == "blur" {
                shell.click("Find");
                shell.expect_focus("Find");
                shell.click("Replace with");
                shell.expect_focus("Replace with");
            } else if !cancelled {
                // The DM may still be choosing a roll when its menu goes away.
                shell.press(match case {
                    "arrow" => "up enter",
                    "lookup-arrow" => "down enter",
                    _ => "enter",
                });
            }
            expect_original_note(&mut shell, before.as_deref());
            assert_eq!(hero_life(&mut shell), hp);
            assert_eq!(amount(&mut shell), "9");
            "reli"
        } else {
            shell.capture(&format!("run-roll-replace__{case}__1200x800"));
            shell.type_text("c");
            if let Some(before) = &before {
                shell.expect_note(before, "the letter must not go into the session note");
            }
            assert_eq!(
                shell.read_run(|run| run.page.panel),
                Panel::Reference,
                "typing in Replace must keep Conditions closed"
            );
            shell.expect_focus("Replace with");
            shell.press("ctrl-a ctrl-c");
            shell.expect_clipboard("relic", "typing continues in the replacement");
            "relic"
        };
        shell.press("enter");
        if let Some(before) = before {
            shell.expect_note(&before.replace("note", replacement), "Enter now replaces");
            shell.press("escape ctrl-z");
            shell.expect_note(&before, "Undo restores the note");
        } else {
            shell.expect_contains(&format!("A {replacement} for tonight."));
        }
        assert_eq!(hero_life(&mut shell), hp);
        assert_eq!(amount(&mut shell), "9");
    }
}

fn choose_sword(shell: &mut Shell, keys: bool) {
    let sword = if shell.read_run(|run| run.page.hide_panel) {
        shell.target_starting(Query::under("run-beside", "Longsword"))
    } else {
        shell.target_starting("Longsword")
    };
    shell.right_click(&sword);
    shell.expect_unclipped("Roll with advantage");
    if keys {
        shell.press("down enter");
    } else {
        shell.click("Roll with advantage");
    }
    assert_eq!(armed(shell), Some(Mode::Advantage));
    assert_eq!(amount(shell), "");
    assert!(shell.read_run(|run| run.aims(index_in(run, WOLF))));
}

fn expect_aimed(shell: &mut Shell) {
    assert_eq!(selected(shell), WOLF);
    assert_eq!(armed(shell), Some(Mode::Advantage));
    shell.expect_unclipped("Roll for them");
}

#[test]
fn a_chosen_roll_keeps_the_fight_keys_out_of_note_text() {
    use crate::gui::pages::sessions::tests as sessions;

    for (notes, pane) in [(true, "notes"), (false, "lookup")] {
        for case in ["digit", "aim", "number", "escape", "strip"] {
            let mut shell = roll_and_note("run-roll-note-text", notes);
            let strip = case == "strip";
            if !strip {
                shell.resize(1920., 1080.);
            }
            select_hero(&mut shell);
            if !strip && case != "number" {
                shell.click("id:run-sheet-pages-Actions");
            }
            let campaign = shell.campaign();
            let file = if notes {
                shell.press("ctrl-j");
                sessions::session_file(&mut shell)
            } else {
                open_ambry(&mut shell);
                shell.click("Text");
                campaign.path.join("NPCs/Rook Ambry.md")
            };
            let draft = |shell: &mut Shell| {
                if notes {
                    sessions::note_words(shell)
                } else {
                    shell.read_app(|app| {
                        let id = app.lookup.current_id().expect("the open note");
                        app.lookup.reader.texts().words(campaign.id, id).unwrap()
                    })
                }
            };
            shell.press("ctrl-end");
            shell.type_text("Silver lamp.");
            shell.press("ctrl-s left");
            let before = draft(&mut shell);
            let saved = std::fs::read_to_string(&file).unwrap();
            assert!(before.contains("Silver lamp.") && saved.contains("Silver lamp."));
            if case == "digit" {
                // Dismissing the menu leaves the selection in the same editor.
                shell.clip("before".to_owned());
                shell.press("shift-left shift-left shift-left shift-left");
                let sword = shell.target_starting("Longsword");
                shell.right_click(&sword);
                shell.expect_unclipped("Roll with advantage");
                shell.press("escape ctrl-c");
                shell.expect_clipboard("lamp", "the word at risk");
            }
            if case == "number" {
                shell.right_click("Strength +4");
                shell.click("Roll with advantage");
                assert!(shell.read_run(|run| run.card_roll().is_some()));
            } else {
                choose_sword(&mut shell, !notes);
            }
            shell.capture_step(&format!("run-roll-note-text__{pane}-{case}"));
            match case {
                "digit" => shell.type_text("8"),
                "aim" => shell.press("down enter"),
                "number" => shell.press("enter"),
                _ => shell.press("escape"),
            }
            assert!(if notes {
                shell.notes_open()
            } else {
                shell.lookup_open()
            });
            let now = draft(&mut shell);
            shell.update_app(|app| {
                app.sessions.save_pending();
                app.world_notes.save_pending();
            });
            shell.settle();
            let disk = std::fs::read_to_string(&file).unwrap();
            assert_eq!((now, disk), (before, saved), "{pane} after {case}");
            match case {
                "digit" => {
                    assert_eq!(amount(&mut shell), "8");
                    shell.expect_focus("Amount");
                }
                "aim" => expect_aimed(&mut shell),
                "number" => {
                    shell.expect_focus(&format!("Selected: {HERO}"));
                    assert_eq!(amount(&mut shell), "9");
                }
                _ => assert_eq!(armed(&mut shell), None, "Escape stops the attack"),
            }
        }
    }
}

fn roll_beside_fields(strip: bool) -> (Shell, std::path::PathBuf) {
    let mut shell = Shell::new("run-roll-field", Seed::Campaign);
    connected(&mut shell);
    let path = "NPCs/Rook Ambry.md";
    let rook = shell.flat_note(path, "splat_type: npc\nsplat_occupation: Boatman", "");
    shell.reload_index(Some(rook));
    if !strip {
        shell.resize(1920., 1080.);
    }
    select_hero(&mut shell);
    if !strip {
        shell.click("id:run-sheet-pages-Actions");
    }
    open_ambry(&mut shell);
    let file = shell.campaign().path.join(path);
    (shell, file)
}

#[test]
fn a_chosen_roll_leaves_the_log_line_unsaved() {
    for strip in [false, true] {
        let (mut shell, file) = roll_beside_fields(strip);
        let saved = std::fs::read_to_string(&file).unwrap();
        shell.type_in("Add to Log", "Silver lamp");
        shell.press("shift-left shift-left shift-left shift-left ctrl-c");
        shell.expect_clipboard("lamp", "the selected word in the Log line");
        choose_sword(&mut shell, true);
        shell.capture_step("run-roll-field__log");
        if strip {
            shell.press("escape");
        } else {
            shell.type_text("8");
        }
        let typed = amount(&mut shell);
        if !strip {
            shell.press("down enter");
        }
        shell.settle();
        let draft = shell.read_app(|app| {
            let index = app.lookup.index()?;
            let item = &index.items[index.position(app.lookup.current_id()?)?];
            Some(app.lookup.reader.log_view(item, &index)?.words)
        });
        let disk = std::fs::read_to_string(&file).unwrap();
        assert_eq!((draft, disk), (Some("Silver lamp".into()), saved));
        assert!(shell.lookup_open());
        if strip {
            assert_eq!(armed(&mut shell), None, "Escape stops the attack");
        } else {
            assert_eq!(typed, "8");
            expect_aimed(&mut shell);
        }
    }
}

#[test]
fn a_chosen_roll_keeps_the_selected_occupation_in_lookup() {
    use crate::world::InlineField;

    let (mut shell, file) = roll_beside_fields(false);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.contains("Boatman"));
    shell.edit_fields();
    shell.choose_menu("Add field", "Edit text fields");
    shell.expect_focus("Occupation");
    shell.press("ctrl-c");
    shell.expect_clipboard("Boatman", "the form selects the whole value");
    choose_sword(&mut shell, false);
    shell.type_text("8");
    shell.update_app(|app| app.lookup.reader.save_fields());
    shell.settle();
    shell.capture_step("run-roll-field__occupation");
    let value = shell.read_app(|app| {
        app.lookup
            .reader
            .field_words(InlineField::Occupation)
            .map(str::to_owned)
    });
    let disk = std::fs::read_to_string(&file).unwrap();
    assert_eq!((value, disk), (Some("Boatman".into()), saved));
    assert_eq!(amount(&mut shell), "8");
    shell.expect_focus("Amount");
}

#[test]
fn a_roll_returns_to_amount_or_the_number_that_had_the_keyboard() {
    for by_key in [false, true] {
        let mut shell = Shell::sized("run-roll-repeat", Seed::Campaign, 1920., 1080.);
        connected(&mut shell);
        select_hero(&mut shell);
        if by_key {
            shell.tab_into("Strength +4", 70);
            shell.press("shift-f10");
        } else {
            shell.expect_focus("Amount");
            shell.right_click("Strength +4");
        }
        shell.expect_unclipped("Roll with advantage");
        shell.press("down enter");
        assert!(shell.read_run(|run| run.card_roll().is_some()));
        if by_key {
            shell.expect_focus("Strength +4");
            shell.press("shift-f10");
            shell.expect_unclipped("Roll with advantage");
            shell.capture_step("run-roll-repeat__strength");
        } else {
            shell.expect_focus("Amount");
            shell.type_text("8");
            assert_eq!(amount(&mut shell), "98");
            shell.replace_in("Dice", "2d");
            shell.right_click("Strength +4");
            shell.click("Roll with advantage");
            shell.expect_focus("Dice");
            shell.type_text("8");
            assert_eq!(shell.read_run(|run| run.dice.clone()), "2d8");
            assert_eq!(amount(&mut shell), "98");
        }
    }
}

#[test]
fn a_chosen_attack_takes_the_keyboard_from_replace() {
    for (notes, tile) in [(true, false), (false, false), (true, true)] {
        let mut shell = roll_and_note("run-chosen-roll", notes);
        if tile {
            shell.resize(1920., 1080.);
        }
        select_hero(&mut shell);
        if tile {
            shell.click("id:run-sheet-pages-Actions");
        }
        let hp = hero_life(&mut shell);
        let before = prepare_replace(&mut shell, notes);
        choose_sword(&mut shell, !notes);
        let case = if tile {
            "tile"
        } else if notes {
            "notes"
        } else {
            "lookup"
        };
        shell.capture_step(&format!("run-chosen-roll__{case}"));
        shell.press("down enter");
        expect_original_note(&mut shell, before.as_deref());
        expect_aimed(&mut shell);
        assert_eq!(hero_life(&mut shell), hp);
    }
}

#[test]
fn the_fight_keeps_escape_and_digits_after_choosing_an_attack() {
    let mut shell = roll_and_note("run-roll-keys", true);
    select_hero(&mut shell);
    let before = prepare_replace(&mut shell, true).unwrap();
    choose_sword(&mut shell, true);
    shell.press("enter");
    shell.expect_note(&before, "a second Enter was for the roll");
    assert!(shell.read_run(|run| run.aims(index_in(run, WOLF))));
    shell.press("escape");
    assert_eq!(armed(&mut shell), None, "Escape stops the attack");
    shell.click("Replace with");
    choose_sword(&mut shell, false);
    shell.press("8");
    assert_eq!(amount(&mut shell), "8");
    shell.expect_focus("Amount");
    shell.click("Replace with");
    shell.press("ctrl-a ctrl-c");
    shell.expect_clipboard("reli", "the digit left the replacement alone");
    shell.expect_note(&before, "no change to the note");
}

#[test]
fn returning_to_replace_from_a_sheet_roll_keeps_the_note() {
    for case in ["setup", "setup-choice", "party", "party-preview", "number"] {
        let mut shell = roll_and_note("run-sheet-roll", true);
        shell.resize(1920., 1080.);
        match case {
            "number" => select_hero(&mut shell),
            "setup" | "setup-choice" => {
                start(&mut shell, SHRINE);
                // Open the card after Notes has taken the space for a third column.
                shell.press("ctrl-j");
                shell.click(&format!("Detail of {HERO}"));
                shell.press("ctrl-j");
            }
            _ => shell.show_page(Page::Party),
        }
        let before = prepare_replace(&mut shell, true).unwrap();
        if matches!(case, "party" | "setup") {
            change_roll(&mut shell, "Strength +4", raise_strength);
            shell.expect_unclipped("Strength +5");
        } else {
            shell.right_click("Strength +4");
            shell.click("Roll with advantage");
        }
        shell.expect_no_target("Roll with advantage", "the menu closed");
        shell.capture(&format!("run-sheet-roll__{case}__1920x1080"));
        shell.press("enter");
        shell.expect_note(&before, "Enter was for the roll");
        if case == "number" {
            shell.expect_focus(&format!("Selected: {HERO}"));
            assert_eq!(amount(&mut shell), "9");
            assert!(shell.read_run(|run| run.card_roll().is_some()));
        } else {
            shell.expect_focus("Replace with");
            if case == "party-preview" {
                shell.expect_unclipped("Roll result");
            }
            shell.press("enter");
            shell.expect_note(&before.replace("note", "reli"), "Enter now replaces");
        }
    }
}

#[test]
fn replace_keeps_the_keyboard_when_prep_no_longer_fits() {
    let mut shell = roll_and_note("run-prep-roll", true);
    shell.resize(1920., 1080.);
    open_saved(&mut shell, RUN);
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    assert!(matches!(phase(&mut shell), Phase::Ended { .. }));
    on_run(&mut shell, |run| {
        let check = RollLink::d20(D20::Check, 6, "Strength");
        run.setup_details = format!("{} to cross the bridge.", check.markdown("Lift the gate"));
        run.page.show(Panel::Encounter);
    });
    let before = prepare_replace(&mut shell, true).unwrap();
    shell.right_click("Lift the gate");
    shell.expect_unclipped("Roll with advantage");
    shell.resize(1200., 800.);
    shell.expect_no_target("Lift the gate", "Prep makes room for Notes");
    shell.expect_no_target("Roll with advantage", "the roll went away");
    shell.capture("run-sheet-roll__ended__1200x800");
    shell.press("down enter");
    shell.expect_note(&before, "Enter was for the roll");
    shell.expect_focus("Replace with");
    shell.press("enter");
    shell.expect_note(&before.replace("note", "reli"), "Enter now replaces");
}

#[test]
fn an_arrow_at_the_end_of_the_roster_leaves_the_keyboard_on_the_heading() {
    let edges = [(HERO, "up", "down"), (CASTER, "down", "up")];
    let hits = edges.map(|(name, out, back)| {
        let mut shell = Shell::new("run-roll-edge", Seed::Campaign);
        connected(&mut shell);
        open_saved(&mut shell, RUN);
        shell.click(name);
        shell.press("ctrl-k");
        shell.expect_index();
        crate::gui::pages::lookup::tests::read(&mut shell, HERO);
        shell.replace_in("Amount", "9");
        shell.expect_focus("Amount");
        change_roll(&mut shell, "Strength +4", raise_strength);
        shell.expect_unclipped("Strength +5");
        shell.expect_no_target("Roll with advantage", "the roll changed");
        shell.expect_focus(&format!("Selected: {name}"));
        let heading = shell.read_window(gpui::Window::focused);
        let life = |shell: &mut Shell| {
            let row = row(shell, name);
            row.hp().unwrap() + row.temporary_hp
        };
        let before = life(&mut shell);
        shell.press(out);
        shell.capture(&format!("run-roll-edge__{out}__1200x800"));
        shell.press("enter");
        assert_eq!(selected(&mut shell), name);
        let hit = (
            before - life(&mut shell),
            amount(&mut shell),
            shell.read_window(gpui::Window::focused) == heading,
        );
        shell.press(back);
        assert_ne!(selected(&mut shell), name, "the other arrow moves");
        shell.expect_focus("Amount");
        hit
    });
    assert_eq!(
        hits,
        [(0, "9".to_owned(), true), (0, "9".to_owned(), true)],
        "an arrow that cannot move must not give Enter to Amount"
    );
}

#[test]
fn an_attack_goes_from_its_tile_to_the_log() {
    let mut shell = Shell::new("run-rolls", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(WOLF);
    let bite = shell.target_starting("Bite");
    let (place, target) = (shell.expect_unclipped(&bite), shell.expect_unclipped(OTHER));
    // Undo has its room from the start, and a frame when there is an act to take back.
    let undo = shell.expect_unclipped("id:run-undo");
    assert!(!shell.has_target("framed:Undo"));
    shell.capture("run-rolls__01-tiles-in-the-stat-block__1200x800");
    shell.click(&bite);
    assert_eq!(armed(&mut shell), Some(Mode::Normal));
    let stop = shell.expect_unclipped("Stop attack");
    shell.press("escape");
    assert_eq!(armed(&mut shell), None);
    shell.press("enter");
    assert_eq!(
        (
            shell.expect_unclipped(&bite).top(),
            shell.expect_unclipped(OTHER)
        ),
        (place.top(), target)
    );
    shell.capture("run-rolls__02-attack-armed__1200x800");
    dice(&mut shell, &[15, 4, 4, 4]);
    let (lines, left) = (shell.read_run(Run::log_len), hp(&mut shell, OTHER));
    shell.click(OTHER);
    assert!(shell.read_run(Run::log_len) > lines && armed(&mut shell).is_some());
    assert_eq!(shell.expect_unclipped("Stop attack"), stop);
    shell.expect_unclipped("Hit · 19 vs AC 13 · 14 damage");
    shell.capture("run-rolls__03-attack-rolled__1200x800");
    // The DM overrules the roll by key and by mouse, and Enter goes on in each case.
    let dealt = amount(&mut shell);
    shell.press("m");
    assert_eq!(amount(&mut shell), "");
    shell.expect_unclipped("Miss · 19 vs AC 13");
    shell.expect_unclipped("Go on");
    shell.capture("run-rolls__03b-attack-missed__1200x800");
    shell.click("Make it a hit");
    assert_eq!(amount(&mut shell), dealt);
    shell.press("i");
    assert_eq!(amount(&mut shell), dealt, "a hit is not made twice");
    shell.press("enter");
    let dealt: i64 = dealt.parse().unwrap();
    assert!(dealt > 0 && row(&mut shell, OTHER).temporary_hp == 0);
    let framed = shell.target_starting("framed:Undo: ");
    assert_eq!(shell.expect_unclipped(&framed).dilate(px(1.)), undo);
    assert_eq!(hp(&mut shell, OTHER), left - dealt);
    let trace = format!("\u{2212}{dealt} HP for {OTHER}");
    shell.expect_unclipped(Query::under("run-roster", &trace));
    shell.capture("run-rolls__03c-attack-applied__1200x800");
    // A late ruling still does nothing after the hit.
    let lines = shell.read_run(Run::log_len);
    shell.press("i m");
    assert_eq!(amount(&mut shell), "");
    assert_eq!(shell.read_run(Run::log_len), lines);
    // Repeating rolls once against the same target. Only the second action deals damage.
    let left = hp(&mut shell, OTHER);
    let first = hp(&mut shell, WOLF);
    for keyboard in [false, true] {
        let lines = shell.read_run(Run::log_len);
        dice(&mut shell, &[15, 1, 1, 1]);
        if keyboard {
            shell.press("alt-enter");
        } else {
            shell.click("id:run-again");
        }
        assert_eq!(shell.read_run(Run::log_len), lines + 2, "repeat rolls now");
        assert_eq!(selected(&mut shell), OTHER);
        assert_eq!(hp(&mut shell, OTHER), left);
        assert_eq!(amount(&mut shell), "5");
        shell.expect_focus("Amount");
        shell.press("enter");
        assert_eq!(hp(&mut shell, OTHER), left - 5);
        assert_eq!(hp(&mut shell, WOLF), first);
        shell.press("ctrl-z");
        assert_eq!(hp(&mut shell, OTHER), left);
        assert_eq!(amount(&mut shell), "5");
        shell.press("ctrl-shift-z");
        assert_eq!(hp(&mut shell, OTHER), left - 5);
        shell.press("ctrl-z m enter");
        assert_eq!(hp(&mut shell, OTHER), left);
    }
    // Repeat cannot spend or replace a separate number, or pick among several targets.
    let lines = shell.read_run(Run::log_len);
    shell.press("7 alt-enter");
    assert_eq!(amount(&mut shell), "7");
    shell.expect_no_target("id:run-again", "the DM is typing");
    shell.press("ctrl-a backspace");
    ctrl_click(&mut shell, CASTER);
    shell.expect_no_target("id:run-again", "more than one target");
    shell.press("alt-enter");
    ctrl_click(&mut shell, OTHER);
    assert_eq!(selected(&mut shell), CASTER);
    shell.expect_no_target("id:run-again", "only a different target remains");
    shell.press("alt-enter");
    assert_eq!(shell.read_run(Run::log_len), lines);
    ctrl_click(&mut shell, OTHER);
    ctrl_click(&mut shell, CASTER);
    // The repeat key rolls even on a miss. A held key never rolls a second attack.
    dice(&mut shell, &[1, 1, 1, 1]);
    shell.press("ctrl-up alt-enter");
    assert_eq!(
        selected(&mut shell),
        OTHER,
        "the previous target takes priority"
    );
    shell.expect_unclipped("Miss · Natural 1");
    assert_eq!(amount(&mut shell), "");
    shell.press("enter");
    let lines = shell.read_run(Run::log_len);
    shell.repeat_key("alt-enter");
    assert_eq!(shell.read_run(Run::log_len), lines);
    assert_eq!(hp(&mut shell, OTHER), left);
    // The tile and its shortcut still let the DM choose another target.
    shell.press("ctrl-1");
    assert_eq!(armed(&mut shell), Some(Mode::Normal));
    shell.press("escape");
    assert_eq!(armed(&mut shell), None);
    shell.press("alt-enter");
    assert_eq!(shell.read_run(Run::log_len), lines, "no completed attack");
    shell.click(&bite);
    dice(&mut shell, &[1, 1, 1, 1]);
    shell.click(CASTER);
    shell.expect_unclipped("Miss · Natural 1");
    assert_eq!(selected(&mut shell), CASTER);
    shell.press("enter");
    // After a miss too, a late ruling types nothing and a click only shows a creature.
    let lines = shell.read_run(Run::log_len);
    shell.press("i m");
    assert_eq!(amount(&mut shell), "");
    shell.click(WOLF);
    assert_eq!(shell.read_run(Run::log_len), lines);
    assert_eq!(selected(&mut shell), WOLF);
    any_dice(&mut shell);
    // Shift, Ctrl and the tile's menu choose the mode.
    shell.click(WOLF);
    let at = shell.expect_unclipped(&bite).center();
    shell.screen_reader();
    for (keys, mode, dice_used) in [
        (Modifiers::shift(), Mode::Advantage, "2d20kh1"),
        (Modifiers::control(), Mode::Disadvantage, "2d20kl1"),
    ] {
        shell.click_at_with(at, keys);
        assert_eq!(armed(&mut shell), Some(mode));
        shell.press("escape");
        // A modifier on the target applies to one roll. The next roll says how it works.
        shell.click(&bite);
        let before = shell.read_run(Run::log_len);
        let target = shell.expect_unclipped(OTHER).center();
        dice(&mut shell, &[15, 14, 1, 1, 1]);
        shell.click_at_with(target, keys);
        assert!(shell.read_run(|run| run.state().log[before].contains(dice_used)));
        assert_eq!(amount(&mut shell), "5");
        shell.press("enter");
        shell.expect_text(Query::under("run-repeat", "Normal roll"));
        shell.accessible(
            "Button",
            &format!("Bite again against {OTHER}. Normal roll"),
        );
        let before = shell.read_run(Run::log_len);
        shell.press("ctrl-k alt-enter");
        assert!(shell.lookup_open());
        assert_eq!(shell.read_run(Run::log_len), before);
        shell.press("escape");
        dice(&mut shell, &[15, 1, 1, 1]);
        shell.press("alt-enter");
        assert_eq!(shell.read_run(Run::log_len), before + 2);
        assert!(shell.read_run(|run| run.state().log[before].contains("1d20 + 4")));
        assert_eq!(amount(&mut shell), "5");
        shell.press("m enter ctrl-z m enter");
        assert_eq!(hp(&mut shell, OTHER), left);
        shell.click(WOLF);
    }
    any_dice(&mut shell);
    shell.right_click(&bite);
    shell.capture("run-rolls__04-source-modes__1200x800");
    shell.click("Roll with advantage");
    assert_eq!(armed(&mut shell), Some(Mode::Advantage));
    shell.right_click(OTHER);
    shell.expect_words("Bite against Cinder Wolf 2");
    shell.press("escape escape");

    // A question about the target is asked under its row.
    shell.click(CASTER);
    shell.click_starting("Scorching Sickle");
    dice(&mut shell, &[19]);
    shell.click(OTHER);
    assert!(shell.read_run(|run| run.asking().is_some()));
    shell.capture("run-rolls__06-damage-question__1200x800");
    shell.press("escape");
    assert!(shell.read_run(|run| run.asking().is_none()));
    enter_is_on(&mut shell, "Roll damage");
    // The keys answer after a hit and after a ruling. Then Enter deals the damage.
    let answer = |shell: &mut Shell, keys: &str| {
        let left = hp(shell, OTHER);
        dice(shell, &[1; 12]);
        shell.press(keys);
        assert!(shell.read_run(|run| run.asking().is_none()));
        assert_ne!(amount(shell), "", "{keys}");
        shell.press("enter");
        assert!(hp(shell, OTHER) < left, "{keys}");
    };
    answer(&mut shell, "enter enter");
    shell.click(CASTER);
    shell.click_starting("Scorching Sickle");
    dice(&mut shell, &[2]);
    shell.click(OTHER);
    shell.click("Make it a hit");
    assert!(shell.read_run(|run| run.asking().is_some()));
    shell.press("escape");
    enter_is_on(&mut shell, "Roll damage");
    answer(&mut shell, "enter down up enter");
    any_dice(&mut shell);

    // A player's own dice are asked for; inspiration rerolls one die, once.
    let rule = on_run(&mut shell, |run| {
        let rule = run.inspiration;
        run.inspiration = Some(Inspiration::Advantage);
        rule
    });
    shell.click(HERO);
    shell.click("id:run-sheet-pages-Actions");
    let sword = shell.target_starting("Longsword");
    shell.right_click(&sword);
    shell.click("Roll with inspiration (advantage)");
    assert!(shell.read_run(|run| run.armed().unwrap().inspired));
    shell.click("Stop attack");
    on_run(&mut shell, |run| run.inspiration = rule);
    shell.click_starting("Longsword");
    shell.click(WOLF);
    shell.expect_unclipped("Roll for them");
    shell.press("i");
    shell.expect_unclipped("Hit · type the damage");
    shell.capture("run-rolls__09-player-hit__1200x800");
    shell.right_click(WOLF);
    shell.click("Roll for them");
    shell.right_click(WOLF);
    shell.expect_words("Inspiration: reroll one die");
    shell.capture("run-rolls__10-reroll-menu__1200x800");
    let lines = shell.read_run(Run::log_len);
    let die = probe::unique_name(|name| !name.starts_with("id:") && name.contains(" on 1d8"));
    shell.click(&die.expect("a reroll of the 1d8"));
    assert!(shell.read_run(Run::log_len) > lines);
    shell.right_click(WOLF);
    shell.click("Roll again");
    shell.right_click(WOLF);
    assert!(
        !shell.shows_text("Inspiration: reroll one die"),
        "it is spent"
    );
    // A repeat still lets a player supply their own roll.
    shell.press("escape m enter");
    shell.expect_text(Query::under("run-repeat", "Player rolls"));
    let lines = shell.read_run(Run::log_len);
    shell.press("alt-enter");
    assert_eq!(selected(&mut shell), WOLF);
    assert_eq!(shell.read_run(Run::log_len), lines);
    shell.expect_unclipped("Roll for them");
    assert_eq!(amount(&mut shell), "");

    // Enter belongs to the roll menu even with damage ready in Amount.
    shell.press("escape");
    shell.click(WOLF);
    shell.type_in("Amount", "1");
    shell.expect_focus("Amount");
    assert_eq!(amount(&mut shell), "1");
    let before = hp(&mut shell, WOLF);
    shell.right_click(&bite);
    shell.expect_unclipped("Roll with advantage");
    shell.press("enter");
    assert_eq!(hp(&mut shell, WOLF), before);
    assert_eq!(armed(&mut shell), Some(Mode::Normal));
    shell.press("escape");

    // A turn can pass while this same creature and its action stay on the card.
    let wolf = index(&mut shell, WOLF);
    shell.right_click(&bite);
    shell.expect_unclipped("Roll with advantage");
    let before = shell.read_run(Run::current);
    on_run(&mut shell, |run| {
        run.next_turn();
        run.select(wolf);
    });
    assert_ne!(shell.read_run(Run::current), before);
    shell.expect_unclipped(&bite);
    shell.expect_no_target("Roll with advantage", "that menu was for the last turn");
    assert_eq!(armed(&mut shell), None);

    // The sheet still says Yes until it confirms the spend. The fight remembers across a restart.
    shell.resize(1200., 1600.);
    shell.click_through(&[HERO, "id:run-sheet-pages-Stat block"]);
    shell.expect_words("Spent in this fight");
    let mut shell = shell.reopen("run-rolls");
    shell.click(HERO);
    shell.expect_words("Spent in this fight");
    shell.show_page(crate::Page::Party);
    shell.press("ctrl-k");
    crate::gui::pages::lookup::tests::read(&mut shell, HERO);
    shell.expect_words("Spent in this fight");
    for (inspired, word) in [(false, "No"), (true, "Yes")] {
        shell.update_app(|app| {
            let mut record = app.party.sheet("9100001").unwrap().clone();
            record.initial.inspiration = inspired;
            record.source.fetched_at += 1;
            app.party.take_read(record);
        });
        shell.settle();
        shell.expect_words(word);
        assert!(!shell.shows_text("Spent in this fight"));
    }
    shell.press("escape");
    shell.show_page(crate::Page::Run);
    shell.expect_words("Yes");
    assert!(!shell.shows_text("Spent in this fight"));

    // A sheet update may arrive while the DM is choosing a roll.
    let mut shell = Shell::new("run-rolls-sync", Seed::Campaign);
    connected(&mut shell);
    open_saved(&mut shell, RUN);
    shell.click(WOLF);
    let bite = shell.target_starting("Bite");
    on_run(&mut shell, |run| run.simulate_connection = true);
    shell.click_through(&["Fight menu", "Start combat sync"]);
    let before = hp(&mut shell, WOLF);
    let hero = hp(&mut shell, HERO);
    shell.replace_in("Amount", "1");
    shell.expect_focus("Amount");
    shell.right_click(&bite);
    shell.expect_unclipped("Roll with advantage");
    on_run(&mut shell, |run| run.simulate_read(HERO, 1));
    assert_ne!(hp(&mut shell, HERO), hero, "the sheet changed");
    assert_eq!(selected(&mut shell), WOLF);
    assert_eq!(amount(&mut shell), "1");
    shell.press("enter");
    assert_eq!(
        hp(&mut shell, WOLF),
        before,
        "Enter in the menu must not deal damage"
    );
    assert_eq!(armed(&mut shell), Some(Mode::Normal));

    // The player's attack changes, then leaves the sheet altogether. In both
    // cases Enter was for the menu that just closed, even with damage ready.
    shell.press("escape");
    shell.click_through(&[HERO, "id:run-sheet-pages-Actions"]);
    let ready = |shell: &mut Shell| {
        shell.replace_in("Amount", "9");
        shell.expect_focus("Amount");
    };
    let heading = format!("Selected: {HERO}");
    let enter = |shell: &mut Shell| {
        shell.expect_no_target("Roll with advantage", "the roll changed");
        shell.expect_focus(&heading);
        assert_eq!(selected(shell), HERO);
        assert_eq!(amount(shell), "9");
        let before = hp(shell, HERO);
        shell.press("enter");
        (before - hp(shell, HERO), amount(shell), armed(shell))
    };
    let [changed, removed] = [Some(6), None].map(|bonus| {
        let bow = shell.target_starting("Heavy Crossbow");
        ready(&mut shell);
        change_roll(&mut shell, &bow, |sheet| {
            let attacks = sheet["attacks"].as_array_mut().unwrap();
            assert_eq!(attacks.last().unwrap()["name"], "Heavy Crossbow");
            if let Some(bonus) = bonus {
                attacks.last_mut().unwrap()["toHit"] = bonus.into();
            } else {
                attacks.pop();
            }
        });
        let shown = shell.read_run(|run| {
            let chips = run.chips(run.panel_row());
            chips.into_iter().find_map(|chip| match chip.link {
                RollLink::D20 { label, bonus, .. } if label == "Heavy Crossbow" => Some(bonus),
                _ => None,
            })
        });
        assert_eq!(shown, bonus, "the fight took the new sheet");
        enter(&mut shell)
    });
    shell.capture("run-rolls-sync__attack-removed__1200x800");

    // A number in Lookup rolls outside the fight, but Amount can still have the keyboard.
    shell.press("ctrl-k");
    shell.expect_index();
    crate::gui::pages::lookup::tests::read(&mut shell, HERO);
    ready(&mut shell);
    change_roll(&mut shell, "Strength +4", raise_strength);
    shell.expect_unclipped("Strength +5");
    let lookup = enter(&mut shell);
    let safe = (0, "9".to_owned(), None);
    assert_eq!(
        [changed, removed, lookup],
        [safe.clone(), safe.clone(), safe],
        "Enter for a changed or removed roll must not deal damage"
    );
    shell.expect_focus(&heading);
    shell.capture("run-rolls-sync__lookup-number__1200x800");
    // The DM can inspect the new roll and return to the same heading.
    shell.right_click("Strength +5");
    shell.expect_unclipped("Roll with advantage");
    shell.press("escape");
    shell.expect_focus(&heading);
    shell.press("enter space");
    assert_eq!(selected(&mut shell), HERO);
    assert_eq!(amount(&mut shell), "9");
    shell.press("escape");
    assert!(!shell.lookup_open());
    // Closing the menu deliberately gives the keyboard back to Amount.
    shell.press("a");
    shell.expect_focus("Amount");
    let sword = shell.target_starting("Longsword");
    shell.right_click(&sword);
    shell.press("escape");
    shell.expect_focus("Amount");
    let before = hp(&mut shell, HERO);
    shell.press("enter");
    assert!(hp(&mut shell, HERO) < before);
}

#[test]
fn a_save_hits_each_target_by_its_own_result() {
    let mut shell = Shell::new("run-rolls", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(CASTER);
    shell.press("ctrl-2");
    dice(&mut shell, &[3, 14, 3, 4]);
    shell.click_through(&[WOLF, OTHER]);
    shell.expect_unclipped(&ember_result(OTHER, "Saved (16)"));
    shell.screen_reader();
    let half_hint = |shell: &mut Shell, name: &str| {
        let mark = format!("Half damage for {name}");
        shell.accessible("Button", &mark)["description"].clone()
    };
    assert_eq!(shell.read_run(Run::key_row), index(&mut shell, WOLF));
    assert_eq!(
        half_hint(&mut shell, WOLF),
        "Press for half damage, rounded down (H)."
    );
    assert_eq!(
        half_hint(&mut shell, OTHER),
        "Half damage, rounded down. Press for full damage."
    );
    shell.capture("run-rolls__07-save-targets__1200x800");
    let chosen = shell.expect_unclipped(OTHER).center();
    let words = shell.texts().len();
    shell.hint_at(chosen, "");
    let hint = "a row that cuts no words covers no other target";
    assert_eq!(shell.texts().len(), words, "{hint}");
    let before = [WOLF, OTHER].map(|name| hp(&mut shell, name));
    enter_is_on(&mut shell, "Roll damage");
    // The Log hides the action's controls, and Enter still shows what it does.
    shell.click_through(&["Log", "Amount"]);
    enter_is_on(&mut shell, "Roll damage");
    assert!(shell.shows_text("2 targets. Enter rolls the damage. H: half for Cinder Wolf 1."));
    shell.capture("run-rolls__07d-save-beside-the-log__1200x800");
    shell.press("enter");
    let other = index(&mut shell, OTHER);
    let held = aim(&mut shell);
    assert_eq!((held.1.clone(), &*held.2), (vec![other], "7"));
    shell.press("c escape");
    assert_eq!(aim(&mut shell), held, "Conditions keeps the save");
    let half = format!("Half damage for {OTHER}");
    shell.click(&half);
    assert!(aim(&mut shell).1.is_empty());
    shell.click(&half);
    shell.capture("run-rolls__07c-save-half__1200x800");
    shell.press("enter");
    let after = [WOLF, OTHER].map(|name| hp(&mut shell, name));
    assert_eq!(after, [before[0] - 7, before[1] - 3]);
    shell.click("id:run-undo");
    assert_eq!([WOLF, OTHER].map(|name| hp(&mut shell, name)), before);
    assert_eq!(aim(&mut shell), held, "Undo gives the cast back");
    shell.click("Stop action");

    // By keyboard, with a target that has no roll yet: its half is the DM's word.
    any_dice(&mut shell);
    let target = index(&mut shell, "Sable Harrowgate");
    shell.click(CASTER);
    shell.press("ctrl-2 ctrl-up space");
    assert_eq!(shell.read_run(Run::targets), [target]);
    shell.click("Roll damage");
    let badge = |shell: &mut Shell, row| shell.read_run(|run| run.row_badge(row));
    assert_eq!(badge(&mut shell, target).as_deref(), Some("Save needed"));
    shell.press("h");
    assert!(
        badge(&mut shell, target)
            .unwrap()
            .ends_with("damage (half)")
    );
    shell.click("Stop action");

    // Four players answer by key, on the row, and with one button for the rest.
    let players = ["Sable Harrowgate", HERO, PLAYER, "Oren Thistlewick"];
    let life = |shell: &mut Shell| {
        players.map(|name| {
            let p = row(shell, name);
            p.hp().unwrap() + p.temporary_hp
        })
    };
    let before = life(&mut shell);
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click_through(&players);
    // Two for the damage. The others are for the saves of the wolf below.
    dice(&mut shell, &[6, 4, 10, 10, 10]);
    let actor = shell.target_starting("Ember Cultist · AC");
    let card = shell.expect_unclipped(&*actor);
    // The keys answer before the damage too, and the panel says for whom.
    shell.expect_words("4 targets. Click more. Sable Harrowgate: F failed, H saved.");
    // A key that is held answers for no one, also with the keyboard on a button.
    shell.press("tab");
    shell.repeat_key("f");
    shell.repeat_key("h");
    shell.expect_words("4 targets. Click more. Sable Harrowgate: F failed, H saved.");
    shell.press("shift-tab");
    // One more press on the same place, or beside the result, keeps the ruling and the target.
    let ruling = |shell: &mut Shell, who: &str| {
        let row = index(shell, who);
        shell.read_run(|run| (run.is_target(row), run.save_outcome(row)))
    };
    let ruled = |words: &str| (true, Some(words.to_owned()));
    let hero = players[2];
    let failed = format!("Failed: the save of {hero}");
    let saved = format!("Saved: the save of {hero}");
    let spot = shell.bounds(&failed).unwrap().center();
    shell.click_at(spot);
    shell.click_at_count(spot, 2);
    assert_eq!(ruling(&mut shell, hero), ruled("Save failed"));
    let name = format!("Name of {hero}");
    shell.click(&*name);
    assert_eq!(ruling(&mut shell, hero), ruled("Save failed"));
    let beside = shell.bounds(&name).unwrap().center();
    shell.hint_at(beside, "Ctrl+click removes this target.");
    // The result asks again, and F answers for its row.
    shell.click(&ember_result(hero, "Save failed"));
    assert_eq!(ruling(&mut shell, hero), (true, None));
    whole(&mut shell, &[&*failed, &*saved]);
    shell.expect_contains(&format!("{hero}: F failed, H saved."));
    shell.click(&*saved);
    assert_eq!(ruling(&mut shell, hero), ruled("Save made"));
    // `Save?` or an answer comes under the pointer. A double click asks again, and no more.
    let twice = |shell: &mut Shell, words: &str| {
        let result = shell.bounds(&ember_result(hero, words));
        let at = result.unwrap().center();
        shell.click_at(at);
        shell.click_at_count(at, 2);
        assert_eq!(ruling(shell, hero), (true, None), "{words}");
        shell.click(&*saved);
        at
    };
    let at = twice(&mut shell, "Save made");
    // A slow second press does the same, and one between the answers too.
    shell.click_at(at);
    shell.click_at(at);
    assert_eq!(
        ruling(&mut shell, hero),
        (true, None),
        "a slow second press"
    );
    let answers = [&failed, &saved].map(|name| shell.bounds(name).unwrap());
    let between = (answers[0].right() + answers[1].left()) / 2.0;
    shell.click_at(point(between, answers[0].center().y));
    assert_eq!(
        ruling(&mut shell, hero),
        (true, None),
        "between the answers"
    );
    // The keys answer for the first player again.
    shell.click("Failed: the save of Sable Harrowgate");
    shell.click(&ember_result("Sable Harrowgate", "Save failed"));
    shell.click("Roll damage");
    shell.expect_unclipped("All failed");
    let next_save = "4 targets. Sable Harrowgate: F failed, H saved.";
    shell.expect_words(next_save);
    assert!(!shell.shows_text("Enter"), "Apply waits for the saves");
    shell.click_through(&["Log", "Amount"]);
    shell.expect_words(next_save);
    assert!(!shell.shows_text("Enter"), "the Log has the same next step");
    shell.capture("run-rolls__07d2-saves-before-apply__1200x800");
    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    shell.click("Amount");
    shell.press("enter");
    // The first name is the player that F and H act on, also below the others in the list.
    let asks = |shell: &mut Shell, who: &str| {
        let asks = shell.texts().into_iter();
        let mut asks: Vec<_> = asks.map(|(words, _)| words).collect();
        asks.retain(|words| words.contains("Save needed"));
        let first = who.split(',').next().unwrap();
        let ask = format!("Save needed: {who} and 1 more. {first}: F failed, H saved.");
        assert_eq!(asks, [&*ask], "one refusal names them");
        shell.expect_unclipped(&*ask);
    };
    asks(
        &mut shell,
        "Sable Harrowgate, Brannoch Vale, Iselle Marrowind",
    );
    assert_eq!(shell.expect_unclipped(&*actor), card, "the card stays");
    shell.capture("run-rolls__07e-four-saves__1200x800");
    shell.press("ctrl-down");
    asks(
        &mut shell,
        "Brannoch Vale, Iselle Marrowind, Oren Thistlewick",
    );
    shell.press("ctrl-up");
    // X11 may send a second down without the repeat flag. Both answer for one player.
    shell.key_down("f");
    shell.repeat_key("f");
    shell.key_down("f");
    shell.key_up("f");
    shell.repeat_key("h");
    shell.expect_contains("Brannoch Vale: F failed, H saved.");
    assert_eq!(shell.read_run(Run::key_row), index(&mut shell, HERO));
    assert_eq!(
        half_hint(&mut shell, HERO),
        "Press for half damage, rounded down."
    );
    shell.press("h");
    shell.expect_contains("Iselle Marrowind: F failed, H saved.");
    whole(&mut shell, &[&*failed]);
    shell.click(&*saved);
    shell.expect_contains("Oren Thistlewick: F failed, H saved.");
    assert_eq!(shell.expect_unclipped(&*actor), card, "the card stays");
    shell.click("Others failed");
    assert!(shell.read_run(|run| run.open_saves().is_empty()));
    shell.capture("run-rolls__07f-saves-recorded__1200x800");
    // With the damage rolled, the mark changes the share. Ctrl+click takes the target out.
    let mark = |shell: &mut Shell, who: &str| {
        let row = index(shell, who);
        let words = shell.read_run(|run| run.row_badge(row)).unwrap();
        whole(shell, &[&ember_result(who, &words)]);
        words
    };
    let was = mark(&mut shell, hero);
    shell.click(&*name);
    assert_eq!(mark(&mut shell, hero), was, "a press beside the mark");
    assert!(was.ends_with("(half)"));
    twice(&mut shell, &was);
    assert_eq!(mark(&mut shell, hero), was);
    shell.click(&ember_result(hero, &was));
    shell.click(&*failed);
    assert_eq!(ruling(&mut shell, hero), ruled("Save failed"));
    assert_ne!(mark(&mut shell, hero), was, "the share follows the ruling");
    let now = mark(&mut shell, hero);
    shell.click(&ember_result(hero, &now));
    shell.click(&*saved);
    assert_eq!(mark(&mut shell, hero), was);
    ctrl_click(&mut shell, &name);
    assert_eq!(ruling(&mut shell, hero), (false, None));
    ctrl_click(&mut shell, &name);
    shell.click(&*saved);
    assert_eq!(mark(&mut shell, hero), was);
    shell.press("enter");
    let after = [(0, 10), (1, 5), (2, 5), (3, 10)].map(|(at, hit)| before[at] - hit);
    assert_eq!(life(&mut shell), after);
    shell.click("id:run-undo");
    shell.click("Stop action");

    // The action's save and a concentration save are two choices.
    play(
        &mut shell,
        Command::Concentrate(other, "Hold Person".into()),
    );
    play(&mut shell, Command::Damage(other, 1));
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click(OTHER);
    shell.press("shift-f10");
    shell.screen_reader();
    shell.accessible("MenuItem", "Concentration save, DC 10 · Save made");
    shell.click(Query::menu(
        "Cinder Wolf 2’s Dexterity save against Ember Burst · Save made",
    ));
    let outcome = shell.read_run(|run| (run.save_outcome(other), run.conc_save_dc(other)));
    assert_eq!(outcome, (Some("Save made".into()), Some(10)));
    let result = ember_result(OTHER, "DEX save made");
    shell.accessible("Button", &result);
    let at = shell.expect_unclipped(&result);
    shell.hint_at(at.center(), "Dexterity save against Ember Burst, DC 12");
    // The middle of the row chose the target. The link under it rolls, and the action still waits.
    shell.click_starting(&format!("Roll the concentration save of {OTHER}"));
    let save = shell.read_run(|run| (run.is_target(other), run.conc_save_dc(other)));
    assert_eq!(save, (true, None));
}

fn ember_result(who: &str, result: &str) -> String {
    format!("{who} · {result} · Dexterity save against Ember Burst, DC 12")
}

/// Beside a fight, a reader's roll is a preview. A drag over a roll selects words.
#[test]
fn a_reader_beside_the_fight_changes_nothing_in_it() {
    let mut shell = Shell::new("run-rolls", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(WOLF);
    let fight = |run: &Run| {
        (
            run.log_len(),
            serde_json::to_value(&run.state().random).unwrap(),
        )
    };
    let before = shell.read_run(fight);
    for label in ["Bite", "Strength +1", "Init +2"] {
        let name = shell.target_starting(label);
        let at = shell.scroll_into_view(&*name);
        shell.drag(at, point(at.x + px(7.), at.y));
        assert_eq!(shell.read_run(fight), before, "drag on {label}");
        assert_eq!(armed(&mut shell), None);
    }
    shell.press("ctrl-k");
    shell.expect_index();
    let wolf = crate::fixtures::module_entry_id("cinder_wolf");
    shell.update_app(|app| app.lookup.open_id(wolf));
    shell.click("Bite");
    let preview = shell.attack_preview("Bite").expect("Lookup previews Bite");
    shell.expect_unclipped(&*preview);
    assert_eq!(
        (shell.read_run(fight), armed(&mut shell)),
        (before.clone(), None)
    );
    shell.capture("run-rolls__11c-lookup-preview__1200x800");
    shell.click("Close Lookup");
    library_entry(&mut shell, "Cinder Wolf");
    shell.click_starting("Bite");
    assert_ne!(shell.attack_preview("Bite").unwrap(), preview);
    assert_eq!(shell.read_run(fight), before);
    shell.capture("run-rolls__11-library-preview__1200x800");

    // The row's own actions stay in reach beside Lookup, and Back steps Lookup, then the window.
    shell.click("Back to fight");
    shell.click(CASTER);
    shell.click_starting("Ashfall");
    shell.click("Open Ashfall in Lookup");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ashfall"));
    shell.click("Timeline");
    shell.press("alt-left");
    assert_eq!(shell.page(), Page::Run);
    shell.press("ctrl-k alt-left");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Cinder Wolf"));
    // A Library draft waits while Lookup opens another entry in its place.
    shell.press("escape");
    library_entry(&mut shell, "Ash Exposure");
    shell.click_through(&["Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text("Unfinished ruling. ");
    shell.press("ctrl-k");
    shell.type_text("ashfall");
    shell.press("enter");
    shell.click("Open in Library");
    shell.expect_library_entry("Ashfall");
    shell.open_draft(crate::gui::pages::library::tests::ASH_DRAFT);
    assert!(shell.library_draft().contains("Unfinished ruling. "));
}

#[test]
fn a_changed_creature_shows_and_rolls_its_changes() {
    const CAPTAIN: &str = "Rival Captain";
    let mut shell = Shell::new("run-overrides", Seed::Groups);
    open_saved(&mut shell, RUN_ARENA);
    shell.expect_unclipped("8 changes");
    shell.click(CAPTAIN);
    shell.expect_contains("→ 40 ft · add by hand");
    let quiet = crate::gui::pages::reader::entry::quiet_frame(&mut shell, "the run reader");
    assert_eq!(quiet, Ok(()));
    shell.capture("run-overrides__01-overridden-participant__1200x800");
    shell.click(Query::child("run-stat-block-actor_rival", "prose-9", "+4").role(gpui::Role::Link));
    assert_eq!(shell.read_run(|run| run.card_roll().unwrap().flat), 4);
    shell.click_starting("Scorching Sickle");
    shell.click(HERO);
    shell.click_starting("None applies · ");
    let verdict = shell.read_run(|run| run.strike().unwrap().words().join(" · "));
    let verdict = shell.target_starting(&verdict);
    let place = shell.expect_unclipped(&verdict).center();
    shell.hint_at(place, "+4 (changed from +3)");
    shell.press("escape");

    // In a narrow row they are one mark.
    let mut shell = Shell::small("run-overrides", Seed::Groups);
    open_saved(&mut shell, RUN_ARENA);
    shell.click(HERO);
    shell.click("8 changes");
    for label in [
        "Name",
        "Maximum HP",
        "AC",
        "Starting conditions",
        "Note",
        "Damage bonus",
    ] {
        shell.expect_words(&format!("{label}: "));
    }
    shell.expect_contains("Attack bonus: ");
    let mut height = |label: &str| {
        shell
            .text_bounds(|words| words == label)
            .unwrap()
            .size
            .height
    };
    assert_eq!(height("Speed: "), height("Attack bonus: "), "one size");
    shell.capture("run-overrides__05-inspect__960x640");

    // An NPC of the campaign fights as its own name; Prep reads the saved encounter.
    let mut shell = Shell::new("npc-in-encounter", Seed::Campaign);
    crate::gui::pages::encounters::tests::add_rook_to_new_encounter(&mut shell, "Rook’s ambush");
    shell.click("Save encounter");
    let path = shell.read_app(|app| app.encounters.open.draft.as_ref().unwrap().path.clone());
    start(&mut shell, &path);
    index(&mut shell, "Rook Ambry");
    shell.capture("npc-in-encounter__03-npc-in-setup__1200x800");
    open_ambry(&mut shell);
    shell.expect_no_target(
        "id:lookup-world-add-to-fight",
        "Rook already has a row in Setup",
    );
    shell.expect_unclipped("id:lookup-world-in-run");
    shell.capture_step("npc-in-encounter__04-lookup-in-setup");
    shell.click("id:lookup-world-in-run");
    assert_eq!(selected(&mut shell), "Rook Ambry");
    if shell.lookup_open() {
        shell.click("Close Lookup");
    }
    on_run(&mut shell, |run| run.page.select_setup(0));
    shell.press("ctrl-g");
    shell.type_text("Rook Ambry");
    shell.expect_contains("Show Rook Ambry");
    shell.press("enter");
    assert_eq!(selected(&mut shell), "Rook Ambry");
    shell.click("Prep");
    shell.expect_words("No prep notes yet");
    shell.click_through(&["Open in Encounters", "Read-aloud and notes"]);
    shell.type_text("Rook waits under the bridge.");
    shell.click("Save encounter");
    shell.click(Query::under("encounter-start", "Back to setup"));
    on_run(&mut shell, |run| run.page.show(Panel::Encounter));
    shell.expect_contains("Rook waits under the bridge.");
    shell.capture("npc-in-encounter__05-prep-after-encounter-save__1200x800");
}

#[test]
fn a_spellbook_spends_rolls_and_targets_from_the_card() {
    use crate::encounter_run::effect::Time;
    let mut shell = Shell::new("run-spells", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let add = |run: &mut Run, file: &str| {
        let path = format!("definitions/creatures/{file}.md");
        let source = splat::content::definitions::source_file(&path).unwrap();
        // The dragon casts Ice Knife two times a day here.
        let knife = "Ice Knife (level 2 version)";
        let will = "At Will: Detect Magic, Hold Monster, ";
        let daily = format!("2/Day Each: {knife}\n\n{will}");
        let source = source.replace(&format!("{will}{knife}, "), &daily);
        let entry = splat::content::Entry::parse(&path, &source).unwrap();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        run.rows().len() - 1
    };
    let [mage, twin, lich] = on_run(&mut shell, |run| {
        ["archmage", "archmage", "lich"].map(|file| add(run, file))
    });
    let left = |shell: &mut Shell, row: usize, name: &str| {
        shell.read_run(|run| {
            let mut conditions = run.rows()[row].conditions.iter();
            let found = conditions.find_map(|c| match c.time() {
                Some(Time::Uses { left, .. }) if c.name() == name => Some(left),
                _ => None,
            });
            found.unwrap()
        })
    };
    let bolt = || Query::under("run-reader", "Lightning Bolt");
    on_run(&mut shell, |run| run.select(mage));
    // A long card opens at its actions, and not at its start.
    shell.expect_target("Active section: Actions", "where the card opens");
    let id = shell.read_run(|run| super::panel::body_id(run, Panel::Reference, mage));
    let scroll = shell.read(|root| root.pages.run.panel_scroll(&id));
    assert!(scroll.offset().y < px(0.0), "the start is above the view");
    shell.click("Spells");
    shell.capture("run-spells__05-spells__1200x800");
    shell.click(Query::under("run-reader", "Prestidigitation"));
    shell.expect_words("Components: V, S");
    whole(&mut shell, &["Close Prestidigitation"]);
    shell.click("Close Prestidigitation");
    shell.press("enter");
    shell.expect_unclipped(&*format!(
        "{}Close Prestidigitation",
        kit::markdown::FOCUSED
    ));
    shell.press("enter");
    shell.click(bolt());
    shell.capture("run-spells__06-lightning__1200x800");
    // A roll of the card is no use of the spell; its total goes where the DM says.
    let lines = shell.read_run(Run::log_len);
    shell.click("12d6");
    assert_eq!(shell.read_run(Run::log_len), lines + 1);
    assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 2);
    let total = shell.read_run(|run| run.card_roll().unwrap().total);
    shell.click("id:run-transfer");
    shell.click(&format!("Put {total} in Amount for {OTHER}"));
    assert_eq!(
        (amount(&mut shell), selected(&mut shell)),
        (total.to_string(), OTHER.into())
    );
    on_run(&mut shell, |run| run.select(mage));
    assert_eq!(
        amount(&mut shell),
        "",
        "another target retires the copied damage"
    );
    shell.click(bolt());
    for uses in [1, 0] {
        shell.scroll_into_view(&*format!("Spend Lightning Bolt · {} of 2 left", uses + 1));
        shell.click_starting("Spend Lightning Bolt");
        assert_eq!(left(&mut shell, mage, "Lightning Bolt"), uses);
    }
    assert_eq!(left(&mut shell, twin, "Lightning Bolt"), 2);
    shell.capture("run-spells__07-spent__1200x800");
    shell.click("Restore Lightning Bolt");
    shell.press("ctrl-z");
    assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 0);
    // The lich casts the same spell at its own level.
    on_run(&mut shell, |run| run.select(lich));
    shell.click("Spells");
    shell.click(bolt());
    shell.scroll_into_view("Choose targets for Lightning Bolt");
    shell.click("Choose targets for Lightning Bolt");
    let link = shell.read_run(|run| run.armed().unwrap().link.clone());
    assert!(crate::rolls::tile_detail(&link).contains("10d6"));
    shell.press("escape");
    shell.click("Legendary");
    shell.click("Spend Legendary actions · 3 of 3 left");
    assert_eq!(left(&mut shell, lich, "Legendary actions"), 2);
    shell.capture("run-spells__09-legendary__1200x800");
    // An attack and a save of one spell are one cast, and spend one use.
    let silver = on_run(&mut shell, |run| add(run, "ancient_silver_dragon"));
    on_run(&mut shell, |run| run.select(silver));
    shell.click("Spells");
    shell.scroll_into_view(Query::under("run-reader", "Ice Knife"));
    shell.click(Query::under("run-reader", "Ice Knife"));
    let casts = [
        "Choose a target for Ice Knife",
        "Choose targets for Ice Knife on hit or miss",
    ]
    .map(|action| {
        shell.click(action);
        shell.click(OTHER);
        shell.read_run(|run| run.armed_view().unwrap().occurrence.unwrap())
    });
    assert_eq!(casts[0], casts[1]);
    shell.click("Roll damage");
    assert_eq!(left(&mut shell, silver, "Ice Knife"), 1);
    shell.press("escape");
    // The first roll of an action that recharges spends it, on the row and in the card.
    shell.click("Actions");
    shell.scroll_into_view(Query::under("run-reader", "Mark Cold Breath spent"));
    let mark = shell.expect_unclipped(Query::under("run-reader", "Mark Cold Breath spent"));
    let reader = shell.read(|root| root.pages.run.roster_scroll.bounds().right());
    let mut names = shell.texts().into_iter();
    let name = names.find(|(words, at)| words.starts_with("Cold Breath") && at.left() > reader);
    let off = f32::from(name.unwrap().1.center().y - mark.center().y).abs();
    assert!(off < 6.0, "the use is {off} px off the line of its action");
    on_run(&mut shell, |run| {
        let mut chips = run.chips(silver).into_iter();
        let breath = chips.position(|chip| chip.label.starts_with("Cold Breath"));
        run.arm_by_number(breath.unwrap() + 1);
    });
    shell.click_through(&[OTHER, "Roll damage"]);
    shell.expect_unclipped("Cold Breath is spent");
    // While the action takes targets, the words of a row are a part of the target.
    shell.click("Stop action");
    let name = shell.read_run(|run| run.rows()[silver].shown_name());
    let menu = format!("Cold Breath of {name} rolls by itself: open its menu");
    shell.scroll_into_view(&*menu);
    let undo = shell.expect_unclipped("id:run-undo");
    assert!(
        shell.drawn_words().iter().any(|(words, at)| {
            undo.contains(&at.center()) && words.starts_with("Cold Breath spent, Anc")
        }),
        "Undo must show the action and the start of the creature’s name"
    );
    shell.capture("run-spells__10-recharge-spent__1200x800");
    shell.click(&menu);
    shell.expect_unclipped(Query::menu("Mark Cold Breath ready"));
    assert!(!shell.shows_text("Roll the recharge of Cold Breath"));
    shell.press("escape escape");
    open_saved(&mut shell, RUN);
    assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 0);
    assert_eq!(left(&mut shell, lich, "Legendary actions"), 2);
    // The roll at the start of its turn stands on the row and in the card.
    let mut places = Vec::new();
    for (face, card, on_row) in [
        (1, "Cold Breath is still spent", "still spent"),
        (6, "Cold Breath recharged: mark it spent", "recharged"),
    ] {
        on_run(&mut shell, |run| {
            for _ in 0..run.rows().len() {
                run.fixture_state().random = Random::controlled([face; 6]);
                run.next_turn();
                if run.current() == Some(silver) {
                    break;
                }
            }
            assert_eq!(run.current(), Some(silver));
        });
        shell.scroll_into_view(card);
        shell.expect_unclipped(card);
        let words: Vec<_> = shell.visible_words().collect();
        assert!(words.iter().any(|it| it == on_row), "{on_row}: {words:?}");
        places.push(shell.expect_unclipped("Mark Cold Breath ready").left());
        shell.capture(&format!("run-spells__11-{face}-recharge-rolled__1200x800"));
        on_run(&mut shell, Run::undo);
    }
    assert_eq!(places[0], places[1], "the result moves nothing");
    // Printed words keep their book in a fight: the rules that they name are links.
    shell.expect_index();
    let [wolf, fanatic] = on_run(&mut shell, |run| {
        ["wolf", "cultist_fanatic"].map(|file| add(run, file))
    });
    on_run(&mut shell, |run| run.select(wolf));
    shell.scroll_into_view(Query::under("run-reader", "Prone"));
    on_run(&mut shell, |run| run.select(fanatic));
    shell.click("Spells");
    shell.click(Query::under("run-reader", "Hold Person"));
    let link = shell.scroll_into_view(Query::under("run-reader", "Paralyzed"));
    shell.capture("run-spells__10-names-of-rules__1200x800");
    // Damage that waits keeps its words beside the count, and the names give it room.
    for words in ["Apply 47", "Read all conditions for Cinder Wolf 2"] {
        let state = shell.target_starting(words);
        shell.expect_unclipped(&*state);
    }
    shell.click_at(link);
    shell.expect_words("Paralyzed [Condition]");
    shell.press("escape");
    shell.click("Close Hold Person");
    shell.press("enter");
    let focused = |name| format!("{}{name}", kit::markdown::FOCUSED);
    shell.expect_unclipped(&focused("Close Hold Person"));
    let rule = focused("Paralyzed");
    let reached = (0..8).any(|_| {
        shell.press("tab");
        probe::find_in_view(&rule).is_some()
    });
    assert!(reached, "Tab reaches the rule in the open spell");
    shell.expect_unclipped(&rule);
    shell.press("enter");
    shell.expect_words("Paralyzed [Condition]");
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.expect_unclipped(Query::under("run-reader", "Paralyzed"));

    // A second Gaze has a legendary cost but no recharge of its own.
    on_run(&mut shell, |run| {
        let mut entry = (*run.rows()[wolf].definition).clone();
        entry.body = "## Actions\n\nGaze (Recharge 5–6). Wisdom Saving Throw: DC 14.\n\n## Legendary Actions\n\nLegendary Action Uses: 4.\n\nGaze (Costs 2 Actions). Wisdom Saving Throw: DC 17.".into();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        run.select(run.rows().len() - 1);
    });
    shell.scroll_into_view(Query::under(
        "run-reader",
        "Spend Legendary actions · 4 of 4 left",
    ));
    shell.expect_text(Query::under("run-reader", "Costs 2 Actions"));
    let mark =
        Query::under("run-reader", "Mark Gaze spent").bounds("only the regular Gaze recharges");
    let recharge = shell.expect_text(Query::under("run-reader", "Recharge 5–6"));
    assert!((mark.center().y - recharge.center().y).abs() < px(6.0));
    shell.capture("run-spells__12-gaze-limits__1200x800");

    // The ghoul’s Claw and the save in its text cost two legendary uses together.
    any_dice(&mut shell);
    let ghoul = on_run(&mut shell, |run| {
        let path = "definitions/creatures/ghoul.md";
        let source = splat::content::definitions::source_file(path).unwrap();
        let mut entry = splat::content::Entry::parse(path, source).unwrap();
        let claw = source
            .lines()
            .find_map(|line| line.strip_prefix("Claw. "))
            .unwrap();
        entry.body = format!(
            "## Legendary Actions\n\nLegendary Action Uses: 4.\n\nClaw (Costs 2 Actions). {claw}"
        )
        .into();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        let last = run.rows().len() - 1;
        run.select(last);
        last
    });
    assert_eq!(left(&mut shell, ghoul, "Legendary actions"), 4);
    let before = hp(&mut shell, WOLF);
    shell.click(Query::under("run-reader", "Claw"));
    let attack = shell.read_run(|run| run.armed_view().unwrap().occurrence);
    dice(&mut shell, &[15, 2]);
    shell.click(WOLF);
    assert_eq!(amount(&mut shell), "4");
    shell.press("enter");
    assert_eq!(hp(&mut shell, WOLF), before - 4);
    assert_eq!(left(&mut shell, ghoul, "Legendary actions"), 2);

    shell.click(Query::under("run-reader", "Choose a target"));
    assert_eq!(shell.read_run(Run::save_caster), Some(ghoul));
    let save = shell.read_run(|run| run.armed_view().unwrap());
    assert!(matches!(save.link, RollLink::SaveDc { dc: 10, .. }));
    dice(&mut shell, &[1]);
    shell.click(WOLF);
    let result = shell.read_run(|run| run.save_outcome(index_in(run, WOLF)));
    assert_eq!(result.as_deref(), Some("Failed (3)"));
    assert_eq!(
        left(&mut shell, ghoul, "Legendary actions"),
        2,
        "the save spent the cost of Claw a second time"
    );
    assert!(attack.is_some());
    assert_eq!(save.occurrence, attack);
    shell.click("Stop action");
    any_dice(&mut shell);

    // Same name, DC and damage. Only the title names the cost.
    use crate::encounter_run::rolling::RowChoice;
    let gaze = on_run(&mut shell, |run| {
        let mut entry = (*run.rows()[wolf].definition).clone();
        let save = "Wisdom Saving Throw: DC 14. Failure: 7 (2d6) Psychic damage.";
        entry.body = format!(
            "## Actions\n\nGaze (Recharge 5–6). {save}\n\n## Legendary Actions\n\nLegendary Action Uses: 4.\n\nGaze (Costs 2 Actions). {save}"
        ).into();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        let last = run.rows().len() - 1;
        run.select(last);
        last
    });
    shell.scroll_into_view(Query::under(
        "run-reader",
        "Spend Legendary actions · 4 of 4 left",
    ));
    let cost = shell.expect_text(Query::under("run-reader", "Costs 2 Actions"));
    shell.click_at(cost.center());
    let marked = |shell: &mut Shell| {
        shell.read_run(|run| {
            let view = run.armed_view().unwrap();
            run.chips(gaze)
                .iter()
                .map(|chip| view.marks(chip))
                .collect::<Vec<_>>()
        })
    };
    on_run(&mut shell, |run| {
        run.row_choice(index_in(run, OTHER), RowChoice::Save(false))
    });
    shell.click("Stop action");
    assert_eq!(left(&mut shell, gaze, "Legendary actions"), 2);
    shell.scroll_into_view(Query::under("run-reader", "Mark Gaze spent"));
    shell.expect_unclipped(Query::under("run-reader", "Mark Gaze spent"));
    shell.press("ctrl-2");
    assert_eq!(marked(&mut shell), [false, true]);
    shell.press("escape ctrl-1");
    assert_eq!(marked(&mut shell), [true, false]);
    shell.press("escape");

    let claw = on_run(&mut shell, |run| {
        let mut entry = (*run.rows()[wolf].definition).clone();
        entry.body = "## Actions\n\nClaw. Melee Attack Roll: +4. Hit: 3 (1d6) Slashing damage.\n\n## Bonus Actions\n\nClaw (3/Day). Melee Attack Roll: +4. Hit: 7 (2d6) Slashing damage.".into();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        let last = run.rows().len() - 1;
        run.select(last);
        last
    });
    shell.scroll_into_view(Query::under("run-reader", "Spend Claw · 3 of 3 left"));
    let daily = shell.expect_text(Query::under("run-reader", "3/Day"));
    shell.click_at(daily.center());
    dice(&mut shell, &[1, 2, 3]);
    on_run(&mut shell, |run| run.target(index_in(run, OTHER), None));
    assert_eq!(left(&mut shell, claw, "Claw"), 2);
    shell.expect_unclipped(Query::under("run-reader", "Spend Claw · 2 of 3 left"));
    any_dice(&mut shell);

    on_run(&mut shell, |run| {
        let mut entry = (*run.rows()[wolf].definition).clone();
        entry.body = "## Actions\n\nGaze (3/Day). Wisdom Saving Throw: DC 14.\n\nGaze (3/Day). Wisdom Saving Throw: DC 17.".into();
        run.add_entry_to_fight(Arc::new(entry), None, None).unwrap();
        run.select(run.rows().len() - 1);
    });
    for dc in [14, 17] {
        let label = format!("Spend Gaze DC {dc} · 3 of 3 left");
        shell.scroll_into_view(Query::under("run-reader", &label));
        shell.expect_unclipped(Query::under("run-reader", &label));
    }
}

#[test]
fn next_turn_stays_under_the_pointer() {
    let round = |shell: &mut Shell| {
        let next = shell.expect_unclipped("Next turn");
        let at = point(next.left() + theme::L, next.center().y);
        let before = shell.read_run(|run| run.state().round);
        for step in 1..=20 {
            let expected = shell.read_run(|run| run.next_up().unwrap());
            shell.click_at(at);
            assert_eq!(shell.read_run(Run::current), Some(expected), "click {step}");
            assert_eq!(shell.expect_unclipped("Next turn"), next, "click {step}");
            let current = turn(shell).unwrap();
            shell.expect_unclipped(&current);
        }
        assert_eq!(shell.read_run(|run| run.state().round), before + 1);
    };
    let views = layouts("run-turns", Seed::LargeRosters, |shell| {
        open_saved(shell, RUN_20);
        on_run(shell, |run| {
            let long = index_in(run, "Cinder Wolf 3");
            let state = run.fixture_state();
            state.round = 9;
            state.participants[long].name =
                "Sable, guardian of the old bridge at Raven Hill".into();
        });
        let who = turn(shell).unwrap();
        give(shell, &who, "Bless 1 round");
        shell.expect_unclipped("id:run-turn-reminders");
        shell.capture_layout("run-turns");
        // The same cue belongs to both injured players, even when one condition is longer.
        for (name, max, condition) in [
            ("Iselle Marrowind", "/38", "Prone"),
            ("Kestrel Dunmoor", "/41", "Poisoned"),
        ] {
            let start = format!("{name}, ");
            let row =
                shell.target_starting(Query::under("run-roster", &start).role(gpui::Role::Group));
            assert!(row.contains("Bloodied") && row.contains(condition), "{row}");
            let row = shell.expect_unclipped(&row);
            let words = shell.drawn_in(row);
            assert!(
                words.contains(condition) && !words.contains("Bloodied"),
                "{words}"
            );
            let mark = format!("Bloodied mark of {name}");
            let mark = shell.expect_unclipped(Query::under("run-roster", &mark));
            assert!(row.contains(&mark.center()));
            let (_, hp) = shell
                .unique_text(|text, at| text == max && row.contains(&at.center()))
                .unwrap();
            assert!(mark.left() >= hp.right() && mark.left() <= hp.right() + theme::S);
        }
        shell.expect_no_target("Bloodied mark of Brannoch Vale", "above half HP");
        let roster = shell.read(|root| root.pages.run.roster_scroll.bounds());
        let shortcut = shell.shows_text("Ctrl+Enter");
        let names = shell.drawn_words();
        let name = names
            .iter()
            .find(|(word, at)| roster.contains(&at.center()) && word.starts_with("Sable,"))
            .expect("the guardian's name");
        let letters = name.0.chars().count();
        let last = shell.bounds("Ember Cultist 3");
        let all = last.is_some_and(|row| row.bottom() <= roster.bottom());
        round(shell);
        assert!(
            shell.drawn_words().iter().any(|(word, at)| {
                matches!(word.as_str(), "Sync off" | "Combat sync off")
                    && at.bottom() <= roster.top()
                    && at.right() <= roster.right()
            }),
            "the roster heading keeps its sync state"
        );
        if shell.size() == gpui::size(px(1920.), px(1080.)) {
            shell.press("ctrl-= ctrl-= ctrl-=");
            assert_eq!(shell.size(), gpui::size(px(1280.), px(720.)));
            round(shell);
        }
        (roster.size, shortcut, letters, all)
    });
    assert!(
        !views.minimum.3 && views.narrow.3,
        "height shows the last turn"
    );
    assert!(
        views.compact.2 < views.desktop.2,
        "width reveals more of the name"
    );
    assert!(views.tall.3 && views.full_4k.3);
    assert!(views.narrow.0.height > views.minimum.0.height);
    assert!(views.desktop.0.width > views.compact.0.width);
    assert!(views.tall.0.height > views.desktop.0.height);
    assert!(!views.minimum.1 && views.desktop.1 && views.full_4k.1);
}

#[test]
fn free_dice_distinguish_equal_rolls() {
    let views = layouts("run-free-dice", Seed::Campaign, |shell| {
        connected(shell);
        open_saved(shell, RUN);
        shell.wait_until("the party’s sheets", |root| {
            !root.app.party.reader.sheets.is_empty()
        });
        shell.click(PLAYER);
        shell.replace_in("Dice", "2d6");
        dice(shell, &[3, 3, 3, 3, 3, 3]);
        let lines = shell.read_run(Run::log_len);
        let button = shell.expect_unclipped("Roll dice");
        for n in 1..=3 {
            if n == 3 {
                shell.replace_in("Dice", "1d");
                shell.press("enter");
                assert!(shell.read_run(|run| run.dice_error.is_some()));
                assert_eq!(shell.read_run(Run::log_len), lines + 2);
                shell.replace_in("Dice", "2d6");
                shell.press("enter");
            } else {
                shell.click_at(button.center());
            }
            assert_eq!(shell.expect_unclipped("Roll dice"), button);
            assert_eq!(shell.read_run(Run::log_len), lines + n);
            assert_eq!(last_log(shell), "DM roll 2d6: [3, 3] = 6.");
            shell.expect_unclipped("Rolled 6");
            let words = shell.drawn_words().into_iter();
            let line = words.filter(|(_, at)| {
                at.left() >= button.right()
                    && at.top() <= button.center().y
                    && at.bottom() >= button.center().y
            });
            let shown = line.map(|(words, _)| words).collect::<Vec<_>>().join(" ");
            assert_eq!(shown.matches("= 6").count(), 1, "{shown}");
            assert!(shown.contains(&format!("Roll {n}")), "{shown}");
            assert!(shown.contains("2d6: [3, 3]"), "{shown}");
        }
        shell.capture_layout("run-free-dice");
        let area = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
        (area, shell.shows_text("Recent log"))
    });
    assert!(views.narrow.0.height > views.minimum.0.height);
    assert!(views.compact.0.width > views.minimum.0.width);
    assert!(views.tall.0.height > views.desktop.0.height);
    assert!(!views.compact.1 && views.desktop.1 && views.full_4k.1);
}

#[test]
fn a_long_roster_builds_only_the_rows_in_view() {
    let mut shell = Shell::small("run-large-roster", Seed::LargeRosters);
    open_saved(&mut shell, RUN_20);
    let view = shell.read(|root| root.pages.run.roster_scroll.bounds());
    let names = shell.read_run(|run| {
        let order = run.state().order.iter();
        order
            .map(|row| run.rows()[*row].name.clone())
            .collect::<Vec<_>>()
    });
    let whole = names.iter().filter(|name| {
        let row = shell.bounds(name);
        row.is_some_and(|row| row.top() >= view.top() && row.bottom() <= view.bottom())
    });
    assert!(whole.count() >= 10, "ten of twenty rows fit");
    assert!(
        shell.shows_text("Cinder Wolf 12"),
        "states that are nearly empty give their room to the names"
    );
    shell.capture("run-large-roster__02-roster-of-20__960x640");
    // In one narrow line, the result of a roll goes before the note, and what has no room is in a
    // count. An action that recharges shows `spent` alone.
    let [noted, due, spent] = ["Cinder Wolf 3", "Cinder Wolf 1", "Cinder Wolf 5"];
    let at = [noted, due, spent].map(|name| index(&mut shell, name));
    play(
        &mut shell,
        Command::Note(at[0], "Holds the bridge until the dawn bell".into()),
    );
    play(&mut shell, Command::Damage(at[1], 1));
    give(&mut shell, due, "Prone");
    give(&mut shell, spent, "Fire Breath recharge 5-6");
    on_run(&mut shell, |run| {
        let check = RollLink::d20(D20::Check, 1, "Strength");
        for row in &at[..2] {
            run.roll_alone(*row, &check, Mode::Normal, false).unwrap();
        }
    });
    on_run(&mut shell, |run| {
        let mut breath = run.rows()[at[2]].conditions.iter();
        let breath = breath.position(|it| it.name() == "Fire Breath").unwrap();
        run.apply(Command::Counter(at[2], breath, Move::Recharge))
            .unwrap();
        while run.current() != Some(at[2]) {
            run.fixture_state().random = Random::controlled([1; 6]);
            run.next_turn();
        }
    });
    shell.capture("run-large-roster__03-narrow-states__960x640");
    shell.expect_unclipped(&*format!("Read the note on {noted}"));
    let counts = ["Read all conditions for", "More that waits for"];
    let count = counts.map(|count| format!("{count} {due}"));
    assert!(
        count.iter().any(|count| shell.has_target(count)),
        "Prone has no count"
    );
    let line = shell.expect_unclipped(spent);
    let words = shell.drawn_words().into_iter();
    let mut words = words.filter(|(_, at)| line.contains(&at.center()));
    assert!(words.any(|(words, _)| words.ends_with(" spent") && !words.contains("Fire")));
    let copies = |run: &mut Run, numbers: std::ops::Range<usize>| {
        let model = run.rows()[run.state().order[0]].clone();
        for at in numbers {
            let mut copy = model.clone();
            (copy.key, copy.name) = (format!("copy-{at}"), format!("Copy {at}"));
            let index = run.rows().len();
            run.fixture_state().order.push(index);
            run.fixture_state().participants.push(copy);
        }
    };
    on_run(&mut shell, |run| copies(run, 0..20));
    assert_eq!(shell.read_run(|run| run.state().listed().len()), 40);
    shell.resize(1920., 1080.);
    lookup_in_a_long_roster(&mut shell, &names);
    shell.resize(960., 640.);
    on_run(&mut shell, |run| copies(run, 20..280));
    assert!(!shell.has_target("Copy 279"));
    select(&mut shell, "Copy 279");
    assert!(shell.has_target("Copy 279") && !shell.has_target("Copy 50"));
    let copies = (0..280).filter_map(|at| shell.bounds(&format!("Copy {at}")));
    let copies = copies.collect::<Vec<_>>();
    let seen = (copies.iter()).filter(|row| row.bottom() > view.top() && row.top() < view.bottom());
    assert!(
        copies.len() <= seen.count() + 2,
        "{} rows are built: those in view and one on each side",
        copies.len()
    );
    shell.capture("run-large-roster__05-last-row-selected__960x640");
    // A row reached by key is built, and its rule opens, takes the keyboard and closes by key.
    select(&mut shell, "Copy 51");
    shell.press("up");
    assert_eq!(selected(&mut shell), "Copy 50");
    give(&mut shell, "Copy 50", "Petrified");
    shell.press("ctrl-k escape");
    shell.press("shift-f10 end up enter");
    assert!(shell.lookup_open());
    shell.press("tab end");
    let read = shell.update(|root, _, _| {
        let rule = root.app.lookup.current_id().unwrap();
        -root.pages.lookup.jump.scroll(rule).offset().y
    });
    assert!(read > px(0.0), "the first Tab is at the text");
    shell.press("escape");
    assert!(!shell.lookup_open());

    // An open Log builds the lines in view, and the newest is first.
    on_run(&mut shell, |run| {
        let line = |at| match at % 5 {
            0 => format!("Round {}: Turn {at}’s turn.", 2 + at / 100),
            _ => format!("Line {at} of the Log"),
        };
        let lines = (0..500).map(line);
        run.fixture_state().log.extend(lines);
        run.page.show(Panel::Log);
    });
    assert!(shell.shows_text("Line 499 of the Log") && !shell.shows_text("Line 9 of the Log"));
    on_run(&mut shell, |run| run.roll_dice("1d1+3").unwrap());
    let last = last_log(&mut shell);
    assert!(shell.shows_text(&last), "a new line shows at the top");

    // Prep of 300 lines builds those in view, and Tab brings a far link into view.
    let link = RollLink::d20(D20::Check, 6, "Strength");
    let lines = "A line of the plan.\n\n".repeat(300);
    on_run(&mut shell, |run| {
        run.setup_details = format!("{lines}{} to lift the gate.\n", link.markdown("+6"));
        run.page.show(Panel::Encounter);
    });
    let rows = kit::markdown::rows_built(|| shell.settle());
    assert!(rows.rows >= 300 && rows.built < 100, "{rows:?}");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let ring = format!("{}+6", kit::markdown::FOCUSED);
    let reached = (0..120).any(|_| {
        shell.press("tab");
        probe::find_in_view(&ring)
            .is_some_and(|(link, view)| link.top() >= view.top() && link.bottom() <= view.bottom())
    });
    assert!(reached, "Tab reaches the link");
}

fn lookup_in_a_long_roster(shell: &mut Shell, names: &[String]) {
    let roster = shell.read(|root| root.pages.run.roster_scroll.clone());
    let actor = turn(shell);
    select(shell, "Copy 19");
    shell.type_in("Amount", "7");
    let row = shell.expect_unclipped("Copy 19");
    let before = roster.offset();
    assert!(before.y < px(0.));
    shell.press("ctrl-k");
    assert!(shell.lookup_open() && roster.offset().y > before.y);
    shell.expect_unclipped("Copy 19");
    shell.press("escape");
    assert!(!shell.lookup_open());
    assert_eq!(roster.offset(), before, "restore the bottom of the roster");
    assert_eq!(shell.expect_unclipped("Copy 19"), row);
    assert_eq!(selected(shell), "Copy 19");
    assert_eq!(turn(shell), actor);
    shell.press("4");
    assert_eq!(amount(shell), "74");

    // A wheel move in Lookup leaves the selection below the view. Keep the new place.
    shell.press("ctrl-a backspace ctrl-k");
    let up = ScrollDelta::Lines(point(0., 4.));
    shell.scroll(roster.bounds().center(), up, Modifiers::default());
    let first = |shell: &mut Shell| {
        names
            .iter()
            .position(|name| {
                shell
                    .bounds(name)
                    .is_some_and(|row| row.top() >= roster.bounds().top())
            })
            .unwrap()
    };
    let at = first(shell);
    assert!(at > 0, "the wheel left rows above the view");
    assert!(
        !shell.has_target("Copy 19"),
        "the selection is below the view"
    );
    shell.press("escape");
    assert_eq!(first(shell), at);
    let middle = roster.offset();
    assert!(before.y < middle.y && middle.y < px(0.));
    shell.press("ctrl-k");
    assert_eq!(first(shell), at);
    shell.press("escape");
    assert_eq!(roster.offset(), middle, "restore the middle of the roster");
    assert_eq!(selected(shell), "Copy 19");

    // A click near the bottom of the shorter rows must still be in view on return.
    shell.press("ctrl-k");
    let other = shell.expect_unclipped("Copy 14");
    shell.click_at(other.center());
    assert!(shell.lookup_open());
    shell.press("ctrl-k escape");
    assert!(!shell.lookup_open());
    assert_eq!(selected(shell), "Copy 14");
    shell.expect_unclipped("Copy 14");
}

/// The header cuts a long name and keeps the conflict, the reminder and Undo apart.
#[test]
fn long_names_keep_the_header_and_the_roster_readable() {
    const LONG: &str =
        "Brannoch Vale of the Ninefold Ashen Watchtowers and the Drowned Bells of Old Marrowmere";
    const ONE_WORD: &str =
        "Brannochvalewatchtowerkeeperofthenineashesandthedrownedbellsofoldmarrowmere A";
    for (name, state, prefix) in [
        (LONG, SyncState::Conflict, "Sync conflict: "),
        (ONE_WORD, SyncState::Error, "Sync error: "),
    ] {
        let mut shell = Shell::small("run-roster-conflict", Seed::LargeRosters);
        open_saved(&mut shell, RUN_12);
        connected(&mut shell);
        on_run(&mut shell, |run| {
            for row in run.fixture_state().participants.iter_mut() {
                if row.name == HERO {
                    row.name = name.into();
                }
            }
            run.simulate_no_steps();
        });
        on_run(&mut shell, |run| run.simulate_sync_state(name, state));
        for condition in ["Blinded", "Charmed", "Grappled", "Paralyzed", "Restrained"] {
            give(&mut shell, name, condition);
        }
        let current = turn(&mut shell).unwrap();
        for words in ["on its turn", "ends 10 rounds"] {
            give(
                &mut shell,
                &current,
                &format!("Wis save DC 15 (Hold Person) {words}"),
            );
        }
        let shown = probe::unique_name(|words| words.starts_with(prefix)).unwrap();
        let cut = shown.trim_start_matches(prefix).split('…').next().unwrap();
        assert!(
            shown.contains('…') && cut.len() >= 3 && name.starts_with(cut),
            "{shown}"
        );
        let notice = shell.bounds(&shown).unwrap();
        let undo = shell.expect_unclipped("id:run-undo");
        assert!(notice.top() >= undo.bottom(), "no notice takes Undo's room");
        let reminder = shell.expect_unclipped("id:run-turn-reminders");
        assert!(!reminder.intersects(&undo) && !reminder.intersects(&notice));
        let cell = shell.expect_unclipped(&*format!("Name of {name}"));
        let states = shell.expect_unclipped(&*format!("Read all conditions for {name}"));
        assert!(!cell.intersects(&states));
        // A part shows with its word or it is in the count: no icon stands alone. What waits for the
        // DM comes before the end of a name, and a name of usual length before the conditions.
        if state == SyncState::Conflict {
            let first = shell.expect_unclipped(&*format!("Review conflict for {name}"));
            assert!(first.size.width >= px(48.0) && first.right() <= states.left());
        } else {
            let error = shell.expect_unclipped(&format!("Review sync error for {name}"));
            assert!(error.right() <= states.left());
            assert!(shell.drawn_in(error).to_lowercase().contains("error"));
            let wolf = shell.expect_unclipped("Name of Cinder Wolf 5");
            let mut words = shell.drawn_words().into_iter();
            assert!(
                words.any(|(words, at)| words == "Cinder Wolf 5" && wolf.contains(&at.center()))
            );
        }
        let size = if state == SyncState::Error { "b" } else { "a" };
        shell.capture(&format!("run-roster-conflict__06{size}-long-name__960x640"));
        shell.click(&format!("Read all conditions for {name}"));
        assert_eq!(shell.read_run(|run| run.page.panel), Panel::Conditions);
        if state == SyncState::Error {
            on_run(&mut shell, |run| run.simulate_sync_conflict(PLAYER));
            let mut sizes = Vec::new();
            for (width, height) in [
                (960., 640.),
                (960., 1080.),
                (1200., 800.),
                (1920., 1080.),
                (1920., 2160.),
                (3840., 2160.),
            ] {
                shell.resize(width, height);
                shell.expect_unclipped(&format!("Review conflict for {PLAYER}"));
                let error = shell.expect_unclipped(&format!("Review sync error for {name}"));
                sizes.push(error.size.width);
                shell.capture_step("run-roster-conflict__07-both-alerts");
            }
            assert!(
                sizes[0] < sizes[3],
                "the full status fits in the larger type"
            );
            shell.click(&format!("Review sync error for {name}"));
            assert_eq!(selected(&mut shell), name);
            assert_eq!(shell.read_run(|run| run.page.panel), Panel::Record);
        }
    }
}

#[test]
fn stacked_notices_leave_all_twelve_rows_in_place() {
    let views = layouts("run-roster-conflict", Seed::LargeRosters, |shell| {
        open_saved(shell, RUN_12);
        connected(shell);
        let positions = |shell: &mut Shell| {
            shell.settle();
            let view = shell.read(|root| root.pages.run.roster_scroll.bounds());
            let names = shell.read_run(|run| {
                run.state()
                    .listed()
                    .into_iter()
                    .map(|i| run.rows()[i].name.clone())
                    .collect::<Vec<_>>()
            });
            assert_eq!(names.len(), 12);
            names
                .iter()
                .map(|name| {
                    let row = shell.expect_unclipped(name);
                    assert!(
                        view.top() <= row.top() && row.bottom() <= view.bottom(),
                        "{name} at {row:?} outside {view:?}"
                    );
                    row.center().y
                })
                .collect::<Vec<_>>()
        };
        let before = positions(shell);
        on_run(shell, |run| {
            run.simulate_sync_state(HERO, SyncState::Conflict);
            let changed = "Brannoch Vale HP 58 → 54, Iselle Marrowind HP 27 → 18";
            run.note_sheet_update(&[changed.to_owned()]);
            run.simulate_error("The turn order cannot change here.");
        });
        shell.expect_contains("The turn order cannot change here.");
        shell.expect_contains("sheet changed");
        shell.expect_unclipped(&format!("Review conflict for {HERO}"));
        shell.capture_step("run-roster-conflict__04-loaded-roster-of-12");
        assert_eq!(positions(shell), before);
        on_run(shell, |run| {
            run.fix(crate::encounter_run::notes::Fix::Dismiss);
            run.simulate_sync_state(HERO, SyncState::Matching);
        });
        assert_eq!(positions(shell), before);
        shell.capture_step("run-roster-conflict__05-cleared-notices");
        before[1] - before[0]
    });
    assert!(views.minimum < views.compact && views.compact < views.desktop);
    assert!(views.desktop < views.tall && views.tall == views.full_4k);
}

/// The words of a name on its row.
fn name_of(shell: &mut Shell, who: &str) -> Bounds<Pixels> {
    let place = shell.expect_unclipped(&*format!("Name of {who}"));
    let mut texts = shell.texts().into_iter();
    let name = texts.find(|(words, at)| !words.trim().is_empty() && place.contains(&at.center()));
    name.expect("the name on the row").1
}

/// Twelve rows have large type at 1920 × 1080. The thirteenth makes it smaller, and it stays so when
/// a creature leaves: the list does not jump in both directions during a fight.
#[test]
fn a_creature_that_leaves_makes_no_row_grow() {
    let mut shell = Shell::sized("fight-size", Seed::LargeRosters, 1920.0, 1080.0);
    open_saved(&mut shell, RUN_12);
    let large = name_of(&mut shell, HERO);
    shell.capture_step("fight-size__01-twelve");
    // The last row leaves as the first act of an opened fight, and the row above it stays.
    let listed = shell.read_run(|run| run.state().listed());
    let above = shell.read_run(|run| run.rows()[listed[10]].shown_name());
    let place = name_of(&mut shell, &above);
    play(&mut shell, Command::Remove(listed[11]));
    assert_eq!(
        name_of(&mut shell, &above),
        place,
        "eleven rows are as high"
    );
    on_run(&mut shell, Run::undo);
    on_run(&mut shell, |run| {
        let mut copy = run.rows()[index_in(run, HERO)].clone();
        (copy.key, copy.name) = ("late".into(), "Late Arrival".into());
        let state = run.fixture_state();
        state.order.push(state.participants.len());
        state.participants.push(copy);
    });
    give(&mut shell, HERO, "Prone");
    let small = name_of(&mut shell, HERO);
    assert!(small.size.height < large.size.height, "{small:?} {large:?}");
    shell.capture_step("fight-size__02-thirteen");
    let late = index(&mut shell, "Late Arrival");
    play(&mut shell, Command::Remove(late));
    assert_eq!(shell.read_run(|run| run.state().order.len()), 12);
    assert_eq!(name_of(&mut shell, HERO), small, "the rows stay");
}

/// In a fight of 20 the DM reads the conditions of the creature on turn, its reminder, the act that
/// Undo takes back, an open save and the end of the enemies, with no hover and no press.
#[test]
fn a_long_fight_says_in_words_what_the_dm_must_hear() {
    let views = layouts("fight-words", Seed::LargeRosters, |shell| {
        open_saved(shell, RUN_20);
        // A save and a condition of one creature cut no name. A change of its HP takes the room of
        // the count, and the save stays.
        let saves = "Cinder Wolf 1";
        let row = index(shell, saves);
        play(shell, Command::Damage(row, 1));
        give(shell, saves, "Prone");
        shell.capture_step("fight-words__07-save-and-count");
        let save = shell.target_starting(&*format!("Roll the concentration save of {saves}"));
        shell.expect_unclipped(&*save);
        if shell.size().width <= px(960.0) {
            shell.expect_unclipped(&*format!("Read all conditions for {saves}"));
        }
        let whole_names = ["Cinder Wolf 1", "Cinder Wolf 12"].map(|name| shell.shows_text(name));
        play(shell, Command::Damage(row, 1));
        shell.capture_step("fight-words__08-save-and-change");
        shell.expect_unclipped(&*save);
        let shows = |shell: &mut Shell, name: &str, starts: &str| {
            let line = shell.expect_unclipped(name);
            let mut words = shell.drawn_words().into_iter();
            words.any(|(words, at)| words.starts_with(starts) && line.contains(&at.center()))
        };
        assert!(shows(shell, saves, "\u{2212}1"), "the change of HP");
        // The first of two conditions keeps its name.
        let two = "Cinder Wolf 3";
        for words in ["Prone", "Blinded"] {
            give(shell, two, words);
        }
        assert!(shows(shell, two, "Prone"), "a count hides both conditions");
        assert_eq!(whole_names, [true; 2], "the save cuts a name");
        // Wide HP leaves room for the count too, when no change of HP shows.
        on_run(shell, |run| {
            let p = &mut run.fixture_state().participants[row];
            p.set_health(Some(127), Some(128)).unwrap();
            p.notes = "Holds the bridge".into();
        });
        give(shell, saves, "Blinded");
        shell.capture_step("fight-words__09-wide-hp");
        if shell.size().width <= px(960.0) {
            shell.expect_unclipped(&*format!("Read all conditions for {saves}"));
        }
        (0..6).for_each(|_| on_run(shell, Run::undo));

        let wolf = turn(shell).unwrap();
        let redo = shell.expect_unclipped("id:run-redo");
        for words in ["Frightened", "Bless 1 round"] {
            give(shell, &wolf, words);
        }
        select(shell, &wolf);
        let states =
            format!("Conditions of {wolf}: Concentrating · Bless · last round · Frightened");
        shell.expect_unclipped(&*states);
        let reminder = shell.expect_unclipped("id:run-turn-reminders");
        let word = |shell: &mut Shell, place: Bounds<Pixels>, starts: &str| {
            let here = shell.drawn_words().into_iter();
            let here = here.filter(|(_, at)| place.contains(&at.center()));
            let here = Vec::from_iter(here.map(|(words, _)| words));
            let shown = here.iter().any(|words| words.starts_with(starts));
            assert!(shown, "{starts} is not in {here:?}");
        };
        // The smallest width has room for the count only.
        let narrow = shell.size().width <= px(960.0);
        let count = shell.read_run(|run| run.turn_reminders().unwrap().more + 1);
        let count = count.to_string();
        word(shell, reminder, if narrow { &count } else { "Bless" });
        shell.capture_step("fight-words__01-turn");
        // More than the line has room for: whole words, then how many more there are.
        let long = ["Held by the roots", "Blinded by ash", "Marked by the wolf"];
        for words in long {
            give(shell, &wolf, words);
        }
        let head = shell.target_starting(&*format!("Conditions of {wolf}: Concentrating"));
        assert!(long.iter().all(|words| head.contains(words)), "{head}");
        let head = shell.expect_unclipped(&*head);
        word(shell, head, "\u{a0}·\u{a0}+");

        // The act of the last step stays whole, and the name gives way.
        select(shell, "Kestrel Dunmoor");
        on_run(shell, |run| run.edit_amount("4".into()));
        on_run(shell, |run| run.use_amount(None));
        let undo = shell.expect_unclipped("id:run-undo");
        assert!(!undo.intersects(&shell.expect_unclipped("id:run-turn-reminders")));
        assert_eq!(shell.expect_unclipped("id:run-redo"), redo, "Redo stays");
        word(shell, undo, "Undo: 4 damage");

        // An answer to an open save has its question, and a result stands on the line of its row.
        select(shell, "Ember Cultist 1");
        on_run(shell, |run| {
            run.arm_by_number(2);
            for name in ["Sable Harrowgate", "Oren Thistlewick"] {
                run.row_click(index_in(run, name), None);
            }
        });
        let row = shell.expect_unclipped("Name of Sable Harrowgate");
        let asks = shell.shows_text("Save?");
        shell.capture_step("fight-words__02-save");
        for _ in 0..2 {
            shell.press("f");
        }
        shell.click("Roll damage");
        let result = shell.target_starting("Sable Harrowgate · Failed · ");
        let result = shell.expect_unclipped(&*result);
        let off = f32::from(result.center().y - row.center().y).abs();
        shell.capture_step("fight-words__03-result");
        let after = shell.expect_unclipped("Name of Sable Harrowgate");
        assert_eq!(
            row.right(),
            after.right(),
            "the last ruling moved the columns"
        );

        // The target bounds alone cannot tell us if the text inside them was cut.
        let rolled = amount(shell);
        let half = index(shell, "Oren Thistlewick");
        on_run(shell, |run| {
            run.edit_amount("24".into());
            run.toggle_half(half);
        });
        let shares = [("Sable Harrowgate", "24"), ("Oren Thistlewick", "12")];
        let shown = shares.map(|(who, amount)| {
            let target = shell.target_starting(&format!("{who} · Failed · {amount} damage"));
            let at = shell.expect_unclipped(&*target);
            let words = shell.drawn_in(at);
            assert!(
                words.contains(amount) && !words.contains('…'),
                "{who}: {words}"
            );
            words
        });
        let roster = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
        shell.capture_step("fight-words__03b-unequal-shares");
        on_run(shell, |run| {
            run.toggle_half(half);
            run.edit_amount(rolled);
        });
        shell.press("enter escape");

        let enemies = shell.read_run(|run| {
            let rows = run.rows().iter().enumerate();
            let rows = rows.filter(|(_, p)| p.side == "enemies");
            Vec::from_iter(rows.map(|(row, p)| (row, p.hp().unwrap())))
        });
        let down = "All enemies are at 0 HP.";
        assert!(!shell.has_target(down));
        let hits = enemies
            .into_iter()
            .map(|(row, hp)| Command::Damage(row, hp));
        play(shell, Command::Several(hits.collect()));
        whole(shell, &[down, "End fight…"]);
        shell.capture_step("fight-words__04-enemies-down");
        shell.click("End fight…");
        assert!(shell.read_run(Run::ending));
        shell.press("escape");
        on_run(shell, Run::undo);
        assert!(!shell.has_target(down), "Undo ends the line");

        // The DM waits for the number of a roll, so it always shows. The words of the reminder have
        // the room beside it, and the next roll moves nothing.
        let line = |shell: &mut Shell| {
            ["id:run-undo", "id:run-redo", "id:run-turn-reminders"]
                .map(|id| shell.expect_unclipped(id))
        };
        let before = line(shell);
        rolls_of(shell, 12, 1..2, "Kestrel Dunmoor", false);
        let after = line(shell);
        assert_eq!(after[..2], before[..2], "Undo and Redo stay");
        let roll = shell.expect_unclipped("Show recent D&D Beyond rolls");
        let desktop = shell.size().width >= px(1920.0);
        let reminder = shell.read_run(|run| run.turn_reminders().unwrap().whole);
        word(shell, after[2], if desktop { &reminder } else { &count });
        if narrow {
            shell.expect_unclipped("label:12");
        } else {
            word(shell, roll, "12   Kes");
        }
        shell.capture_step("fight-words__05-roll");
        rolls_of(shell, 104, 2..3, "Bo", true);
        assert_eq!(line(shell), after, "the next roll moves nothing");
        // A total of three digits is whole, also beside a count of two digits.
        let total = |shell: &mut Shell, beside: &str| {
            let place = shell.expect_unclipped("Private roll. Show recent D&D Beyond rolls");
            let words = shell.drawn_words().into_iter();
            let mut words = words.filter(|(_, at)| place.contains(&at.center()));
            assert!(
                words.any(|(words, _)| words.contains("104")),
                "the total beside {beside}"
            );
        };
        total(shell, "one reminder");
        for at in 1..=10 {
            give(shell, &wolf, &format!("Mark {at} on its turn"));
        }
        assert_eq!(shell.read_run(|run| run.turn_reminders().unwrap().more), 10);
        total(shell, "eleven");
        shell.capture_step("fight-words__06-high-roll");

        // The menu separates an unfinished entry from the ready hit even at minimum width.
        select(shell, HERO);
        let before = shell.expect_unclipped(HERO);
        on_run(shell, |run| {
            for words in ["5-", "7"] {
                run.edit_amount(words.into());
                run.leave_amount();
            }
        });
        shell.settle();
        assert_eq!(
            shell.expect_unclipped(HERO),
            before,
            "an amount warning moves no row"
        );
        shell.expect_words(&format!("{HERO} · Check “5-”. 7 damage ready."));
        shell.right_click(HERO);
        for choice in ["Apply 7 damage", "Correct “5-”", "Drop “5-”…"] {
            shell.expect_unclipped(Query::menu(choice));
        }
        shell.capture_step("fight-words__10-check-amount");
        (asks, off, shown[1].contains("damage (half)"), roster)
    });
    for (size, (asks, off, ..)) in [("compact", &views.compact), ("desktop", &views.desktop)] {
        assert!(asks, "{size}: the save asks");
        assert!(*off <= 1.5, "{size}: the result is {off} px off its line");
    }
    assert!(views.minimum.3.height < views.narrow.3.height);
    assert!(views.compact.3.width < views.desktop.3.width);
    assert!(views.desktop.3.height < views.tall.3.height);
    assert!(!views.minimum.2 && views.desktop.2 && views.full_4k.2);
}

/// Silence still saves audio. The advice works without leaving the fight or stopping the recorder.
#[test]
fn recording_silence_during_play() {
    use crate::gui::pages::sessions::tests::{new_session_on_page, set_note};
    use crate::recording::Health;
    let views = layouts("recording-silence", Seed::Campaign, |shell| {
        new_session_on_page(shell, "Night watch");
        set_note(shell, &"Wait until dark.\n\n".repeat(100));
        open_saved(shell, RUN);
        shell.click_through(&["Session", "Record"]);
        shell.capture_layout("recording-consent");
        shell.click("Start recording");
        let recording = |shell: &mut Shell| {
            shell.read_app(|app| {
                app.sessions
                    .live
                    .as_ref()
                    .map(|live| live.recorder.path().to_owned())
            })
        };
        let wav = recording(shell).expect("a live recording");
        shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Silent));
        shell.update_and_notify(|root| root.app.processing.simulate_no_recorder());
        shell.expect_no_target("id:session-check-input", "the input cannot be changed");
        shell.expect_unclipped("Stop recording");
        shell.update_and_notify(|root| {
            root.app.processing.simulate_recorder_plugged_in();
            root.app.processing.look_again();
        });
        assert!(shell.poll_until(200, |shell| {
            shell.read_app(|app| app.processing.ready_recorder().is_ok())
        }));
        let advice = |shell: &mut Shell| {
            shell.settle();
            let notices = shell
                .visible_words()
                .filter(|words| words.contains("Check mute"))
                .count();
            assert_eq!(notices, 2, "show the next step here and in the rail");
            shell.expect_unclipped("id:rail-recording");
        };
        advice(shell);
        shell.expect_unclipped("Stop recording");
        shell.expect_unclipped("Change input");
        shell.capture_layout("recording-silent-session");
        let note = shell.expect_unclipped("Note text").size;
        shell.click("id:run-strip-back");
        advice(shell);
        shell.expect_unclipped("Next turn");
        shell.capture_layout("recording-silent-fight");
        let roster = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
        shell.click_through(&["id:rail-recording", "Change input"]);
        shell.expect_contains("Stop recording to check");
        shell.capture_layout("recording-silent-input");
        shell.click("Check input");
        assert!(shell.read_app(|app| app.processing.sound_status().is_none()));
        shell.click("Session");
        shell.update_and_notify(|root| root.app.sessions.simulate_recorder_health(Health::Hearing));
        shell.expect_words("Hearing sound");
        assert!(!shell.has_text(|text| text.contains("Check mute")));
        assert_eq!(recording(shell), Some(wav), "the recording did not restart");
        shell.click("Stop recording");
        assert!(recording(shell).is_none());
        (note, roster)
    });
    for size in [views.map(|v| v.0), views.map(|v| v.1)] {
        assert!(size.minimum.height < size.narrow.height);
        assert!(
            size.compact.height < size.desktop.height && size.desktop.height < size.tall.height
        );
    }
    assert!(views.narrow.1.width < views.desktop.1.width);
}

/// One fight through its phases at each window size: more room shows more rows and more words.
#[test]
fn fight_layouts() {
    let views = layouts("fight-phases", Seed::Groups, |shell| {
        let roster = |shell: &mut Shell| shell.read(|root| root.pages.run.roster_scroll.bounds());
        start(shell, SHRINE);
        whole(
            shell,
            &[
                "Fight menu",
                "Add to fight",
                "Roll NPC initiative",
                "Start round 1",
            ],
        );
        let tools = |shell: &mut Shell| {
            ["Add to fight", "Fight menu"].map(|name| shell.expect_unclipped(name).top())
        };
        let at_rest = tools(shell);
        let drawn = shell.drawn_words();
        let title = ["Shrine of Cinders", "Setup: Shrine of Cinders"];
        assert!(
            drawn.iter().any(|(words, _)| title.contains(&&**words)),
            "{drawn:?}"
        );
        // A name never runs under the controls of its row.
        for name in [1, 2].map(|n| format!("Ember Cultist {n}")) {
            let words = shell.expect_unclipped(&format!("Name of {name}"));
            let next = shell.expect_unclipped(&format!("Add one more {name}"));
            assert!(words.right() <= next.left(), "{words:?} runs into {next:?}");
        }
        shell.click(&format!("Initiative for {PLAYER}"));
        shell.type_text("x");
        let field = shell.expect_unclipped(&format!("Initiative for {PLAYER}"));
        let wrong = shell.expect_unclipped(&format!("{PLAYER}: Enter a whole number."));
        let beside = (wrong.left() - field.left()).abs();
        assert!(
            wrong.top() >= field.bottom() && beside <= px(2.0),
            "{wrong:?} is not under {field:?}"
        );
        assert!(!shell.shows_text("No initiative"));
        shell.capture_step("fight-phases__01-setup");
        shell.press("backspace");
        open_saved(shell, RUN);
        // The tools keep their height in each phase. In a small list the phase has one more line.
        let list = roster(shell).size.width - theme::XS;
        let more = match list < px(theme::RUN_REGULAR.max_width) {
            true => px(Type::Small.line()),
            false => px(0.0),
        };
        let down = at_rest[0] - tools(shell)[0];
        assert!(px(0.0) <= down && down <= more, "{down:?} over {more:?}");
        shell.click("Add to fight");
        shell.press("escape");
        shell.type_in("Find a creature or a group", "Goblin Wave");
        shell.press("enter");
        shell.capture_step("fight-phases__02-add");
        whole(shell, &["Initiative total for Goblin Wave"]);
        let preview = shell.target_starting("Enemies · 3 members · Adds 150 XP · Fight after:");
        shell.expect_unclipped(&preview);
        shell.expect_contains("Adds 150 XP · Fight after:");
        shell.click_through(&["Close Add to fight", HERO, "Edit"]);
        shell.capture_step("fight-phases__03-correct");
        shell.click("Close Edit");

        // An attack is rolled, applied and passed: the verdict is whole and moves nothing.
        on_run(shell, |run| {
            let other = index_in(run, OTHER);
            run.fixture_state().participants[other].armor_class = Some(15);
        });
        shell.click(WOLF);
        shell.press("ctrl-1");
        // Each number stands under the name of its own creature: the target has the band, and the
        // name of the one that acts comes over its card.
        let card = |shell: &mut Shell, start: &str| {
            let name = shell.target_starting(start);
            shell.expect_unclipped(&*name)
        };
        let still = ["Stop attack", OTHER].map(|name| shell.expect_unclipped(name));
        let own = card(shell, "AC 13");
        dice(shell, &[20, 4, 4, 4, 4, 6, 6]);
        shell.click(OTHER);
        assert_eq!(
            still,
            ["Stop attack", OTHER].map(|name| shell.expect_unclipped(name))
        );
        let verdict = "Hit · Natural 20 · 30 damage";
        whole(shell, &[verdict, "Make it a miss"]);
        let target = shell.expect_unclipped("AC 15 · Bite by Cinder Wolf 1");
        assert!(target.bottom() <= shell.expect_unclipped("Amount").top());
        let actor = card(shell, "Cinder Wolf 1 · AC 13");
        assert_eq!(actor.top(), own.top(), "a target moves no card");
        assert!(still[0].bottom() <= actor.top());
        // The verdict has the whole line, and the acts on it stand in one row under it.
        let words = shell.expect_unclipped(verdict);
        let miss = shell.expect_unclipped("Make it a miss");
        assert!(still[0].top() >= words.bottom() && still[0].center().y == miss.center().y);
        enter_is_on(shell, "Damage");
        shell.capture_step("fight-phases__09-attack");
        shell.press("m");
        enter_is_on(shell, "Go on");
        shell.press("i enter");
        let trace = shell.read_run(|run| run.hp_change(index_in(run, OTHER)));
        assert!(trace.is_some_and(|change| change < 0));
        let again = format!("Bite again against {OTHER}");
        whole(
            shell,
            &[
                &format!("{again}. Normal roll"),
                "AC 15 · Bite by Cinder Wolf 1",
            ],
        );
        assert!(shell.drawn_words().iter().any(|(text, _)| text == &again));
        let button = shell.expect_unclipped("id:run-again");
        let key = shell.expect_text(Query::under("run-again", "Alt+Enter"));
        assert_eq!(key.intersect(&button), key);
        let outline = button.dilate(theme::HAIRLINE_WIDTH);
        let method = shell.expect_text(Query::under("run-repeat", "Normal roll"));
        assert!(method.top() >= outline.bottom());
        assert!(method.bottom() <= actor.top());
        assert_eq!(method.left(), outline.left());
        assert!(method.right() <= outline.right());
        shell.capture_step("fight-phases__10-attack-applied");
        // Eight rows leave room for large type, and there a state that comes moves no name.
        let few = name_of(shell, HERO);
        let quiet = "Oren Thistlewick";
        let still = name_of(shell, quiet);
        give(shell, quiet, "Prone");
        let moved = still.top() - name_of(shell, quiet).top();
        on_run(shell, Run::undo);
        let words = "Holds the bridge until the dawn bell";
        let row = index(shell, quiet);
        play(shell, Command::Note(row, words.into()));
        let mut texts = shell.texts().into_iter();
        assert!(
            texts.any(|(text, _)| text.contains(words)),
            "a note with room is whole"
        );
        shell.capture_step("fight-phases__10c-whole-note");
        on_run(shell, Run::undo);
        shell.press("ctrl-1");
        let next = shell.read_run(|run| (run.enter_does(), index_in(run, OTHER)));
        assert_eq!(next.0, Some(Enter::Target(next.1)), "at the same target");
        enter_is_on(shell, "Attack");
        // The first press puts the action down, and the next one takes the attack back.
        shell.press("ctrl-z ctrl-z");
        whole(shell, &[verdict]);
        shell.press("m enter escape");
        // The largest change of HP stands whole beside the menu of its row. In the panel the name
        // comes before it.
        let large = "Adult Black Dragon";
        let was = shell.read_run(|run| run.rows()[index_in(run, OTHER)].clone());
        let row = index(shell, OTHER);
        on_run(shell, |run| {
            let row = &mut run.fixture_state().participants[row];
            (row.name, row.hp_by) = (large.into(), was.hp_by);
            row.set_health(Some(195), Some(195)).unwrap();
        });
        shell.click(large);
        play(shell, Command::Damage(row, 182));
        let trace = format!("\u{2212}182 HP for {large}");
        let trace = shell.expect_unclipped(Query::under("run-roster", &trace));
        let menu = shell.expect_unclipped(&*format!("id:run-row-more-{}", was.key));
        assert!(!trace.intersects(&menu), "{menu:?} covers {trace:?}");
        let title = shell.expect_unclipped(&*format!("Selected: {large}"));
        let need = shell.update(|_, window, _| measure::width(window, Type::Title, large));
        assert!(
            title.size.width >= need - px(1.0),
            "{title:?} cuts the name"
        );
        shell.capture_step("fight-phases__10b-large-change");
        on_run(shell, |run| {
            run.undo();
            run.fixture_state().participants[row] = was;
        });

        // The card opens at the actions, and later at the place where the DM left it.
        shell.click(CASTER);
        let first = shell.target_starting("Scorching Sickle");
        assert!(shell.expect_unclipped(&*first).top() > card(shell, "AC 12").bottom());
        let id =
            shell.read_run(|run| super::panel::body_id(run, run.page.panel, run.page.selected));
        let scroll = shell.read(|root| root.pages.run.panel_scroll(&id));
        scroll.set_offset(gpui::Point::default());
        shell.click_through(&[WOLF, CASTER]);
        assert_eq!(scroll.offset().y, px(0.0));
        // Arming, rolling and a half move nothing.
        let still = card(shell, "AC 12");
        let init = shell.expect_unclipped("Init +1");
        shell.press("ctrl-2");
        dice(shell, &[9, 10, 3, 4]);
        shell.click_through(&[WOLF, OTHER]);
        whole(
            shell,
            &["Selected: 2 targets", "Ember Burst by Ember Cultist"],
        );
        let controls = ["Stop action", "Apply", "Heal", "Give temporary HP"];
        let before = controls.map(|name| shell.expect_unclipped(name));
        // The next act stays in the line of Amount while the Log hides the action's controls.
        on_run(shell, |run| run.page.show(Panel::Log));
        enter_is_on(shell, "Roll damage");
        let line = ["Amount", "Heal", "Give temporary HP"];
        let line = line.map(|name| shell.expect_unclipped(name).center().y);
        assert!(line[0] == line[1] && line[1] == line[2], "{line:?}");
        on_run(shell, |run| run.page.show(Panel::Reference));
        enter_is_on(shell, "Roll damage");
        shell.click("Roll damage");
        assert_eq!(controls.map(|name| shell.expect_unclipped(name)), before);
        enter_is_on(shell, "Apply");
        assert_eq!(card(shell, "Ember Cultist · AC 12").top(), still.top());
        assert_eq!(shell.expect_unclipped("Init +1"), init);
        whole(
            shell,
            &[
                "Reroll damage",
                "Half damage for Cinder Wolf 2",
                &ember_result(WOLF, "Failed · 7 damage"),
                &ember_result(OTHER, "Saved · 3 damage (half)"),
            ],
        );
        shell.capture_step("fight-phases__04-save");
        let log = shell.shows_text("Recent log");
        shell.click("Stop action");
        // Two more numbers wait: one with no target and one with an open save.
        shell.press("ctrl-2 9");
        shell.click("Stop action");
        shell.press("ctrl-2");
        shell.click("Sable Harrowgate");
        shell.expect_words("1 target. Click more. Sable Harrowgate: F failed, H saved.");
        shell.capture_step("fight-phases__04a-save-keys");
        shell.click("Stop action");
        shell.press("ctrl-2");
        shell.click(HERO);
        shell.press("6");
        shell.click("Stop action");
        let decide = format!("Decide 6 damage to {HERO}");
        shell.click(HERO);
        whole(shell, &["Put 9 damage in Amount", &decide]);
        let before = shell.read_run(Run::unapplied_note);
        let review = "Drop all 4 amounts…";
        let actions = ["Apply", "Put 9 damage in Amount", review];
        // The probe measures inside the frames. Count the space between their outer edges.
        let [apply, put, drop] =
            actions.map(|name| shell.expect_unclipped(name).dilate(theme::HAIRLINE_WIDTH));
        assert_eq!([apply.top(), put.top()], [drop.top(); 2]);
        assert_eq!(drop.left() - put.right(), theme::L);
        let health = |shell: &mut Shell| [WOLF, OTHER, HERO].map(|name| hp(shell, name));
        let [first, second, hero] = health(shell);
        shell.click("Apply");
        assert_eq!(health(shell), [first, second, hero]);
        assert_eq!(shell.read_run(Run::unapplied_note), before);
        shell.expect_contains("Apply waits for all saves.");
        shell.expect_contains(&format!(
            "Ready on their rows: 7 damage for {WOLF} and 3 damage for {OTHER}."
        ));
        let save = format!("Review {HERO}’s save");
        whole(shell, &[&save, review]);
        shell.capture_step("fight-phases__04e-apply-waits");
        shell.click(&save);
        shell.expect_words("Save needed for 6 damage · Ember Cultist, Ember Burst");
        shell.expect_unclipped(Query::menu("Full: apply 6 damage"));
        shell.expect_words(&format!("For {HERO}"));
        shell.press("escape");
        assert_eq!(health(shell), [first, second, hero]);
        shell.click(&format!("Apply 7 damage to {WOLF}"));
        shell.click(&format!("Apply 3 damage to {OTHER}"));
        assert_eq!(health(shell), [first - 7, second - 3, hero]);
        shell.expect_contains(&format!(
            "9 damage with no target and 6 damage for {HERO} (save needed)"
        ));
        shell.press("ctrl-z ctrl-z");
        assert_eq!(health(shell), [first, second, hero]);
        assert_eq!(shell.read_run(Run::unapplied_note), before);
        // Even with all four amounts in the footer, all eight rows fit.
        let names = shell.read_run(|run| Vec::from_iter(run.rows().iter().map(|p| p.name.clone())));
        assert_eq!(names.len(), 8);
        for name in names {
            shell.expect_unclipped(Query::under("run-roster", &name));
        }
        shell.click(review);
        shell.expect_focus("Cancel");
        shell.expect_unclipped("Drop 4 amounts");
        for line in [
            "9 damage with no target".to_owned(),
            format!("6 damage for {HERO} (save needed) · Ember Cultist, Ember Burst"),
            format!("7 damage for {WOLF}"),
            format!("3 damage for {OTHER}"),
        ] {
            shell.expect_words(&line);
        }
        shell.capture_step("fight-phases__04b-review-amounts");
        shell.press("enter");
        assert_eq!(
            shell.read_run(Run::unapplied_note),
            before,
            "Cancel is first"
        );
        shell.click(&decide);
        shell.expect_unclipped(Query::menu("Drop 6 damage…"));
        shell.expect_words(&format!("For {HERO}"));
        shell.capture_step("fight-phases__04d-save-menu");
        shell.click(Query::menu("Drop 6 damage…"));
        shell.expect_focus("Cancel");
        shell.expect_unclipped("Drop amount");
        shell.expect_words(&format!(
            "6 damage for {HERO} (save needed) · Ember Cultist, Ember Burst"
        ));
        shell.capture_step("fight-phases__04c-review-save");
        shell.press("escape");
        assert_eq!(shell.read_run(Run::unapplied_note), before);

        // Conditions: a long effect keeps its own row and moves no row.
        let place = shell.expect_unclipped(OTHER);
        let long = "Wreathed in the cinders of the old shrine, so every light burns low";
        give(shell, WOLF, long);
        assert_eq!(shell.expect_unclipped(OTHER), place);
        shell.click_through(&[WOLF, "id:run-dock-conditions"]);
        shell.scroll_into_view("Remove");
        let id =
            shell.read_run(|run| super::panel::body_id(run, run.page.panel, run.page.selected));
        let panel = shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size);
        // The number that waits leaves room for the states after it.
        let more = format!("Read all conditions for {WOLF}");
        let last = if shell.has_target(&more) { &more } else { long };
        whole(shell, &[last]);
        shell.capture_step("fight-phases__05-conditions");
        shell.press("escape");

        // Beside Lookup the target, the amount and the actions stay in reach.
        shell.click(CASTER);
        shell.press("ctrl-k");
        shell.expect_index();
        dice(shell, &[15, 3]);
        on_run(shell, |run| {
            run.arm_by_number(3);
            run.row_click(index_in(run, OTHER), None);
        });
        whole(
            shell,
            &[
                "Selected: Cinder Wolf 2",
                "Amount",
                "Stop attack",
                "Hit · 18 vs AC 15 · 5 damage",
                "Make it a miss",
                OTHER,
            ],
        );
        enter_is_on(shell, "Damage");
        shell.expect_focus("Amount");
        let shortcut = |shell: &mut Shell, button: &str, key: &str| {
            let area = shell.expect_unclipped(button);
            let mut texts = shell.texts().into_iter();
            assert!(
                texts.any(|(text, at)| text == key && area.contains(&at.center())),
                "missing {key} on {button}"
            );
        };
        shortcut(shell, "Make it a miss", "M");
        if shell.size().width >= px(1920.0) {
            shortcut(shell, "Conditions for this participant", "C");
            shortcut(shell, "Effect: words for this row", "E");
        }
        shell.capture_step("fight-phases__06-beside-lookup");
        shell.press("m");
        shortcut(shell, "Make it a hit", "I");
        enter_is_on(shell, "Go on");
        // After the attack the actions still say whose they are.
        on_run(shell, Run::enter);
        shortcut(shell, "id:run-again", "Alt+Enter");
        if shell.shows_text("Ember Cultist:") {
            let actor = shell.expect_text(Query::from("Ember Cultist:"));
            let action = shell.target_starting("Scorching Sickle");
            assert!(actor.right() <= shell.expect_unclipped(&*action).left());
            // The narrowest head has one action, and the others in their menu.
            if shell.size().width <= px(960.0) {
                shell.click("id:run-compact-more");
                let item = shell.target_starting(Query::menu("Ember Burst"));
                shell.expect_unclipped(Query::menu(&item));
                shell.press("escape");
            }
        } else {
            // A wide window keeps the panel, with the name over the card.
            card(shell, "Ember Cultist · AC 12");
        }
        on_run(shell, |run| {
            run.arm_by_number(2);
            run.row_click(index_in(run, OTHER), None);
        });
        enter_is_on(shell, "Roll damage");
        let lookup = roster(shell).size;
        shell.click("Stop action");
        shell.press("ctrl-shift-d");
        shell.expect_unclipped("Roll dice");
        shell.press("escape");
        shell.click("Conditions for this participant");
        shell.expect_unclipped("Blinded");
        if shell.lookup_open() {
            shell.press("ctrl-k escape escape");
        }

        // A hero who is down keeps the place and the colours. A dead monster goes to the end when
        // its turn is over.
        enter(shell, HERO, "=0");
        let down = index(shell, HERO);
        play(shell, Command::DeathSaves(down, 1, 2));
        enter(shell, OTHER, "99");
        assert_eq!(turn(shell).as_deref(), Some(OTHER));
        // With nobody else who acts, it keeps the heading, and the reason stands where `Next` was.
        let others = on_run(shell, |run| {
            let order = run.state().order.clone();
            let others = order.into_iter().filter(|row| Some(*row) != run.current());
            let others = Vec::from_iter(others);
            for row in &others {
                run.run_command(Command::Presence(*row, false));
            }
            others.len()
        });
        whole(shell, &[NOBODY_ACTS]);
        shell.capture_step("fight-phases__11a-nobody-acts");
        on_run(shell, |run| (0..others).for_each(|_| run.undo()));
        shell.press("ctrl-enter");
        let last = shell.read_run(|run| run.state().listed().pop());
        assert_eq!(last, Some(index(shell, OTHER)));
        select(shell, OTHER);
        whole(shell, &["Name of Cinder Wolf 2"]);
        shell.capture_step("fight-phases__11-dead");
        // The row of the hero counts the death saves, also beside a number that waits.
        select(shell, HERO);
        let counts = [(icons::CLOSE, "2 failed"), (icons::OK, "1 saved")];
        let counts = counts.map(|(mark, words)| {
            let long = format!("{mark} {words}");
            let short = long.rsplit_once(' ').unwrap().0.to_owned();
            let shown = if shell.has_target(&long) { long } else { short };
            shell.expect_unclipped(&shown)
        });
        assert!(counts[0].right() <= counts[1].left());
        whole(
            shell,
            &["Saved 1 of 3", "Failed 3 of 3", "Roll a death save"],
        );
        shell.capture_step("fight-phases__11b-death-saves");
        select(shell, OTHER);
        shell.right_click(OTHER);
        whole(shell, &["Keep its turns", "Remove from fight"]);
        shell.capture_step("fight-phases__12-dead-menu");
        shell.press("escape");

        // One creature joins by hand.
        shell.press("ctrl-g");
        shell.type_text("Ghost of the Mill");
        shell.click("Make up “Ghost of the Mill”");
        shell.type_text("22");
        shell.type_in("New creature AC", "14");
        shell.type_in("New creature initiative total", "9");
        shell.press("enter");
        shell.capture_step("fight-phases__13-joined");
        shell.click("Close Add to fight");

        // A name with no state has the place of a name with one.
        let [quiet, busy] = ["Ghost of the Mill", WOLF].map(|who| {
            let name = shell.expect_unclipped(&format!("Name of {who}"));
            name.center().y - shell.expect_unclipped(who).top()
        });
        assert!((quiet - busy).abs() <= px(0.5), "{quiet:?} and {busy:?}");

        // Sixteen rows, some with many states, under a sync notice.
        let undo = shell.expect_unclipped("id:run-undo");
        on_run(shell, |run| {
            run.keep_party_synced();
            let model = run.rows()[index_in(run, WOLF)].clone();
            for at in 3..10 {
                let mut copy = model.clone();
                (copy.key, copy.name) = (format!("wolf-{at}"), format!("Cinder Wolf {at}"));
                copy.set_hp(copy.max_hp);
                copy.conditions.clear();
                let state = run.fixture_state();
                state.order.push(state.participants.len());
                state.participants.push(copy);
            }
        });
        for name in ["Cinder Wolf 3", "Cinder Wolf 9"] {
            let row = index(shell, name);
            play(shell, Command::Note(row, "Carries the brass key".into()));
        }
        for (name, states) in [
            ("Cinder Wolf 3", &[long][..]),
            ("Cinder Wolf 4", &["Prone", "Exhaustion (3)"]),
            ("Cinder Wolf 5", &["Exhaustion 3"]),
            ("Cinder Wolf 6", &["Hunter’s Mark 1 round"]),
            ("Cinder Wolf 7", &["Poisoned"]),
            ("Cinder Wolf 8", &["Restrained", "Poisoned"]),
            ("Cinder Wolf 9", &[long, "Prone"]),
        ] {
            for state in states {
                give(shell, name, state);
            }
        }
        for name in ["Cinder Wolf 5", "Cinder Wolf 6"] {
            let row = index(shell, name);
            play(shell, Command::Concentrate(row, "Hold Person".into()));
        }
        let shown_undo = |shell: &mut Shell| {
            let here = shell.expect_unclipped("id:run-undo");
            assert_eq!(here, undo, "the same target after each step");
            shell
                .drawn_words()
                .into_iter()
                .filter(|(_, at)| here.contains(&at.center()))
                .map(|(words, _)| words)
                .collect::<Vec<_>>()
        };
        let mut damage = Vec::new();
        for (name, amount) in [("Cinder Wolf 7", 12), ("Cinder Wolf 6", 4), (CASTER, 13)] {
            let row = index(shell, name);
            play(shell, Command::Damage(row, amount));
            if name == "Cinder Wolf 6" {
                damage = shown_undo(shell);
            }
        }
        select(shell, "Cinder Wolf 4");
        // The same sixteen rows show both states. More width or a second line restores full names.
        let minimum = shell.size().width == px(960.0) && shell.size().height == px(640.0);
        let drawn = shell.drawn_words();
        for (name, first, second) in [
            ("Cinder Wolf 4", "Prone", "(3)"),
            ("Cinder Wolf 5", "Conc", "3"),
            (
                "Cinder Wolf 8",
                if minimum { "Rstr." } else { "Restrained" },
                "Poisoned",
            ),
        ] {
            let row = shell.expect_unclipped(name);
            let own = drawn.iter().filter(|(_, at)| row.contains(&at.center()));
            let words: Vec<_> = own.map(|(words, _)| words.trim()).collect();
            assert!(
                words.contains(&name) && words.contains(&"/22"),
                "{name}: {words:?}"
            );
            assert!(
                words.iter().any(|word| word.contains(first)),
                "{name}: {words:?}"
            );
            if second == "Poisoned" {
                assert!(words.contains(&second), "{name}: {words:?}");
            } else if minimum {
                assert!(words.contains(&"Exh 3"), "{name}: {words:?}");
            } else {
                assert!(
                    words.contains(&"Exhaustion") && words.contains(&second),
                    "{name}: {words:?}"
                );
            }
        }
        if shell.size().width > px(960.0) {
            let why = "a level with no brackets has the rule and one number";
            shell.expect_bounds("Rule: Exhaustion 3", why);
        }
        let still = shell.expect_unclipped("id:run-undo");
        assert_eq!(still, undo, "no notice and no step moves Undo");
        shell.expect_hp_on_one_line("/62");
        // Blue names the creature that has the turn, not the one that the DM chose.
        let picture = shell.screenshot();
        let turn = shell.read_run(|run| run.rows()[run.current().unwrap()].shown_name());
        assert_ne!(turn, "Cinder Wolf 4");
        for (name, blue) in [(&*turn, true), ("Cinder Wolf 4", false)] {
            let at = shell.expect_unclipped(&*format!("Name of {name}"));
            let turn = theme::colors().turn.current;
            assert_eq!(shell.paints(&picture, at, turn), blue, "{name}");
        }
        let chosen = shell.expect_unclipped("Selected: Cinder Wolf 4");
        assert!(!shell.paints(&picture, chosen, theme::colors().accent));
        // The chosen row keeps its face beside its menu, and no mark stands without its word.
        let list = roster(shell);
        let chosen = ["Side mark of", "Name of", "More actions for"];
        let chosen = chosen.map(|part| shell.expect_unclipped(&*format!("{part} Cinder Wolf 4")));
        assert!(chosen[0].right() <= chosen[1].left() && chosen[1].right() <= chosen[2].left());
        let marks = [icons::BLOODIED, icons::CONCENTRATING, icons::ZERO_HP];
        let words = shell.texts().into_iter();
        let words = words.filter(|(_, at)| list.contains(&at.center()));
        let mut words = Vec::from_iter(words.map(|(words, _)| words.trim().to_owned()));
        words.retain(|words| marks.iter().any(|mark| words.starts_with(mark)));
        let alone = words.iter().any(|words| marks.contains(&words.as_str()));
        assert!(
            !words.is_empty() && !alone,
            "a mark without its word: {words:?}"
        );
        // Two rows of header: the turn and who is next, then Undo and the fight's menu.
        let next = shell
            .text_bounds(|words| words.starts_with("Next: "))
            .unwrap();
        let title = shell.target_starting("Turn heading: ");
        let title = shell.expect_unclipped(&*title);
        let menu = shell.expect_unclipped("Fight menu");
        assert!(
            still.bottom() - title.top() <= px(92.0) && menu.center().y == still.center().y,
            "{title:?} {still:?} {menu:?}"
        );
        let beside = next.left() >= title.right();
        if beside {
            let words = [&title, &next].map(|at| at.center());
            shell.update(|root, window, _| {
                let run = root.app.encounters.run().unwrap();
                let turn = format!("{}’s turn", run.rows()[run.current().unwrap()].shown_name());
                let wide =
                    |ty, size: f32, words: &str| measure::width_at(window, ty, px(size), words);
                let (scale, small) = (theme::RUN_REGULAR, theme::RUN_COMPACT.name);
                let sizes = [theme::RUN_LARGE.hp, scale.hp, scale.name].into_iter();
                let mut sizes = sizes.filter(|size| {
                    (wide(Type::Title, *size, &turn) - title.size.width).abs() <= px(1.0)
                });
                let size = sizes.next().expect("the turn has one of its sizes");
                let line = run.next_words().unwrap();
                assert!(
                    next.size.width >= wide(Type::Name, small, &line) - px(1.0),
                    "who is next keeps its size: {next:?}"
                );
                let base = |ty: Type, size: f32| measure::baseline_at(window, ty, px(size));
                let turn = words[0].y + base(Type::Title, size);
                let next = words[1].y + base(Type::Name, small);
                assert!(
                    (turn - next).abs() <= px(1.0),
                    "one baseline: {turn:?} {next:?}"
                );
            });
        }
        let due = shell.text_bounds(|words| words.ends_with("DC 10"));
        assert!(
            due.is_some_and(|at| list.contains(&at.center())),
            "a due save shows"
        );
        shell.capture_step("fight-phases__14-crowded");
        let down = shell.expect_unclipped(HERO);
        let failed = format!("{} 2", icons::CLOSE);
        let text = shell.drawn_in(down);
        assert!(
            text.contains(&failed),
            "the failed death saves must stay visible: {text}"
        );
        let many = (shell.size().width == px(1920.0)).then(|| name_of(shell, HERO).size.height);
        let at = shell.expect_unclipped("Name of Cinder Wolf 7").center();
        shell.hint_at(at, "Cinder Wolf 7");
        shell.capture_step("fight-phases__15-hint");
        // The menu of a row under the pointer covers no link of it.
        let row = index(shell, OTHER);
        let menu = shell.read_run(|run| format!("id:run-row-more-{}", run.rows()[row].key));
        let link = shell.target_starting("Apply 3 damage to");
        // It is in the last row.
        let end = ScrollDelta::Pixels(point(px(0.0), px(-900.0)));
        shell.scroll(list.center(), end, Modifiers::default());
        let link = shell.expect_unclipped(&*link);
        shell.hint_at(link.center(), "");
        let menu = shell.expect_unclipped(&*menu);
        assert!(!menu.intersects(&link), "{menu:?} covers {link:?}");
        shell.capture_step("fight-phases__16-row-under-pointer");
        // A due save shows on a target too, before the result of its roll.
        shell.click(CASTER);
        shell.press("ctrl-2");
        dice(shell, &[14]);
        shell.click("Cinder Wolf 6");
        let row = index(shell, "Cinder Wolf 6");
        let rolled = shell.read_run(|run| (run.is_target(row), run.save_outcome(row)));
        assert_eq!(rolled, (true, Some("Saved (16)".into())));
        let due = shell.target_starting("Roll the concentration save of Cinder Wolf 6");
        shell.expect_unclipped(&*due);
        if shell.size().width >= px(1920.0) {
            shell.expect_words("DEX saved (16)");
            shell.expect_unclipped(&ember_result("Cinder Wolf 6", "DEX saved (16)"));
        } else if shell.size().width == px(960.0) && shell.size().height == px(1080.0) {
            // Naming the ability must not displace the button for changing the ruling.
            let result = if shell.shows_text("DEX saved (16)") {
                "DEX saved (16)"
            } else {
                "Saved (16)"
            };
            shell.expect_unclipped(&ember_result("Cinder Wolf 6", result));
        }
        shell.capture_step("fight-phases__17-target-with-a-save");
        // The last condition shows, or a count says that there is more: also beside a result.
        dice(shell, &[14]);
        on_run(shell, |run| {
            run.target(index_in(run, "Cinder Wolf 9"), None);
        });
        for (name, last) in [("Cinder Wolf 8", "Poisoned"), ("Cinder Wolf 9", "Prone")] {
            shell.scroll_into_view(name);
            // While the action takes targets, the count is a part of the target.
            let row = shell.expect_unclipped(name);
            let words = Vec::from_iter(shell.texts());
            let counts = |words: &str| {
                let words = words.trim();
                let count = words.strip_prefix('+').or(words.strip_suffix(" more"));
                count.is_some_and(|count| count.parse::<u8>().is_ok())
            };
            let mut own = words.iter().filter(|(_, at)| row.contains(&at.center()));
            if let Some((words, at)) = own.find(|(words, _)| counts(words)) {
                let sizes = [theme::RUN_COMPACT, theme::RUN_REGULAR, theme::RUN_LARGE];
                let whole = shell.update(|_, window, _| {
                    let width = |size| measure::width_at(window, Type::Body, px(size), words);
                    let mut widths = sizes.map(|scale| width(scale.condition)).into_iter();
                    widths.any(|width| (width - at.size.width).abs() <= px(1.0))
                });
                let inside = at.left() >= row.left() && at.right() <= row.right();
                assert!(whole && inside, "{name} cuts {words:?}: {at:?} in {row:?}");
                continue;
            }
            let words = words.into_iter();
            let words = Vec::from_iter(words.filter(|(words, _)| words.trim() == last));
            let whole = words.iter().map(|(_, at)| at.size.width).max();
            let mut own = words.iter().filter(|(_, at)| row.contains(&at.center()));
            let shown = own.any(|(_, at)| Some(at.size.width) == whole);
            assert!(shown, "{name} hides {last} and does not say so");
        }
        shell.capture_step("fight-phases__18-two-conditions");
        if shell.size().width >= px(1200.0) {
            shell.expect_unclipped(&*due);
            shell.expect_unclipped(&ember_result("Cinder Wolf 6", "DEX saved (16)"));
            shell.expect_unclipped("Half damage for Cinder Wolf 6");
        }
        shell.click("Stop action");
        // The note keeps its icon beside a long effect and beside what waits. A press opens its
        // field. A narrow row can have no room for the icon beside a count or two states that always
        // show, and the menu of the row has the note.
        let size = shell.size();
        let low = |width| size.width <= px(width) && size.height <= px(800.0);
        let small = px(theme::RUN_COMPACT.condition);
        let icon =
            shell.update(|_, window, _| measure::width_at(window, Type::Body, small, icons::NOTES));
        let start = ScrollDelta::Pixels(point(px(0.0), px(9000.0)));
        for (name, may_hide) in [
            ("Cinder Wolf 3", false),
            ("Cinder Wolf 9", low(960.0)),
            (HERO, low(1200.0)),
        ] {
            let note = format!("Read the note on {name}");
            if name == HERO {
                // The first row: a scroll to its middle leaves its top out.
                shell.scroll(list.center(), start, Modifiers::default());
            }
            shell.scroll_into_view(name);
            if may_hide && !shell.has_target(&note) {
                continue;
            }
            let target = shell.expect_unclipped(&*note);
            let shown = shell.texts().into_iter().find(|(words, at)| {
                words.starts_with(icons::NOTES) && target.contains(&at.center())
            });
            let (_, at) = shown.expect("the icon of the note");
            assert!(
                at.size.width >= icon - px(1.0),
                "{name} cuts the icon: {at:?}"
            );
        }
        // A note alone on its line is cut to the room and stays more than an icon.
        let quiet = index(shell, "Cinder Wolf 8");
        on_run(shell, |run| {
            run.fixture_state().participants[quiet].conditions.clear();
        });
        let words = "Holds the bridge until the dawn bell";
        play(shell, Command::Note(quiet, words.into()));
        shell.scroll(list.center(), end, Modifiers::default());
        shell.scroll_into_view("Cinder Wolf 8");
        let note = shell.expect_unclipped("Read the note on Cinder Wolf 8");
        assert!(note.size.width >= icon + px(64.0), "no words: {note:?}");
        shell.capture_step("fight-phases__19-note-alone");
        // Beside a condition only the note gives room.
        give(shell, "Cinder Wolf 8", "Restrained");
        let condition = shown_undo(shell);
        for (shown, act, number) in [
            (&damage, "4 damage", " 6"),
            (&condition, "add Restrained", " 8"),
        ] {
            assert!(
                shown.iter().any(|words| words.contains(act)
                    && words.contains("Cind")
                    && words.ends_with(number)),
                "{act} on Cinder Wolf{number} needs the act, name and number on Undo: {damage:?}, {condition:?}"
            );
        }
        let line = shell.expect_unclipped("Cinder Wolf 8");
        let mut shown = shell.texts().into_iter();
        let shown =
            shown.find(|(words, at)| words.trim() == "Restrained" && line.contains(&at.center()));
        let (_, at) = shown.expect("the condition beside the note");
        let full =
            shell.update(|_, window, _| measure::width_at(window, Type::Body, small, "Restrained"));
        assert!(at.size.width >= full - px(1.0), "the note cuts it: {at:?}");
        shell.capture_step("fight-phases__20-condition-and-note");
        shell.scroll(list.center(), start, Modifiers::default());
        let note = format!("Read the note on {HERO}");
        if shell.has_target(&note) {
            shell.click(&note);
        } else {
            shell.right_click(HERO);
            shell.click(Query::menu("Note"));
        }
        shell.type_text("Not yet");
        let key = shell.read_run(|run| run.rows()[index_in(run, HERO)].key.clone());
        let typed = shell.read_run(|run| run.typed(&key, Field::Note).map(str::to_owned));
        assert_eq!(typed.as_deref(), Some("Not yet"));
        shell.press("ctrl-a backspace");
        shell.click("Close Edit");
        // A step for two creatures names neither of them as the one.
        let hit = Command::Damage(index(shell, "Cinder Wolf 7"), 3);
        let both = [hit, Command::Heal(row, 2)];
        play(shell, Command::Several(both.into()));
        shell.expect_unclipped("Undo: 2 changes");
        on_run(shell, Run::undo);

        // One press reaches the outcome; the result keeps the roster and its Undo.
        shell.expect_contains("Not connected");
        shell.click("Fight menu");
        whole(shell, &["Stop sync", "Connect D&D Beyond"]);
        shell.capture_step("fight-phases__18-fight-menu");
        shell.click("End fight…");
        whole(shell, &["Outcome", "Back to fight"]);
        shell.capture_step("fight-phases__07-outcome");
        shell.press("enter");
        assert!(matches!(phase(shell), Phase::Ended { .. }));
        whole(
            shell,
            &["Close fight", "Copy log", "Name of Sable Harrowgate"],
        );
        assert_eq!(tools(shell), at_rest);
        shell.expect_unclipped("Show rewards");
        let ended = shell.read(|root| root.pages.run.final_scroll.bounds().size);
        shell.capture_step("fight-phases__08-ended");
        // A small list has the views in the menu.
        if shell.has_target("Prep") {
            whole(shell, &["Log", "Prep"]);
        } else {
            shell.click("Fight menu");
            for view in ["Log", "Prep"] {
                shell.expect_unclipped(Query::menu(view));
            }
            shell.press("escape");
        }
        shell.click("Show rewards");
        shell.expect_focus("Copy rewards");
        shell.expect_unclipped("Open in Timeline");
        (
            panel,
            lookup,
            log,
            beside,
            (few.size.height, many, moved),
            ended,
        )
    });
    let height = views.map(|view| view.0.height);
    let beside = views.map(|view| view.1);
    assert!(
        height.narrow > height.minimum && height.tall > height.desktop,
        "{views:?}"
    );
    assert!(
        beside.compact.width > beside.minimum.width && beside.tall.height > beside.desktop.height
    );
    assert!(
        !views.compact.2 && views.desktop.2 && views.full_4k.2,
        "a wide window adds the Log"
    );
    assert!(
        views.compact.3 && views.desktop.3 && views.full_4k.3,
        "who is next stands beside the turn"
    );
    let few = views.map(|view| view.4.0);
    assert!(
        few.minimum < few.compact && few.compact < few.desktop,
        "the names grow with the window: {few:?}"
    );
    assert_eq!([few.tall, few.full_4k], [few.desktop; 2]);
    let many = views.desktop.4.1;
    assert!(many < Some(few.desktop), "sixteen rows keep the overview");
    let moved = views.map(|view| view.4.2);
    let moved = [moved.minimum, moved.compact, moved.desktop, moved.full_4k];
    assert_eq!(moved, [px(0.0); 4], "a state moves no name");
    let ended = views.map(|view| view.5);
    assert!(ended.minimum.width < ended.compact.width && ended.compact.width < ended.desktop.width);
    assert!(
        ended.compact.height < ended.desktop.height && ended.desktop.height < ended.tall.height
    );
}

#[test]
fn rewards_are_one_press_away_with_eight_or_twelve_rows() {
    for (name, rows) in [(RUN, 8), (RUN_12, 12)] {
        for (width, height) in [(960., 640.), (1200., 800.)] {
            let mut shell = Shell::sized("rewards-jump", Seed::LargeRosters, width, height);
            open_saved(&mut shell, name);
            assert_eq!(shell.read_run(|run| run.state().listed().len()), rows);
            shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
            shell.expect_unclipped("Show rewards");
            shell.click("Show rewards");
            shell.expect_focus("Copy rewards");
            shell.expect_unclipped("Open in Timeline");
            shell.capture_step(&format!("rewards-jump__{rows}-rows"));
        }
    }
}

#[test]
fn the_last_roll_moves_out_of_the_standing_creatures_fold() {
    let views = layouts("standing-loot", Seed::Loot, |shell| {
        open_saved(shell, crate::fixtures::RUN_VAULT);
        let guard = index(shell, "Vault Guard");
        on_run(shell, |run| {
            let guard = &mut run.fixture_state().participants[guard];
            guard.changes.as_mut().unwrap().overrides.loot = Some("Roll gems".into());
        });
        play(shell, Command::Heal(guard, 1));
        shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
        shell.expect_unclipped("Show loot and rewards");
        shell.expect_words("1 loot line ready");
        shell.click("Show loot and rewards");
        shell.expect_focus("Copy rewards");
        shell.click_through(&["1 creature still carries loot", "Roll gems for Vault Guard"]);
        shell.expect_no_target(
            "1 creature still carries loot",
            "all of the guard’s loot was rolled",
        );
        shell.expect_words("Included in rewards");
        shell.expect_unclipped("Copy loot");
        shell.expect_unclipped("Roll 2 × gems for Sunken Vault");
        shell.capture_layout("standing-loot");
        shell.read(|root| root.pages.run.final_scroll.bounds().size)
    });
    assert!(views.minimum.width < views.compact.width && views.compact.width < views.desktop.width);
    assert!(views.minimum.height < views.narrow.height && views.desktop.height < views.tall.height);
}

/// The panel's splitter: a drag saves a width, and the panel has a least and a greatest one.
#[test]
fn the_panel_splitter_keeps_the_dm_width() {
    let mut shell = Shell::new("column-resize", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let saved = |shell: &mut Shell| shell.read(|root| root.app.ui_store.saved_width("run_panel"));
    let splitter = "Resize fight panel column";
    let natural = shell.expect_bounds(splitter, "the splitter").center();
    shell.drag(natural, point(natural.x - px(40.0), natural.y));
    assert!(saved(&mut shell).is_some(), "the dragged width is saved");
    let edge = shell.expect_bounds(splitter, "the splitter").center();
    assert!((f32::from(natural.x - edge.x) - 40.0).abs() <= 1.0);
    for (width, step) in [
        (0.0, "01-run-panel-narrow"),
        (10_000.0, "02-run-panel-wide"),
    ] {
        shell.update(|_, _, cx| {
            kit::edge::set_column_width("run_panel", Some(width), cx);
            cx.notify();
        });
        shell.capture(&format!("column-resize__{step}__1200x800"));
        whole(&mut shell, &["Amount", "Dice", "Next turn", PLAYER]);
    }
}

/// The run folder's form reads 2,001 files once, tells what it could not read, and offers both
/// choices.
#[test]
fn the_run_folder_form_counts_before_it_moves() {
    use crate::encounter_settings::CombatFolder;
    use splat_combat::encounter_run::{body_reads, read_saved};
    let mut shell = Shell::new("run-folder-defect", Seed::Campaign);
    shell.show_page(Page::Campaign);
    shell.click("Link and folder");
    shell.wait_until("the encounter settings", |root| {
        root.app.encounters.folder(CombatFolder::Runs).is_some()
    });
    let campaign = shell.campaign();
    let path = shell.read_app(|app| {
        app.encounters
            .saved_runs()
            .iter()
            .next()
            .unwrap()
            .path
            .clone()
    });
    let folder = path.parent().unwrap();
    // The folder's list knows a run that is old enough: a written file is read again on any machine.
    outside::write(&path, std::fs::read(&path).unwrap()).unwrap();
    let mut foreign = read_saved(&path, campaign.id).unwrap();
    foreign.campaign = uuid::Uuid::new_v4();
    let bytes = serde_json::to_vec(&foreign).unwrap();
    for n in 0..1999 {
        outside::write(folder.join(format!("Foreign {n}.json")), &bytes).unwrap();
    }
    outside::write(folder.join("Broken run.json"), "{ not a run").unwrap();
    shell.click(&format!("id:run_folder-{}", campaign.id));
    shell.press("ctrl-a");
    let start = body_reads();
    shell.type_text("Elsewhere");
    shell.settle();
    assert_eq!(body_reads() - start, 2001, "one pass over the source");
    assert!(shell.poll_until(200, |shell| shell.has_target("Move fights and save")));
    whole(&mut shell, &["Move fights and save", "Save without moving"]);
    shell.expect_contains("1 saved fight in");
    shell.expect_contains(
        "1 is unfinished. Splat cannot read 1, so whether it is unfinished is unknown. ",
    );
    shell.capture("run-folder-defect__01-run-folder-edited__1200x800");
}

/// A table of a note rolls in World and in Lookup, each with its own result.
#[test]
fn an_authored_table_rolls_where_it_is_read() {
    let body = "# Table Workshop\n\n<!-- splat:rolls key=valid dice=1d6 per=fortnight -->\n\n| d6 | Result |\n|---|---|\n| 1 | Rain |\n| 2-5 | Fog |\n| 6 | Sun |\n\n<!-- splat:rolls key=gap dice=1d4 -->\n\n| d4 | Gap |\n|---|---|\n| 1 | One |\n| 3-4 | Later |\n\n<!-- splat:rolls key=overlap dice=1d4 -->\n\n| d4 | Overlap |\n|---|---|\n| 1-3 | First |\n| 3-4 | Second |\n";
    let mut shell = Shell::new("roll-table-author", Seed::World);
    outside::write(shell.campaign().path.join("Table Workshop.md"), body).unwrap();
    shell.reload_index(None);
    let note = shell.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = index
            .items
            .iter()
            .find(|item| item.entry.name == "Table Workshop");
        item.unwrap().entry.id.as_u128() as u64
    });
    shell.show_page(Page::World);
    shell.click_starting("Table Workshop · ");
    shell.type_in("Your roll for Valid", "4");
    shell.press("enter");
    shell.capture("roll-table-author__02-authored-table-typed-roll__1200x800");
    shell.press("ctrl-k");
    shell.expect_index();
    shell.type_text("Table Workshop");
    shell.press("enter");
    let field = Query::under(("lookup-entry", note), "Your roll for Valid");
    let lookup = shell.expect_bounds(field, "Lookup’s field");
    shell.click_at(lookup.center());
    shell.type_text("6");
    shell.press("enter");
    let result = |shell: &mut Shell, words: &str| {
        let name = format!("{}: {words}", kit::markdown::ROLL_RESULT);
        shell.bounds(&name).unwrap().left()
    };
    let world = result(&mut shell, "Typed 4 on 1d6: Fog");
    assert!(result(&mut shell, "Typed 6 on 1d6: Sun") > world);
    shell.capture("roll-table-author__04-authored-table-in-lookup__1200x800");
}
