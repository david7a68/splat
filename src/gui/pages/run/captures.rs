//! Captures of the run page for side-by-side review with the reference captures. Each test
//! builds the state of one scenario's run steps and captures it as `<scenario>__<step>__<w>x<h>`,
//! so it pairs with its reference by name.
//! The asserts only check that each state was reached, so a fixture change fails here rather
//! than giving a wrong picture.
use crate::encounter_settings::CombatFolder;

use super::test_open::{open_saved, start};
use super::tests::{conflict_choice, current_name};
use crate::Page;
use crate::encounter_run::{Command, Panel, Phase, Run};
use crate::fixtures::{RUN, RUN_12, RUN_20, RUN_ARENA, Seed};
use crate::gui::harness::{Query, Shell};
use crate::gui::kit;
use crate::gui::theme::TypeFace;
use gpui::{point, px};

const SHRINE: &str = "Encounters/Shrine of Cinders.md";

/// Change the open run, then settle.
fn on_run<R>(shell: &mut Shell, change: impl FnOnce(&mut Run) -> R) -> R {
    shell.update(|root, _, cx| {
        let result = change(root.app.encounters.run_mut().expect("an open run"));
        cx.notify();
        result
    })
}

fn index(shell: &mut Shell, name: &str) -> usize {
    shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .position(|p| p.name == name)
            .unwrap_or_else(|| panic!("no participant {name}"))
    })
}

fn phase(shell: &mut Shell) -> Phase {
    shell.read_run(|run| run.state().phase.clone())
}

fn count(shell: &mut Shell) -> usize {
    shell.read_run(|run| run.state().participants.len())
}

fn selected(shell: &mut Shell) -> String {
    shell.read_run(|run| run.state().participants[run.page.selected()].name.clone())
}

fn row_text(shell: &mut Shell, name: &str) -> String {
    let at = index(shell, name);
    shell.read_run(|run| {
        run.state().participants[at]
            .conditions
            .iter()
            .map(|c| c.words())
            .collect::<Vec<_>>()
            .join(" · ")
    })
}

/// Select a row as the DM's click does when nothing is armed.
fn select(shell: &mut Shell, name: &str) {
    let at = index(shell, name);
    on_run(shell, |run| run.select(at));
    assert_eq!(selected(shell), name);
}

/// Where the first target whose name starts with `prefix` was laid out.
fn bounds_starting(shell: &mut Shell, prefix: &str) -> gpui::Bounds<gpui::Pixels> {
    let name = shell.target_starting(prefix);
    shell.bounds(&name).unwrap_or_else(|| panic!("{name}"))
}

fn open_lookup(shell: &mut Shell) {
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Lookup opens");
    shell.expect_index();
}

// ---------------------------------------------------------------------------------------------
// run-rolls

const ATTACKER: &str = "Cinder Wolf 1";
const TARGET: &str = "Cinder Wolf 2";
const CASTER: &str = "Ember Cultist";
const PLAYER: &str = "Iselle Marrowind";
const HERO: &str = "Brannoch Vale";

/// The Library with the entry `name` of the campaign's package open from the package's list
/// (its row): the Library's read waited for on its result.
fn library_entry(shell: &mut Shell, name: &str) {
    shell.show_page(Page::Library);
    crate::gui::pages::library::tests::loaded(shell);
    shell.click_through(&["id:library-scope", "Ashen Marches"]);
    shell.click_starting(&format!("{name} · "));
    assert_eq!(
        shell.read_app(|app| app.library.open_name().map(str::to_owned)),
        Some(name.to_owned())
    );
}

fn rolls_tiles(shell: &mut Shell) {
    open_saved(shell, RUN);
    select(shell, ATTACKER);
    shell.target_starting("Bite");
}

/// Scenario `run-rolls`: the attack tiles, an armed attack, its roll on a row, a row's menu, a
/// damage question, a save’s targets and their damage, and a player's attack.
#[test]
fn run_rolls() {
    let mut shell = Shell::new("run-rolls", Seed::Campaign);
    rolls_tiles(&mut shell);
    // A tile alone on its line takes the line.
    let bite = shell.target_starting("Bite");
    let width = shell.bounds(&bite).expect("the Bite tile").size.width;
    assert!(
        f32::from(width) > crate::rolls::plain::TILE_WIDTH + 40.0,
        "the lone Bite tile fills its line: {width:?}"
    );
    shell.capture("run-rolls__01-tiles-in-the-stat-block__1200x800");
    let target_before = shell.expect_unclipped(TARGET);
    let bite_top = shell.expect_unclipped(&bite).top();

    shell.click_starting("Bite");
    assert!(shell.read_run(|run| run.armed().is_some()), "Bite arms");
    assert_eq!(shell.expect_unclipped(&bite).top(), bite_top);
    let stop = shell.expect_unclipped("Stop");
    // Enter on the tile (the press gave it the keyboard) does what its click does: it arms
    // Bite for the attacker, not a preview.
    shell.press("escape");
    assert!(
        shell.read_run(|run| run.armed().is_none()),
        "Escape stops it"
    );
    shell.press("enter");
    assert!(
        shell.read_run(|run| run.armed().is_some()),
        "Enter on the tile arms Bite again"
    );
    assert_eq!(
        shell.expect_unclipped(TARGET),
        target_before,
        "arming keeps the target in place"
    );
    shell.capture("run-rolls__02-attack-armed__1200x800");

    let lines = shell.read_run(Run::log_len);
    shell.click(TARGET);
    assert!(
        shell.read_run(|run| run.armed().is_some()),
        "the attack stays armed after its roll"
    );
    assert!(shell.read_run(Run::log_len) > lines, "the attack is rolled");
    shell.expect_unclipped("Cinder Wolf 1 · stat block");
    shell.expect_unclipped("Damage");
    shell.expect_unclipped("Heal");
    assert_eq!(shell.expect_unclipped(&bite).top(), bite_top);
    assert_eq!(shell.expect_unclipped("Stop"), stop);
    shell.capture("run-rolls__03-attack-rolled__1200x800");
    shell.press("enter");
    // A second attack and its damage, then Escape stops the action.
    shell.click(TARGET);
    shell.press("enter escape");
    assert!(shell.read_run(|run| run.armed().is_none()));
    shell.click(ATTACKER);
    let bite = shell.target_starting("Bite");
    shell.right_click(&bite);
    shell.expect_unclipped("Roll with disadvantage");
    shell.capture("run-rolls__04-source-modes__1200x800");
    shell.click("Roll with advantage");
    assert_eq!(
        shell.read_run(|run| run.armed().map(|a| a.mode)),
        Some(crate::rolls::Mode::Advantage),
        "the source menu arms the attack"
    );
    shell.press("escape");
    let tile = shell.bounds(&bite).expect("the Bite tile");
    shell.click_at_with(
        tile.center(),
        gpui::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(
        shell.read_run(|run| run.armed().map(|armed| armed.mode)),
        Some(crate::rolls::Mode::Advantage),
        "Shift arms Bite with advantage"
    );
    assert_eq!(shell.expect_unclipped("Stop"), stop);
    assert_eq!(shell.expect_unclipped(&bite).top(), bite_top);

    // 05: the target's row menu, with Bite armed (a right-click on the row opens it).
    let target = index(&mut shell, TARGET);
    shell.right_click(TARGET);
    assert!(
        shell.shows_text("Bite against Cinder Wolf 2"),
        "the row menu is headed with the action and its target: {:?}",
        kit::probe::names()
    );
    shell.capture("run-rolls__05-row-menu__1200x800");
    // The first Escape closes the row menu, the second stops the armed action.
    shell.press("escape escape");
    assert!(
        shell.read_run(|run| run.armed().is_none()),
        "Escape stops the armed action"
    );

    // A damage that depends on what the DM knows asks before it rolls.
    select(&mut shell, CASTER);
    let damage = shell.expect_unclipped("5\u{a0}(1d6\u{a0}+\u{a0}2)");
    assert!(
        damage.size.width > px(60.),
        "a damage link stays on one line: {damage:?}"
    );
    shell.click_starting("Scorching Sickle");
    shell.click(TARGET);
    assert!(
        shell.read_run(|run| run.asking().is_some()),
        "the attack asks its question"
    );
    shell.expect_bounds("Cancel", "the question opens its menu under the row");
    shell.capture("run-rolls__06-damage-question__1200x800");
    // Escape closes the question's menu, and the question with it.
    shell.press("escape");
    assert!(
        shell.read_run(|run| run.asking().is_none()),
        "a closed question is cancelled"
    );
    on_run(&mut shell, |run| run.disarm());

    // A save: each clicked row is a target.
    select(&mut shell, CASTER);
    shell.click_starting("Ember Burst");
    shell.click(ATTACKER);
    shell.click(TARGET);
    assert_eq!(shell.read_run(|run| run.targets().len()), 2);
    assert_eq!(
        shell.read_run(|run| run.save_outcome(target)).as_deref(),
        Some("Saved (15)")
    );
    assert_eq!(
        shell
            .read_run(|run| run.save_outcome(index_in(run, ATTACKER)))
            .as_deref(),
        Some("Failed (4)")
    );
    let wolf = shell.expect_unclipped("Selected: Cinder Wolf 1");
    let caster = shell
        .text_bounds(|words| words == "Action by Ember Cultist")
        .expect("the caster heads its own stat block");
    let ac = shell
        .text_bounds(|words| words == "AC 12")
        .expect("the caster’s AC");
    assert!(wolf.bottom() <= caster.top() && caster.bottom() <= ac.top());
    shell.capture("run-rolls__07-save-targets__1200x800");
    let before = shell.read_run(|run| {
        (
            run.state().participants[index_in(run, ATTACKER)].hp(),
            run.state().participants[target].hp(),
        )
    });
    shell.click("Roll damage");
    let damage = shell.read_run(|run| {
        assert_eq!(run.save_on_row(target), Some(("DEX".into(), 15)));
        assert_eq!(run.page.halved(), &[target].into(), "the save marked half");
        run.amount().parse::<i64>().unwrap()
    });
    let pending = |shell: &mut Shell| {
        shell.read_run(|run| {
            (
                run.targets(),
                run.page.halved().clone(),
                run.amount().to_owned(),
                run.save_caster(),
            )
        })
    };
    let ready = pending(&mut shell);
    shell.press("c");
    assert_eq!(
        shell.read_run(|run| run.page.panel()),
        Panel::Conditions,
        "C opens Conditions during a save"
    );
    shell.press("escape");
    assert_eq!(
        (shell.read_run(|run| run.page.panel()), pending(&mut shell)),
        (Panel::Reference, ready),
        "leaving Conditions keeps the outstanding save"
    );
    shell.click("Half damage for Cinder Wolf 2");
    assert!(shell.has_text(|words| words.contains("Enter applies full damage")));
    assert!(shell.read_run(|run| run.page.halved().is_empty()));
    shell.capture("run-rolls__07b-save-full__1200x800");
    shell.click("Half for those at or above DC");
    assert_eq!(
        shell.read_run(|run| run.page.halved().clone()),
        [target].into()
    );
    assert!(shell.has_text(|words| words.contains("the damage shown for each target")));
    shell.capture("run-rolls__07c-save-half__1200x800");
    shell.press("enter");
    let after = shell.read_run(|run| {
        (
            run.state().participants[index_in(run, ATTACKER)].hp(),
            run.state().participants[target].hp(),
        )
    });
    assert_ne!(before, after, "the save’s damage is applied");
    assert!(!shell.shows_text("Action by Ember Cultist"));
    assert_eq!(
        after,
        (
            before.0.map(|hp| hp - damage),
            before.1.map(|hp| hp - damage / 2)
        )
    );
    shell.capture("run-rolls__08-save-applied__1200x800");
    shell.click("id:run-undo");
    shell.read_run(|run| {
        assert_eq!(
            run.state().participants[index_in(run, ATTACKER)].hp(),
            before.0
        );
        assert_eq!(run.state().participants[target].hp(), before.1);
        assert_eq!(run.page.halved(), &[target].into());
    });
    shell.press("enter");
    on_run(&mut shell, Run::disarm);

    // A player rolls their own dice: the tile, on the Actions page of the linked sheet, only
    // targets the row.
    select(&mut shell, PLAYER);
    shell.click("id:run-sheet-pages-Actions");
    shell.click_starting("Dagger");
    assert!(
        shell.read_run(|run| run.armed().is_some()),
        "a click arms Dagger"
    );
    shell.click(ATTACKER);
    assert!(shell.read_run(|run| run.armed().is_some()));
    assert!(shell.shows_text("Action by Iselle Marrowind"));
    shell.expect_unclipped("Iselle Marrowind · sheet");
    assert!(
        shell.expect_unclipped("Stop").bottom()
            <= shell.expect_unclipped("id:run-sheet-pages-Actions").top()
    );
    shell.capture("run-rolls__09-player-attack__1200x800");
    shell.press("enter escape");

    // 10: a roll made for a player, then the row's menu offers inspiration's reroll of each die.
    select(&mut shell, HERO);
    shell.click("id:run-sheet-pages-Actions");
    let rule = on_run(&mut shell, |run| {
        let rule = run.inspiration;
        run.set_inspiration(Some(splat::content::inspiration::Inspiration::Advantage));
        rule
    });
    let sword = shell.target_starting("Longsword");
    shell.right_click(&sword);
    let choice = "Roll with inspiration (advantage)";
    shell.expect_unclipped(choice);
    shell.capture("run-rolls__09a-sheet-modes__1200x800");
    shell.click(choice);
    assert_eq!(
        shell.read_run(|run| run.armed().map(|a| (a.actor, a.inspired))),
        Some((index(&mut shell, HERO), true)),
        "the sheet menu arms the hero with inspiration"
    );
    shell.click("Stop");
    on_run(&mut shell, |run| run.set_inspiration(rule));
    shell.click_starting("Longsword");
    shell.click(ATTACKER);
    shell.click("Roll for them");
    shell.right_click(ATTACKER);
    let shown = shell.texts();
    assert!(
        shown
            .iter()
            .any(|(words, _)| words == "Inspiration: reroll one die"),
        "the row menu offers the reroll: {:?}",
        kit::probe::names()
    );
    let d20_words =
        kit::probe::unique_name(|name| !name.starts_with("id:") && name.ends_with(" on the d20"))
            .unwrap_or_else(|| panic!("a reroll of the d20: {:?}", kit::probe::names()));
    shell.capture("run-rolls__10-reroll-menu__1200x800");
    let lines = shell.read_run(Run::log_len);
    let one_d8 =
        kit::probe::unique_name(|name| !name.starts_with("id:") && name.contains(" on 1d8"))
            .unwrap_or_else(|| {
                panic!(
                    "a reroll of the 1d8 ({d20_words}): {:?}",
                    kit::probe::names()
                )
            });
    shell.click(&one_d8);
    assert!(shell.read_run(Run::log_len) > lines, "the reroll is logged");
    assert!(
        !shell.shows_text("Longsword against Cinder Wolf 1"),
        "the choice closes the row’s menu"
    );
    // The inspiration is spent: a new roll made for the same player offers no reroll, where
    // the first one did (the run's spend is what the menu reads; the saved die alone is not).
    shell.click(ATTACKER);
    shell.click("Roll for them");
    shell.right_click(ATTACKER);
    let shown = shell.texts();
    assert!(
        shown
            .iter()
            .any(|(words, _)| words == "Longsword against Cinder Wolf 1"),
        "a new roll’s menu opens: {:?}",
        shown.iter().map(|(words, _)| words).collect::<Vec<_>>()
    );
    assert!(
        !shown
            .iter()
            .any(|(words, _)| words == "Inspiration: reroll one die"),
        "the inspiration is spent: the new roll offers no reroll"
    );
    shell.press("escape escape");

    // With Lookup open the actions are compact chips over the dock: Shift and Ctrl on a chip
    // arm its attack as they do on a tile.
    on_run(&mut shell, Run::disarm);
    select(&mut shell, ATTACKER);
    open_lookup(&mut shell);
    for (keys, mode) in [
        (
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            crate::rolls::Mode::Advantage,
        ),
        (
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            crate::rolls::Mode::Disadvantage,
        ),
    ] {
        let chip = bounds_starting(&mut shell, "id:run-compact-");
        let at = chip.center();
        shell.drag_with(at, point(at.x + px(7.), at.y), keys);
        assert!(
            shell.read_run(|run| run.armed().is_none()),
            "drag on compact Bite"
        );
        shell.click_at_with(at, keys);
        assert!(!shell.has_text(|words| words.contains("Escape stops.")));
        let title = match mode {
            crate::rolls::Mode::Advantage => "Cinder Wolf 1 · Bite · Advantage",
            _ => "Cinder Wolf 1 · Bite · Disadvantage",
        };
        assert!(shell.shows_text(title), "the mode stays with the attack");
        assert!(shell.shows_text("Click a target."));
        shell.expect_unclipped("Stop");
        assert_eq!(
            shell.read_run(|run| run.armed().map(|armed| (armed.actor, armed.mode))),
            Some((index(&mut shell, ATTACKER), mode)),
            "the compact Bite reads {keys:?}"
        );
        shell.replace_in("Amount", "17");
        assert!(
            shell.shows_text("Enter applies Amount."),
            "the pending step comes first"
        );
        shell.press("ctrl-a backspace");
        on_run(&mut shell, Run::disarm);
    }
    select(&mut shell, CASTER);
    on_run(&mut shell, |run| {
        run.run_command(Command::Tag(run.page.selected(), "Blue".into()));
    });
    shell.click_starting("Ember Burst");
    shell.click(ATTACKER);
    shell.click(TARGET);
    assert!(shell.shows_text("Ember Cultist · Blue · Ember Burst"));
    shell.expect_unclipped("Roll damage");
    shell.click("Roll damage");
    shell.expect_unclipped("Half for those at or above DC");
    shell.expect_unclipped("Reroll damage");
    shell.expect_unclipped("Stop");
    shell.capture("run-rolls__11b-save-beside-lookup__1200x800");
    shell.click("Stop");
    assert!(shell.lookup_open());
    assert!(shell.read_run(|run| run.armed().is_none()));
    shell.press("escape");
    if shell.lookup_open() {
        shell.press("escape");
    }

    // The same Bite in Lookup belongs to the package. The run keeps its dice and Log.
    select(&mut shell, ATTACKER);
    let fight = |run: &Run| {
        (
            run.log_len(),
            serde_json::to_value(&run.state().random).unwrap(),
        )
    };
    let before = shell.read_run(fight);
    open_lookup(&mut shell);
    shell.update_app(|app| {
        app.lookup
            .open_id(crate::fixtures::module_entry_id("cinder_wolf"))
    });
    shell.click("Bite");
    let beside = shell.attack_preview("Bite").expect("Lookup previews Bite");
    shell.scroll_into_view(&beside);
    shell.expect_unclipped(&beside);
    assert!(
        shell.shows_text("Preview"),
        "Lookup rolls name their effect beside a fight"
    );
    assert_eq!(shell.read_run(fight), before);
    assert!(shell.read_run(|run| run.armed().is_none()));
    shell.capture("run-rolls__11c-lookup-preview__1200x800");
    shell.click("id:nav-lookup");
    shell.expect_no_target(&beside, "a participant never shows a reader preview");
    reader_drags(&mut shell);

    // 11: outside a run, a tile previews its attack and damage.
    library_entry(&mut shell, "Cinder Wolf");
    shell.expect_unclipped(&beside);
    shell.click_starting("Bite");
    assert_ne!(
        shell.attack_preview("Bite").expect("Library rolled again"),
        beside
    );
    let preview = shell
        .unique_text(|words, _| words.ends_with(" to hit"))
        .unwrap_or_else(|| panic!("the preview’s total: {:?}", shell.texts()));
    let tile = bounds_starting(&mut shell, "Bite");
    assert!(
        preview.1.top() >= tile.bottom(),
        "the preview {preview:?} is under its tile {tile:?}"
    );
    assert!(
        f32::from(tile.size.width) > 2.0 * crate::rolls::plain::TILE_WIDTH,
        "the Library’s lone Bite tile takes the line: {tile:?}"
    );
    shell.capture("run-rolls__11-library-preview__1200x800");

    // 12: two tiles share a line where the reader has room.
    library_entry(&mut shell, "Ember Cultist");
    let sickle = bounds_starting(&mut shell, "Scorching Sickle");
    let burst = bounds_starting(&mut shell, "Ember Burst");
    assert!(
        (sickle.top() - burst.top()).abs() < px(1.0) && sickle.right() < burst.left(),
        "the two tiles share one line: {sickle:?}, {burst:?}"
    );
    shell.capture("run-rolls__12-library-two-tiles__1200x800");

    let mut shell = Shell::small("run-rolls", Seed::Campaign);
    rolls_tiles(&mut shell);
    shell.capture("run-rolls__01-tiles-in-the-stat-block__960x640");
    shell.click_starting("Bite");
    shell.capture("run-rolls__02-attack-armed__960x640");
    let (_, hint) = shell
        .unique_text(|text, _| text.starts_with("Click a target"))
        .expect("an armed attack explains how to use it");
    assert!(
        hint.right() <= shell.size().width - crate::gui::theme::S,
        "the full attack hint fits inside the card: {hint:?}"
    );
    shell.click("Stop");
    select(&mut shell, PLAYER);
    open_lookup(&mut shell);
    let dagger = shell.target_starting("Dagger");
    shell.right_click(&dagger);
    shell.expect_unclipped("Roll with disadvantage");
    shell.capture("run-rolls__09c-compact-modes__960x640");
    shell.click("Roll with disadvantage");
    assert_eq!(
        shell.read_run(|run| run.armed().map(|a| (a.actor, a.mode))),
        Some((index(&mut shell, PLAYER), crate::rolls::Mode::Disadvantage)),
        "the compact menu arms the player beside Lookup"
    );
    shell.click("Stop");
    shell.click_starting("Dagger");
    shell.click(ATTACKER);
    shell.expect_unclipped("Roll for them");
    let stop = shell.expect_unclipped("Stop");
    let title = shell
        .text_bounds(|words| words == "Iselle Marrowind · Dagger")
        .expect("the player and attack stay in view");
    assert!(title.top() < stop.bottom() && stop.top() < title.bottom());
    shell.capture("run-rolls__09b-player-beside-lookup__960x640");
    shell.click("Stop");
    assert!(shell.lookup_open() && shell.read_run(|run| run.armed().is_none()));
}

#[test]
fn action_and_concentration_saves_have_separate_choices() {
    let mut shell = Shell::sized("run-two-saves", Seed::Campaign, 960., 640.);
    open_saved(&mut shell, RUN);
    let row = index(&mut shell, TARGET);
    on_run(&mut shell, |run| {
        run.concentrate_on(row, "Hold Person");
        run.run_command(Command::Damage(row, 1));
    });
    shell.screen_reader();
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click(TARGET);
    shell.press("shift-f10");
    let action = "Cinder Wolf 2’s Dexterity save against Ember Burst · Save made";
    shell.accessible("MenuItem", action);
    shell.accessible("MenuItem", "Concentration save, DC 10 · Save made");
    shell.capture("run-two-saves__menu__960x640");
    shell.click(Query::menu(action));
    assert_eq!(
        shell.read_run(|run| run.save_outcome(row)).as_deref(),
        Some("Save made"),
        "record the action save"
    );
    assert_eq!(
        shell.read_run(|run| run.conc_save_dc(row)),
        Some(10),
        "concentration still needs a save"
    );
    on_run(&mut shell, |run| {
        let entry = std::sync::Arc::make_mut(&mut run.fixture_state().participants[row].definition);
        entry.fields.get_mut("splat_creature").unwrap()["resistances_text"] = "Fire".into();
    });
    shell.click(ATTACKER);
    shell.click("Roll damage");
    shell.right_click(TARGET);
    shell.capture("run-two-saves__defence__960x640");
    shell.press("end");
    shell.capture("run-two-saves__end__960x640");
    let last = shell.bounds("Tag").unwrap();
    shell.scroll(
        last.center(),
        gpui::ScrollDelta::Lines(point(0., 100.)),
        Default::default(),
    );
    shell.settle();
    shell.capture("run-two-saves__wheel__960x640");
    shell.press("enter");
    shell.capture("run-two-saves__reveal__960x640");
    shell.press("escape");
    let player = index(&mut shell, PLAYER);
    on_run(&mut shell, |run| {
        run.disarm();
        run.select(player);
    });
    on_run(&mut shell, |run| {
        let sheet = std::sync::Arc::make_mut(run.sheet.as_mut().unwrap());
        crate::gui::pages::party::tests::add_cantrip(sheet);
        sheet.character.attacks.push(serde_json::json!({
            "name":"Ash Veil", "toHit":4, "damage":{"value":{"diceString":"1d4"},"type":"Fire"}
        }));
        let number = run.chips(player).len();
        run.arm_by_number(number);
    });
    shell.right_click(TARGET);
    shell.capture("run-two-saves__physical__960x640");
    shell.click(Query::menu("Ash Veil against Cinder Wolf 2 · Record miss"));
    assert_eq!(
        shell
            .read_run(|run| run.state().participants[player]
                .conc_spell()
                .map(str::to_owned))
            .as_deref(),
        Some("Ash Veil"),
        "the linked spell starts concentration on a physical miss"
    );
}

/// A save on one player by keyboard. Only the listed participant changes, including
/// after overriding the share by hand and after Undo restores the preview.
#[test]
fn save_damage_keyboard_targets() {
    let mut shell = Shell::new("run-save-keyboard", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let hp = |shell: &mut Shell| {
        shell.read_run(|run| {
            run.state()
                .participants
                .iter()
                .map(|p| (p.hp(), p.temporary_hp))
                .collect::<Vec<_>>()
        })
    };
    let before = hp(&mut shell);
    let target = index(&mut shell, "Sable Harrowgate");
    shell.click(CASTER);
    shell.press("ctrl-2 ctrl-up space");
    assert_eq!(shell.read_run(Run::targets), [target]);
    shell.click("Roll damage");
    let full = shell.read_run(|run| run.amount().parse::<i64>().unwrap());
    assert_eq!(
        shell.read_run(|run| run.row_badge(target)),
        Some("Save needed".into())
    );
    shell.press("h");
    let half = full / 2;
    let shown = format!("{half} damage (half)");
    assert_eq!(
        shell.read_run(|run| run.row_badge(target)).as_ref(),
        Some(&shown)
    );
    assert_eq!(hp(&mut shell), before);
    shell.press("enter");
    let mut after = before.clone();
    let absorbed = after[target].1.min(half);
    after[target].1 -= absorbed;
    after[target].0 = after[target].0.map(|hp| hp - (half - absorbed));
    assert_eq!(hp(&mut shell), after);
    shell.click("id:run-undo");
    assert_eq!(hp(&mut shell), before);
    assert_eq!(shell.read_run(Run::targets), [target]);
    assert_eq!(shell.read_run(|run| run.row_badge(target)), Some(shown));
}

/// The controls below an armed save stay under the pointer as the hint and roll change.
#[test]
fn save_damage_layout() {
    let views = crate::gui::harness::layout(
        "run-save-damage",
        Seed::Campaign,
        |shell| {
            open_saved(shell, RUN);
            shell.click(CASTER);
            let stats = shell.expect_unclipped("Init +1");
            shell.press("ctrl-2");
            assert_eq!(shell.expect_unclipped("Init +1"), stats);
            on_run(shell, |run| {
                run.fixture_state().random =
                    splat::execution::dice::Random::controlled([9, 10, 3, 4])
            });
            shell.click(ATTACKER);
            shell.click(TARGET);
            let controls = |shell: &mut Shell, roll: &str| {
                [
                    roll,
                    "Half for those at or above DC",
                    "Stop",
                    "Apply",
                    "Heal",
                    "Replace temporary HP",
                ]
                .map(|name| shell.expect_unclipped(name))
            };
            let before = controls(shell, "Roll damage");
            let conditions = shell.expect_unclipped("Conditions for this participant");
            assert_eq!(shell.expect_unclipped("Init +1"), stats);
            shell.click("Roll damage");
            assert_eq!(controls(shell, "Reroll damage"), before);
            assert_eq!(shell.expect_unclipped("Init +1"), stats);
            assert_eq!(
                shell.expect_unclipped("Conditions for this participant"),
                conditions
            );
            shell.click("Half damage for Cinder Wolf 2");
            assert_eq!(controls(shell, "Reroll damage"), before);
            shell.click("Half for those at or above DC");
            assert_eq!(controls(shell, "Reroll damage"), before);
            assert_eq!(shell.expect_unclipped("Init +1"), stats);
        },
        |shell| {
            shell.expect_unclipped("Apply");
            shell.expect_unclipped("Half damage for Cinder Wolf 2");
            shell.expect_unclipped("Cinder Wolf 2 · Saved · 3 damage (half)");
            shell.expect_unclipped("Cinder Wolf 1 · Failed · 7 damage");
            assert!(shell.shows_text("H halves one share."));
            assert!(shell.shows_text("2 targets. Enter applies the damage shown for each target."));
            assert_eq!(
                shell
                    .visible_words()
                    .filter(|words| words.starts_with("2 targets."))
                    .count(),
                1
            );
            let layout = (
                shell.expect_unclipped(TARGET).size.width,
                shell.expect_unclipped("Roll dice").top() - shell.expect_unclipped("Stop").bottom(),
                shell.shows_text("Recent log"),
            );
            shell.click("id:run-edit");
            assert!(shell.shows_text("2 targets. Enter deals damage. H halves one share."));
            shell.click("id:run-edit");
            for key in ["ctrl-k", "ctrl-j"] {
                shell.press(key);
                assert!(shell.read_run(|run| run.page.lookup_open()));
                assert!(
                    shell.shows_text("Click a mark for half or full damage."),
                    "{key}"
                );
                shell.expect_unclipped("Half damage for Cinder Wolf 2");
                shell.press(key);
                assert!(!shell.read_run(|run| run.page.lookup_open()));
            }
            layout
        },
    );
    assert!(
        views.desktop.0 > views.compact.0 && views.full_4k.0 >= views.desktop.0,
        "more width for results and conditions: {views:?}"
    );
    assert!(
        views.narrow.1 > views.minimum.1 && views.tall.1 > views.desktop.1,
        "taller windows show more of the caster’s card below the controls: {views:?}"
    );
    assert_eq!(
        [
            views.minimum.2,
            views.narrow.2,
            views.compact.2,
            views.desktop.2,
            views.tall.2,
            views.full_4k.2
        ],
        [false, false, false, true, true, true],
        "desktop and wider also fit the Log next to the caster’s card"
    );
}

fn reader_drags(shell: &mut Shell) {
    use crate::gui::harness::MouseInput::{Down, Move, Up};
    use gpui::MouseButton::{Left, Right};
    // Add a skill to the snapshot and advance the revision that keys the stat block.
    on_run(shell, |run| {
        let actor = index_in(run, ATTACKER);
        let entry =
            std::sync::Arc::make_mut(&mut run.fixture_state().participants[actor].definition);
        entry.fields.get_mut("splat_creature").unwrap()["skills_text"] = "Perception +11".into();
    });
    assert!(shell.has_target("Saves, skills and details"));
    shell.target_starting(Query::link("Perception"));
    for label in ["Bite", "Strength +1", "Init +2", "Perception", "Dagger"] {
        if label == "Dagger" {
            select(shell, PLAYER);
            shell.click("id:run-sheet-pages-Actions");
        }
        let target = |name| {
            if label == "Perception" {
                Query::link(name)
            } else {
                Query::from(name)
            }
        };
        let name = shell.target_starting(target(label));
        let center = shell.scroll_into_view(target(&name));
        let at = if label == "Perception" {
            point(
                shell.expect_unclipped(target(&name)).left() + px(8.),
                center.y,
            )
        } else {
            center
        };
        let log = shell.read_run(Run::log_len);
        shell.drag(at, point(at.x + px(7.), at.y));
        let away = point(at.x + px(40.), at.y);
        shell.pointer_batch(
            [
                (Down, at, Left),
                (Move, away, Left),
                (Move, at, Left),
                (Up, at, Left),
                (Down, at, Right),
                (Up, at, Right),
            ]
            .into_iter()
            .map(|(what, pos, button)| what.event(pos, gpui::Modifiers::default(), button))
            .collect::<Vec<_>>(),
        );
        assert_eq!(
            shell.read_run(|run| (run.armed().is_some(), run.log_len())),
            (false, log),
            "drag on {label}"
        );
        // The right click can now open a mode menu. Close it before selecting text.
        if shell.has_target("Roll with advantage") {
            shell.press("escape");
        }
        if label == "Init +2" {
            let button = shell.bounds(&name).unwrap();
            shell.drag(
                point(button.left() + crate::gui::theme::S, center.y),
                point(button.right() - crate::gui::theme::S, center.y),
            );
            assert_eq!(super::super::reader::tests::copy(shell), label);
            assert_eq!(shell.read_run(Run::log_len), log);
        }
        if label == "Perception" {
            shell.drag(at, point(at.x + px(55.), at.y));
            let copied = super::super::reader::tests::copy(shell);
            assert!(
                copied.starts_with("erc") || copied.starts_with("Perc"),
                "{copied:?}"
            );
            assert_eq!(shell.read_run(Run::log_len), log);
            for (shift, control, dice) in [(true, false, "2d20kh1"), (false, true, "2d20kl1")] {
                let before = shell.read_run(Run::log_len);
                shell.click_at_with(
                    at,
                    gpui::Modifiers {
                        shift,
                        control,
                        ..Default::default()
                    },
                );
                let lines = shell.read_run(|run| run.state().log[before..].to_vec());
                assert!(
                    lines.len() == 1 && lines[0].contains(ATTACKER) && lines[0].contains(dice),
                    "{lines:?}"
                );
            }
        }
    }
}

fn index_in(run: &Run, name: &str) -> usize {
    run.state()
        .participants
        .iter()
        .position(|p| p.name == name)
        .unwrap_or_else(|| panic!("no participant {name}"))
}

// ---------------------------------------------------------------------------------------------
// run-sync-states

const SYNC_STATES: [(&str, crate::combat_sync::SyncState); 5] = {
    use crate::combat_sync::SyncState;
    [
        ("Brannoch Vale", SyncState::Conflict),
        ("Iselle Marrowind", SyncState::Matching),
        ("Kestrel Dunmoor", SyncState::Pending),
        ("Oren Thistlewick", SyncState::ReadOnly),
        ("Sable Harrowgate", SyncState::Error),
    ]
};

fn every_sync_state(shell: &mut Shell) {
    open_saved(shell, RUN);
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
        for (name, state) in SYNC_STATES {
            app.encounters.simulate_sync_state(name, state);
        }
    });
    let states = shell.read_run(|run| run.syncs().len());
    assert!(states >= 5, "every linked row has a sync state: {states}");
}

/// The same five linked participants in setup, play and results. The control
/// belongs to the fight even while one sheet has a conflict.
#[test]
fn party_sync_layout() {
    use crate::gui::harness::{Layout, layout, layouts};

    let check_growth = |name: &str, views: Layout<gpui::Size<gpui::Pixels>>| {
        assert!(
            views.narrow.height > views.minimum.height && views.tall.height > views.desktop.height,
            "taller windows show more of the sync panel: {name} {views:?}"
        );
        assert!(
            views.desktop.width >= views.compact.width && views.full_4k.width >= views.tall.width,
            "the panel keeps its reading room as the roster grows: {name} {views:?}"
        );
    };
    let stop_sync = |shell: &mut Shell| {
        shell.expect_unclipped("Stop sync");
        assert_eq!(kit::probe::find_all("Stop sync").len(), 1);
        for (who, _) in SYNC_STATES {
            shell.expect_no_target(&format!("Stop sync for {who}"), "one choice for this fight");
        }
    };
    let conflict = |shell: &mut Shell| {
        let choice = conflict_choice(shell, HERO, true);
        shell.expect_unclipped(&choice);
        assert_eq!(kit::probe::find_all(&choice).len(), 1);
        choice
    };
    let panel_size = |shell: &mut Shell| {
        let id =
            shell.read_run(|run| super::panel::body_id(run, run.page.panel(), run.page.selected()));
        shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size)
    };

    let setup = layout(
        "run-sync-setup",
        Seed::Campaign,
        |shell| {
            start(shell, SHRINE);
            shell.update_app(|app| {
                app.settings.simulate(crate::settings::Account::Connected);
                app.encounters.run_mut().unwrap().keep_party_synced();
                for (who, state) in SYNC_STATES {
                    app.encounters.simulate_sync_state(who, state);
                }
            });
        },
        |shell| {
            stop_sync(shell);
            let choice = conflict(shell);
            shell.expect_unclipped("Review 1 sync conflict");
            shell.click("Review 1 sync conflict");
            assert_eq!(selected(shell), HERO);
            shell.expect_unclipped(&choice);
            shell.click("Correct");
            assert_eq!(kit::probe::find_all(&choice).len(), 1);
            shell.expect_unclipped(&choice);
            panel_size(shell)
        },
    );
    check_growth("run-sync-setup", setup);

    let play = layouts("run-sync-correct", Seed::Campaign, |shell| {
        every_sync_state(shell);
        let original = selected(shell);
        let roster = shell.read(|root| root.pages.run.roster_scroll.clone());
        let offset = roster.offset();
        shell.click_through(&[PLAYER, "Correct"]);
        // Temporary HP belongs with the run's HP, before Initiative.
        shell.scroll_into_view("Increase Temporary HP");
        shell.expect_unclipped("Increase Temporary HP");
        assert_eq!(kit::probe::find_all("Increase Temporary HP").len(), 1);
        shell.capture_layout("run-sync-correct");
        stop_sync(shell);
        shell.expect_no_target("Sync this sheet with D&D Beyond", "no individual opt-in");
        shell.scroll_into_view("Read now");
        shell.expect_unclipped("Read now");
        let correct = panel_size(shell);

        // End from the same selection and roster position as the saved fight.
        shell.click("Close Correct");
        select(shell, &original);
        if roster.offset() != offset {
            roster.set_offset(offset);
            shell.settle();
        }
        assert_eq!(roster.offset(), offset);
        shell.click_through(&["End fight…", "id:run-end-confirm"]);
        shell.capture_layout("run-sync-ended");
        stop_sync(shell);
        conflict(shell);
        (correct, shell.expect_unclipped("run-ended-panel-body").size)
    });
    check_growth("run-sync-correct", play.map(|pair| pair.0));
    check_growth("run-sync-ended", play.map(|pair| pair.1));

    let _ = layout(
        "run-correct-lost-rest",
        Seed::Campaign,
        |shell| {
            every_sync_state(shell);
            shell.click_through(&[PLAYER, "Correct"]);
            on_run(shell, |run| {
                let who = index_in(run, PLAYER);
                let sync = run.sync_editor(who).unwrap();
                sync.open_rest(true);
                sync.take_rest().unwrap();
                sync.simulate_lost_action();
            });
            shell.scroll_into_view("Read now");
        },
        |shell| {
            crate::gui::pages::party::tests::check_dismiss(
                shell,
                "No reply about the rest",
                crate::design::outcome::DISMISS_NAME,
            );
            assert!(
                shell.has_text(|text| text.starts_with("Next read in ")),
                "Correct names the next read"
            );
            let follow_up = on_run(shell, |run| {
                let who = index_in(run, PLAYER);
                run.sync_editor(who)
                    .unwrap()
                    .simulate_failure("Read failed.")
            });
            assert!(follow_up.is_none(), "Correct never replays the lost rest");
        },
    );

    let no_reply = layout(
        "run-sync-no-reply",
        Seed::Campaign,
        |shell| {
            every_sync_state(shell);
            on_run(shell, |run| {
                let who = index_in(run, PLAYER);
                run.fixture_only_sync(who);
                let sync = run.sync_editor(who).unwrap();
                sync.open_rest(true);
                sync.take_rest().unwrap();
            });
            shell.click_through(&["End fight…", "id:run-end-confirm"]);
            on_run(shell, |run| {
                let who = index_in(run, PLAYER);
                run.sync_editor(who).unwrap().simulate_lost_action();
            });
        },
        |shell| {
            let rest = "No reply about the rest";
            assert_eq!(
                shell.visible_words().filter(|t| t.contains(rest)).count(),
                1,
                "the failed rest appears once after End"
            );
            shell.expect_no_target("Stop sync", "the request has finished");
            assert_eq!(shell.read_run(|run| run.close_block()), None);
            let size = shell.expect_unclipped("run-ended-panel-body").size;
            crate::gui::pages::party::tests::check_dismiss(
                shell,
                rest,
                crate::design::outcome::DISMISS_NAME,
            );
            let read = "The next sheet read failed.";
            on_run(shell, |run| {
                let who = index_in(run, PLAYER);
                run.sync_editor(who).unwrap().simulate_read_error(read);
            });
            assert!(shell.shows_text(read) && shell.has_text(|t| t.contains(rest)));
            shell.click(crate::design::outcome::DISMISS_NAME);
            assert_eq!(
                shell.read_run(|run| run.page.panel()),
                Panel::Log,
                "Dismiss leaves Log open"
            );
            size
        },
    );
    check_growth("run-sync-no-reply", no_reply);
}

/// Scenario `run-sync-states`: each sync state on its row, a linked row with sync off, and the
/// ended view with a conflict.
#[test]
fn run_sync_states() {
    use crate::combat_sync::SyncState;
    let mut shell = Shell::new("run-sync-states", Seed::Campaign);
    every_sync_state(&mut shell);
    shell.capture("run-sync-states__01-every-sync-state__1200x800");

    shell.update_app(|app| {
        app.encounters
            .simulate_sync_state("Sable Harrowgate", SyncState::Off);
    });
    shell.click("Sable Harrowgate");
    assert_eq!(selected(&mut shell), "Sable Harrowgate");
    shell.capture("run-sync-states__02-linked-row-sync-off__1200x800");

    shell.update_app(|app| {
        app.encounters
            .simulate_sync_state("Sable Harrowgate", SyncState::Error);
        app.encounters.simulate_sync_conflict("Iselle Marrowind");
    });
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    assert!(matches!(phase(&mut shell), Phase::Ended { .. }));
    // The ended view keeps the sync's choices and a way to stop it, or the run cannot close.
    assert!(
        shell.has_target("Stop sync") && !shell.has_target("Stop sync for Iselle Marrowind"),
        "the ended view shows the unsettled sync: {:?}",
        kit::probe::names()
    );
    let close = shell.expect_unclipped("Close fight");
    let why = shell
        .read_run(|run| run.close_reason())
        .expect("a conflict blocks closing");
    let reason = shell
        .text_bounds(|words| words == why)
        .expect("the close reason stays visible");
    assert!(reason.top() >= close.bottom());
    shell.capture("run-sync-states__03-ended-with-conflict__1200x800");

    // Keep Splat's value, stop the rest, and the ended run can close; Undo takes the end back, and
    // a new conflict shows on the strip of another page.
    let choice = conflict_choice(&mut shell, "Iselle Marrowind", false);
    shell.click(&choice);
    shell.click("Stop sync");
    shell.expect_unclipped("id:confirm-stop-sync");
    assert!(
        shell
            .has_text(|text| text.contains("Kestrel Dunmoor") && text.contains("Iselle Marrowind"))
    );
    shell.capture("run-sync-states__06-stop-group__1200x800");
    shell.click("id:confirm-stop-sync");
    assert!(
        shell.read_run(
            |run| !run.syncs().is_empty() && run.syncs().values().all(|sync| !sync.enabled)
        )
    );
    shell.click_starting("Undo: end fight");
    assert_eq!(phase(&mut shell), Phase::Running, "Undo takes the end back");
    shell.update_app(|app| {
        for (name, state) in SYNC_STATES {
            app.encounters.simulate_sync_state(name, state);
        }
        app.encounters.simulate_sync_conflict("Brannoch Vale");
    });
    shell.show_page(Page::Library);
    crate::gui::pages::library::tests::loaded(&mut shell);
    // The strip's link (`kit::status_link`) names its words as its target; it stands in view,
    // before Back to fight (the strip reads from its right edge).
    let back = shell.expect_bounds("Back to fight", "Back to fight");
    let (link, view) = kit::probe::find_in_view("Sync conflict: Brannoch Vale")
        .unwrap_or_else(|| panic!("the strip shows the conflict: {:?}", kit::probe::names()));
    assert!(
        view.contains(&link.center()) && link.right() < back.left(),
        "the strip’s conflict link {link:?} is in view {view:?}, before Back to fight {back:?}"
    );
    shell.capture("run-sync-states__04-conflict-on-strip__1200x800");

    let mut shell = Shell::small("run-sync-states", Seed::Campaign);
    every_sync_state(&mut shell);
    shell.capture("run-sync-states__01-every-sync-state__960x640");
}

// ---------------------------------------------------------------------------------------------
// run-add-creature

const FIELD: &str = "Find or name a creature";

fn arrivals_made_up(shell: &mut Shell) {
    open_saved(shell, RUN);
    on_run(shell, Run::show_arrivals);
    assert!(shell.read_run(|run| run.page.panel() == Panel::Groups));
}

/// Arrivals' Find a group: the group named `name` is chosen, and shows as a row.
fn choose_group(shell: &mut Shell, name: &str) {
    shell.click("Find a group");
    shell.fixture_text(name);
    shell.press("enter");
    assert!(
        shell.has_target(&format!("Initiative total for {name}")),
        "{name} is chosen: {:?}",
        kit::probe::names()
    );
}

/// The target `name` in the run panel ends clear of the scroll bar's lane at the window's
/// right (the page's `M` gutter, then the track).
fn clear_of_bar(shell: &mut Shell, name: &str) {
    let right = shell
        .bounds(name)
        .unwrap_or_else(|| panic!("{name}"))
        .right();
    let edge = shell.size().width - crate::gui::theme::M - crate::gui::theme::SCROLL_BAR_WIDTH;
    assert!(
        right <= edge,
        "{name} ends at {right:?}, under the bar from {edge:?}"
    );
}

/// Exercise the real search, Show all, keyboard scroll and validation at library scale.
fn search_large_catalogue(shell: &mut Shell) {
    use crate::encounter_run::ad_hoc::{CANDIDATES_EXAMINED, MATCHES_MADE, MATCHES_REQUESTED};
    use crate::test_support::{CachedWork, Counts};
    use std::cell::Cell;

    let indexed = || splat_content::matching::DOCUMENTS_TOKENISED.with(Cell::get);
    let before = indexed();
    shell.update_app(|app| {
        app.encounters.simulate_run_creatures(
            (0..100)
                .map(|n| format!("Quill {n:02}"))
                .chain((100..100_000).map(|n| format!("Mimic {n}"))),
        );
    });
    assert!(
        indexed() - before >= 100_000,
        "the large catalogue was indexed"
    );
    let before = indexed();
    // Count verification of long phrases inside the index as well as ranking in Run.
    let examined = || {
        splat_content::matching::NAMES_TESTED.with(Cell::get) + CANDIDATES_EXAMINED.with(Cell::get)
    };
    let candidates = CachedWork::start("Arrivals candidates", shell, |_| Counts {
        reached: MATCHES_REQUESTED.with(Cell::get),
        work: examined(),
    });
    shell.type_in(FIELD, "m");
    let many = shell.read_run(|run| run.creature_matches().0.len());
    let broad = candidates.warm(shell, many >= 99_900, 1).unwrap();
    assert!(
        broad.work < 64,
        "a common letter reads too many names: {broad:?}"
    );
    let typed = candidates
        .refresh(shell, 1, |shell| {
            shell.replace_in(FIELD, "quill");
            shell.has_target("Show all 100") && shell.read_run(Run::creature_add).made_up
        })
        .unwrap();
    assert!(
        typed.work < 320,
        "five keys searched too many creatures: {typed:?}"
    );
    candidates
        .steady(shell, |shell| {
            shell.click("Show all 100");
            shell.click(FIELD);
            shell.press("pagedown pagedown pagedown pagedown");
            shell.frame_cost(3);
            let at = shell
                .read(|root| root.pages.run.creature_keys.active(100))
                .unwrap();
            let quill = format!("Quill {at:02} · ");
            at >= 20
                && kit::probe::names()
                    .iter()
                    .any(|name| name.starts_with(&quill))
        })
        .unwrap();

    let exact = candidates
        .refresh(shell, 1, |shell| {
            shell.type_text(" 99");
            shell.has_target("id:run-creature-hp-11")
        })
        .unwrap();
    assert!(
        exact.work <= 36,
        "two digits narrow to ten names and one: {exact:?}"
    );
    candidates
        .steady(shell, |shell| {
            shell.frame_cost(3);
            shell.type_in("New creature HP", "17");
            shell.has_target("Add Quill 99 to the initiative list")
        })
        .unwrap();
    shell.press("ctrl-a backspace");
    shell.click(FIELD);
    shell.press("end");
    let made = || MATCHES_MADE.with(Cell::get);
    let before_miss = made();
    let before_candidates = examined();
    shell.type_text("x");
    assert_eq!(
        made() - before_miss,
        1,
        "one search even when nothing matches"
    );
    assert_eq!(
        examined(),
        before_candidates,
        "the index rules out every name"
    );
    let miss = made();
    candidates
        .steady(shell, |shell| {
            shell.frame_cost(3);
            let add = shell.read_run(Run::creature_add);
            assert!(add.made_up && add.blocked().unwrap().contains("Type its HP"));
            shell.type_in("New creature HP", "19");
            shell.has_target("Add quill 99x to the initiative list")
        })
        .unwrap();
    assert_eq!(made(), miss, "a miss stays cached through HP edits");
    assert!(indexed() - before < 100_000, "no key rebuilt the catalogue");
    shell.press("ctrl-a backspace");
    shell.click("Clear the creature search");
}

/// A package change can change the answer without changing the query. Two packages can
/// supply Wolf. Add must wait for an explicit choice of source.
fn package_wolves(shell: &mut Shell) {
    let path = shell.read_app(|app| {
        app.campaigns.modules()[0]
            .path
            .join("Creatures/Cinder Wolf.md")
    });
    let original = std::fs::read_to_string(&path).unwrap();
    let change = |shell: &mut Shell, name: &str| {
        let edited = original.replace("Cinder Wolf", name);
        splat_campaign::file_batch::outside::write(&path, edited).unwrap();
        shell.update_app(|app| {
            let campaign = app.campaigns.active_campaign().unwrap();
            app.encounters
                .refresh_now(&campaign, app.campaigns.modules());
        });
    };
    let module = crate::fixtures::module_entry_id("cinder_wolf");
    let (before, _) = shell.read_run(Run::creature_matches);
    assert_eq!(before.exact, 1);
    let builtin = before[0].entry.id;
    change(shell, "Wolf");
    let (wolves, _) = shell.read_run(Run::creature_matches);
    assert_eq!(
        wolves.exact, 2,
        "a package refresh adds the second whole match"
    );
    let mut ids = [builtin, module];
    ids.sort();
    assert_eq!([wolves[0].entry.id, wolves[1].entry.id], ids);
    shell.screen_reader();
    for wolf in wolves.iter().take(2) {
        let label = format!("Wolf · {}", wolf.detail);
        assert_eq!(
            shell.accessible("ListBoxOption", &label)["selected"].as_bool(),
            Some(false)
        );
    }
    shell.capture("run-add-creature__09b-two-sources__1200x800");
    let hp = |id| if id == module { 22 } else { 11 };
    let before = count(shell);
    assert!(shell.shows_text("Several creatures have this name. Choose one from the list."));
    shell.type_in("New creature HP", "99");
    shell.press("enter");
    assert_eq!(count(shell), before, "HP alone cannot choose a source");
    shell.press("ctrl-a backspace");
    shell.click(FIELD);
    shell.press("down enter");
    assert!(shell.shows_text(&wolves[0].detail));
    assert!(shell.has_target(&format!("id:run-creature-hp-{}", hp(ids[0]))));
    let add = |shell: &mut Shell, id| {
        let at = count(shell);
        shell.click("Add Wolf to the initiative list");
        shell.read_run(|run| {
            let wolf = &run.state().participants[at];
            assert_eq!((wolf.definition.id, wolf.max_hp), (id, Some(hp(id))));
            if id == module {
                assert_eq!(
                    wolf.definition.fields["splat_run_source_path"].as_str(),
                    path.to_str()
                );
            }
        });
        on_run(shell, Run::undo);
        on_run(shell, Run::show_arrivals);
    };
    add(shell, ids[0]);
    shell.type_in(FIELD, "wolf");
    shell.press("down down enter");
    assert!(shell.has_target(&format!("id:run-creature-hp-{}", hp(ids[1]))));
    add(shell, ids[1]);
    shell.type_in(FIELD, "Cinder Wolf");
    assert!(shell.read_run(Run::creature_add).made_up);
    change(shell, "Cinder Wolf");
    assert!(shell.has_target("id:run-creature-hp-22"));
    let add = shell.read_run(Run::creature_add);
    assert!(!add.made_up && add.blocked().is_none());
}

/// Scenario `run-add-creature`: Arrivals empty, a made-up creature from its HP to its row, a found
/// creature, every match, and a group whose Add waits for a total.
#[test]
fn run_add_creature() {
    let mut shell = Shell::new("run-add-creature", Seed::Groups);
    arrivals_made_up(&mut shell);
    for name in ["Goblin Wave", "Rival Team"] {
        choose_group(&mut shell, name);
    }
    shell.capture("run-add-creature__01-arrivals-empty__1200x800");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("7");
    assert_eq!(
        shell.read_run(|run| run.page.panel()),
        Panel::Reference,
        "typing damage shows the selected participant"
    );
    shell.expect_bounds("Amount", "the typed amount is visible");
    shell.press("ctrl-a backspace");
    shell.press("ctrl-g");

    shell.type_text("Mist");
    shell.press("escape");
    assert!(shell.read_run(|run| run.ad_hoc.query.is_empty() && run.page.panel() == Panel::Groups));
    shell.press("escape");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
    shell.type_text("8");
    assert_eq!(shell.read_run(|run| run.amount().to_owned()), "8");
    shell.press("escape ctrl-g");
    search_large_catalogue(&mut shell);
    let search_width = shell.expect_unclipped(FIELD).size.width;
    shell.click(FIELD);
    shell.type_text("Ghost of the Mill");
    assert_eq!(shell.expect_unclipped(FIELD).size.width, search_width);
    assert!(shell.read_run(|run| run.creature_add().made_up));
    shell.capture("run-add-creature__02-arrivals-made-up-needs-hp__1200x800");
    let before_add = shell.expect_unclipped("id:run-creature-add");
    let count_x = shell.expect_unclipped("New creature count").left();
    shell.type_in("New creature HP", "50");
    shell.press("escape");
    assert!(
        shell.read_run(|run| run.ad_hoc.hp.is_empty() && run.ad_hoc.query == "Ghost of the Mill")
    );
    shell.press("escape");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
    shell.press("ctrl-g");
    assert_eq!(
        shell.read_run(|run| run.ad_hoc.query.clone()),
        "Ghost of the Mill"
    );

    for (field, words) in [
        ("New creature HP", "22"),
        ("New creature AC", "14"),
        ("New creature initiative total", "9"),
    ] {
        shell.click(field);
        shell.type_text(words);
    }
    assert!(shell.read_run(|run| run.creature_add().blocked().is_none()));
    shell.capture("run-add-creature__03-arrivals-made-up-ready__1200x800");
    assert_eq!(
        (
            shell.expect_unclipped("id:run-creature-add").top(),
            shell
                .expect_unclipped("New creature initiative total")
                .left()
        ),
        (before_add.top(), count_x),
        "the Add button stays in place and the first fields align"
    );

    let before = count(&mut shell);
    let log = shell.read_run(Run::log_len);
    shell.type_text("x");
    shell.press("enter");
    assert_eq!(
        count(&mut shell),
        before,
        "Enter cannot roll for a malformed initiative"
    );
    shell.click("id:run-creature-add");
    assert_eq!(
        count(&mut shell),
        before,
        "a malformed initiative cannot roll"
    );
    assert_eq!(shell.read_run(Run::log_len), log);
    assert_eq!(shell.read_run(|run| run.ad_hoc.total.clone()), "9x");
    assert!(shell.has_text(|words| words.contains("Enter a whole number")));
    shell.capture("run-add-creature__03b-invalid-total__1200x800");
    shell.click("New creature initiative total");
    shell.press("end backspace");
    shell.click("Add Ghost of the Mill to the initiative list");
    assert_eq!(count(&mut shell), before + 1, "the ghost joins");
    let result = shell.expect_unclipped("run-creature-result");
    assert!(result.top() >= shell.expect_unclipped(FIELD).bottom());
    assert!(result.bottom() <= shell.expect_unclipped("Find a group").top());
    shell.capture("run-add-creature__04-arrivals-made-up-added__1200x800");

    select(&mut shell, "Ghost of the Mill");
    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    // Nine rows fit the roster: nothing scrolls and no line says what is out of view.
    let end = shell.read(|root| f32::from(root.pages.run.roster_scroll.max_offset().y));
    assert!(end < 1.0, "the roster of nine scrolls by {end}");
    shell.capture("run-add-creature__05-made-up-creature-sheet__1200x800");

    let ghost = index(&mut shell, "Ghost of the Mill");
    on_run(&mut shell, |run| run.run_command(Command::Damage(ghost, 5)));
    assert_eq!(
        shell.read_run(|run| run.state().participants[ghost].hp()),
        Some(17)
    );
    shell.capture("run-add-creature__06-made-up-creature-after-damage__1200x800");
    on_run(&mut shell, Run::undo);

    on_run(&mut shell, Run::show_arrivals);
    shell.click(FIELD);
    shell.type_text("wolf");
    let (matches, _) = shell.read_run(|run| run.creature_matches());
    assert!(matches.len() > 1, "wolf finds several creatures");
    for name in [
        "Clear the creature search",
        "Add Goblin Wave to the initiative list",
    ] {
        clear_of_bar(&mut shell, name);
    }
    shell.capture("run-add-creature__07-arrivals-found__1200x800");

    // The matches are a key list: Down in the search goes to the second match (the first is the
    // start), and Enter picks it, as a press does.
    shell.press("down down enter");
    let second = matches[1].entry.name.clone();
    assert_eq!(
        shell.read_run(|run| run
            .ad_hoc
            .picked
            .as_ref()
            .map(|picked| picked.entry.name.clone())),
        Some(second),
        "Down, Down and Enter pick the second match"
    );
    on_run(&mut shell, |run| run.ad_hoc.picked = None);

    // A row is known by its creature's entry: two creatures that read the same (name, CR, HP,
    // AC and source) but are two entries are two rows, and the keys reach each one.
    let hounds = [
        splat::character::stable_id("visual:note:twin-hound-1"),
        splat::character::stable_id("visual:note:twin-hound-2"),
    ];
    shell.update(move |root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        for (at, id) in hounds.iter().enumerate() {
            let relative = format!("Notes/Twin Hound {at}.md");
            let fields = format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: Twin Hound\nsplat_creature: {{size: medium, type: beast}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n"
            );
            let text = splat::content::formats::fixture(&relative, &fields, "").unwrap();
            crate::test_support::write_note_fixture(&campaign.path, &relative, None, &text)
                .unwrap();
        }
        let modules = root.app.campaigns.modules().to_vec();
        root.app.encounters.refresh_now(&campaign, &modules);
    });
    on_run(&mut shell, |run| run.ad_hoc.query = "twin hound".to_owned());
    shell.click(FIELD);
    let (twins, _) = shell.read_run(|run| run.creature_matches());
    assert_eq!(twins.len(), 2, "both hounds match");
    assert_eq!(
        (twins[0].entry.name.as_str(), &twins[0].detail),
        (twins[1].entry.name.as_str(), &twins[1].detail),
        "the two rows read the same"
    );
    // The matches are kept by the search words and the catalogue: frames with neither changed
    // search no creature again.
    let made = || crate::encounter_run::ad_hoc::MATCHES_MADE.with(std::cell::Cell::get);
    let before = made();
    shell.frame_cost(3);
    assert_eq!(
        made(),
        before,
        "frames with the same words and catalogue keep the matches"
    );
    shell.press("down down enter");
    assert_eq!(
        shell.read_run(|run| run.ad_hoc.picked.as_ref().map(|picked| picked.entry.id)),
        Some(twins[1].entry.id),
        "Down, Down and Enter pick the second of two rows that read the same"
    );
    on_run(&mut shell, |run| run.ad_hoc.picked = None);

    // A long search builds only the rows in view, and a move brings the active row into view.
    let (matches, found) = on_run(&mut shell, |run| {
        run.ad_hoc.query = "e".to_owned();
        run.ad_hoc.show_all = Some("e".to_owned());
        run.creature_matches()
    });
    assert!(found > 30, "e finds many creatures: {found}");
    let ids: std::collections::HashSet<String> = matches
        .iter()
        .map(|creature| format!("{} · {}", creature.entry.name, creature.detail))
        .collect();
    shell.click(FIELD);
    let drawn = kit::probe::names()
        .into_iter()
        .filter(|name| ids.contains(name))
        .count();
    assert!(
        (1..=12).contains(&drawn),
        "only the rows in view are built: {drawn} of {found}"
    );
    for _ in 0..4 {
        shell.press("pagedown");
    }
    let active = shell
        .read(|root| root.pages.run.creature_keys.active(found))
        .expect("an active row");
    assert!(active >= 20, "Page Down moved far: row {active}");
    let name = matches[active].entry.name.clone();
    shell.expect_bounds(
        &format!("{name} · {}", matches[active].detail),
        &format!("the active row {name} is in view"),
    );
    on_run(&mut shell, |run| {
        run.ad_hoc.query = "wolf".to_owned();
        run.ad_hoc.show_all = None;
    });
    shell.click_starting("Wolf · ");
    assert!(shell.read_run(|run| run.ad_hoc.picked.is_some()));
    // The chosen Wolf's HP is the new default.
    assert!(
        shell.has_target("id:run-creature-hp-11"),
        "HP shows the Wolf’s 11: {:?}",
        kit::probe::names()
    );
    shell.type_in("New creature count", "2");
    // A group's name shows whole while the heading has room for it (`Rival Team`).
    let title = shell.expect_bounds("Arrivals title of Rival Team", "Rival Team’s title");
    let whole = shell.read_window(|window, _| {
        crate::gui::kit::measure::width(window, crate::gui::theme::Type::Strong, "Rival Team")
    });
    assert!(
        title.size.width >= whole,
        "Rival Team’s title is {:?} wide for {whole:?}",
        title.size.width
    );
    shell.capture("run-add-creature__08-arrivals-found-chosen__1200x800");
    shell.type_in("New creature initiative total", "-");
    shell.click("Choose another creature");
    assert_eq!(
        shell.read_run(|run| (run.ad_hoc.count.clone(), run.ad_hoc.total.clone())),
        ("2".into(), "-".into())
    );
    shell.click(FIELD);
    shell.type_text("wolf");
    shell.click_starting("Wolf · ");
    assert!(shell.read_run(|run| run.creature_add().blocked().is_some()));
    shell.click("Close Add to fight");
    shell.press("ctrl-g");
    shell.click("Reset to defaults");
    assert!(
        shell.read_run(|run| run.ad_hoc.picked.is_some() && !run.ad_hoc.has_overrides()),
        "reset removes retained edits and keeps the new source"
    );
    shell.type_in("New creature count", "2");

    let before = count(&mut shell);
    shell.click("Add Wolf to the initiative list");
    assert_eq!(count(&mut shell), before + 2, "two wolves join");
    on_run(&mut shell, Run::show_arrivals);
    shell.click(FIELD);
    shell.type_text("wolf");
    shell.capture("run-add-creature__09-arrivals-found-all__1200x800");
    package_wolves(&mut shell);

    // A group whose first member has no initiative bonus: its Add waits for a typed total.
    const RIDERS: &str = "Mist Riders";
    let mut shell = Shell::new("run-add-creature", Seed::Groups);
    shell.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        let rider = splat::character::stable_id("visual:note:mist-rider");
        for (relative, fields) in [
            (
                "Notes/Mist Rider.md".to_owned(),
                format!(
                    "splat_id: {rider}\nsplat_kind: creature\nsplat_name: Mist Rider\nsplat_creature: {{size: medium, type: undead}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n"
                ),
            ),
            (
                format!("Encounter Groups/{RIDERS}.md"),
                format!(
                    "splat_id: {}\nsplat_kind: encounter_group\nsplat_name: {RIDERS}\nsplat_encounter_group:\n  side: rivals\n  members:\n  - creature: {{id: {rider}}}\n    count: 2\n",
                    splat::character::stable_id("visual:group:mist-riders")
                ),
            ),
        ] {
            let text = splat::content::formats::fixture(&relative, &fields, "").unwrap();
            crate::test_support::write_note_fixture(&campaign.path, &relative, None, &text).unwrap();
        }
    });
    arrivals_made_up(&mut shell);
    let waits = shell.read_run(|run| {
        let group = run
            .groups
            .as_ref()
            .unwrap()
            .iter()
            .find(|group| group.name == RIDERS)
            .unwrap();
        run.add_waits_words(group).unwrap()
    });
    assert!(
        !shell.has_text(|text| text.contains(&waits)),
        "a hidden group takes no room"
    );
    choose_group(&mut shell, RIDERS);
    let add = format!("Add {RIDERS} to the initiative list");
    let reason = shell
        .text_bounds(|text| text == waits)
        .expect("the visible row explains its own wait");
    assert!(reason.top() >= shell.expect_unclipped(&add).bottom());
    assert!(
        kit::probe::names()
            .iter()
            .any(|name| name.starts_with("id:run-arrival-total-") && name.ends_with("-Total"))
    );
    shell.capture("run-add-creature__11-arrivals-add-waits-for-a-total__1200x800");

    let mut shell = Shell::small("run-add-creature", Seed::Groups);
    arrivals_made_up(&mut shell);
    choose_group(&mut shell, "Goblin Wave");
    shell.click(FIELD);
    shell.type_text("Ghost of the Mill");
    for name in [
        "Clear the creature search",
        "Add Goblin Wave to the initiative list",
    ] {
        clear_of_bar(&mut shell, name);
    }
    shell.capture("run-add-creature__02-arrivals-made-up-needs-hp__960x640");
    assert_eq!(
        shell.expect_unclipped("New creature AC").top(),
        shell.expect_unclipped("New creature count").top(),
        "Count, HP and AC fit in the first row"
    );
}

// ---------------------------------------------------------------------------------------------
// run-edge-states

const LONG_EFFECT: &str =
    "Wreathed in the cinders of the old shrine, so every light within thirty feet burns low";
const EDGE_TARGET: &str = "Kestrel Dunmoor";

fn long_effect(shell: &mut Shell) {
    open_saved(shell, RUN);
    select(shell, EDGE_TARGET);
    on_run(shell, Run::open_conditions_tab);
    shell.click("Other effect");
    shell.fixture_text(LONG_EFFECT);
    shell.click("id:run-other-effect-add");
    assert!(
        row_text(shell, EDGE_TARGET).contains("Wreathed"),
        "the effect joins the row"
    );
}

/// The same long effect and condition controls beside the roster at each width.
#[test]
fn run_conditions_layout() {
    let views = crate::gui::harness::layout(
        "run-conditions",
        Seed::Campaign,
        |shell| {
            rolls_tiles(shell);
            let before = shell.expect_unclipped("Rule: Poisoned");
            shell.click_starting("Bite");
            assert_eq!(
                shell.expect_unclipped("Rule: Poisoned"),
                before,
                "aiming keeps conditions still"
            );
            let chance = shell.read_run(|run| run.row_badge(index_in(run, TARGET)).unwrap());
            let hit = shell.expect_unclipped(&format!("{TARGET} · {chance}"));
            let header = shell
                .text_bounds(|text| text.split_whitespace().collect::<String>() == "HIT")
                .expect("odds replace PP");
            assert_eq!(hit.left(), header.left());
            let size = shell.size();
            shell.capture(&format!(
                "run-conditions__aiming__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            shell.click("Stop");
            select(shell, EDGE_TARGET);
            let before = shell.expect_unclipped(EDGE_TARGET);
            on_run(shell, |run| {
                run.run_command(Command::Condition(run.page.selected(), LONG_EFFECT.into()));
                run.open_conditions_tab();
            });
            assert_eq!(
                shell.expect_unclipped(EDGE_TARGET),
                before,
                "an effect cannot move the target"
            );
        },
        |shell| {
            if shell.size().width == px(1920.) {
                assert!(
                    shell.has_target("Wreathed in the cinders…"),
                    "desktop keeps the second effect"
                );
            }
            let first = shell.expect_unclipped("Blinded");
            let second = shell.expect_unclipped("Charmed");
            assert!(first.right() <= second.left());
            // A focused button has an inset ring. The action centres still align.
            assert_eq!(first.center().y, second.center().y);
            let remove = shell.expect_bounds("Remove", "the effect has its own row");
            let last = shell.expect_bounds("Unconscious", "the last standard condition");
            let field = shell.expect_bounds("Other effect", "a new effect");
            assert!(last.bottom() <= remove.top() && remove.bottom() <= field.top());
            shell.scroll_into_view("Remove");
            shell.expect_unclipped("Remove");
            let id = shell
                .read_run(|run| super::panel::body_id(run, run.page.panel(), run.page.selected()));
            let height = shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size.height);
            let width = shell.expect_unclipped(EDGE_TARGET).size.width;
            shell.click_through(&["id:run-dock-conditions", ATTACKER]);
            shell.click_starting("Bite");
            let size = shell.size();
            shell.capture(&format!(
                "run-conditions__aiming-with-effects__{}x{}",
                f32::from(size.width),
                f32::from(size.height)
            ));
            if size.width == px(1920.) {
                assert!(
                    shell.has_target("Wreathed in the cinders…"),
                    "aiming keeps the second effect"
                );
            }
            (width, height)
        },
    );
    assert!(views.desktop.0 > views.compact.0 && views.full_4k.0 >= views.desktop.0);
    assert!(views.narrow.1 > views.minimum.1 && views.tall.1 > views.desktop.1);
}

/// Keep the same controls and roster while opening and cancelling the end step.
#[test]
fn fight_phases_layout() {
    let check_back = |shell: &mut Shell| {
        let rail = shell.read_root_window(|root, window, cx| root.rail_width(window, cx));
        let back = shell.expect_unclipped("View encounters");
        assert!(
            back.left() >= rail,
            "View encounters reaches into the rail: {back:?}"
        );
        let exit = if phase(shell) == Phase::Running {
            "Pause fight"
        } else {
            "Close fight"
        };
        let action = shell.expect_unclipped(exit);
        assert!(
            (action.left() - back.left()).abs() <= crate::gui::theme::M,
            "fight exit starts the action line: {action:?} {back:?}"
        );
    };
    let panels = crate::gui::harness::layout(
        "fight-phases",
        Seed::Groups,
        |shell| {
            let capture = |shell: &mut Shell, step: &str| {
                let size = shell.size();
                shell.capture(&format!(
                    "fight-phases__{step}__{}x{}",
                    f32::from(size.width),
                    f32::from(size.height)
                ));
            };
            start(shell, SHRINE);
            check_back(shell);
            for name in ["Log", "Prep", "Close fight", "Add to fight"] {
                shell.expect_unclipped(name);
            }
            shell.expect_unclipped("Add to fight…");
            shell.expect_unclipped("Sync on · Not connected");
            capture(shell, "01-setup");
            open_saved(shell, RUN);
            check_back(shell);
            shell.click("Add to fight");
            choose_group(shell, "Goblin Wave");
            shell.click(FIELD);
            shell.fixture_text("Ghost of the Mill");
            shell.expect_unclipped("Clear the creature search");
            capture(shell, "02-add");
            shell.click("Close Add to fight");
            let row =
                shell.read_run(|run| run.state().participants[run.state().order[0]].name.clone());
            shell.click(&row);
            shell.click("Correct");
            shell.click("DM note");
            shell.fixture_text("Holds the door");
            let note = shell.expect_unclipped("DM note");
            let add = shell.expect_unclipped("Add note");
            assert!(
                note.right() <= add.left()
                    && note.top() < add.bottom()
                    && add.top() < note.bottom()
            );
            capture(shell, "03-note");
            shell.press("enter");
            shell.click("Close Correct");
            let roster = shell.read(|root| root.pages.run.roster_scroll.bounds());
            shell.click_through(&["End fight…"]);
            shell.fixture_text("Fled");
            assert_eq!(
                shell.read(|root| root.pages.run.roster_scroll.bounds()),
                roster
            );
            shell.expect_unclipped("Outcome");
            shell.expect_unclipped("Back to fight");
            capture(shell, "04-outcome");
            shell.press("enter");
            assert!(shell.read_run(Run::ended));
        },
        |shell| {
            check_back(shell);
            for name in ["Log", "Prep", "Close fight", "Copy log", "Close Log"] {
                shell.expect_unclipped(name);
            }
            for word in ["AC", "PP", "HP"] {
                assert!(
                    shell.has_text(|text| text.replace('\u{200a}', "") == word),
                    "the read-only roster keeps {word}"
                );
            }
            let name = shell.expect_unclipped("Name of Sable Harrowgate");
            let needed = shell.read_window(|window, _| {
                super::measure::width_at(
                    window,
                    crate::gui::theme::Type::Name,
                    Some(px(crate::gui::theme::RUN_COMPACT.name)),
                    "Sable Harrowgate",
                )
            });
            assert!(
                name.size.width >= needed + px(8.0),
                "a wider roster lost the surname: {name:?}"
            );
            let undo = shell.expect_unclipped("id:run-undo");
            let edge = shell.expect_unclipped("Prep");
            assert!(
                (undo.right() - edge.right()).abs() <= crate::gui::theme::M,
                "Undo and Prep share the right edge: {undo:?} {edge:?}"
            );
            shell.expect_unclipped("run-ended-panel-body").size
        },
    );
    assert!(
        panels.narrow.height > panels.minimum.height && panels.tall.height > panels.desktop.height
    );
    assert!(
        panels.desktop.width >= panels.compact.width && panels.full_4k.width >= panels.tall.width
    );
}

/// Scenario `run-edge-states`: a long effect, Conc on and off with its Undo, every row absent,
/// the run changed on disk, the close dialog while not saved, and saving it as a new run.
#[test]
fn run_edge_states() {
    let mut shell = Shell::new("run-edge-states", Seed::Campaign);
    long_effect(&mut shell);
    shell.capture("run-edge-states__01-long-effect-text__1200x800");

    let at = index(&mut shell, EDGE_TARGET);
    on_run(&mut shell, |run| {
        run.run_command(Command::Concentration(at, true))
    });
    assert!(shell.read_run(|run| run.state().participants[at].concentrates()));
    shell.capture("run-edge-states__02-start-concentration-undo__1200x800");
    on_run(&mut shell, |run| {
        run.run_command(Command::Concentration(at, false))
    });
    assert!(!shell.read_run(|run| run.state().participants[at].concentrates()));
    shell.capture("run-edge-states__03-stop-concentration-undo__1200x800");

    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    shell.click("Conditions for this participant");
    assert_eq!(
        shell.read_run(|run| run.page.panel()),
        Panel::Conditions,
        "the full effect is read in Conditions"
    );
    shell.capture("run-edge-states__04-full-effect-in-conditions__1200x800");

    let all = count(&mut shell);
    on_run(&mut shell, |run| {
        for at in 0..all {
            run.select(at);
            run.run_command(Command::Presence(at, false));
        }
    });
    assert!(shell.read_run(|run| run.state().participants.iter().all(|p| !p.present)));
    assert!(shell.read_run(|run| run.current().is_none()));
    shell.expect_no_target("id:run-turn-name", "there is no current turn");
    let crowded = shell.expect_unclipped(EDGE_TARGET);
    let absent = format!("{} Absent", crate::gui::icons::ABSENT);
    assert!(
        kit::probe::find_all(&absent)
            .iter()
            .any(|label| crowded.contains(&label.center())),
        "Kestrel’s conditions leave her attendance visible"
    );
    assert!(
        shell.shows_text("Choose Mark present from a row menu."),
        "show how to resume the fight"
    );
    shell.capture("run-edge-states__05-all-absent__1200x800");
    shell.show_page(Page::Encounters);
    assert!(shell.shows_text("Nobody present"));
    let before = shell.read_run(|run| (run.state().round, run.error.clone()));
    let next = shell.expect_unclipped("id:run-strip-next-turn");
    shell.click_at(next.center());
    assert_eq!(
        shell.read_run(|run| (run.state().round, run.error.clone())),
        before,
        "a blocked turn never reaches the run"
    );
    shell.click("Back to fight");
    on_run(&mut shell, |run| {
        for at in 0..all {
            run.run_command(Command::Presence(at, true));
        }
    });

    let path = shell.read_run(|run| run.path().unwrap().to_path_buf());
    let change_on_disk = |shell: &mut Shell, path: &std::path::Path, damage: &str| {
        let text = std::fs::read_to_string(path).expect("read the run") + "\n";
        splat_campaign::file_batch::outside::write(path, text).expect("change the run on disk");
        shell.click(EDGE_TARGET);
        shell.type_text(damage);
        shell.press("enter");
        assert!(
            shell.poll_until(100, |shell| shell.read_run(Run::has_disk_conflict)),
            "the run sees the file changed on disk at {path:?}"
        );
    };
    change_on_disk(&mut shell, &path, "3");
    shell.capture("run-edge-states__06-changed-on-disk__1200x800");

    shell.click_through(&["Pause fight"]);
    assert!(shell.has_target("Save as a new file and pause"));
    shell.capture("run-edge-states__07-close-while-not-saved__1200x800");
    let id = shell.read_run(Run::id);
    let directory = path.parent().unwrap();
    let moved = directory.with_file_name("Moved runs");
    crate::gui::pages::sessions::tests::move_run_outside(directory, &moved);
    shell.click("Save as a new file and pause");
    assert!(shell.read_run(|run| run.id() == id && run.has_disk_conflict() && run.closing()));
    assert!(
        shell.has_text(|words| words.contains("could not save a new file")
            && words.contains(&directory.display().to_string())
            && words.contains("try again"))
    );
    crate::gui::pages::sessions::tests::move_run_outside(&moved, directory);

    // Escape keeps the run, Replace saves over the changed file; a second change on disk is saved
    // as a new run beside it; a third, to the new file, opens the same close choices for it.
    shell.press("escape");
    assert!(!shell.has_target("Back to fight"), "Escape keeps the run");
    assert!(shell.has_text(|words| words.contains("could not save a new file")));
    shell.click("Replace the file with this fight");
    assert!(shell.read_run(|run| run.copy_failure.is_none()));
    assert!(!shell.read_run(Run::has_disk_conflict));
    change_on_disk(&mut shell, &path, "1");
    shell.click("Save as a new file");
    let new_path = shell
        .read_run(|run| run.path().map(std::path::Path::to_path_buf))
        .expect("the new run’s file");
    assert!(
        new_path != path && new_path.exists(),
        "Save as a new file saves beside the changed file: {new_path:?}"
    );
    let before = std::fs::read_to_string(&new_path).expect("read the new run");
    change_on_disk(&mut shell, &new_path, "1");
    shell.click_through(&["Pause fight"]);
    assert!(shell.has_target("Save as a new file and pause"));
    shell.capture("run-edge-states__08-save-new-run-before-close__1200x800");

    // 09: Save as a new file and pause keeps the other file as it was and closes the run; the
    // paused runs show the recovery copy's number and mark the kept file Changed on disk.
    shell.click("Save as a new file and pause");
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "the run closes: {:?}",
        shell.read_app(|app| app.encounters.run().map(|run| (
            run.id(),
            run.error.clone(),
            run.draft_fields()
        )))
    );
    assert_eq!(
        std::fs::read_to_string(&new_path).expect("the changed file"),
        before + "\n",
        "the changed file is kept as it was"
    );
    // Both files left behind have changed on disk. The first recovery copy
    // keeps its number before the warning. Check each file against its own Resume.
    let shown = shell.texts();
    let original = shell.expect_unclipped(&format!("id:resume:{}", path.display()));
    let kept = shell.expect_unclipped(&format!("id:resume:{}", new_path.display()));
    let resumes = kit::probe::find_all("Resume fight");
    let newest = resumes
        .into_iter()
        .min_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
        .expect("a paused run");
    let changed = crate::design::save_row::SaveWord::ChangedOnDisk.words();
    let preserved = format!("Copy 1\u{a0}· {changed}");
    for (words, row) in [
        (changed, original),
        (preserved.as_str(), kept),
        ("Copy 2", newest),
    ] {
        assert!(
            shown.iter().any(|(text, seen)| (text == words
                || text.starts_with(&format!("{words}\u{a0}· ")))
                && (seen.center().y - row.center().y).abs() < row.size.height),
            "{words:?} is on its row at {row:?}: {:?}",
            shown.iter().map(|(text, _)| text).collect::<Vec<_>>()
        );
    }
    shell.capture("run-edge-states__09-saved-new-run-and-closed__1200x800");

    // 10: the first Resume fight opens the recovery copy closed last.
    shell.click_at(newest.center());
    let resumed = shell.read_run(|run| run.path().map(std::path::Path::to_path_buf));
    assert!(
        resumed
            .as_ref()
            .is_some_and(|copy| *copy != new_path && *copy != path),
        "Resume opens the recovery copy: {resumed:?}, not {new_path:?} or {path:?}"
    );
    assert!(
        shell.has_target("End fight…") && shell.has_target("Pause fight"),
        "End stays beside Pause fight"
    );
    shell.capture("run-edge-states__10-resumed-last-closed-copy__1200x800");

    let mut shell = Shell::small("run-edge-states", Seed::Campaign);
    long_effect(&mut shell);
    shell.capture("run-edge-states__01-long-effect-text__960x640");
    on_run(&mut shell, |run| {
        for at in 0..run.state().participants.len() {
            run.run_command(Command::Presence(at, false));
        }
    });
    shell.capture("run-edge-states__05-all-absent__960x640");
}

// ---------------------------------------------------------------------------------------------
// run-effects

const ISELLE: &str = "Iselle Marrowind";
const HOLD: &str = "Wis save DC 15 (Hold Person)";

fn effect(shell: &mut Shell, name: &str, words: &str) {
    let at = index(shell, name);
    on_run(shell, |run| {
        run.select(at);
        run.run_command(Command::Condition(at, words.to_owned()));
    });
}

fn effects_on_its_turn(shell: &mut Shell) -> String {
    open_saved(shell, RUN);
    let current = current_name(shell).expect("a turn");
    effect(shell, ISELLE, "Frightened");
    effect(shell, &current, "Bless 10 rounds");
    effect(shell, &current, &format!("{HOLD} on its turn"));
    assert!(row_text(shell, &current).contains("Bless 10"));
    current
}

/// Scenario `run-effects`: effects on the current row, uses and a recharge on rows, an effect beside
/// Lookup, and the effects in Conditions.
#[test]
fn run_effects() {
    let mut shell = Shell::new("run-effects", Seed::Campaign);
    let current = effects_on_its_turn(&mut shell);
    shell.capture("run-effects__01-effects-on-its-turn__1200x800");

    effect(&mut shell, ATTACKER, "Hexed until the hag dies");
    effect(&mut shell, ATTACKER, "Legendary actions 3 uses");
    effect(&mut shell, CASTER, "Fire Breath recharge 5-6");
    // The counts act from their rows, as the DM's clicks do.
    shell.click(&format!("Spend one use of Legendary actions of {ATTACKER}"));
    assert!(row_text(&mut shell, ATTACKER).contains("2 of 3"));
    shell.replace_in("Dice", "2d8");
    shell.click_through(&["Mark Fire Breath spent", "Roll 1d6. 5–6 makes it ready"]);
    assert!(row_text(&mut shell, CASTER).contains("Fire Breath"));
    assert!(
        shell.shows_text("Recharge d6") && shell.read_run(|run| run.dice == "2d8"),
        "identify the counter’s die and keep Dice"
    );
    shell.capture("run-effects__02-effects-on-rows__1200x800");

    // Beside Lookup: an effect added from Conditions.
    let _ = current;
    open_lookup(&mut shell);
    shell.type_text("frightened");
    select(&mut shell, ISELLE);
    effect(
        &mut shell,
        ISELLE,
        &format!("Frightened 10 rounds, end of {CASTER}’s turn"),
    );
    if !shell.lookup_open() {
        shell.press("ctrl-k");
    }
    assert!(shell.lookup_open());
    assert!(row_text(&mut shell, ISELLE).contains("Frightened 10"));
    shell.capture("run-effects__03-effects-beside-lookup__1200x800");

    shell.press("escape");
    // An effect on the caster's clock says whose turn moves it.
    effect(
        &mut shell,
        ISELLE,
        &format!("Hold Person 10 rounds, end of {CASTER}’s turn"),
    );
    on_run(&mut shell, Run::open_conditions_tab);
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    // Check the displayed roster targets. The model and the Conditions
    // panel know these effects even when the roster folds both away.
    shell.expect_unclipped("Rule: Frightened");
    shell.expect_unclipped("Wis save DC 15…");
    // Both formerly folded counts have room for the effect itself.
    shell.expect_unclipped("Bless");
    shell.expect_unclipped("Hold Person");
    let clock = format!("goes down at the end of {CASTER}’s turn");
    let before = shell.shows_text(&clock);
    shell.capture("run-effects__04-effects-in-conditions__1200x800");
    on_run(&mut shell, |run| run.page.show(Panel::Log));
    shell.capture("run-effects__05-log__1200x800");
    let caster = index(&mut shell, CASTER);
    on_run(&mut shell, |run| {
        for _ in 0..run.state().order.len() {
            let at = run.current();
            run.next_turn();
            if at == Some(caster) {
                break;
            }
        }
    });
    select(&mut shell, ISELLE);
    on_run(&mut shell, Run::open_conditions_tab);
    assert!(
        before && shell.shows_text(&clock) && shell.has_target("Frightened 9"),
        "Frightened counts down on the caster’s turn"
    );

    let mut shell = Shell::small("run-effects", Seed::Campaign);
    effects_on_its_turn(&mut shell);
    // The sync state notice stays whole on its line, clear of the roster: beside the
    // reminders it once gave way, wrapped and ran over the first row.
    let alert = shell.expect_unclipped("Start combat sync");
    let roster_top = shell.read(|root| root.pages.run.roster_scroll.bounds().top());
    assert!(
        alert.bottom() <= roster_top,
        "{alert:?} runs over the roster at {roster_top:?}"
    );
    shell.capture("run-effects__01-effects-on-its-turn__960x640");
    on_run(&mut shell, |run| run.page.show(Panel::Log));
    shell.capture("run-effects__05-log__960x640");
}

// ---------------------------------------------------------------------------------------------
// run-overrides

/// Scenario `run-overrides`: a changed creature's card in the run, and setup with its row.
#[test]
fn run_overrides() {
    let mut shell = Shell::new("run-overrides", Seed::Groups);
    open_saved(&mut shell, RUN_ARENA);
    shell.click("Rival Captain");
    shell.expect_bounds(
        "Add by hand: speed 40 ft",
        "the card lists the manual change",
    );
    crate::gui::pages::reader::entry::assert_quiet_frame(&mut shell, "the run reader");
    let changed = format!("{}\u{a0}", crate::gui::icons::CHANGED);
    assert!(
        kit::probe::names().iter().any(|name| {
            name.strip_prefix(&changed)
                .is_some_and(|words| words == "Changed" || words.ends_with("changes"))
        }),
        "the row marks the change: {:?}",
        kit::probe::names()
    );
    shell.capture("run-overrides__01-overridden-participant__1200x800");
    shell.click(
        Query::child("run-stat-block-actor_rival", "action-text-2", "+4,").role(gpui::Role::Link),
    );
    assert_eq!(
        shell.read_run(|run| run.card_roll().unwrap().flat),
        4,
        "the direct attack has the changed bonus"
    );
    assert!(
        shell.read_run(|run| {
            let rolled = run.card_roll().unwrap();
            rolled.natural.is_some()
                && rolled.headline().ends_with("to hit")
                && run.armed().is_none()
        }),
        "the attack number rolls a standalone attack"
    );
    shell.click_starting("1d6+3");
    assert_eq!(
        shell.read_run(|run| run.card_roll().unwrap().pieces[0].dice.clone()),
        "1d6+3",
        "the damage expression has the bonus without its average"
    );
    // The captain's attack through its tile and a target: the target row's roll words say,
    // on hover and as their name, the dice and the run change with the bonus it replaced.
    shell.click_starting("Scorching Sickle");
    assert!(
        shell.read_run(|run| run.armed().is_some()),
        "the attack arms"
    );
    let target = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .find(|p| p.name != "Rival Captain" && p.present)
            .map(|p| p.name.clone())
            .expect("a target")
    });
    shell.click(&target);
    // Its damage asks whether the cultist moved first.
    shell.click_starting("No · ");
    let detail = kit::probe::unique_name(|name| name.contains("to hit:"))
        .unwrap_or_else(|| panic!("the roll’s detail: {:?}", kit::probe::names()));
    assert!(
        detail.contains("+4 (changed from +3)"),
        "the run change and the bonus it replaced: {detail}"
    );
    shell.press("escape");

    start(&mut shell, &format!("Encounters/{RUN_ARENA}.md"));
    assert_eq!(phase(&mut shell), Phase::Setup);
    assert!(shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .any(|p| p.name == "Rival Captain")
    }));
    shell.capture("run-overrides__04-setup-with-a-changed-row__1200x800");

    let mut shell = Shell::small("run-overrides", Seed::Groups);
    open_saved(&mut shell, RUN_ARENA);
    let captain = "Rival Captain";
    let changes = kit::probe::unique_name(|name| {
        name.ends_with("\u{a0}changes") || name.ends_with("\u{a0}more")
    })
    .expect("a narrow row folds the captain’s bonuses");
    let hp = |shell: &mut Shell| {
        shell.read_run(|run| {
            [HERO, PLAYER, captain].map(|name| {
                let p = &run.state().participants[index_in(run, name)];
                p.hp().unwrap() + p.temporary_hp
            })
        })
    };
    let [a, b, c] = hp(&mut shell);
    shell.click(HERO);
    shell.press("ctrl-down space ctrl-up h 9");
    shell.click(&changes);
    assert!(
        shell.shows_text("Attack bonus: "),
        "the captain’s changes are readable"
    );
    shell.capture("run-overrides__05-inspect__960x640");
    shell.click("Close Correct");
    for action in ["Correct", "Tag"] {
        shell.right_click(captain);
        shell.click(Query::menu(action));
        shell.click("Close Correct");
    }
    shell.press("enter");
    assert_eq!(
        hp(&mut shell),
        [a - 4, b - 9, c],
        "inspection keeps the original split"
    );
    shell.click(captain);
    shell.press("ctrl-2");
    shell.click(HERO);
    shell.click("Roll damage");
    let pending = |shell: &mut Shell| {
        shell.read_run(|run| (run.save_caster(), run.targets(), run.amount().to_owned()))
    };
    let before = pending(&mut shell);
    shell.click(&changes);
    shell.press("escape");
    assert_eq!(
        pending(&mut shell),
        before,
        "inspection keeps the armed save"
    );

    let views = crate::gui::harness::layout(
        "run-interrupted",
        Seed::Groups,
        |shell| {
            open_saved(shell, RUN_ARENA);
            shell.click(captain);
            shell.press("ctrl-2");
            shell.click(PLAYER);
            shell.click("Roll damage");
            on_run(shell, |run| {
                run.simulate_sync_conflict(HERO);
                run.review_conflict(None);
            });
            if shell.size().width == px(960.) {
                assert!(
                    shell.has_target("Connect"),
                    "a compact sync action fits beside the conflict"
                );
            }
            shell.capture_layout("run-interrupted-review");
            on_run(shell, |run| {
                run.inspect_record(
                    index_in(run, captain),
                    crate::encounter_run::RowFocus::Changes,
                );
            });
        },
        |shell| shell.expect_unclipped("id:run-resume-action").size.width,
    );
    assert!(
        views.compact > views.minimum
            && views.desktop >= views.compact
            && views.full_4k >= views.desktop,
        "Resume uses the available card width"
    );
}

// ---------------------------------------------------------------------------------------------
// run-lookup

fn in_the_run(shell: &mut Shell) {
    open_saved(shell, RUN);
    select(shell, CASTER);
}

/// At the last participant, opening Lookup and then arming a save each take
/// height from the roster. Keep the selected participant and controls in view.
#[test]
fn run_lookup_layout() {
    let views = crate::gui::harness::layout(
        "run-lookup-dock",
        Seed::Campaign,
        |shell| {
            in_the_run(shell);
            open_lookup(shell);
            shell.expect_unclipped(CASTER);
            on_run(shell, |run| run.arm_by_number(2));
        },
        |shell| {
            shell.expect_unclipped(CASTER);
            shell.expect_unclipped("Selected: Ember Cultist");
            shell.expect_unclipped("Acting: Ember Cultist · Ember Burst");
            shell.expect_unclipped("Amount");
            let stop = shell.expect_unclipped("Stop");
            if shell.read_run(|run| run.page.hide_panel()) {
                shell.expect_no_target("Dice", "Lookup leaves more room for targets");
                shell.expect_no_target(
                    "id:run-edit",
                    "the compact dock keeps the target and amount on one line",
                );
                shell.expect_unclipped("Effect: words for this row");
                let title = shell
                    .text_bounds(|words| words == "Ember Cultist · Ember Burst")
                    .expect("compact action names the actor and spell");
                assert!(title.top() < stop.bottom() && stop.top() < title.bottom());
            } else {
                shell.expect_unclipped("Roll dice");
            }
            let size = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
            let hidden = shell.read_run(|run| run.page.hide_panel());
            shell.click("Stop");
            shell.type_in(crate::lookup::SEARCH_NAME, "fireball");
            if hidden {
                shell.press("ctrl-shift-d");
                shell.expect_unclipped("Roll dice");
                let window = shell.size();
                shell.capture(&format!(
                    "run-lookup-dock__temp-dice__{}x{}",
                    f32::from(window.width),
                    f32::from(window.height)
                ));
                let lines = shell.read_run(Run::log_len);
                shell.press("enter enter escape");
                assert_eq!(
                    shell.read_run(Run::log_len),
                    lines + 2,
                    "the temporary roller keeps focus"
                );
            }
            shell.press("enter");
            let reading = shell.read_app(|app| app.lookup.current_id().expect("the spell"));
            let scroll = shell.update(|root, _, _| root.pages.lookup.jump.scroll(reading));
            shell.scroll(
                scroll.bounds().center(),
                gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)),
                gpui::Modifiers::default(),
            );
            let offset = scroll.offset();
            if scroll.max_offset().y > px(0.0) {
                assert!(offset.y < px(0.0));
            }
            shell.click("Conditions for this participant");
            assert_eq!(shell.lookup_open(), !hidden);
            assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
            shell.expect_unclipped("Blinded");
            if hidden {
                open_lookup(shell);
                assert!(
                    !shell.read_app(|app| app.lookup.results_shown()),
                    "the reference stays folded after Conditions"
                );
            } else {
                shell.click("Correct");
                assert!(shell.lookup_open());
                shell.press("ctrl-g");
                assert!(shell.lookup_open());
                shell.expect_unclipped(FIELD);
            }
            assert_eq!(shell.read_app(|app| app.lookup.current_id()), Some(reading));
            assert_eq!(
                shell.update(|root, _, _| root.pages.lookup.jump.scroll(reading).offset()),
                offset
            );
            size
        },
    );
    assert!(
        views.narrow.height > views.minimum.height && views.tall.height > views.desktop.height,
        "more height for targets: {views:?}"
    );
    assert!(
        views.compact.width > views.minimum.width && views.full_4k.width >= views.desktop.width,
        "more room for the roster up to its width limit: {views:?}"
    );
}

/// Scenario `run-lookup`: the run, a spell read beside it, entries found, the run back, a spell
/// opened from the stat block, and Lookup’s Back by key.
#[test]
fn run_lookup() {
    let mut shell = Shell::new("run-lookup", Seed::Campaign);
    in_the_run(&mut shell);
    shell.capture("run-lookup__01-in-the-run__1200x800");

    open_lookup(&mut shell);
    shell.type_text("fireball");
    assert!(shell.read_app(|app| app.lookup.match_count()) > 0);
    shell.expect_unclipped("Cinder Dart +3");
    shell.expect_no_target("id:run-compact-more", "all three actions fit");
    shell.capture("run-lookup__02-reading-spell-beside-run__1200x800");

    shell.press("ctrl-a");
    shell.type_text("captain varra");
    assert_eq!(shell.lookup_query(), "captain varra");
    assert!(shell.shows_text("Creature · Campaign"));
    shell.capture("run-lookup__05-found-package-and-campaign-entries__1200x800");

    shell.press("escape");
    if shell.lookup_open() {
        shell.press("escape");
    }
    assert!(!shell.lookup_open());
    assert_eq!(selected(&mut shell), CASTER, "the selection is kept");
    shell.capture("run-lookup__06-back-in-the-run__1200x800");

    shell.click_starting("Ashfall");
    shell.click("Open Ashfall in Lookup");
    assert!(shell.lookup_open(), "the spell opens beside the run");
    shell.capture("run-lookup__07-spell-from-stat-block__1200x800");

    // With the keyboard outside Lookup, Alt+Left and Alt+Right step the window between the
    // pages, and Lookup keeps its spell.
    let page = |shell: &mut Shell| shell.page();
    let spell = |shell: &mut Shell| {
        shell.read_app(|app| {
            let crate::lookup::panel_view::Showing::Entry(at) = app.lookup.showing() else {
                return None;
            };
            let index = app.lookup.index()?;
            Some(index.items.get(at)?.entry.name.clone())
        })
    };
    let beside = spell(&mut shell);
    assert_eq!(beside.as_deref(), Some("Ashfall"));
    shell.click("Timeline");
    shell.press("alt-left");
    assert_eq!(
        page(&mut shell),
        crate::Page::Run,
        "Alt+Left returns to the run"
    );
    shell.press("alt-right");
    assert_eq!(
        page(&mut shell),
        crate::Page::Timeline,
        "Alt+Right on the run steps the window, not Lookup"
    );
    shell.press("alt-left");
    assert_eq!(page(&mut shell), crate::Page::Run);
    assert_eq!(spell(&mut shell), beside, "Lookup keeps the spell");
    // Ctrl+K moves the keyboard into the open Lookup; there Alt+Left is Lookup's Back.
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Ctrl+K keeps the open Lookup open");
    shell.press("alt-left");
    let shown = shell.read_app(|app| {
        let crate::lookup::panel_view::Showing::Entry(at) = app.lookup.showing() else {
            return None;
        };
        let index = app.lookup.index()?;
        Some(index.items.get(at)?.entry.name.clone())
    });
    assert_eq!(
        shown.as_deref(),
        Some("Captain Varra"),
        "Alt+Left goes back in Lookup"
    );
    shell.capture("run-lookup__08-lookup-back-by-key__1200x800");
    shell.press("escape");

    // 09: a Library draft does not block Lookup, whose open action says why it is locked, and
    // Lookup does not touch the draft.
    const DRAFT_WORDS: &str = "Unfinished ruling. ";
    library_entry(&mut shell, "Ash Exposure");
    shell.click_through(&["Edit Markdown", "Markdown editor"]);
    shell.press("ctrl-end");
    shell.type_text(DRAFT_WORDS);
    assert!(shell.library_dirty(), "a draft");
    open_lookup(&mut shell);
    shell.type_text("ashfall");
    let half = shell.size().width / 2.0;
    let reason = "To open this in Library, save or discard the Library draft first.";
    assert!(
        shell
            .texts()
            .iter()
            .any(|(words, seen)| words == reason && seen.left() > half),
        "Lookup’s pane shows why its open action is locked: {:?}",
        shell.texts()
    );
    shell.capture("run-lookup__09-lookup-with-draft-open__1200x800");
    shell.press("escape");
    assert!(
        shell.read_app(|app| app.library.dirty() && app.library.draft_text().contains(DRAFT_WORDS)),
        "the draft keeps its words"
    );

    // 10: Lookup lists the creatures that `wolf` finds in the one creature order.
    const WOLF_ORDER: [&str; 6] = [
        "Wolf",
        "Cinder Wolf",
        "Dire Wolf",
        "Giant Wolf Spider",
        "Werewolf",
        "Winter Wolf",
    ];
    open_lookup(&mut shell);
    shell.press("ctrl-a");
    shell.type_text("wolf");
    // Body matches now follow the six names, putting the last name behind Show all.
    let visible_wolves = || {
        let mut wolves: Vec<(gpui::Pixels, &str)> = kit::probe::names()
            .into_iter()
            .filter_map(|name| {
                let wolf = WOLF_ORDER
                    .iter()
                    .find(|wolf| name.starts_with(&format!("{wolf} · ")))?;
                let (bounds, view) = kit::probe::find_in_view(&name)?;
                (bounds.left() > half && view.contains(&bounds.center()))
                    .then_some((bounds.top(), *wolf))
            })
            .collect();
        wolves.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        wolves.into_iter().map(|(_, wolf)| wolf).collect::<Vec<_>>()
    };
    assert_eq!(visible_wolves(), WOLF_ORDER[..5], "the first five names");
    shell.click("id:lookup-show-all");
    let wolves = visible_wolves();
    assert_eq!(wolves, WOLF_ORDER, "Lookup’s wolves, top to bottom");
    shell.capture("run-lookup__10-lookup-creature-order__1200x800");

    let mut shell = Shell::small("run-lookup", Seed::Campaign);
    in_the_run(&mut shell);
    open_lookup(&mut shell);
    shell.type_text("fireball");
    shell.expect_unclipped("Ember Burst DC 12");
    shell.expect_no_target("Cinder Dart +3", "no partial button beside Lookup");
    shell.expect_unclipped("+1 action");
    shell.expect_unclipped(CASTER);
    shell.expect_unclipped("Selected: Ember Cultist");
    shell.expect_unclipped("Amount");
    shell.expect_no_target("Dice", "the compact dock leaves room for targets");
    let caster = index(&mut shell, CASTER);
    shell.capture("run-lookup__02-reading-spell-beside-run__960x640");
    let first = shell.expect_unclipped(TARGET);
    assert_eq!(
        first.top(),
        shell.read(|root| root.pages.run.roster_scroll.bounds().top()),
        "the first visible row starts with its name"
    );
    assert!(
        shell.shows_text("2 above"),
        "count both hidden participants above the selection"
    );
    shell.click("+1 action");
    let item = shell.expect_unclipped("Cinder Dart +3");
    let edge = shell.read(|root| root.pages.run.roster_scroll.bounds().right());
    assert!(
        item.right() <= edge,
        "the menu stays in the roster: {item:?}, {edge:?}"
    );
    shell.capture("run-lookup__02b-more-actions__960x640");
    shell.click("Cinder Dart +3");
    assert!(shell.lookup_open());
    assert!(
        shell.read_run(|run| run.armed().is_some_and(|armed| {
            armed.actor == caster && crate::rolls::link_label(&armed.link) == "Cinder Dart"
        })),
        "the menu arms the selected creature’s action"
    );
    // A signed correction still controls Enter while the attack is armed.
    let target = index(&mut shell, TARGET);
    on_run(&mut shell, |run| run.target(target, None));
    for (words, hp) in [("=2", 2), ("+5", 7)] {
        shell.replace_in("Amount", words);
        assert!(shell.has_text(|text| text.contains("Enter applies Amount.")));
        shell.press("enter");
        assert_eq!(
            shell.read_run(|run| run.state().participants[target].hp()),
            Some(hp)
        );
    }
}

// ---------------------------------------------------------------------------------------------
// column-resize

/// Scenario `column-resize`, the run's steps: the panel at its narrowest and widest, Next turn with
/// the wide panel, and Lookup beside the run; then the panel's splitter by drag and keys.
#[test]
fn column_resize() {
    let mut shell = Shell::new("column-resize", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.update(|_, _, cx| {
        kit::edge::set_column_width("run_panel", Some(0.0), cx);
        cx.notify();
    });
    shell.capture("column-resize__01-run-panel-narrow__1200x800");

    shell.update(|_, _, cx| {
        kit::edge::set_column_width("run_panel", Some(10_000.0), cx);
        cx.notify();
    });
    shell.capture("column-resize__02-run-panel-wide__1200x800");

    let before = current_name(&mut shell);
    shell.click("Next turn");
    assert_ne!(before, current_name(&mut shell));
    // In the narrow roster, the dock's fields show their placeholders whole (`Amount`, `1d20`).
    for (field, placeholder) in [("Amount", "Amount"), ("Dice", "1d20")] {
        let room = shell
            .bounds(&format!("{field} words"))
            .unwrap_or_else(|| panic!("{field}’s words"))
            .size
            .width;
        let words = shell.read_window(|window, _| {
            kit::measure::width(window, crate::gui::theme::Type::Body, placeholder)
        });
        assert!(
            room >= words,
            "{field} has {room:?} for {placeholder} ({words:?})"
        );
    }
    shell.capture("column-resize__06-run-rail-keeps-roster-room__1200x800");

    open_lookup(&mut shell);
    shell.capture("column-resize__07-lookup-beside-run-rail__1200x800");

    let mut shell = Shell::small("column-resize", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.update(|_, _, cx| {
        kit::edge::set_column_width("run_panel", Some(0.0), cx);
        cx.notify();
    });
    shell.capture("column-resize__01-run-panel-narrow__960x640");

    let mut shell = Shell::new("column-resize", Seed::Campaign);
    open_saved(&mut shell, RUN);
    // The panel's splitter (`kit::EdgeColumn`): a drag moves its edge, the width is saved under
    // its id for the next start, Left widens it by `L`, and Home gives the natural width back.
    let saved = |shell: &mut Shell| shell.read(|root| root.app.ui_store.saved_width("run_panel"));
    let splitter = "Resize fight panel column";
    let edge = shell.expect_bounds(splitter, "the panel splitter");
    let natural = edge.center().x;
    shell.drag(edge.center(), point(natural - px(40.0), edge.center().y));
    let dragged = saved(&mut shell).expect("the dragged width is saved");
    let edge = shell.expect_bounds(splitter, "the panel splitter");
    assert!((f32::from(natural - edge.center().x) - 40.0).abs() <= 1.0);
    shell.click_at(edge.center());
    shell.press("left");
    assert_eq!(saved(&mut shell), Some(dragged + 16.0));
    shell.press("home");
    assert_eq!(saved(&mut shell), None);
    let edge = shell.expect_bounds(splitter, "the panel splitter");
    assert_eq!(edge.center().x, natural);
    on_run(&mut shell, Run::simulate_fresh_live_history);
    let reason = shell.expect_unclipped("Nothing to undo: Nothing to undo");
    let needed = shell.read_window(|window, _| {
        kit::measure::exact_width(window, crate::gui::theme::Type::Small, "Nothing to undo")
    });
    assert!(
        reason.size.width + px(0.5) >= needed,
        "the whole reason fits beside Undo: {reason:?}, {needed:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// npc-in-encounter

/// The first pixel column, from `from` rightwards inside `band`'s rows, whose colour differs
/// clearly from the column at `from` (the background): where the band's first ink starts.
fn first_ink(
    picture: &image::RgbaImage,
    width: gpui::Pixels,
    from: gpui::Pixels,
    band: gpui::Bounds<gpui::Pixels>,
) -> Option<u32> {
    let scale = picture.width() as f32 / f32::from(width);
    let at = |x: gpui::Pixels| (f32::from(x) * scale).round().max(0.0) as u32;
    let (left, right) = (at(from), at(band.right()).min(picture.width() - 1));
    let (top, bottom) = (at(band.top()), at(band.bottom()).min(picture.height() - 1));
    let background = picture.get_pixel(left, (top + bottom) / 2).0;
    (left..=right).find(|&x| {
        (top..=bottom).any(|y| {
            let pixel = picture.get_pixel(x, y).0;
            (0..3)
                .map(|channel| pixel[channel].abs_diff(background[channel]) as u32)
                .sum::<u32>()
                > 96
        })
    })
}

/// Scenario `npc-in-encounter`: a named NPC added to a new encounter, then the encounter's setup.
#[test]
fn npc_in_encounter() {
    let mut shell = Shell::new("npc-in-encounter", Seed::Campaign);
    crate::gui::pages::encounters::tests::add_rook_to_new_encounter(
        &mut shell,
        "Rook’s ambush",
        false,
    );
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty());
    let path = shell.read_app(|app| app.encounters.draft_path().unwrap().to_owned());
    start(&mut shell, &path);
    assert_eq!(phase(&mut shell), Phase::Setup);
    index(&mut shell, "Rook Ambry");
    shell.capture("npc-in-encounter__03-npc-in-setup__1200x800");

    // 04: Prep has no notes yet, and its Open in Encounters (at its title's words, right of the
    // panel's splitter) opens the encounter, with the way back to the run.
    on_run(&mut shell, |run| run.page.show(Panel::Encounter));
    let title = shell
        .text_bounds(|words| words == "No prep notes yet")
        .expect("Prep says it has no notes");
    let action = shell.expect_bounds("Open in Encounters", "Open in Encounters");
    let splitter = shell.expect_bounds("Resize fight panel column", "the panel’s splitter");
    assert!(
        action.left() >= splitter.right(),
        "Open in Encounters {action:?} starts right of the splitter {splitter:?}"
    );
    // The action's words start at the title's (its padding hangs in the gutter): the first
    // inked column of each line, read from the pixels.
    let picture = shell.screenshot();
    let width = shell.size().width;
    let from = (title.left() - crate::gui::theme::M).min(action.left());
    let (title_ink, action_ink) = (
        first_ink(&picture, width, from, title),
        first_ink(&picture, width, from, action),
    );
    assert!(
        title_ink
            .zip(action_ink)
            .is_some_and(|(title, action)| title.abs_diff(action) <= 1),
        "the Open in Encounters action aligns with the title: ink at {action_ink:?} and {title_ink:?}"
    );
    shell.click("Open in Encounters");
    assert_eq!(shell.page(), Page::Encounters);
    assert!(shell.encounter_editor_open());
    assert!(
        shell.has_target("Back to setup"),
        "the editor leads back to setup"
    );
    shell.capture("npc-in-encounter__04-edit-encounter-from-prep__1200x800");

    // 05: notes saved in the encounter reach the open fight's Prep, and the fight keeps its
    // setup.
    const NOTES: &str = "Rook waits under the bridge.";
    shell.click("Read-aloud and notes");
    shell.type_text(NOTES);
    shell.click(Query::under("run-strip-back", "Back to setup"));
    shell.click("id:nav-Encounters");
    assert!(shell.encounter_editor_open() && shell.encounter_dirty());
    shell.click("Save encounter");
    assert!(!shell.encounter_dirty());
    shell.click(Query::under("encounter-start", "Back to setup"));
    assert_eq!(shell.page(), Page::Run);
    shell.click("View encounters");
    assert_eq!(shell.page(), Page::Encounters);
    assert!(
        !shell.encounter_editor_open(),
        "the clean builder returns to the list"
    );
    shell.click("Back to setup");
    on_run(&mut shell, |run| run.page.show(Panel::Encounter));
    let shown = shell.texts();
    assert!(
        shown.iter().any(|(words, _)| words.contains(NOTES))
            && !shown.iter().any(|(words, _)| words == "No prep notes yet"),
        "Prep shows the saved notes: {:?}",
        shown.iter().map(|(words, _)| words).collect::<Vec<_>>()
    );
    assert!(
        shell.has_target("Initiative for Rook Ambry"),
        "the fight keeps its setup"
    );
    shell.expect_unclipped("Open in Encounters");
    shell.capture("npc-in-encounter__05-prep-after-encounter-save__1200x800");
}

// ---------------------------------------------------------------------------------------------
// run-large-roster

/// Check the actual label in the row, not a full name in a title or tooltip.
fn compact_name(shell: &mut Shell, name: &str, prefix: &str, suffix: &str) {
    use crate::gui::theme;
    let cell = shell.expect_unclipped(&format!("Name of {name}"));
    let (label, _) = shell
        .unique_text(|_, bounds| cell.contains(&bounds.center()))
        .expect("the roster name is drawn");
    assert!(
        label.starts_with(prefix) && label.ends_with(suffix),
        "a compact name keeps its prefix and copy number: {name} became {label}"
    );
    let width = shell.read_window(|window, _| {
        super::measure::width_at(
            window,
            theme::Type::Name,
            Some(px(theme::RUN_COMPACT.name)),
            &label,
        )
    });
    assert!(
        width + theme::S <= cell.size.width,
        "the name stays clear of AC: {label}"
    );
}

/// Scenario `run-large-roster`: rosters of 12 and 20, and the middle of a round of 20.
#[test]
fn run_large_roster() {
    let mut shell = Shell::new("run-large-roster", Seed::LargeRosters);
    open_saved(&mut shell, RUN_12);
    assert_eq!(count(&mut shell), 12);
    shell.capture("run-large-roster__01-roster-of-12__1200x800");

    open_saved(&mut shell, RUN_20);
    assert_eq!(count(&mut shell), 20);
    shell.capture("run-large-roster__02-roster-of-20__1200x800");

    for _ in 0..=10 {
        shell.click("Next turn");
    }
    shell.capture("run-large-roster__03-mid-round__1200x800");

    let mut shell = Shell::small("run-large-roster", Seed::LargeRosters);
    open_saved(&mut shell, RUN_20);
    assert_eq!(count(&mut shell), 20);
    let view = shell.read(|root| root.pages.run.roster_scroll.bounds());
    let names = shell.read_run(|run| {
        run.state()
            .order
            .iter()
            .map(|index| run.state().participants[*index].name.clone())
            .collect::<Vec<_>>()
    });
    let whole = names
        .iter()
        .filter(|name| {
            shell
                .bounds(name)
                .is_some_and(|row| row.top() >= view.top() && row.bottom() <= view.bottom())
        })
        .count();
    assert!(
        whole >= 10,
        "only {whole} of twenty participants fit: {view:?}"
    );
    shell.capture("run-large-roster__02-roster-of-20__960x640");

    let views = crate::gui::harness::layout(
        "run-dense-rows",
        Seed::LargeRosters,
        |shell| {
            open_saved(shell, RUN_20);
            assert!(shell.shows_text("Printed: AC 13 ·\u{a0}HP 22 (4d8 + 4) ·\u{a0}Init +2"));
            let (first, second) = shell.read_run(|run| {
                (
                    run.state().order[0],
                    run.state().participants[run.state().order[1]].name.clone(),
                )
            });
            let before = shell.expect_unclipped(&second);
            on_run(shell, |run| {
                run.run_command(Command::Condition(first, "Prone".into()))
            });
            assert!(shell.read_run(|run| {
                run.state().participants[first]
                    .conditions
                    .iter()
                    .any(|c| c.name() == "Prone")
            }));
            assert_eq!(
                shell.expect_unclipped(&second),
                before,
                "a condition cannot move the next row"
            );
            if shell.size().width == px(960.0) {
                compact_name(shell, "Cinder Wolf 12", "Cinder", " 12");
            }
        },
        |shell| shell.read(|root| root.pages.run.roster_scroll.bounds().size),
    );
    assert!(views.narrow.height > views.minimum.height && views.tall.height > views.desktop.height);
    assert!(views.desktop.width > views.compact.width && views.full_4k.width >= views.tall.width);

    // A roster far longer than its room builds only the rows in view and a view's height each
    // side (`kit::placed_rows`), so a frame costs what a short roster's does; it still scrolls
    // to the selection and says what is out of view.
    let mut shell = Shell::new("run-large-roster", Seed::LargeRosters);
    open_saved(&mut shell, RUN_20);
    let built = || super::live::ROWS_BUILT.get();
    let twenty = shell.frame_cost(10);
    let twenty_built = built();
    on_run(&mut shell, |run| {
        let model = run.state().participants[run.state().order[0]].clone();
        for at in 0..280 {
            let mut copy = model.clone();
            copy.key = format!("copy-{at}");
            copy.name = format!("Copy {at}");
            let index = run.state().participants.len();
            run.fixture_state().order.push(index);
            run.fixture_state().participants.push(copy);
        }
    });
    assert_eq!(count(&mut shell), 300);
    shell.settle();
    // A frame in which nothing the rows show changed fits no row again; a change does.
    let made = || super::roster::PLANS_MADE.get();
    let before = made();
    let many = shell.frame_cost(10);
    assert_eq!(made(), before, "still frames reuse the roster’s plan");
    let first = shell.read_run(|run| run.state().order[0]);
    on_run(&mut shell, |run| {
        run.run_command(Command::Condition(first, "Prone".into()))
    });
    assert!(made() > before, "a change fits the rows again");
    on_run(&mut shell, Run::undo);
    eprintln!(
        "run-large-roster frame cost: 20 rows {twenty:?} ({twenty_built} built), 300 rows {many:?} ({} built)",
        built()
    );
    assert!(
        (1..80).contains(&built()),
        "only the rows near the view are built: {}",
        built()
    );
    shell.capture("run-large-roster__04-roster-of-300__1200x800");
    assert!(
        !shell.has_target("Copy 279"),
        "a row far out of view is not built"
    );
    let last = index(&mut shell, "Copy 279");
    // A selection (a click on a row, the panel's, a step) brings its row into view.
    on_run(&mut shell, |run| run.select(last));
    // The last row is in view: the roster is scrolled to its end.
    let (offset, end) = shell.read(|root| {
        let handle = &root.pages.run.roster_scroll;
        (
            -f32::from(handle.offset().y),
            f32::from(handle.max_offset().y),
        )
    });
    assert!(
        offset > 1000.0 && (end - offset).abs() < 1.0,
        "{offset} of {end}"
    );
    assert!(
        shell.has_target("Copy 279"),
        "the selected row is built once it is in view"
    );
    assert!(
        (1..80).contains(&built()),
        "the view at the end builds its own rows only: {}",
        built()
    );
    shell.capture("run-large-roster__05-last-row-selected__1200x800");
    // The keys step the selection through rows that were never built; each comes into view.
    let first = shell.read_run(|run| run.state().order[0]);
    on_run(&mut shell, |run| run.select(first));
    assert!(!shell.has_target("Copy 50"));
    for _ in 0..70 {
        shell.press("down");
    }
    assert_eq!(selected(&mut shell), "Copy 50");
    assert!(
        shell.has_target("Copy 50"),
        "the row the keys reached is built"
    );
    open_lookup(&mut shell);
    shell.press("escape");
    let row = index(&mut shell, "Copy 50");
    on_run(&mut shell, |run| {
        run.run_command(Command::Condition(row, "Blinded".into()))
    });
    shell.press("shift-f10 end enter");
    let opened = shell.lookup_open();
    shell.press("escape");
    assert!(
        opened && !shell.lookup_open() && selected(&mut shell) == "Copy 50",
        "read a rule from a row initially off screen and return by keyboard"
    );
    // The ended view's final state is a virtual list too, and keeps its plan while nothing it
    // reads changes: a quiet frame builds only the rows near the view and fits none again.
    let live_fits = made();
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    assert!(matches!(phase(&mut shell), Phase::Ended { .. }));
    shell.settle();
    assert!(
        made() > live_fits,
        "the final state is fitted once it shows"
    );
    let ended_built = || super::ended::ROWS_BUILT.get();
    let before = made();
    shell.frame_cost(10);
    assert_eq!(made(), before, "still frames reuse the final state’s plan");
    assert!(
        (1..80).contains(&ended_built()),
        "only the final state’s rows near the view are built: {}",
        ended_built()
    );
}

// ---------------------------------------------------------------------------------------------
// run-absent-player

const ABSENT: &str = "Brannoch Vale";
const OTHERS: [(&str, &str); 4] = [
    ("Iselle Marrowind", "19"),
    ("Kestrel Dunmoor", "21"),
    ("Oren Thistlewick", "11"),
    ("Sable Harrowgate", "13"),
];

fn ready_with_one_absent(shell: &mut Shell) {
    start(shell, SHRINE);
    let at = index(shell, ABSENT);
    on_run(shell, |run| run.run_command(Command::Presence(at, false)));
    shell.click("Roll NPCs");
    for (name, total) in OTHERS {
        shell.click(&format!("Initiative for {name}"));
        shell.type_text(total);
    }
    assert_eq!(shell.read_run(Run::setup_blocked), None, "ready to begin");
}

/// Scenario `run-absent-player`: setup with one absent, the fight begun without them, back with no
/// initiative, its field in the row, and the initiative set in combat.
#[test]
fn run_absent_player() {
    let mut shell = Shell::new("run-absent-player", Seed::Campaign);
    ready_with_one_absent(&mut shell);
    // An initiative field shows a whole total: its words' room holds `-12` and the caret (a
    // narrower field scrolled to its last digit).
    let fits_total = |shell: &mut Shell, field: &str| {
        let room = shell
            .bounds(&format!("{field} words"))
            .expect("the initiative field")
            .size
            .width;
        let total = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Body, "-12")
        });
        // The caret's room after the digits.
        assert!(
            room - px(2.0) >= total,
            "{field} has {room:?} for a total of {total:?}"
        );
    };
    fits_total(&mut shell, "Initiative for Kestrel Dunmoor");
    shell.capture("run-absent-player__01-ready-with-one-absent__1200x800");
    shell.click_through(&["Roll NPC initiative another way", "Individually"]);
    assert!(
        shell.read_root_window(|root, window, _| root
            .pages
            .run
            .begin_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))),
        "an alternate roll also focuses Begin"
    );
    shell.click("Undo: NPC initiative roll");

    let start = shell.expect_unclipped("Start round 1").center();
    shell.click_at_count(start, 1);
    assert_eq!(phase(&mut shell), Phase::Running);
    let first = shell.read_run(Run::current);
    shell.click_at_count(start, 2);
    assert_eq!(
        shell.read_run(Run::current),
        first,
        "double-clicking Start keeps the first turn"
    );
    shell.capture("run-absent-player__02-began-without-them__1200x800");

    let next = shell.expect_unclipped("Next turn").center();
    shell.click_at_count(next, 1);
    let second = shell.read_run(Run::current);
    shell.click_at_count(next, 2);
    assert_ne!(
        shell.read_run(Run::current),
        second,
        "a repeated Next turn still acts"
    );
    shell.press("ctrl-z");
    let at = index(&mut shell, ABSENT);
    let turn = shell.read_run(Run::current);
    shell.press("ctrl-g");
    shell.type_in(&format!("Initiative total for {ABSENT}"), "23");
    shell.press("enter");
    let joined = shell.read_run(|run| {
        let player = &run.state().participants[at];
        player.present && player.initiative == Some(23) && run.current() == turn
    });
    shell.click("id:run-undo");
    assert!(
        joined
            && shell.read_run(|run| {
                let player = &run.state().participants[at];
                !player.present && player.initiative.is_none() && run.current() == turn
            }),
        "arrival with a total and its Undo keep the turn"
    );
    shell.click("Close Add to fight");
    shell.right_click(ABSENT);
    shell.expect_unclipped("Mark present");
    shell.click("Mark present");
    assert!(shell.read_run(|run| run.state().participants[at].present));
    assert_eq!(
        shell.read_run(|run| run.state().participants[at].initiative),
        None
    );
    shell.expect_unclipped("Undo: mark present");
    shell.capture("run-absent-player__03-back-with-no-initiative__1200x800");

    shell.click(&format!("No initiative for {ABSENT}"));
    assert!(shell.read_run(|run| run.inline_initiative(at).is_some()));
    shell.expect_unclipped(&format!("Initiative for {ABSENT}"));
    fits_total(&mut shell, &format!("Initiative for {ABSENT}"));
    // The field stays in the initiative column, clear of the side's mark.
    let field = shell
        .bounds(&format!("Initiative for {ABSENT}"))
        .expect("the field");
    let mark = shell
        .bounds(&format!("Side mark of {ABSENT}"))
        .expect("the side mark");
    assert!(
        field.right() + px(2.0) <= mark.left(),
        "the field ({field:?}) runs into the side mark ({mark:?})"
    );
    shell.capture("run-absent-player__04-initiative-field-in-row__1200x800");

    // The field has the keyboard: the typed total and Enter set it.
    shell.type_text("20");
    shell.press("enter");
    assert_eq!(
        shell.read_run(|run| run.state().participants[at].initiative),
        Some(20)
    );
    shell.capture("run-absent-player__05-initiative-set-in-combat__1200x800");

    let mut shell = Shell::small("run-absent-player", Seed::Campaign);
    ready_with_one_absent(&mut shell);
    // In a narrow roster the detail line runs under the row's controls, so Roll and the initiative
    // field never cover it.
    for name in ["Ember Cultist 1", "Sable Harrowgate"] {
        let detail = shell
            .bounds(&format!("Detail of {name}"))
            .expect("the detail line");
        let field = shell
            .bounds(&format!("Initiative for {name}"))
            .expect("the initiative field");
        assert!(
            field.bottom() <= detail.top(),
            "{name}’s detail ({detail:?}) is beside its field ({field:?})"
        );
        if let Some(roll) = shell.bounds(&format!("Roll for {name}")) {
            assert!(roll.bottom() <= detail.top(), "Roll covers {name}’s detail");
        }
    }
    shell.capture("run-absent-player__01-ready-with-one-absent__960x640");
}

// ---------------------------------------------------------------------------------------------
// run-restart

/// Scenario `run-restart`, the run's steps: the run before a restart, and the paused run resumed
/// from its saved file.
#[test]
fn run_restart() {
    let mut shell = Shell::new("run-restart", Seed::Campaign);
    open_saved(&mut shell, RUN);
    select(&mut shell, CASTER);
    shell.click("Next turn");
    let current = current_name(&mut shell);
    shell.capture("run-restart__01-before-restart__1200x800");

    shell.click_through(&["Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    open_saved(&mut shell, RUN);
    assert_eq!(
        current_name(&mut shell),
        current,
        "the saved turn comes back"
    );
    shell.capture("run-restart__06-paused-run-resumed__1200x800");
    let file = shell.read_run(|run| run.path().unwrap().to_owned());
    shell.click("Pause fight");
    shell.show_page(Page::Sessions);
    let campaign = shell.read_app(|app| app.campaigns.active_campaign().unwrap());
    shell.update_and_notify(|root| root.app.encounters.open_saved_run(&file, &campaign));
    shell.click("View encounters");
    shell.click_starting("id:resume-open:");
    shell.click("Pause fight");
    let from_row = shell.page();
    shell.update_and_notify(|root| root.app.encounters.open_saved_run(&file, &campaign));
    shell.show_page(Page::Timeline);
    let mut resumed = shell.restart("run-restart", crate::gui::harness::Exit::Crash);
    resumed.click_through(&["View encounters", "id:run-strip-back", "Pause fight"]);
    assert_eq!(
        (from_row, resumed.page()),
        (Page::Sessions, Page::Sessions),
        "row and strip keep the original return page across a restart"
    );

    // A session change while paused cannot move an unfinished effect to the active actor.
    open_saved(&mut resumed, RUN);
    resumed.click(CASTER);
    resumed.type_in("Effect: words for this row", "Warded");
    resumed.click("Pause fight");
    resumed.show_page(Page::Sessions);
    crate::gui::pages::sessions::tests::new_session(&mut resumed, "Harbor");
    resumed.click("Play session");
    open_saved(&mut resumed, RUN);
    // The harness holds the clock still. Let the new editor claim the draft.
    resumed.advance_clock(std::time::Duration::from_secs(2));
    resumed.settle();
    resumed.read_run(|run| {
        let owner = &run.state().participants[index_in(run, CASTER)];
        assert_eq!(
            run.effect_fields
                .get(&owner.key)
                .map(|field| field.words.as_str()),
            Some("Warded"),
            "the pending effect returns to its author’s row after a session switch"
        );
        assert_eq!(
            Some(run.key_row()),
            run.current(),
            "resume selects the saved turn"
        );
    });
}

// ---------------------------------------------------------------------------------------------
// run-roster-conflict

const LOADED_ROW: &str = "Kestrel Dunmoor";
const ONE_MORE_LINE: &str = "Cinder Wolf 3";
const LONG_MESSAGE: &str =
    "Brannoch Vale HP 58 → 54, Iselle Marrowind HP 27 → 18, Kestrel Dunmoor HP 11 → 8";
const LOADED_CONDITIONS: [&str; 5] = ["Blinded", "Charmed", "Grappled", "Paralyzed", "Restrained"];

fn conflict_of_12(shell: &mut Shell) {
    use crate::combat_sync::SyncState;
    open_saved(shell, RUN_12);
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
        app.encounters
            .simulate_sync_state("Brannoch Vale", SyncState::Conflict);
    });
    assert_eq!(count(shell), 12);
}

/// Scenario `run-roster-conflict`: a conflict in a roster of 12, a sheet message on one line, the
/// conditions read from their summary, the loaded roster with a fault, and a full round of 20.
#[test]
fn run_roster_conflict() {
    // At 960 a long synced name shortens beside Undo: its whole words in its room, a first word too
    // long for it cut to its letters (at least three, then `…`), and the room left by the Undo the
    // line really draws (with `Nothing to undo` while the history is empty). The whole words are
    // the hover and the name (`Sync conflict: …`).
    use crate::combat_sync::SyncState;
    const LONG: &str = "Brannoch Vale of the Ninefold Ashen Watchtowers";
    const ONE_WORD: &str = "Brannochvalewatchtowerkeeperofthenineashes";
    let mut any_empty = false;
    for (name, state, prefix, empty_history) in [
        (LONG, SyncState::Conflict, "Sync conflict: ", false),
        (ONE_WORD, SyncState::Conflict, "Sync conflict: ", true),
        (ONE_WORD, SyncState::Error, "Sync error: ", true),
        // Two long names with one final initial: each keeps its own first letters.
        (
            "Brannochvalewatchtowerkeeperofthenineashes A",
            SyncState::Conflict,
            "Sync conflict: ",
            true,
        ),
        (
            "Ostrowalewatchtowerkeeperofthenineashesmoor A",
            SyncState::Conflict,
            "Sync conflict: ",
            true,
        ),
    ] {
        let mut shell = Shell::small("run-roster-conflict", Seed::LargeRosters);
        open_saved(&mut shell, RUN_12);
        let at = index(&mut shell, "Brannoch Vale");
        on_run(&mut shell, |run| {
            run.fixture_state().participants[at].name = name.into();
            if empty_history {
                run.simulate_no_steps();
            } else {
                run.run_command(Command::Condition(at, "Prone".into()));
            }
        });
        shell.update_app(|app| {
            app.settings.simulate(crate::settings::Account::Connected);
            app.encounters.simulate_sync_state(name, state);
        });
        let shown = kit::probe::unique_name(|words| words.starts_with(prefix))
            .unwrap_or_else(|| panic!("the sync notice: {:?}", kit::probe::names()));
        assert!(shown.contains('…'), "{name} is cut: {shown}");
        // At least three letters of the name itself, then `…`, then its copy letter if any.
        let cut = shown
            .trim_start_matches(prefix)
            .split('…')
            .next()
            .unwrap_or_default();
        assert!(
            cut.chars().count() >= 3 && name.starts_with(cut),
            "at least three letters of the name: {shown}"
        );
        if let Some((_, initial)) = name.rsplit_once(' ').filter(|(_, last)| last.len() == 1) {
            assert!(shown.ends_with(&format!("… {initial}")), "{shown}");
        }
        let notice = shell.bounds(&shown).expect("the notice’s bounds");
        let undo = shell.expect_bounds("id:run-undo", "Undo");
        let words = shell.read_window(|window, _| {
            crate::gui::kit::measure::width(window, crate::gui::theme::Type::Small, &shown)
        });
        // The Undo row starts at its reason while the history is empty, else at Undo.
        let band = kit::probe::unique_name(|name| name.starts_with("Nothing to undo: "))
            .and_then(|name| shell.bounds(&name))
            .map_or(undo.left(), |reason| reason.left());
        let empty_now = shell.read_run(|run| run.step_count() == 0);
        assert_eq!(
            band != undo.left(),
            empty_now,
            "the reason shows with no history"
        );
        any_empty |= empty_now;
        // The notice's words end `L` before the Undo row (the line's gap), so its box never
        // clips them; the Undo row, its key letter too, ends inside the roster's column.
        assert!(
            notice.left() + crate::gui::theme::ICON_SLOT + words + crate::gui::theme::L <= band,
            "{shown}: {words:?} from {:?} reaches the Undo row at {band:?}",
            notice.left()
        );
        let column = shell.read(|root| root.pages.run.roster_scroll.bounds().right());
        assert!(
            undo.right() <= column + px(1.0),
            "Undo ends at {:?}, past the column at {column:?}",
            undo.right()
        );
        assert!(
            notice.size.height <= crate::gui::theme::Density::Read.control(),
            "{shown} on one line: {notice:?}"
        );
    }
    assert!(any_empty, "a case with an empty history and its reason");

    let mut shell = Shell::new("run-roster-conflict", Seed::LargeRosters);
    conflict_of_12(&mut shell);
    shell.capture("run-roster-conflict__01-roster-of-12-with-conflict__1200x800");

    shell.update_app(|app| app.encounters.simulate_connection());
    if shell.has_target("Start combat sync") {
        shell.click("Start combat sync");
    } else {
        on_run(&mut shell, Run::toggle_party_sync);
    }
    select(&mut shell, LOADED_ROW);
    on_run(&mut shell, Run::open_conditions_tab);
    for condition in LOADED_CONDITIONS {
        shell.click(&format!("id:run-condition-{condition}"));
    }
    shell.update_app(|app| app.encounters.simulate_sheet_update(LONG_MESSAGE));
    select(&mut shell, ONE_MORE_LINE);
    on_run(&mut shell, Run::open_conditions_tab);
    shell.click("id:run-condition-Prone");
    shell.update_app(|app| app.encounters.simulate_sheet_update(LONG_MESSAGE));
    assert!(row_text(&mut shell, LOADED_ROW).contains("Restrained"));
    // The sheet's notice keeps one line: a shorter form of its changes, the Log the whole.
    let whole = shell
        .read_run(|run| run.notice.clone())
        .expect("the sheet’s notice");
    let words = shell.bounds(&whole).expect("the notice under the roster");
    assert!(
        words.size.height < crate::gui::theme::Type::Small.line_px() * 1.5,
        "the notice is on one line: {words:?}"
    );
    // Its `Log` stands `L` after the words on their line (`kit::Message`), not at the line's end.
    let log = shell.expect_bounds("id:run-live-notice-log", "the notice’s Log");
    let gap = f32::from(log.left() - words.right());
    assert!(
        (gap - f32::from(crate::gui::theme::L)).abs() < 1.5,
        "Log stands L after the words: {gap}"
    );
    shell.capture("run-roster-conflict__02-message-on-one-line__1200x800");

    select(&mut shell, LOADED_ROW);
    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    shell.click(&format!("Read all conditions for {LOADED_ROW}"));
    assert_eq!(
        shell.read_run(|run| run.page.panel()),
        Panel::Conditions,
        "open the crowded row’s conditions"
    );
    shell.capture("run-roster-conflict__03-all-conditions-from-summary__1200x800");

    select(&mut shell, ONE_MORE_LINE);
    on_run(&mut shell, Run::open_conditions_tab);
    shell.click("id:run-condition-Prone");
    select(&mut shell, LOADED_ROW);
    shell.update_app(|app| {
        app.encounters.simulate_run_error(
            "Ember Cultist’s stat block could not be read. Its row still works. Repair it in",
        );
    });
    shell.capture("run-roster-conflict__04-loaded-roster-of-12__1200x800");

    shell.update_app(|app| app.encounters.simulate_run_error(""));
    open_saved(&mut shell, RUN_20);
    for _ in 0..20 {
        shell.click("Next turn");
    }
    assert_eq!(count(&mut shell), 20);
    shell.capture("run-roster-conflict__05-after-full-round__1200x800");
}

// ---------------------------------------------------------------------------------------------
// run-resume, run-no-groups, run-folder-defect, roll-table-author

/// Scenario `run-resume`: from a cold start, Resume on Encounters opens the paused run at the
/// turn it stopped on, with that participant selected.
#[test]
fn run_resume() {
    const INTERRUPTED: &str = "Cinder Wolf 2";
    let mut shell = Shell::new("run-resume", Seed::Campaign);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.click("Resume fight");
    assert_eq!(shell.page(), Page::Run);
    assert_eq!(current_name(&mut shell).as_deref(), Some(INTERRUPTED));
    assert_eq!(selected(&mut shell), INTERRUPTED);
    shell.capture("run-resume__02-resumed__1200x800");
}

/// Scenario `run-no-groups`: Arrivals in a campaign with no groups says how to make one.
#[test]
fn run_no_groups() {
    let mut shell = Shell::new("run-no-groups", Seed::Campaign);
    open_saved(&mut shell, RUN);
    on_run(&mut shell, Run::show_arrivals);
    assert!(
        shell.has_target("New group"),
        "Arrivals says how to make a group: {:?}",
        kit::probe::names()
    );
    shell.capture("run-no-groups__01-no-groups__1200x800");
}

/// Scenario `run-folder-defect`: the campaign's run folder edited on Link and folder warns that
/// the runs stay in the old folder, with the choice to move them.
#[test]
fn run_folder_defect() {
    let mut shell = Shell::new("run-folder-defect", Seed::Campaign);
    shell.show_page(Page::Campaign);
    shell.click("Link and folder");
    // The settings are read on a thread of their own, in real time.
    shell.wait_until("the encounter settings", |root| {
        root.app.encounters.folder(CombatFolder::Runs).is_some()
    });
    // Issue #1165: a file of the old folder that does not read may hold an unfinished fight or
    // not, so the warning says its count apart from the unfinished runs'.
    let campaign = shell.campaign();
    let folder = shell.read_app(|app| app.encounters.run_directory(&campaign).unwrap());
    // 2,001 files sharing one folder. Of these, one is this campaign’s,
    // one cannot be read and the others belong to another campaign.
    let path = shell.read_app(|app| {
        app.encounters
            .saved_runs()
            .iter()
            .next()
            .unwrap()
            .path
            .clone()
    });
    let mut foreign = splat_campaign::encounter_run::read_saved(&path, campaign.id).unwrap();
    foreign.campaign = uuid::Uuid::new_v4();
    foreign.undo = None;
    let bytes = serde_json::to_vec(&foreign).unwrap();
    for n in 0..1999 {
        splat_campaign::file_batch::outside::write(
            folder.join(format!("Foreign {n}.json")),
            &bytes,
        )
        .unwrap();
    }
    splat_campaign::file_batch::outside::write(folder.join("Broken run.json"), "{ not a run")
        .expect("a file that does not read");
    let id = campaign.id;
    shell.click(&format!("id:run_folder-{id}"));
    shell.press("ctrl-a");
    let start = crate::encounter_run::folder_work();
    shell.type_text("E");
    shell.settle();
    let before = crate::encounter_run::folder_work();
    assert_eq!(
        [before[0] - start[0], before[1] - start[1]],
        [1, 2001],
        "one source pass at 2001 files"
    );
    for letter in "lsewhere".chars() {
        shell.type_text(&letter.to_string());
        shell.settle();
    }
    assert_eq!(
        crate::encounter_run::folder_work(),
        before,
        "typing the destination does not scan the source"
    );
    assert_eq!(
        shell.read_app(|app| app.encounters.folder(CombatFolder::Runs).map(str::to_owned)),
        Some("Elsewhere".to_owned())
    );
    // The runs the old folder keeps are read after the edit: wait on the choices they bring.
    for _ in 0..200 {
        if shell.has_target("Move runs and save") {
            break;
        }
        shell.wait(std::time::Duration::from_millis(50));
    }
    assert!(
        shell.has_target("Move runs and save"),
        "the folder move offers its choices: {:?}",
        kit::probe::names()
    );
    let warning = shell
        .texts()
        .into_iter()
        .map(|(text, _)| text)
        .find(|text| text.contains(" unfinished."))
        .expect("the warning");
    assert!(
        warning.contains(
            "1 is unfinished. Splat cannot read 1, so whether it is unfinished is unknown. "
        ),
        "the unknown count is said apart: {warning}"
    );
    assert!(
        warning.contains("1 saved run in"),
        "only verified saves count: {warning}"
    );
    shell.capture("run-folder-defect__01-run-folder-edited__1200x800");
    // A frame with no change reads no folder and opens no run for the warning.
    shell.settle();
    let reads = crate::encounters::runs_left_reads();
    shell.frame_cost(3);
    assert_eq!(
        crate::encounters::runs_left_reads() - reads,
        0,
        "an unchanged frame does not read the runs the change leaves"
    );
}

#[test]
fn run_folder_choices_layout() {
    let fields = crate::gui::harness::layout(
        "run-folder-choices",
        Seed::Campaign,
        |shell| {
            shell.show_page(Page::Campaign);
            shell.click("Link and folder");
            shell.wait_until("the run folder form", |root| {
                root.app.encounters.run_form().is_some()
            });
            shell.update_app(|app| app.encounters.set_folder(CombatFolder::Runs, "Elsewhere"));
            shell.scroll_into_view("Save without moving");
        },
        |shell| {
            shell.expect_unclipped("Move runs and save");
            shell.expect_unclipped("Save without moving");
            shell
                .expect_bounds("Save run folder", "the disabled commit stays in place")
                .top()
        },
    );
    assert!(
        fields.desktop < fields.narrow,
        "more width brings both columns into view"
    );
}

/// Scenario `roll-table-author`: a note's roll tables as the World reader shows them: an
/// interval it cannot read, a typed roll on a valid table, a gap and an overlap, and the same
/// note in Lookup.
#[test]
fn roll_table_author() {
    let body = format!(
        "# Table Workshop\n\n<!-- splat:rolls key=valid dice=1d6 per=fortnight -->\n\n| d6 | Result |\n|---|---|\n| 1 | Rain |\n| 2-5 | Fog |\n| 6 | Sun |\n\n<!-- splat:rolls key=gap dice=1d4 -->\n\n| d4 | Gap |\n|---|---|\n| 1 | One |\n| 3-4 | Later |\n\n<!-- splat:rolls key=overlap dice=1d4 -->\n\n| d4 | Overlap |\n|---|---|\n| 1-3 | First |\n| 3-4 | Second |\n\n{}<!-- splat:rolls key=words dice=1d6 -->\n\n| d6 | Words |\n|---|---|\n| 1 | One |\n| 2 to 5 | Fog |\n| 6 | Six |\n",
        "\nThe next table checks a range written as words.\n".repeat(8)
    );
    let mut shell = Shell::new("roll-table-author", Seed::World);
    let folder = shell.campaign().path;
    splat_campaign::file_batch::outside::write(folder.join("Table Workshop.md"), body)
        .expect("write the note");
    shell.reload_index(None);
    let note = shell.read_app(|app| {
        app.lookup.index().and_then(|index| {
            index
                .items
                .iter()
                .find(|item| item.entry.name == "Table Workshop")
                .map(|item| item.entry.id)
        })
    });
    let note = note.expect("the note is read");
    shell.show_page(Page::World);
    shell.click_starting("Table Workshop · ");
    assert!(
        shell.has_target("Roll 1d6"),
        "the valid table rolls: {:?}",
        kit::probe::names()
    );
    shell.capture("roll-table-author__01-authored-table-validation__1200x800");

    shell.type_in("Your roll for Valid", "4");
    shell.press("enter");
    assert!(
        shell.has_target(kit::markdown::ROLL_RESULT),
        "a typed roll shows its row"
    );
    shell.capture("roll-table-author__02-authored-table-typed-roll__1200x800");

    let at = shell.expect_bounds("Roll 1d6", "the Roll button").center();
    shell.scroll(
        at,
        gpui::ScrollDelta::Pixels(point(px(0.0), px(-600.0))),
        gpui::Modifiers::default(),
    );
    shell.capture("roll-table-author__03-authored-table-gap-and-overlap__1200x800");

    open_lookup(&mut shell);
    shell.type_text("Table Workshop");
    shell.press("enter");
    assert!(shell.has_target("Roll 1d6"), "Lookup’s table rolls too");
    // A typed roll belongs to the reader that asked: World's result stays in World, and
    // Lookup shows the table with no result.
    let fields = kit::probe::find_all("Your roll for Valid");
    assert_eq!(fields.len(), 2, "World and Lookup each show the table");
    let id = note.as_u128() as u64;
    let lookup = shell.expect_bounds(
        Query::under(("lookup-entry", id), "Your roll for Valid"),
        "Lookup’s roll",
    );
    let world = shell.expect_bounds(
        Query::under(("world-reader", id), "Your roll for Valid"),
        "World’s roll",
    );
    // Lookup's pane is right of World's reader, whose table ends before it.
    let in_lookup = |bounds: &gpui::Bounds<gpui::Pixels>| bounds.left() > world.right();
    let results = kit::probe::find_all(kit::markdown::ROLL_RESULT);
    assert_eq!(results.len(), 1, "one result, World’s: {results:?}");
    assert!(!in_lookup(&results[0]), "the result is World’s");
    assert!(shell.has_target(&format!(
        "{}: Typed 4 on 1d6: Fog",
        kit::markdown::ROLL_RESULT
    )));
    shell.capture("roll-table-author__04-authored-table-in-lookup__1200x800");

    // Lookup's own typed roll shows in Lookup only, and World's stays as it was.
    shell.click_at(lookup.center());
    shell.type_text("6");
    shell.press("enter");
    let words = |result: &str| format!("{}: {result}", kit::markdown::ROLL_RESULT);
    let lookup_result = shell
        .bounds(&words("Typed 6 on 1d6: Sun"))
        .expect("Lookup’s result");
    assert!(in_lookup(&lookup_result), "Lookup’s result is in Lookup");
    let world_result = shell
        .bounds(&words("Typed 4 on 1d6: Fog"))
        .expect("World’s result stays");
    assert!(!in_lookup(&world_result), "World’s result is in World");
    assert_eq!(kit::probe::find_all(kit::markdown::ROLL_RESULT).len(), 2);
}

/// The Prep panel’s notes are drawn in the side panel’s scroll column: a link at the end of a
/// long note comes into the panel’s view when Tab reaches it.
#[test]
fn a_prep_link_comes_into_view_on_tab() {
    let mut shell = Shell::new("run-prep-links", Seed::Campaign);
    open_saved(&mut shell, RUN);
    select(&mut shell, ATTACKER);
    let dice = splat::content::dice_text::RollLink::d20(
        splat::content::dice_text::D20::Check,
        6,
        "Strength",
    );
    let prep = format!(
        "{}{} to lift the gate.\n",
        "A line of the plan.\n\n".repeat(300),
        dice.markdown("+6")
    );
    on_run(&mut shell, move |run| {
        run.setup_details = prep;
        run.page.show(Panel::Encounter);
    });
    // Issue 982: the long note builds only the rows near the panel's view.
    let prep = kit::markdown::rows_built(&mut shell);
    assert!(
        prep.rows >= 300 && prep.built < 100,
        "the Prep panel builds only the rows near its view: {prep:?}"
    );
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    let id =
        shell.read_run(|run| super::panel::body_id(run, Panel::Encounter, run.page.selected()));
    let column = shell.read(|root| root.pages.run.panel_scroll(&id).bounds());
    let ring = format!("{}+6", kit::markdown::FOCUSED);
    assert!(
        shell
            .bounds("+6")
            .is_some_and(|place| place.top() >= column.bottom()),
        "the link starts out of view"
    );
    for _ in 0..120 {
        shell.press("tab");
        if let Some(place) = shell.bounds(&ring) {
            assert!(
                place.top() >= column.top() && place.bottom() <= column.bottom(),
                "the focused link is in the panel’s view: {place:?} in {column:?}"
            );
            for control in [TARGET, "Next turn"] {
                shell.click(control);
                if control == TARGET {
                    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
                    shell.click("Prep");
                }
                assert_eq!(
                    shell.expect_unclipped("+6").top(),
                    place.top(),
                    "Prep keeps its place after {control}"
                );
            }
            shell.click_through(&["End fight…", "id:run-end-confirm", "Prep"]);
            assert!(shell.read_run(|run| run.ended() && run.page.panel() == Panel::Encounter));
            let ended = shell.expect_unclipped("run-ended-panel-body");
            shell.update(|root, window, cx| window.focus(&root.focus, cx));
            let start = shell.expect_bounds("+6", "the distant Prep link is a Tab stop in Results");
            assert!(
                start.top() >= ended.bottom(),
                "the link starts below Results: {start:?} in {ended:?}"
            );
            for _ in 0..120 {
                shell.press("tab");
                if let Some(link) = shell.bounds(&ring) {
                    assert!(link.top() >= ended.top() && link.bottom() <= ended.bottom());
                    shell.expect_unclipped("+6");
                    return;
                }
            }
            panic!("Tab never reached the Prep link in Results");
        }
    }
    panic!("Tab never reached the Prep link");
}

/// The Spells tab uses the linked character’s own description, even without a Library match.
#[test]
fn linked_spell_layout() {
    use crate::gui::pages::party::tests::{add_cantrip, cantrip_layout};
    let views = crate::gui::harness::layout(
        "run-sheet-spell",
        Seed::Campaign,
        |shell| {
            open_saved(shell, RUN);
            select(shell, PLAYER);
            on_run(shell, |run| {
                let sheet = run.sheet.as_mut().expect("the selected player’s sheet");
                add_cantrip(std::sync::Arc::make_mut(sheet));
            });
            let log = shell.read_run(Run::log_len);
            shell.click_through(&["id:run-sheet-pages-Spells", "Ash Veil"]);
            assert_eq!(shell.read_run(Run::log_len), log, "reading does not roll");
            if shell.size().height == px(640.) {
                shell.expect_unclipped("id:run-sheet-pages-Spells");
            }
        },
        |shell| {
            let layout = cantrip_layout(shell);
            if shell.size().height == px(640.) {
                let tabs = "id:run-sheet-pages-Spells";
                assert!(
                    (0..8).any(|_| {
                        shell.press("shift-tab");
                        kit::probe::focused()
                            .is_some_and(|(focus, _)| Some(focus) == shell.bounds(tabs))
                    }),
                    "Shift-Tab returns to Spells"
                );
                shell.expect_unclipped(tabs);
            }
            layout
        },
    );
    assert!(
        views.narrow.height > views.desktop.height,
        "the wider side panel needs fewer lines for the cantrips: {views:?}"
    );
    assert!(
        !views.minimum.fireball && views.narrow.fireball,
        "{views:?}"
    );
}

/// Use the real add-to-fight and spell resolution paths, including two copies
/// of one definition. A direct roll never spends a use or applies damage.
#[test]
fn live_spellbook() {
    let mut visible_effects = Vec::new();
    for (w, h) in [
        (960, 640),
        (960, 1080),
        (1200, 800),
        (1920, 1080),
        (1920, 2160),
        (3840, 2160),
    ] {
        let mut shell = Shell::sized("run-spells", Seed::Campaign, w as f32, h as f32);
        open_saved(&mut shell, RUN);
        let capture = |shell: &mut Shell, step: &str| {
            shell.capture(&format!("run-spells__{step}__{w}x{h}"));
        };
        let add = |run: &mut Run, file: &str| {
            let path = format!("definitions/creatures/{file}.md");
            let source = splat::content::definitions::source_file(&path).unwrap();
            let entry = splat::content::Entry::parse(&path, source).unwrap();
            let at = run.state().participants.len();
            run.add_entry_to_fight(std::sync::Arc::new(entry), None)
                .unwrap();
            at
        };
        let (mage, twin, lich, dragon) = on_run(&mut shell, |run| {
            let rows = (
                add(run, "archmage"),
                add(run, "archmage"),
                add(run, "lich"),
                add(run, "adult_red_dragon"),
            );
            run.select(rows.0);
            rows
        });
        shell.settle();
        capture(&mut shell, "01-stats");
        if w == 960 {
            compact_name(&mut shell, "Archmage 2", "Ar", " 2");
            compact_name(&mut shell, "Cinder Wolf 2", "Ci", " 2");
            compact_name(&mut shell, "Archmage", "Ar", "");
        }
        shell.expect_unclipped("Pause fight");
        shell.click("End fight…");
        shell.expect_unclipped("Back to fight");
        capture(&mut shell, "02-end-dialog");
        shell.press("escape");
        shell.click("Amount");
        shell.press("shift-f10");
        for name in ["Conditions", "Correct", "Tag", "Mark absent"] {
            shell.expect_unclipped(Query::menu(name));
        }
        capture(&mut shell, "02-row-menu");
        shell.press("escape");
        let roster = shell.read(|root| root.pages.run.roster_scroll.bounds());
        shell.click("Log");
        shell.expect_unclipped("Close Log");
        assert_eq!(
            shell.read(|root| root.pages.run.roster_scroll.bounds()),
            roster
        );
        capture(&mut shell, "03-log");
        shell.click("Prep");
        shell.expect_unclipped("Close Prep");
        assert_eq!(
            shell.read(|root| root.pages.run.roster_scroll.bounds()),
            roster
        );
        capture(&mut shell, "04-prep");
        assert_eq!(shell.read_run(|run| run.page.selected()), mage);
        shell.click("Close Prep");
        shell.click("Spells");
        capture(&mut shell, "05-spells");
        if w == 1200 {
            let tile = shell.expect_unclipped(Query::under("run-reader", "Prestidigitation"));
            crate::gui::pages::reader::tests::rest_pointer(&mut shell, tile.center());
            shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
            shell.expect_unclipped("Link card");
            assert!(shell.shows_text("Components: V, S"));
        }
        shell.click(Query::under("run-reader", "Prestidigitation"));
        shell.expect_no_target("Link card", "the expanded action takes over");
        capture(&mut shell, "05-prestidigitation");
        let effects = [
            "Sensory Effect.",
            "Fire Play.",
            "Clean or Soil.",
            "Minor Sensation.",
            "Magic Mark.",
            "Minor Creation.",
        ];
        let shown = effects
            .iter()
            .filter(|name| {
                shell
                    .text_bounds(|s| s.starts_with(**name))
                    .is_some_and(|bounds| {
                        bounds.size.height >= crate::gui::theme::Type::Body.line_px()
                    })
            })
            .count();
        assert!(
            shown >= if w >= 1200 { 2 } else { 1 },
            "{w}×{h} opens on {shown} effects"
        );
        visible_effects.push(shown);
        if w >= 1200 {
            assert!(
                shell.shows_text("Components: V, S"),
                "the spell shows its casting facts"
            );
        }
        let close = shell.expect_unclipped("Close Prestidigitation");
        let roster_offset = shell.read(|root| root.pages.run.roster_scroll.offset());
        let lookup = shell.scroll_into_view("Open Prestidigitation in Lookup");
        assert!(
            shell.has_text(|s| s.starts_with("Minor Creation.") && s.contains("no monetary worth"))
        );
        // Scroll back over the visible end of the spell, even when its start is above the window.
        let now = shell.expect_bounds("Close Prestidigitation", "the open spell");
        let by = close.top() - now.top();
        if by > px(0.0) {
            let factor = shell.read(|root| root.app.touchpad_speed.factor());
            shell.scroll(
                lookup,
                gpui::ScrollDelta::Pixels(point(px(0.0), by / factor)),
                gpui::Modifiers::default(),
            );
        }
        shell.expect_unclipped("Close Prestidigitation");
        assert_eq!(
            shell.read(|root| root.pages.run.roster_scroll.offset()),
            roster_offset
        );
        shell.click("Close Prestidigitation");
        shell.expect_no_target("Close Prestidigitation", "the spell closed");
        shell.expect_unclipped(Query::under("run-reader", "Prestidigitation"));
        if w == 1200 {
            // Closing returns focus to the trigger. Keyboard activation moves into the panel.
            shell.press("enter");
            shell.expect_unclipped(&format!("{}Close Prestidigitation", kit::markdown::FOCUSED));
            shell.press("enter");
            shell.expect_unclipped(&format!("{}Prestidigitation", kit::markdown::FOCUSED));
            shell.expect_no_target("Close Prestidigitation", "Enter closed the panel");
        }
        shell.click("Spells");
        let fly = shell.expect_bounds("Fly", "the concentration spell");
        let cast = shell.expect_bounds("Cast Fly", "the Cast for that spell");
        assert!(
            (cast.top() - fly.top()).abs() <= crate::gui::theme::Density::Read.control(),
            "Cast stays in the same spell’s cell: {cast:?} and {fly:?}"
        );
        if w == 1200 {
            let tile = shell.expect_unclipped(Query::under("run-reader", "Lightning Bolt"));
            crate::gui::pages::reader::tests::rest_pointer(&mut shell, tile.center());
            shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
            let card = shell.expect_unclipped("Link card");
            let summary = shell
                .text_bounds(|s| s.contains("12d6") && s.contains("DC 17"))
                .expect("the current cast");
            assert!(card.contains(&summary.center()));
            assert!(shell.shows_text("Press the name to read the spell."));
            assert!(shell.shows_text("Printed rules · Level 3"));
            capture(&mut shell, "05-bolt-card");
        }
        shell.click(Query::under("run-reader", "Lightning Bolt"));
        capture(&mut shell, "06-lightning");
        let dice = shell.expect_unclipped("12d6");
        let time = shell
            .text_bounds(|s| s == "Casting time: Action")
            .expect("the casting time");
        assert!(
            dice.bottom() <= time.top(),
            "the cast comes before the reference facts"
        );
        shell.expect_unclipped("Choose targets for Lightning Bolt");
        let remaining = |run: &Run, row: usize, name: &str| {
            run.state().participants[row]
                .conditions
                .iter()
                .find_map(|condition| match condition.time() {
                    Some(crate::encounter_run::effect::Time::Uses { left, .. })
                        if condition.name() == name =>
                    {
                        Some(left)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let left = |shell: &mut Shell, row: usize, name: &str| {
            shell.read_run(|run| remaining(run, row, name))
        };
        let before = shell.read_run(Run::log_len);
        shell.click("12d6");
        assert_eq!(shell.read_run(Run::log_len), before + 1);
        assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 2);
        assert!(shell.read_run(|run| run.amount().is_empty()));
        let result = shell.read_run(|run| run.card_roll().unwrap().total);
        shell.expect_unclipped("Roll result");
        assert!(shell.read_run(|run| run.dock_roll().is_none()));
        shell.click("id:run-transfer");
        capture(&mut shell, "06a-choose-recipient");
        shell.click(&format!("Put {result} in Amount for Cinder Wolf 2"));
        assert_eq!(
            shell.read_run(|run| run.amount().to_owned()),
            result.to_string()
        );
        assert_eq!(
            shell.read_run(|run| run.state().participants[run.page.selected()].shown_name()),
            "Cinder Wolf 2"
        );
        on_run(&mut shell, |run| run.select(mage));
        assert!(
            shell.read_run(|run| run.amount().is_empty()),
            "selecting a new target retires copied damage"
        );
        shell.click(Query::under("run-reader", "Lightning Bolt"));
        shell.click("12d6");
        shell.click("id:run-transfer");
        let total = shell.read_run(|run| run.card_roll().unwrap().total);
        shell.click(&format!("Put {total} in Amount for Archmage"));
        shell.click("12d6");
        assert!(
            shell.read_run(|run| run.amount().is_empty()),
            "a new result retires copied damage"
        );
        shell.replace_in("Amount", "17");
        shell.click("12d6");
        assert_eq!(
            shell.read_run(|run| run.amount().to_owned()),
            "17",
            "a roll keeps typed damage"
        );
        shell.scroll_into_view("Spend Lightning Bolt · 2 of 2 left");
        let card = shell.expect_bounds("12d6", "the open spell’s roll");
        let restore = shell.expect_unclipped("Restore Lightning Bolt");
        shell.click_starting("Spend Lightning Bolt");
        assert_eq!(shell.expect_bounds("12d6", "the spell stays open"), card);
        let pip = shell.scroll_into_view("Spend Lightning Bolt · 1 of 2 left");
        shell.click_at(pip);
        shell.click_at(pip);
        assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 0);
        assert_eq!(
            shell.expect_bounds("12d6", "the spent spell stays open"),
            card
        );
        assert_eq!(shell.expect_unclipped("Restore Lightning Bolt"), restore);
        assert_eq!(left(&mut shell, twin, "Lightning Bolt"), 2);
        assert!(
            !kit::probe::names()
                .iter()
                .any(|name| name.starts_with("Spend Lightning Bolt")),
            "Spent has no spend button"
        );
        capture(&mut shell, "07-spent");
        shell.click("Restore Lightning Bolt");
        assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 2);
        shell.press("ctrl-z");
        assert_eq!(left(&mut shell, mage, "Lightning Bolt"), 0);
        shell.click("Cone of Cold");
        shell.expect_bounds("12d8", "level nine");
        shell.replace_in("Amount", "1");
        shell.press("backspace");
        assert!(shell.read_run(|run| run.amount().is_empty()));
        shell.click_through(&["Teleport", "1d100"]);
        assert_eq!(
            shell.read_run(|run| run.card_roll().unwrap().expression.clone()),
            "1d100"
        );
        let line = shell.read_run(|run| run.card_roll().unwrap().line());
        assert!(
            line.contains("Teleport: 1d100: ["),
            "one destination roll: {line}"
        );
        shell.expect_no_target("id:run-transfer", "a destination die is not damage");
        shell.click("Reactions");
        shell.click_starting("Spend Protective Magic");
        assert_eq!(left(&mut shell, mage, "Protective Magic"), 2);
        on_run(&mut shell, |run| run.select(lich));
        shell.click("Spells");
        shell.click(Query::under("run-reader", "Lightning Bolt"));
        shell.expect_bounds("10d6", "level five");
        capture(&mut shell, "08-lich");
        shell.scroll_into_view("Choose targets for Lightning Bolt");
        shell.click("Choose targets for Lightning Bolt");
        let armed = shell.read_run(|run| {
            run.armed_view()
                .expect("the lich targets a spell")
                .link
                .clone()
        });
        assert!(crate::rolls::tile_detail(&armed).contains("10d6"));
        shell.press("escape");
        assert!(shell.read_run(|run| run.armed_view().is_none()));
        shell.click("Legendary");
        shell.expect_unclipped("Active section: Legendary");
        let spend = shell.expect_unclipped("Spend Legendary actions · 3 of 3 left");
        shell.click_at(spend.center());
        assert_eq!(left(&mut shell, lich, "Legendary actions"), 2);
        capture(&mut shell, "09-legendary");
        shell.expect_unclipped("Active section: Legendary");
        let next = shell.expect_unclipped("Spend Legendary actions · 2 of 3 left");
        assert_eq!(
            next.top(),
            spend.top(),
            "spending keeps the counter in place"
        );
        shell.scroll(
            next.center(),
            gpui::ScrollDelta::Lines(point(0.0, 1000.0)),
            gpui::Modifiers::default(),
        );
        shell.settle();
        shell.expect_unclipped("Active section: Stats");
        on_run(&mut shell, |run| run.select(dragon));
        capture(&mut shell, "10-dragon");
        shell.click_starting("Spend Legendary Resistance");
        assert_eq!(left(&mut shell, dragon, "Legendary Resistance"), 2);
        assert_eq!(left(&mut shell, lich, "Legendary actions"), 2);
        shell.click("Legendary");
        assert_eq!(
            kit::probe::find_all("Scorching Ray").len(),
            2,
            "a legendary action reuses its listed spell"
        );
        capture(&mut shell, "11-dragon-legendary");
        shell.click("Spells");
        assert_eq!(
            kit::probe::find_all("Fireball").len(),
            1,
            "the explicit spell wins over a campaign namesake"
        );
        shell.click(Query::under("run-reader", "Fireball").role(gpui::Role::Button));
        shell.expect_unclipped("Spend Fireball · 1 of 1 left");
        shell.expect_unclipped("Choose targets for Fireball");
        assert!(
            shell.shows_text("Save: half on a success"),
            "Fireball gives its save rule"
        );
        capture(&mut shell, "11-fireball");
        if w == 1200 {
            // The claw’s secondary save can be targeted without rolling the attack.
            let ghoul = on_run(&mut shell, |run| {
                let row = add(run, "ghoul");
                run.select(row);
                row
            });
            let log = shell.read_run(Run::log_len);
            let save = shell.target_starting(Query::link("Choose a target"));
            shell.click(Query::link(&save));
            assert!(shell.read_run(|run| {
                run.armed().is_some_and(|armed| {
                    armed.actor == ghoul
                        && crate::rolls::tile_detail(&armed.link) == "DC 10 Constitution"
                })
            }));
            assert_eq!(shell.read_run(Run::log_len), log);
            shell.press("escape");
        }
        let silver = on_run(&mut shell, |run| {
            let row = add(run, "ancient_silver_dragon");
            run.select(row);
            row
        });
        shell.click("Spells");
        let knife = shell.scroll_into_view(Query::under("run-reader", "Ice Knife"));
        if w == 1200 {
            crate::gui::pages::reader::tests::rest_pointer(&mut shell, knife);
            shell.wait(kit::link_card::WAIT + std::time::Duration::from_millis(50));
            shell.expect_unclipped("Link card");
            assert!(shell.has_text(|s| s.contains("+15 · 1d10 piercing")));
            assert!(shell.has_text(|s| s.contains("Hit or miss · DC 23 Dexterity · 3d6 cold")));
            assert!(shell.shows_text("Components: S"));
            capture(&mut shell, "12-knife-card");
        }
        shell.click(Query::under("run-reader", "Ice Knife"));
        let attack = "Choose a target for Ice Knife";
        let save = "Choose targets for Ice Knife on hit or miss";
        for name in [attack, "1d10", save, "3d6"] {
            shell.expect_unclipped(name);
        }
        assert!(
            shell.shows_text("Hit or miss: no damage on a success"),
            "Ice Knife gives the explosion rule"
        );
        capture(&mut shell, "12-ice-knife");
        if w == 1200 {
            let mut cast = None;
            for (action, expected) in [
                (attack, "+15 · 1d10 piercing"),
                (save, "DC 23 Dexterity · 3d6 cold"),
            ] {
                let log = shell.read_run(Run::log_len);
                shell.click(action);
                let occurrence = shell.read_run(|run| {
                    let armed = run.armed().expect("the selected effect");
                    assert_eq!(armed.actor, silver);
                    assert_eq!(crate::rolls::tile_detail(&armed.link), expected);
                    run.armed_view().unwrap().occurrence.unwrap()
                });
                assert_eq!(*cast.get_or_insert(occurrence), occurrence);
                assert_eq!(shell.read_run(Run::log_len), log);
                if action == save {
                    assert!(
                        shell.read_run(|run| run.amount().is_empty() && run.targets().is_empty())
                    );
                }
                shell.click(TARGET);
                assert!(shell.read_run(Run::log_len) > log);
                if action == attack {
                    shell.replace_in("Amount", "9");
                } else {
                    shell.right_click(TARGET);
                    shell.click(Query::menu("Save failed"));
                    assert!(
                        shell.read_run(|run| run.amount().is_empty()),
                        "the failed save cannot spend the hit"
                    );
                }
            }
            shell.click("Roll damage");
            assert!(shell.read_run(|run| run.armed().unwrap().damage.is_some()));
            shell.press("escape");
        }
        // Resume through the UI after each Ice Knife path. At the other sizes
        // check the same file without refreshing the whole encounter list.
        let check = |run: &Run| {
            assert_eq!(remaining(run, mage, "Lightning Bolt"), 0);
            assert_eq!(remaining(run, twin, "Lightning Bolt"), 2);
            assert_eq!(remaining(run, dragon, "Legendary Resistance"), 2);
        };
        if matches!((w, h), (1200, 800) | (960, 640)) {
            open_saved(&mut shell, RUN);
            shell.read_run(check);
        } else {
            let path = shell.read_run(|run| run.path().unwrap().to_owned());
            check(&Run::open(&path, shell.campaign().id).unwrap());
        }
    }
    assert!(
        visible_effects[0] < visible_effects[3],
        "{visible_effects:?}"
    );
    assert!(
        visible_effects[2] < visible_effects[3],
        "{visible_effects:?}"
    );
    assert_eq!(visible_effects[4..], [6, 6]);
}
