//! The run page's workflows, one test for each. `captures.rs` holds the layouts and the scale.
use super::tests_open::{open_saved, read_fights, start};
use crate::Page;
use crate::combat_sync::SyncState;
use crate::encounter_run::{Command, Condition, Field, Panel, Participant, Phase, Run};
use crate::fixtures::{RUN, Seed};
use crate::gui::harness::{Exit, Query, Shell};
use crate::gui::kit::probe::{names, unique_name};
use crate::gui::pages::sessions::tests as sessions;
use crate::gui::pages::trackers::tests::{race_in_play, value};
use gpui::{Modifiers, Window, px};
use splat::dice::Random;
use splat_campaign::file_batch::outside;
use splat_combat::encounter_run::{NOBODY_ACTS, NOBODY_PRESENT};
use std::fs;
use std::path::PathBuf;

pub(super) const SHRINE: &str = "Encounters/Shrine of Cinders.md";
pub(crate) const CASTER: &str = "Ember Cultist";
pub(crate) const WOLF: &str = "Cinder Wolf 1";
pub(crate) const OTHER: &str = "Cinder Wolf 2";
pub(super) const HERO: &str = "Brannoch Vale";
pub(super) const PLAYER: &str = "Iselle Marrowind";
const SABLE: &str = "Sable Harrowgate";
const EFFECT: &str = "Effect: words for this row";

pub(crate) fn on_run<R>(shell: &mut Shell, change: impl FnOnce(&mut Run) -> R) -> R {
    shell.update(|root, _, cx| {
        let result = change(root.app.encounters.run_mut().expect("an open run"));
        cx.notify();
        result
    })
}

pub(super) fn play(shell: &mut Shell, command: Command) {
    on_run(shell, |run| run.run_command(command));
}

pub(crate) fn index_in(run: &Run, name: &str) -> usize {
    let mut rows = run.rows().iter();
    rows.position(|p| p.name == name)
        .unwrap_or_else(|| panic!("no participant {name}"))
}

pub(super) fn index(shell: &mut Shell, name: &str) -> usize {
    shell.read_run(|run| index_in(run, name))
}

pub(super) fn row(shell: &mut Shell, name: &str) -> Participant {
    shell.read_run(|run| run.rows()[index_in(run, name)].clone())
}

pub(crate) fn hp(shell: &mut Shell, name: &str) -> i64 {
    row(shell, name).hp().unwrap()
}

/// The words of a row's conditions, joined.
pub(super) fn states(shell: &mut Shell, name: &str) -> String {
    let words = row(shell, name).conditions;
    words
        .iter()
        .map(Condition::words)
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn give(shell: &mut Shell, name: &str, words: &str) {
    let at = index(shell, name);
    play(shell, Command::Condition(at, words.to_owned()));
}

pub(super) fn select(shell: &mut Shell, name: &str) {
    let at = index(shell, name);
    on_run(shell, |run| run.select(at));
}

pub(super) fn count(shell: &mut Shell) -> usize {
    shell.read_run(|run| run.rows().len())
}

pub(super) fn phase(shell: &mut Shell) -> Phase {
    shell.read_run(|run| run.state().phase.clone())
}

fn panel(shell: &mut Shell) -> Panel {
    shell.read_run(|run| run.page.panel)
}

pub(crate) fn selected(shell: &mut Shell) -> String {
    shell.read_run(|run| run.rows()[run.page.selected].name.clone())
}

pub(crate) fn turn(shell: &mut Shell) -> Option<String> {
    shell.read_run(|run| run.current().map(|at| run.rows()[at].name.clone()))
}

pub(super) fn amount(shell: &mut Shell) -> String {
    shell.read_run(|run| run.amount().to_owned())
}

pub(super) fn last_log(shell: &mut Shell) -> String {
    shell.read_run(|run| run.state().log.last().unwrap().clone())
}

/// What an unfinished hit holds: its targets, the halved rows, the amount.
pub(super) fn aim(shell: &mut Shell) -> (Vec<usize>, Vec<usize>, String) {
    shell.read_run(|run| {
        let halved = (0..run.rows().len()).filter(|row| run.takes_half(*row));
        (run.targets(), halved.collect(), run.amount().to_owned())
    })
}

fn state(shell: &mut Shell) -> serde_json::Value {
    shell.read_run(|run| serde_json::to_value(run.state()).unwrap())
}

fn typed(shell: &mut Shell, name: &str, field: Field) -> Option<String> {
    let key = row(shell, name).key;
    shell.read_run(|run| run.typed(&key, field).map(str::to_owned))
}

pub(super) fn whole(shell: &mut Shell, targets: &[&str]) {
    for target in targets {
        shell.expect_unclipped(*target);
    }
}

pub(super) fn enter(shell: &mut Shell, field: &str, words: &str) {
    shell.replace_in(field, words);
    shell.press("enter");
}

pub(super) fn ctrl_click(shell: &mut Shell, name: &str) {
    let at = shell.bounds(name).unwrap().center();
    shell.click_at_with(at, Modifiers::control());
}

fn run_path(shell: &mut Shell) -> PathBuf {
    shell.read_run(|run| run.path().unwrap().to_owned())
}

pub(super) fn connected(shell: &mut Shell) {
    shell.update_app(|app| app.settings.simulate(crate::settings::Account::Connected));
}

pub(super) fn conflict_choice(shell: &mut Shell, who: &str, key: &str, sheet: bool) -> String {
    shell.read_run(|run| {
        let rows = run.syncs()[&index_in(run, who)].conflict_rows();
        let row = rows.into_iter().find(|row| row.key == key).unwrap();
        let label = if sheet {
            crate::gui::pages::party::sync_editor::USE_SHEET
        } else {
            row.keep
        };
        format!("{who} · {} · {label}", row.title)
    })
}

#[test]
fn an_amount_hits_heals_halves_and_comes_back() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    on_run(&mut shell, Run::simulate_no_steps);
    shell.capture("encounter-run__02-live-with-no-history__1200x800");
    shell.press("ctrl-z");
    shell.expect_words("Nothing more to undo.");
    shell.capture("encounter-run__02b-nothing-to-undo__1200x800");
    shell.click("Roll dice");
    let rolled = shell.read_run(|run| run.dock_roll().is_some());
    assert!(rolled, "the words of Ctrl+Z cover no button");
    let before = turn(&mut shell);
    shell.click("Next turn");
    assert_ne!(before, turn(&mut shell));
    shell.click(CASTER);
    let full = hp(&mut shell, CASTER);
    // A leading sign is the verb, and a sum is its total.
    for (words, lost) in [("7", 7), ("+3", 4), ("1+2", 7)] {
        shell.type_text(words);
        shell.press("enter");
        assert_eq!(hp(&mut shell, CASTER), full - lost, "{words}");
    }
    // A digit typed here or sent from the roster is the field's edit.
    let steps = shell.read_run(Run::step_count);
    shell.press("8 ctrl-z");
    assert_eq!(amount(&mut shell), "", "Undo edits the number first");
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("7 ctrl-z");
    assert_eq!(amount(&mut shell), "", "Undo also edits a redirected digit");
    shell.press("9 c down escape");
    shell.expect_focus("Amount");
    assert_eq!(amount(&mut shell), "9");
    shell.press("ctrl-a backspace");
    assert_eq!(shell.read_run(Run::step_count), steps);
    // Closing Conditions with the same button gives Backspace to Amount too.
    let before = hp(&mut shell, CASTER);
    shell.press("1 c");
    shell.click("Conditions for this participant");
    shell.press("backspace 2 enter");
    assert_eq!(before - hp(&mut shell, CASTER), 2);
    shell.press("ctrl-z ctrl-a backspace");
    // Words that do not read stay, with the reason beside them, and change nothing.
    for words in ["1.5", "1 2", "\u{ff11}2", "5-"] {
        shell.insert_text(words);
        shell.press("enter");
        let reason = format!("Splat cannot read “{words}”.");
        assert!(shell.has_text(|text| text.contains(&reason)), "{words}");
        assert_eq!(amount(&mut shell), words);
        if words == "5-" {
            shell.capture("encounter-run__05b-amount-refused__1200x800");
        }
        shell.press("ctrl-a backspace");
        assert!(!shell.has_text(|text| text.contains(&reason)));
    }
    assert_eq!(shell.read_run(Run::step_count), steps);
    // A sign typed anywhere on the page starts an amount.
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.type_text("=20");
    assert_eq!(amount(&mut shell), "=20");
    shell.press("ctrl-a backspace 8");
    // Amount takes no letter, and no letter alone runs a command of the fight.
    let now = |shell: &mut Shell| (shell.read_run(Run::step_count), turn(shell), amount(shell));
    let before = now(&mut shell);
    shell.press("s t u n x shift-a shift-c");
    assert_eq!(now(&mut shell), before, "a letter changed the fight");
    shell.press("ctrl-a backspace");

    let undo = shell.expect_unclipped("id:run-undo");
    shell.click("id:run-undo");
    let redo = shell.read_run(|run| run.redo_label().unwrap());
    assert!(undo.right() <= shell.expect_unclipped(&redo).left());
    assert_eq!(hp(&mut shell, CASTER), full - 4);
    assert_eq!(amount(&mut shell), "1+2");
    shell.click(&redo);
    assert_eq!(hp(&mut shell, CASTER), full - 7);
    assert_eq!(amount(&mut shell), "");

    // The half mark acts on its own row and keeps the targets.
    ctrl_click(&mut shell, WOLF);
    let cultist = index(&mut shell, CASTER);
    let mark = format!("Half damage for {CASTER}");
    let (at, name) = (
        shell.bounds(&mark).unwrap(),
        shell.bounds("Name of Ember Cultist").unwrap(),
    );
    assert!(!at.intersects(&name));
    shell.drag(at.center(), name.center());
    assert!(aim(&mut shell).1.is_empty(), "a press must end on the mark");
    shell.screen_reader();
    shell.type_in(&mark, "9");
    assert_eq!(shell.accessible("Button", &mark)["toggled"], "True");
    let (targets, halved, _) = aim(&mut shell);
    assert_eq!((targets.len(), halved), (2, vec![cultist]));
    let wolf_hp = hp(&mut shell, WOLF);
    shell.press("enter");
    let now = [CASTER, WOLF].map(|name| hp(&mut shell, name));
    assert_eq!(now, [full - 11, wolf_hp - 9]);
    shell.expect_unclipped("Undo: damage for 2 participants");
    // With no digit of its own, Amount gives Ctrl+Z to the fight.
    shell.press("ctrl-z");
    let now = [CASTER, WOLF].map(|name| hp(&mut shell, name));
    assert_eq!(now, [full - 7, wolf_hp], "one step for both rows");
    shell.expect_unclipped("Redo: damage for 2 participants");
    assert_eq!(aim(&mut shell), (targets, vec![cultist], "9".into()));
    shell.press("ctrl-shift-z");
    assert_eq!(
        [CASTER, WOLF].map(|name| hp(&mut shell, name)),
        [full - 11, wolf_hp - 9]
    );
    assert_eq!(amount(&mut shell), "");
    let damage = shell.read_run(Run::undo_label);
    assert_eq!(damage, "Undo: damage for 2 participants");
    let current = turn(&mut shell);
    shell.click_through(&["Next turn", "Undo: next turn"]);
    shell.expect_unclipped(&damage);
    shell.expect_unclipped("Redo: next turn");
    shell.press("ctrl-shift-z");
    assert_ne!(turn(&mut shell), current);
    shell.press("ctrl-z ctrl-z");
    assert_eq!(turn(&mut shell), current);
    assert_eq!(
        [CASTER, WOLF].map(|name| hp(&mut shell, name)),
        [full - 7, wolf_hp]
    );

    // The keyboard does the same on its own row, and the letters act on that row.
    shell.press("escape");
    shell.click(CASTER);
    // One plain target has no half, and H says so.
    shell.press("h");
    let refused = shell.read_run(|run| run.error.clone());
    let why = "For one target, type the damage it takes.";
    assert_eq!(refused.as_deref(), Some(why));
    shell.expect_contains(why);
    shell.capture("encounter-run__05c-no-half__1200x800");
    shell.press("ctrl-up");
    let key_row = shell.read_run(Run::key_row);
    let name = shell.read_run(|run| run.rows()[key_row].name.clone());
    assert_ne!(key_row, cultist);
    shell.expect_bounds(&format!("Keyboard on {name}"), "the outlined row");
    shell.press("space h 9");
    assert_eq!(aim(&mut shell).1, [key_row]);
    let held = aim(&mut shell);
    // The keyboard can leave both targets while the dock still addresses the pair.
    shell.press("ctrl-up");
    assert!(shell.read_run(|run| !run.is_target(run.key_row())));
    assert_eq!(aim(&mut shell), held);
    for (button, hint) in [
        ("Conditions for 2 targets", "Conditions for 2 targets"),
        (
            "Effect on 2 targets",
            "Effect on 2 targets, such as Bless 10 rounds",
        ),
    ] {
        assert_eq!(shell.accessible("Button", button)["description"], hint);
    }
    shell.press("ctrl-down");
    assert_eq!(shell.read_run(Run::key_row), key_row);
    // Letters find a condition by its name. Space goes on, and Enter ends the visit.
    shell.press("c");
    assert_eq!(panel(&mut shell), Panel::Conditions);
    shell.press("down space");
    assert!(states(&mut shell, &name).contains("Deafened"));
    let before = turn(&mut shell);
    shell.press("n i t");
    assert_eq!((aim(&mut shell), turn(&mut shell)), (held.clone(), before));
    shell.press("p r space p space r enter");
    let after = (
        states(&mut shell, &name),
        panel(&mut shell),
        aim(&mut shell),
    );
    let marked = "Deafened · Prone · Paralyzed · Restrained".to_owned();
    assert_eq!(
        after,
        (marked, Panel::Reference, held.clone()),
        "conditions by key"
    );
    // They go to each target, as the damage does. The one that has it keeps it, and one Undo takes
    // back what the act gave.
    let both = |shell: &mut Shell| [&*name, CASTER].map(|name| states(shell, name));
    let before = both(&mut shell);
    assert_eq!(before[0], before[1]);
    give(&mut shell, CASTER, "Frightened");
    let one = both(&mut shell);
    shell.click("Amount");
    shell.expect_focus("Amount");
    assert_eq!(
        shell.accessible("Button", "Effect on 2 targets")["description"],
        "Effect on 2 targets, such as Bless 10 rounds (E)"
    );
    shell.press("c");
    whole(
        &mut shell,
        &["Selected: 2 targets", "Conditions for 2 targets"],
    );
    shell.expect_words("1 of 2 targets");
    shell.expect_accessible_focus("Blinded");
    assert_eq!(
        shell.accessible("Button", "Effect on 2 targets")["description"],
        "Effect on 2 targets, such as Bless 10 rounds"
    );
    shell.expect_unclipped("Other effect on 2 targets");
    shell.capture("encounter-run__08-conditions-for-two-targets__1200x800");
    // Adding the missing condition gives level 1 and leaves the first level alone.
    give(&mut shell, CASTER, "Exhaustion 4");
    let partial = both(&mut shell);
    shell.expect_unclipped("label:Exhaustion");
    shell.expect_accessible_toggle("Button", "Exhaustion", "False");
    shell.expect_no_target("label:Exhaustion 4", "the button does not give level 4");
    shell.expect_words("1 of 2 targets at level 4");
    shell.capture("encounter-run__08b-partial-exhaustion__1200x800");
    shell.click("Exhaustion");
    let added = both(&mut shell);
    assert_eq!(added[1], partial[1]);
    let other = row(&mut shell, &name);
    let levels: Vec<_> = other
        .conditions
        .iter()
        .filter_map(|c| crate::encounter_run::view::exhaustion(c.name()))
        .collect();
    assert_eq!(levels, [1]);
    on_run(&mut shell, |run| {
        run.undo();
    });
    assert_eq!(both(&mut shell), partial);
    shell.expect_words("1 of 2 targets at level 4");
    for (words, label, removal) in [
        ("Exhaustion 4", "label:Exhaustion 4", "exhaustion 4 → 0"),
        ("Exhaustion 2", "label:Exhaustion", "remove Exhaustion"),
    ] {
        give(&mut shell, &name, words);
        assert!(both(&mut shell)[0].contains(words));
        shell.expect_unclipped(label);
        let spoken = label.strip_prefix("label:").unwrap();
        shell.expect_accessible_toggle("Button", spoken, "True");
        shell.press("left e x");
        shell.expect_accessible_focus(spoken);
        let levels = both(&mut shell);
        shell.press("space");
        let step = format!("{removal} for 2 participants");
        assert_eq!(shell.read_run(Run::undo_label), format!("Undo: {step}"));
        assert!(
            both(&mut shell)
                .iter()
                .all(|words| !words.contains("Exhaustion"))
        );
        on_run(&mut shell, Run::undo);
        assert_eq!(both(&mut shell), levels);
        assert_eq!(
            shell.read_run(Run::redo_label),
            Some(format!("Redo: {step}"))
        );
        on_run(&mut shell, |run| {
            run.undo();
        });
    }
    on_run(&mut shell, |run| {
        run.undo();
    });
    shell.press("f enter e");
    shell.type_text("Bless 10 rounds");
    shell.expect_accessible_focus("Effect on 2 targets");
    shell.press("enter");
    for states in both(&mut shell) {
        assert!(
            states.contains("Frightened") && states.contains("Bless 10"),
            "{states}"
        );
    }
    on_run(&mut shell, |run| {
        run.undo();
        run.undo();
    });
    assert_eq!((both(&mut shell), aim(&mut shell)), (one, held));
    // With a time it is the same: the target that has it keeps its own time.
    let clocks = |shell: &mut Shell| {
        [&*name, CASTER].map(|name| {
            let mut all = row(shell, name).conditions;
            all.retain(|condition| condition.named("Frightened"));
            all
        })
    };
    for turn in ["", ", end of Ember Cultist's turn"] {
        give(&mut shell, CASTER, "Frightened 2 rounds, start of turn");
        let before = clocks(&mut shell);
        assert_eq!((before[0].len(), before[1].len()), (0, 1));
        shell.press("e");
        shell.type_text(&format!("Frightened 10 rounds{turn}"));
        shell.press("enter");
        let after = clocks(&mut shell);
        assert!(after[0][0].words().contains("10"), "{after:?}");
        assert_eq!(after[0][0].clock().is_some(), !turn.is_empty());
        assert_eq!(after[1], before[1], "its own time stays");
        shell.press("e");
        shell.type_text(&format!("Frightened 3 rounds{turn}"));
        shell.press("enter");
        shell.expect_words("Each target has Frightened. Choose one creature to change it.");
        assert_eq!(clocks(&mut shell), after);
        shell.press("ctrl-a backspace enter");
        on_run(&mut shell, Run::undo);
        assert_eq!(clocks(&mut shell), before);
        on_run(&mut shell, Run::undo);
    }
    // Concentration is for one creature: by key as with the button.
    shell.press("alt-c");
    let refused = shell.read_run(|run| run.error.clone());
    assert_eq!(refused.as_deref(), Some("Choose one creature first."));
    let marks = ["alt-a", "alt-a ctrl-a backspace 4 alt-t"].map(|keys| {
        shell.press(keys);
        let p = row(&mut shell, &name);
        (p.concentrates(), p.present, p.temporary_hp == 4)
    });
    assert_eq!(marks, [(false, false, false), (false, true, true)]);

    // Edit stays on its creature, by name, and a second target is one for the whole panel.
    shell.click(CASTER);
    shell.press("alt-c");
    assert!(row(&mut shell, CASTER).concentrates());
    shell.expect_accessible_toggle("Button", "Concentrating", "True");
    shell.click("Edit");
    ctrl_click(&mut shell, WOLF);
    whole(&mut shell, &["Selected: 2 targets"]);
    assert_eq!(
        shell.accessible("Button", "Concentrate")["description"],
        "Choose one creature first."
    );
    shell.expect_words("Edit Ember Cultist");
    shell.press("e");
    shell.type_text("Bless 10 rounds");
    shell.press("enter");
    for name in [CASTER, WOLF] {
        assert!(states(&mut shell, name).contains("Bless 10"), "{name}");
    }
    shell.click("id:run-edit");
    assert_eq!(panel(&mut shell), Panel::Reference);

    // The refusal belongs to this draft and these targets, even when the words recur.
    let why = "Each target has Bless. Choose one creature to change it.";
    shell.press("e");
    shell.type_text("Bless");
    shell.press("enter");
    shell.expect_words(why);
    shell.type_text("x");
    shell.press("backspace");
    assert!(!shell.shows_text(why));
    shell.press("enter");
    shell.expect_words(why);
    ctrl_click(&mut shell, WOLF);
    assert_eq!(
        typed(&mut shell, CASTER, Field::Effect).as_deref(),
        Some("Bless")
    );
    assert!(!shell.shows_text(why));
    ctrl_click(&mut shell, WOLF);
    assert!(!shell.shows_text(why));
    shell.press("e enter");
    shell.expect_words(why);
    shell.press("escape");
    shell.click(HERO);
    shell.press("e");
    shell.type_text("Bless");
    assert!(!shell.shows_text(why));
    shell.press("enter");
    assert!(states(&mut shell, HERO).contains("Bless"));

    // A change on another row keeps the refusal. Removing Bless ends it without editing the draft.
    shell.click(CASTER);
    ctrl_click(&mut shell, WOLF);
    shell.click("Conditions for 2 targets");
    shell.replace_in("Other effect on 2 targets", "Bless");
    shell.press("enter");
    let refusal = |shell: &mut Shell| {
        shell.settle();
        shell.read_run(|run| {
            run.effect_refusal(&run.rows()[index_in(run, CASTER)].key)
                .map(str::to_owned)
        })
    };
    assert_eq!(refusal(&mut shell).as_deref(), Some(why));
    give(&mut shell, HERO, "Veil of mist");
    assert_eq!(refusal(&mut shell).as_deref(), Some(why));
    shell.click("Remove");
    let check_draft = |shell: &mut Shell| {
        assert_eq!(refusal(shell), None);
        shell.scroll_into_view("Other effect on 2 targets");
        assert_eq!(
            typed(shell, CASTER, Field::Effect).as_deref(),
            Some("Bless")
        );
        assert!(!shell.shows_text(why));
    };
    check_draft(&mut shell);
    for name in [CASTER, WOLF] {
        assert!(!states(&mut shell, name).contains("Bless"));
    }
    on_run(&mut shell, Run::undo);
    check_draft(&mut shell);
    for name in [CASTER, WOLF] {
        assert!(states(&mut shell, name).contains("Bless 10"));
    }
    assert!(states(&mut shell, HERO).contains("Veil of mist"));
}

/// `Next turn` never gets the keyboard back by itself: Enter goes on with the armed attack.
#[test]
fn enter_after_a_dismissed_message_ends_no_turn() {
    let mut shell = Shell::new("run-dismiss", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.show_page(Page::Library);
    shell.click("Back to fight");
    for _ in 0..shell.read_run(|run| run.rows().len()) {
        if turn(&mut shell).as_deref() != Some(CASTER) {
            shell.click("Next turn");
        }
    }
    // Ctrl+Z takes back each target and then the action, before it takes back a step of the fight.
    let file = run_path(&mut shell);
    let written = fs::read(&file).unwrap();
    shell.press("ctrl-2");
    shell.click_through(&[HERO, PLAYER]);
    let undo = |shell: &mut Shell| {
        let named = shell.read_run(Run::undo_label);
        shell.press("ctrl-z");
        let aims = shell.read_run(|run| run.armed().is_some().then(|| run.targets().len()));
        (named, aims, turn(shell).as_deref() == Some(CASTER))
    };
    let target = |name: &str| format!("Undo: target {name}");
    assert_eq!(undo(&mut shell), (target(PLAYER), Some(1), true));
    assert_eq!(undo(&mut shell), (target(HERO), Some(0), true));
    let action = "Undo: choose Ember Burst".to_owned();
    assert_eq!(undo(&mut shell), (action, None, true));
    assert!(
        fs::read(&file).unwrap() == written,
        "the fight has no change"
    );
    assert_eq!(undo(&mut shell), ("Undo: next turn".into(), None, false));
    shell.click("Next turn");
    shell.press("ctrl-1 ctrl-up");
    assert!(shell.read_run(|run| run.keyboard_mark().is_some()));
    let attack = |shell: &mut Shell| {
        let state = shell.read_run(|run| (run.armed().is_some(), run.asking().is_some()));
        (state, aim(shell))
    };
    let before = attack(&mut shell);
    assert_eq!(before.0, (true, false), "an attack is armed");
    on_run(&mut shell, |run| run.simulate_error("The dice fell."));
    shell.click("Dismiss");
    assert_eq!(attack(&mut shell), before);
    let hit = Random::controlled([19]);
    on_run(&mut shell, |run| run.fixture_state().random = hit);
    shell.press("enter");
    assert_eq!(turn(&mut shell).as_deref(), Some(CASTER), "no turn ends");
    let asks = attack(&mut shell).0;
    assert_eq!(asks, (true, true), "the attack asks which damage applies");
}

/// The keyboard is on `Next turn` while the DM opens something that gives the keyboard back.
#[test]
fn enter_after_a_closed_layer_ends_no_turn() {
    let mut shell = Shell::new("run-layer-closed", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let [_, abel] = ["Aaro", "Abel"]
        .map(|name| shell.flat_note(&format!("NPCs/{name}.md"), "splat_type: npc", ""));
    shell.show_page(Page::World);
    shell.reload_index(Some(abel));
    let row = format!("id:world-note-{}", abel.as_u128() as u64);
    let next = |shell: &mut Shell| {
        shell.click("id:run-strip-next-turn");
        shell.expect_focus("id:run-strip-next-turn");
        turn(shell)
    };
    let menu = |shell: &mut Shell| {
        let now = next(shell);
        shell.right_click(&row);
        shell.expect_bounds("Rename…", "the menu of the row");
        now
    };
    let now = menu(&mut shell);
    shell.press("escape enter");
    assert_eq!(turn(&mut shell), now, "after Escape");
    let now = menu(&mut shell);
    shell.click("Rename…");
    shell.replace_in("New name", "Abelard");
    shell.press("enter");
    assert!(shell.campaign().path.join("NPCs/Abelard.md").exists());
    shell.press("enter");
    assert_eq!(turn(&mut shell), now, "after the dialog");
    sessions::new_session_on_page(&mut shell, "Bridge");
    let now = next(&mut shell);
    shell.press("ctrl-f");
    shell.expect_bounds("Close find", "the bar of the note");
    shell.press("escape enter");
    assert_eq!(turn(&mut shell), now, "after the find bar");
    shell.block_campaign_drafts();
    shell.show_page(Page::World);
    shell.update_and_notify(|root| {
        use crate::sessions::page::FormField;
        let sessions = &mut root.app.sessions;
        sessions.gv_open_form();
        sessions.gv_form_set(FormField::Title, "A winter night");
    });
    let now = next(&mut shell);
    assert!(!shell.close_window(), "the draft cannot be written");
    shell.press("escape");
    shell.expect_no_target("id:close-stay", "the window stays open");
    shell.press("enter");
    assert_eq!(turn(&mut shell), now, "after the prompt");
}

/// The DM looks at the table: a number that is not applied waits on its creature, says so, and
/// goes to no other one.
#[test]
fn a_number_goes_to_the_creature_that_the_panel_names() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let [cultist, wolf] = [CASTER, WOLF].map(|name| hp(&mut shell, name));
    shell.click(CASTER);
    shell.press("8 ctrl-enter");
    shell.capture("encounter-run__14-number-not-applied__1200x800");
    // The menu of a row does not choose it. What opens from the menu is about that row, whole.
    shell.right_click(WOLF);
    shell.click(Query::menu("Conditions"));
    shell.capture("encounter-run__15-conditions-from-the-menu__1200x800");
    shell.press("5 enter");
    let both = |shell: &mut Shell| [CASTER, WOLF].map(|name| hp(shell, name));
    assert_eq!(both(&mut shell), [cultist, wolf - 5], "a digit is damage");
    // The footer applies it, and so does the row. Its menu can drop it.
    shell.click("Apply");
    // Escape empties the field, and the number waits.
    shell.press("3 escape");
    assert_eq!(amount(&mut shell), "");
    shell.click(&format!("Apply 3 damage to {WOLF}"));
    assert_eq!(both(&mut shell), [cultist - 8, wolf - 8], "applied");
    shell.screen_reader();
    shell.press("6 up 2 down shift-f10");
    let before = shell.read_run(Run::unapplied_note);
    shell.expect_unclipped(Query::menu("Drop 6 damage…"));
    shell.click(Query::menu("Drop 6 damage…"));
    assert_eq!(
        shell.read_run(Run::unapplied_note),
        before,
        "ask before dropping the amount on one row"
    );
    shell.expect_focus("Cancel");
    shell.expect_accessible_focus("Cancel");
    shell.expect_words(&format!("6 damage for {WOLF}"));
    shell.press("escape");
    assert_eq!(shell.read_run(Run::unapplied_note), before);
    shell.right_click(WOLF);
    shell.click(Query::menu("Drop 6 damage…"));
    shell.press("tab enter");
    assert_eq!(
        shell.read_run(|run| run.unapplied(index_in(run, WOLF))),
        None
    );
    shell.expect_contains("Not applied: 2 damage for");
    // Two rows share one number. A drop on one keeps the other's share.
    shell.press("escape");
    shell.click(WOLF);
    ctrl_click(&mut shell, OTHER);
    shell.press("8 escape shift-f10 down");
    shell.expect_accessible_focus(&format!("Drop 8 damage after confirmation. For {WOLF}"));
    shell.press("enter");
    shell.expect_words(&format!("8 damage for {WOLF}"));
    shell.click("Drop amount");
    let waiting = |run: &Run| [WOLF, OTHER].map(|who| run.unapplied(index_in(run, who)));
    assert_eq!(shell.read_run(waiting), [None, Some("8 damage".into())]);
    // A batch can include a number without a target and a spell set aside with an
    // open save. A new amount being typed isn't part of the batch.
    shell.click(CASTER);
    shell.press("ctrl-2 9");
    shell.click("Stop action");
    shell.press("ctrl-2");
    shell.click(HERO);
    shell.press("6");
    shell.right_click(WOLF);
    shell.click(Query::menu("Conditions"));
    shell.expect_unclipped("Resume Ember Burst");
    shell.press("escape 4");
    let now = state(&mut shell);
    let held = aim(&mut shell);
    assert_eq!(held.2, "4");
    shell.accessible("Button", "Drop all 4 amounts…");
    shell.click("Drop all 4 amounts…");
    shell.expect_words("This also ends Ember Burst.");
    shell.expect_words(&format!(
        "6 damage for {HERO} (save needed) · Ember Cultist, Ember Burst"
    ));
    shell.expect_words("9 damage with no target");
    shell.expect_words(&format!("8 damage for {OTHER}"));
    shell.click("Drop 4 amounts");
    assert_eq!(shell.read_run(Run::unapplied_note), None);
    assert_eq!(aim(&mut shell), held);
    assert_eq!(state(&mut shell), now, "Drop applies no damage");
    shell.press("ctrl-a backspace");
    assert_eq!(shell.read_run(Run::waiting_action), None);
    shell.expect_no_target("Drop amount…", "nothing waits");
    // A number that comes back is whole: a digit takes its place, and does not go on after it.
    shell.click(CASTER);
    let mut got = Vec::new();
    let mut digit = |shell: &mut Shell, case: &'static str, came: &str, typed: &str| {
        assert_eq!(amount(shell), came, "{case}");
        shell.type_text(typed);
        got.push((case, amount(shell), typed.to_owned()));
        shell.press("ctrl-a backspace");
    };
    // Enter does the same act again: `+` heals, and no sign gives temporary HP.
    for (case, keys, came) in [
        ("damage", "5 enter ctrl-z", "5"),
        ("healing", "5 shift-enter ctrl-z", "+5"),
        ("temporary HP", "5 alt-t ctrl-z", ""),
        ("Undo after Redo", "5 enter ctrl-z ctrl-shift-z ctrl-z", "5"),
    ] {
        shell.press(keys);
        digit(&mut shell, case, came, "7");
    }
    shell.press("5 enter");
    shell.click("id:run-undo");
    digit(&mut shell, "the Undo button", "5", "7");
    let roster = |shell: &mut Shell| {
        shell.press("5 enter ctrl-z");
        shell.update(|root, window, cx| window.focus(&root.focus, cx));
    };
    roster(&mut shell);
    digit(&mut shell, "a digit from the roster", "5", "7");
    roster(&mut shell);
    shell.click("Amount");
    digit(&mut shell, "a click in Amount", "5", "7");
    shell.press("5 enter ctrl-z");
    shell.click("Log");
    digit(&mut shell, "the same digit first, from the Log", "5", "51");
    shell.click(CASTER);
    shell.press("5 enter ctrl-z");
    ctrl_click(&mut shell, WOLF);
    digit(&mut shell, "one more target", "5", "7");
    ctrl_click(&mut shell, WOLF);
    let visit = |shell: &mut Shell| {
        shell.show_page(Page::Party);
        shell.show_page(Page::Run);
    };
    shell.press("5 enter ctrl-z");
    visit(&mut shell);
    digit(&mut shell, "another page and back", "5", "7");
    shell.press("ctrl-2 9");
    shell.click_through(&["Stop action", "Put 9 damage in Amount"]);
    digit(&mut shell, "a number that had no target", "9", "7");
    shell.click(WOLF);
    shell.press("ctrl-1");
    on_run(&mut shell, |run| {
        run.fixture_state().random = Random::controlled(vec![15, 4, 4, 4]);
    });
    shell.click(OTHER);
    on_run(&mut shell, |run| {
        run.fixture_state().random = Random::seeded(1);
    });
    shell.press("6 m i");
    digit(&mut shell, "a miss that is a hit again", "6", "7");
    shell.click("Stop attack");
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click(WOLF);
    shell.press("6");
    shell.right_click(HERO);
    shell.click(Query::menu("Conditions"));
    shell.click("Resume Ember Burst");
    digit(&mut shell, "an action that waited", "6", "7");
    shell.click("Stop action");
    got.retain(|(_, words, typed)| words != typed);
    assert!(
        got.is_empty(),
        "a digit went on after a number that came back: {got:?}"
    );
    // What the DM still types goes on when the keyboard was away for a moment.
    shell.click(CASTER);
    shell.press("1");
    ctrl_click(&mut shell, WOLF);
    shell.press("2");
    visit(&mut shell);
    shell.press("3 ctrl-k");
    assert!(shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open());
    shell.expect_focus("Amount");
    shell.press("4 c escape 5");
    assert_eq!(amount(&mut shell), "12345");
    ctrl_click(&mut shell, WOLF);
    shell.press("ctrl-a backspace");
    // Enter applies the number again as it is, Escape empties the field, and a digit corrects it.
    let before = hp(&mut shell, CASTER);
    shell.press("5 enter ctrl-z enter");
    assert_eq!(hp(&mut shell, CASTER), before - 5);
    shell.press("ctrl-z escape");
    assert_eq!(hp(&mut shell, CASTER), before);
    let row = index(&mut shell, CASTER);
    let waits = shell.read_run(|run| (run.amount().to_owned(), run.unapplied(row)));
    assert_eq!(waits, (String::new(), None));
    shell.press("5 enter ctrl-z 4 enter");
    assert_eq!(hp(&mut shell, CASTER), before - 4);

    // Two identical saves have separate keyboard stops and give their order in the review.
    for _ in 0..2 {
        shell.click(CASTER);
        shell.press("ctrl-2");
        shell.click(HERO);
        shell.press("6");
        shell.click("Stop action");
    }
    shell.click(HERO);
    shell.press("shift-f10");
    let heading = |at| format!("Save needed for 6 damage · {at} of 2 · Ember Cultist, Ember Burst");
    for at in 1..=2 {
        let save = heading(at);
        shell.expect_words(&save);
        shell.expect_accessible_focus(&format!("{save} · Full: apply 6 damage"));
        shell.press("down");
        shell.expect_accessible_focus(&format!("{save} · Half: apply 3 damage"));
        shell.press("down");
        shell.expect_accessible_focus(&format!(
            "{save} · Drop 6 damage after confirmation. For {HERO}"
        ));
        if at == 1 {
            shell.press("down");
        }
    }
    shell.capture("encounter-run__15a-repeated-saves__1200x800");
    shell.press("enter");
    shell.expect_words(&format!(
        "6 damage for {HERO} (save needed) · 2 of 2 · Ember Cultist, Ember Burst"
    ));
    shell.click("Drop amount");
    let left = shell.read_run(|run| run.unruled(index_in(run, HERO)));
    assert_eq!(left.as_deref(), Some("6 damage"));

    // Each incomplete entry can come back or be dropped without taking the ready amount.
    for words in ["5-", "3+", "7"] {
        shell.click(CASTER);
        shell.replace_in("Amount", words);
        shell.click(WOLF);
    }
    let ready = format!("Apply 7 damage to {CASTER}");
    shell.expect_unclipped(&*ready);
    shell.right_click(CASTER);
    shell.expect_unclipped(Query::menu("Correct “5-”"));
    shell.capture("encounter-run__15b-check-amount__1200x800");
    shell.click(Query::menu("Drop “3+”…"));
    shell.expect_focus("Cancel");
    shell.expect_words(&format!("“3+” for {CASTER}"));
    shell.click("Drop amount");
    shell.expect_unclipped(&*ready);
    shell.right_click(CASTER);
    shell.click(Query::menu("Correct “5-”"));
    shell.expect_focus("Amount");
    assert_eq!(amount(&mut shell), "5-");
    assert_eq!(selected(&mut shell), CASTER);
    shell.expect_unclipped(&*ready);
    shell.replace_in("Amount", "5");
    shell.press("enter");
    assert_eq!(hp(&mut shell, CASTER), before - 9);
    shell.expect_unclipped(&*ready);

    // The hero still needs a save and a separate hit waits on the wolf.
    shell.click(WOLF);
    shell.replace_in("Amount", "7");
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click(WOLF);
    shell.replace_in("Amount", "5-");
    shell.click("Stop action");
    shell.right_click(WOLF);
    shell.click(Query::menu("Correct “5-”"));
    shell.replace_in("Amount", "8");
    shell.expect_unclipped("Review");
    let wolf = hp(&mut shell, WOLF);
    shell.capture("encounter-run__15c-review-correction__1200x800");
    shell.click("Review");
    assert_eq!(hp(&mut shell, WOLF), wolf);
    assert!(
        shell.read_run(|run| run.error.is_none()),
        "Review succeeded"
    );
    let ink = crate::gui::theme::colors().result;
    shell.capture_message("encounter-run__15d-corrected-amount", ink.info, |line| {
        line.contains("Corrected the amount.")
    });
    let review = format!("Review {WOLF}’s save");
    shell.expect_unclipped(&review);
    shell.click(HERO);
    shell.click(&review);
    shell.expect_words("Save needed for 8 damage · Ember Cultist, Ember Burst");
    shell.expect_unclipped(Query::menu("Full: apply 8 damage"));
    shell.expect_accessible_focus(
        "Save needed for 8 damage · Ember Cultist, Ember Burst · Full: apply 8 damage",
    );
    shell.press("escape");
    shell.click(WOLF);
    shell.press("shift-f10");
    shell.expect_accessible_focus("Apply 7 damage");
    shell.press("escape");
    shell.click(&review);
    shell.click(Query::menu("Half: apply 4 damage"));
    assert_eq!(
        shell
            .read_run(|run| run.unapplied(index_in(run, WOLF)))
            .as_deref(),
        Some("7 damage")
    );
    assert_eq!(hp(&mut shell, WOLF), wolf - 4);
    shell.expect_no_target(&review, "the corrected share was applied");
    assert_eq!(shell.read_run(|run| run.unruled(index_in(run, HERO))), left);
}

#[test]
fn matching_unfinished_amounts_keep_their_place_in_the_menu_and_drop_dialog() {
    let mut shell = Shell::small("run-matching-amounts", Seed::Campaign);
    open_saved(&mut shell, RUN);
    for _ in 0..2 {
        shell.click(CASTER);
        shell.press("ctrl-2");
        shell.click(HERO);
        shell.replace_in("Amount", "5-");
        shell.click("Stop action");
    }
    let source = |at| format!("{at} of 2 · Ember Cultist, Ember Burst");
    let review = |at| format!("“5-” for {HERO} (save needed) · {}", source(at));
    shell.screen_reader();
    shell.click(HERO);
    shell.press("shift-f10");
    for at in 1..=2 {
        let correct = format!("Correct “5-” · {}", source(at));
        shell.expect_accessible_focus(&correct);
        shell.expect_unclipped(Query::menu(&correct));
        shell.press("down");
        shell.expect_accessible_focus(&format!(
            "Check amount · Drop “5-” · {} after confirmation. For {HERO}",
            source(at)
        ));
        if at == 1 {
            shell.press("down");
        }
    }
    shell.capture_step("fight-words__11-matching-amounts");
    shell.press("enter");
    shell.expect_words(&review(2));
    shell.capture_step("fight-words__12-drop-matching-amount");
    shell.press("escape");
    shell.right_click(HERO);
    shell.click(Query::menu(&format!("Drop “5-” · {}…", source(1))));
    shell.expect_words(&review(1));
    shell.press("escape");
    shell.right_click(HERO);
    shell.click(Query::menu(&format!("Correct “5-” · {}", source(2))));
    shell.expect_focus("Amount");
    assert_eq!(amount(&mut shell), "5-");
    assert_eq!(
        shell
            .read_run(|run| run.incomplete(index_in(run, HERO)))
            .as_deref(),
        Some("“5-”")
    );
}

#[test]
fn lookup_returns_to_the_edit_in_amount() {
    let moved = crate::gui::harness::layouts("run-lookup-amount", Seed::Campaign, |shell| {
        open_saved(shell, RUN);
        shell.click(CASTER);
        let caster = index(shell, CASTER);
        let read = |shell: &mut Shell, spell: &str| {
            shell.expect_focus("Amount");
            let held = aim(shell);
            shell.press("ctrl-k");
            shell.expect_index();
            shell.type_text(spell);
            shell.press("enter");
            shell.expect_entry(spell, "the spell opened");
            let moved = shell.read_run(|run| run.page.hide_panel);
            shell.expect_unclipped("Amount");
            shell.press("escape");
            shell.settle();
            assert!(!shell.lookup_open());
            assert_eq!(selected(shell), CASTER);
            assert_eq!(aim(shell), held);
            moved
        };
        let before = hp(shell, CASTER);
        shell.type_text("7");
        let moved = read(shell, "Moonbeam");
        let focused = shell.read_root_window(|_, window, _| {
            crate::gui::kit::field::in_context("RunAmount", window)
        });
        shell.press("backspace");
        let cleared = amount(shell);
        shell.press("2");
        let typed = amount(shell);
        shell.press("enter");
        assert_eq!(
            (focused, cleared.as_str(), typed.as_str(), hp(shell, CASTER)),
            (true, "", "2", before - 2)
        );

        // Both 723 and 732 would drop the original creature to zero.
        play(shell, Command::Health(caster, Some(800), Some(800)));
        assert_eq!(hp(shell, CASTER), 800);
        shell.type_text("73");
        shell.press("left");
        assert_eq!(read(shell, "Levitate"), moved);
        shell.expect_focus("Amount");
        shell.capture_step("run-lookup-amount__caret");
        shell.press("2");
        assert_eq!(amount(shell), "723");
        shell.press("enter");
        assert_eq!(hp(shell, CASTER), 77);
        shell.type_text("7");
        shell.click("id:nav-lookup");
        assert!(shell.lookup_open());
        shell.press("escape backspace 2 enter");
        assert_eq!(
            hp(shell, CASTER),
            75,
            "correct the amount after a rail click"
        );
        moved
    });
    assert!(moved.minimum && moved.narrow && moved.compact);
    assert!(!moved.desktop && !moved.tall && !moved.full_4k);
}

#[test]
fn a_correction_after_lookup_never_targets_the_roster() {
    let mut answers = Vec::new();
    for (field, words, keys) in [
        ("Dice", "1d6", "ctrl-k escape backspace 8 enter"),
        ("Dice", "1d6", "left ctrl-k escape delete"),
        ("Dice", "1d6", "left click escape delete"),
        (
            "Effect",
            "Bless 3 rounds",
            "left left left left left left left ctrl-k escape backspace 2 enter",
        ),
    ] {
        let mut shell = Shell::new("run-side-correction", Seed::Campaign);
        open_saved(&mut shell, RUN);
        shell.click(CASTER);
        if field == "Effect" {
            shell.press("e");
            shell.type_text(words);
        } else {
            shell.replace_in(field, words);
        }
        shell.expect_focus(field);
        let roster = |shell: &mut Shell| {
            shell.read_run(|run| {
                run.rows()
                    .iter()
                    .map(|row| (row.key.clone(), row.hp()))
                    .collect::<Vec<_>>()
            })
        };
        let before = roster(&mut shell);
        let lines = shell.read_run(Run::log_len);
        if let Some((before, after)) = keys.split_once(" click ") {
            shell.press(before);
            shell.click("id:nav-lookup");
            assert!(shell.lookup_open());
            shell.press(after);
        } else {
            shell.press(keys);
        }
        shell.settle();
        let unchanged = roster(&mut shell) == before;
        let corrected = if field == "Effect" {
            unchanged && states(&mut shell, CASTER).contains("Bless 2")
        } else {
            let dice = shell.read_run(|run| run.dice.clone());
            if keys.ends_with("delete") {
                dice == "1d"
            } else {
                dice == "1d8" && shell.read_run(Run::log_len) > lines
            }
        };
        answers.push((unchanged, corrected));
    }
    assert_eq!(
        answers,
        [(true, true); 4],
        "roster and edit for Dice, Delete and Effect"
    );
}

#[test]
fn a_panel_returns_to_the_last_fight_field_that_still_exists() {
    let mut shell = Shell::new("run-side-field", Seed::Campaign);
    open_saved(&mut shell, RUN);
    // A new turn from Lookup replaces the opener. Give the commands to
    // the fight, even when the new participant also has an Amount field.
    let actor = turn(&mut shell).unwrap();
    shell.click(&actor);
    shell.expect_focus("Amount");
    shell.press("ctrl-k ctrl-enter");
    assert_ne!(turn(&mut shell).as_ref(), Some(&actor));
    assert_ne!(selected(&mut shell), actor);
    shell.expect_focus(crate::lookup::SEARCH_NAME);
    shell.press("ctrl-w");
    assert!(shell.read_root_window(|root, window, _| root.focus.is_focused(window)));

    // The compact head leaves Dice out. Resize while away, then switch
    // panels. Shift+Left must still extend the selection over the d.
    shell.replace_in("Dice", "2d8");
    shell.press("shift-left ctrl-k");
    shell.expect_no_target("Dice", "the compact head keeps Dice in a menu");
    shell.resize(1920., 1080.);
    shell.press("ctrl-t ctrl-w");
    shell.expect_focus("Dice");
    shell.press("shift-left");
    shell.type_text("d4");
    assert_eq!(shell.read_run(|run| run.dice.clone()), "2d4");
    shell.resize(1200., 800.);

    for (open, rail) in [
        ("ctrl-j", Some("id:nav-notes")),
        ("ctrl-t", Some("id:nav-trackers")),
        ("ctrl-j", None),
    ] {
        shell.replace_in("Dice", "2d8");
        shell.press("left");
        shell.press(open);
        assert!(shell.notes_open() || shell.lookup_open());
        match rail {
            Some(button) => shell.click(button),
            None => shell.press("ctrl-w"),
        }
        assert!(!shell.notes_open() && !shell.lookup_open());
        shell.expect_focus("Dice");
        shell.press("delete");
        assert_eq!(shell.read_run(|run| run.dice.clone()), "2d");
    }

    // Search again from the compact head. Its new opener is Effect.
    shell.click(CASTER);
    shell.press("ctrl-k");
    shell.click("Amount");
    shell.press("e");
    shell.type_text("sow");
    shell.press("left left ctrl-k");
    shell.expect_focus(crate::lookup::SEARCH_NAME);
    shell.click("Close Lookup");
    shell.expect_focus("Effect");
    shell.type_text("l");
    assert_eq!(
        typed(&mut shell, CASTER, Field::Effect).as_deref(),
        Some("slow")
    );
    shell.press("escape");

    // A button must give Enter back to the fight.
    shell.click(CASTER);
    shell.press("7 tab");
    shell.expect_focus("Damage");
    shell.press("ctrl-k escape");
    assert!(shell.read_root_window(|root, window, _| root.focus.is_focused(window)));

    // The DM chose a different field and closed Lookup without leaving it.
    shell.press("ctrl-k");
    shell.click(WOLF);
    shell.expect_focus("Amount");
    shell.press("ctrl-a 7 3 left ctrl-w");
    shell.expect_focus("Amount");
    shell.press("2");
    assert_eq!(selected(&mut shell), WOLF);
    assert_eq!(amount(&mut shell), "723");

    // The DM can leave Dice for the page even when Notes has no editor.
    for width in [1920., 1200.] {
        shell.resize(width, 800.);
        shell.replace_in("Dice", "2d8");
        shell.press("ctrl-j");
        shell.expect_words("No session yet.");
        if width == 1920. {
            shell.click("Dice");
            shell.expect_focus("Dice");
        } else {
            shell.expect_no_target("Dice", "the compact head hides it");
        }
        // The rail splitter extends into the page gutter. Click just past it.
        let splitter = shell.expect_bounds("Resize navigation column", "the rail's splitter");
        let x = splitter.right() + crate::gui::theme::XS;
        shell.click_at(gpui::point(x, splitter.center().y));
        let page = |shell: &mut Shell| {
            shell.read_root_window(|root, window, _| root.focus.is_focused(window))
        };
        assert!(page(&mut shell), "the page takes the keyboard at {width}");
        shell.click("id:nav-notes");
        assert!(!shell.notes_open());
        shell.capture_step("run-side-field__left-dice");
        assert!(page(&mut shell), "the page keeps the keyboard at {width}");
        shell.press("e");
        shell.expect_focus("Effect");
        assert_eq!(shell.read_run(|run| run.dice.clone()), "2d8");
        shell.press("escape");
    }
}

#[test]
fn a_spell_card_lends_lookup_the_amount_field() {
    let mut shell = Shell::new("run-spell-return", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(CASTER);
    shell.replace_in("Amount", "73");
    shell.press("left");
    shell.click_starting("Ashfall");
    shell.click("Open Ashfall in Lookup");
    assert_eq!(shell.lookup_entry_name().as_deref(), Some("Ashfall"));
    shell.click("Close Lookup");
    shell.expect_focus("Amount");
    shell.press("2");
    assert_eq!(amount(&mut shell), "723");
}

/// The names of the rows as they are drawn, from the top. `part` is what each row shows with it.
fn drawn(shell: &mut Shell, part: &str) -> Vec<String> {
    let names = shell.read_run(|run| Vec::from_iter(run.rows().iter().map(|p| p.name.clone())));
    let mut rows = Vec::new();
    for name in names {
        let at = shell.bounds(&format!("{part}{name}"));
        rows.extend(at.map(|at| (at.top(), name)));
    }
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    Vec::from_iter(rows.into_iter().map(|(_, name)| name))
}

/// A monster at 0 HP waits at the end of the list and gives no turn. The DM gives its turns back,
/// and takes a creature out of the fight, by mouse and by key.
#[test]
fn the_dead_wait_at_the_end_and_a_creature_leaves_the_fight() {
    let mut shell = Shell::new("fight-dead", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let next = |shell: &mut Shell| {
        let next = shell.read_run(|run| run.next_up().map(|row| run.rows()[row].name.clone()));
        next.expect("somebody is next")
    };
    let drawn = |shell: &mut Shell| drawn(shell, "Name of ");
    let before = drawn(&mut shell);
    for _ in 0..before.len() {
        if next(&mut shell) != OTHER {
            shell.press("ctrl-enter");
        }
    }
    let standing = Vec::from_iter(before.iter().filter(|name| *name != OTHER).cloned());
    let dead = [standing.clone(), vec![OTHER.to_owned()]].concat();
    assert_ne!(before, dead);
    enter(&mut shell, OTHER, "99");
    assert_eq!(drawn(&mut shell), dead);
    let after = next(&mut shell);
    assert_ne!(after, OTHER);
    let keep = |shell: &mut Shell, words: &str| {
        shell.right_click(OTHER);
        shell.click(Query::menu(words));
    };
    keep(&mut shell, "Keep its turns");
    assert_eq!(
        (drawn(&mut shell), &*next(&mut shell)),
        (before.clone(), OTHER)
    );
    keep(&mut shell, "Skip its turns");
    assert_eq!(
        (drawn(&mut shell), next(&mut shell)),
        (dead.clone(), after.clone())
    );
    shell.press("alt-a");
    assert_eq!(drawn(&mut shell), before, "Alt+A gives the turns back");
    shell.press("ctrl-z");
    let mut shell = shell.restart("fight-dead", Exit::Crash);
    shell.show_page(Page::Run);
    assert_eq!((drawn(&mut shell), next(&mut shell)), (dead.clone(), after));

    // The turn goes on from a creature that leaves: absent, or out of the fight.
    let current = turn(&mut shell);
    let follows = next(&mut shell);
    shell.press("escape");
    shell.key_down("alt-a");
    shell.repeat_key("alt-a");
    shell.key_down("alt-a");
    shell.key_up("alt-a");
    assert_eq!(turn(&mut shell), Some(follows.clone()));
    shell.expect_unclipped(&format!("Turn heading: {follows}’s turn"));
    shell.press("ctrl-z");
    assert_eq!(turn(&mut shell), current);
    shell.click(WOLF);
    shell.press("7");
    let steps = shell.read_run(Run::step_count);
    shell.right_click(WOLF);
    shell.click(Query::menu("Remove from fight"));
    shell.expect_contains("Apply or clear 7 damage for Cinder Wolf 1 first.");
    assert_eq!(shell.read_run(Run::step_count), steps);
    shell.press("ctrl-a backspace");
    // A refusal for unsent words opens their field.
    on_run(&mut shell, |run| {
        let key = run.rows()[index_in(run, WOLF)].key.clone();
        run.type_in(&key, Field::Note, "Fled to the north");
    });
    shell.click(OTHER);
    shell.right_click(WOLF);
    assert_eq!(shell.read_run(Run::key_row), index(&mut shell, OTHER));
    for (item, key) in [
        ("Conditions", "C"),
        ("Mark concentration", "Alt+C"),
        ("Mark absent", "Alt+A"),
        ("Remove from fight", "Delete"),
    ] {
        let area = shell.expect_unclipped(Query::menu(item));
        let words: Vec<_> = shell
            .drawn_words()
            .into_iter()
            .filter(|(_, bounds)| area.contains(&bounds.center()))
            .map(|(words, _)| words)
            .collect();
        // Query::menu checks the visible label. Only shortcuts and details use kit::text.
        assert!(!words.iter().any(|word| word == key), "{key}: {words:?}");
    }
    shell.click(Query::menu("Remove from fight"));
    shell.capture("fight-dead__03-show-the-note__1200x800");
    shell.click("Show the note");
    shell.type_text("!");
    let note = |run: &Run| {
        let key = run.rows()[index_in(run, WOLF)].key.clone();
        run.typed(&key, Field::Note).map(str::to_owned)
    };
    assert_eq!(shell.read_run(note).as_deref(), Some("Fled to the north!"));
    shell.press("ctrl-a backspace");
    shell.click(OTHER);
    shell.press("shift-f10 up enter");
    assert_eq!(drawn(&mut shell), standing);
    let ring = shell.read_run(Run::keyboard_mark);
    assert_eq!(ring, None, "the keyboard goes where the panel is");
    shell.expect_unclipped("Undo: remove Cinder Wolf 2 from the fight");
    shell.press("ctrl-z");
    assert_eq!(drawn(&mut shell), dead);
    // Delete in the list does the same and goes on to the next row. In Amount it edits the number.
    shell.click(OTHER);
    shell.press("delete");
    assert_eq!(drawn(&mut shell), dead);
    let in_list = |shell: &mut Shell| {
        shell.read_root_window(|root, window, _| {
            let list = root.pages.run.roster_focus.as_ref();
            list.is_some_and(|list| list.is_focused(window))
        })
    };
    for _ in 0..60 {
        if !in_list(&mut shell) {
            shell.press("shift-tab");
        }
    }
    for left in [&standing[..], &standing[..standing.len() - 1]] {
        assert!(in_list(&mut shell));
        shell.press("delete");
        assert_eq!(drawn(&mut shell), left);
    }
    shell.press("ctrl-z ctrl-z");
    assert_eq!(drawn(&mut shell), dead);

    // In a long list a creature that dies leaves the screen. Shift+F10 brings its row back.
    on_run(&mut shell, |run| {
        let model = run.rows()[index_in(run, WOLF)].clone();
        let state = run.fixture_state();
        for at in 3..33 {
            let mut copy = model.clone();
            (copy.key, copy.name) = (format!("wolf-{at}"), format!("Cinder Wolf {at}"));
            state.order.insert(at - 3, state.participants.len());
            state.cursor += 1;
            state.participants.push(copy);
        }
    });
    enter(&mut shell, "Cinder Wolf 3", "99");
    let third = shell.bounds("Name of Cinder Wolf 3");
    assert!(third.is_none(), "the dead one is below the list");
    shell.press("shift-f10");
    shell.expect_unclipped("Name of Cinder Wolf 3");
    shell.press("up enter");
    let third = index(&mut shell, "Cinder Wolf 3");
    assert!(!shell.read_run(|run| run.state().has(third)));

    // The heading says so when nobody can act.
    let (current, last) = (index(&mut shell, CASTER), index(&mut shell, WOLF));
    on_run(&mut shell, |run| {
        let state = run.fixture_state();
        state.cursor = state.order.iter().position(|row| *row == current).unwrap();
    });
    let rows = shell.read_run(|run| run.state().order.clone());
    for row in rows.iter().filter(|row| ![current, last].contains(row)) {
        play(&mut shell, Command::Presence(*row, false));
    }
    play(&mut shell, Command::Damage(current, 999));
    play(&mut shell, Command::Damage(last, 999));
    for page in [Page::World, Page::Run] {
        shell.show_page(page);
        shell.expect_contains(NOBODY_ACTS);
    }
    shell.expect_unclipped(&format!("Turn heading: {CASTER}’s turn"));

    // With no turn at all, the heading says what to do.
    for row in rows {
        play(&mut shell, Command::Presence(row, false));
    }
    shell.expect_words(NOBODY_PRESENT);
    let why = shell.text_bounds(|text| text == NOBODY_PRESENT).unwrap();
    let number = shell.expect_unclipped("Round number");
    assert!(
        why.right() < number.left(),
        "the reason overlaps the round number: {why:?} {number:?}"
    );
    let next = shell.expect_bounds("Next turn", "it waits");
    assert!(
        why.right() < next.left(),
        "the reason stays beside: {why:?} {next:?}"
    );
    shell.capture("fight-dead__01-nobody-present__1200x800");

    // A hero who fails the last death save has no menu choice to keep taking turns.
    let hero = index(&mut shell, HERO);
    play(&mut shell, Command::Presence(hero, true));
    play(&mut shell, Command::Damage(hero, 999));
    play(&mut shell, Command::DeathSaves(hero, 0, 3));
    assert_eq!(
        shell.read_run(|run| run.turns_action(hero).0),
        "Mark absent"
    );
    for page in [Page::World, Page::Run] {
        shell.show_page(page);
        shell.expect_contains("Check death saves, restore HP or end the fight.");
        assert!(!shell.has_text(|text| text.contains("Keep its turns")));
    }
    play(&mut shell, Command::DeathSaves(hero, 0, 2));
    assert!(shell.read_run(|run| run.state().no_turns().is_none()));
}

#[test]
fn a_concentration_save_waits_on_its_row() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(CASTER);
    shell.screen_reader();
    shell.press("alt-c");
    let hint =
        |shell: &mut Shell| shell.accessible("Button", "Concentrating")["description"].clone();
    assert_eq!(
        hint(&mut shell),
        "Clear concentration (Alt+C). It records your ruling only."
    );
    shell.press("ctrl-up");
    let other = shell.read_run(|run| run.keyboard_mark().unwrap());
    assert_eq!(selected(&mut shell), CASTER);
    assert_eq!(
        hint(&mut shell),
        "Clear concentration. It records your ruling only."
    );
    assert!(!shell.read_run(|run| run.rows()[other].concentrates()));
    shell.press("alt-c");
    assert!(shell.read_run(|run| run.rows()[other].concentrates()));
    assert!(row(&mut shell, CASTER).concentrates());
    shell.press("ctrl-z");
    assert!(!shell.read_run(|run| run.rows()[other].concentrates()));
    assert!(row(&mut shell, CASTER).concentrates());
    shell.click(CASTER);
    shell.press("2 enter");
    let at = index(&mut shell, CASTER);
    let due = |shell: &mut Shell| shell.read_run(|run| run.conc_save_dc(at));
    assert_eq!(due(&mut shell), Some(10));
    ctrl_click(&mut shell, WOLF);
    shell.type_in(&format!("Half damage for {CASTER}"), "9");
    let held = aim(&mut shell);
    shell.click(&format!("Record the concentration save of {CASTER}"));
    shell.expect_bounds("Save made", "the DC opens the row menu");
    let before = hp(&mut shell, CASTER);
    // No run key and no Keys panel acts behind the menu.
    shell.press("ctrl-z f1");
    assert!(!shell.read_window(crate::gui::keys::open));
    shell.press("escape");
    assert_eq!((aim(&mut shell), hp(&mut shell, CASTER)), (held, before));
    shell.press("escape shift-f10 enter");
    assert_eq!(due(&mut shell), None);
    assert!(row(&mut shell, CASTER).concentrates());
    play(&mut shell, Command::Damage(at, 2));
    shell.press("shift-f10");
    shell.click(Query::menu("Save failed: concentration ends"));
    assert!(!row(&mut shell, CASTER).concentrates());
}

const REPLACE_FIGHT: &str = "Replace the file with this fight";

/// A sync writes the run file while a fight is open: a press keeps the sync's bytes, says why,
/// and offers the choices. Then Undo of the first act leaves an unrelated note alone.
#[test]
fn a_changed_run_file_stops_undo_and_keeps_both_versions() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let earlier = shell.add_day_to_undo();
    give(&mut shell, CASTER, "Frightened");
    let file = run_path(&mut shell);
    let folder = shell.campaign().path;
    let mut synced: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    synced["name"] = "Bridge Ambush from the sync".into();
    let synced = serde_json::to_vec_pretty(&synced).unwrap();
    let relative = file.strip_prefix(&folder).unwrap().to_owned();
    let there = (file.clone(), synced.clone());
    shell.outside_change_of(relative.to_str().unwrap(), &synced, move |_| {
        fs::read(&there.0).is_ok_and(|bytes| bytes == there.1)
    });
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("ctrl-z");
    let name = file.file_name().unwrap().to_string_lossy();
    let refusal =
        format!("“add Frightened on Ember Cultist” was not undone. {name} changed on disk.");
    shell.expect_contains(&refusal);
    assert!(
        shell.read_root_window(|root, _, _| root.undo.notice.is_none()),
        "the footer keeps the file choices in view"
    );
    assert!(states(&mut shell, CASTER).contains("Frightened"));
    assert_eq!(fs::read(&file).unwrap(), synced);
    shell.capture("encounter-run__07b-undo-refused-file-changed__1200x800");
    shell.show_page(Page::Timeline);
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.undo_day_after_refusal(&earlier);
    shell.show_page(Page::Run);
    shell.screen_reader();
    shell.tab_into(REPLACE_FIGHT, 80);
    shell.press("enter");
    shell.expect_focus(Query::menu("Cancel"));
    shell.expect_accessible_focus("Cancel");
    shell.press("enter");
    shell.expect_focus(REPLACE_FIGHT);
    assert_eq!(fs::read(&file).unwrap(), synced);

    // A second sync arrives with the menu open. Keep both versions and ask again.
    shell.press("space");
    shell.expect_focus(Query::menu("Cancel"));
    let mut again: serde_json::Value = serde_json::from_slice(&synced).unwrap();
    again["name"] = "Bridge Ambush from a later sync".into();
    let again = serde_json::to_vec_pretty(&again).unwrap();
    outside::write(&file, &again).unwrap();
    shell.press("down");
    shell.expect_accessible_focus(&format!(
        "Replace file. {refusal} Choose how to keep this fight."
    ));
    shell.press("enter");
    shell.expect_focus(REPLACE_FIGHT);
    assert_eq!(fs::read(&file).unwrap(), again);
    assert!(states(&mut shell, CASTER).contains("Frightened"));
    shell.expect_contains(&format!("{name} changed again"));
    shell.capture("encounter-run__07c-changed-again__1200x800");
    shell.press("enter down enter");
    shell.expect_focus("Amount");
    assert!(!shell.read_run(Run::has_disk_conflict));
    assert_eq!(
        state(&mut shell),
        serde_json::from_slice::<serde_json::Value>(&fs::read(&file).unwrap()).unwrap()["state"]
    );
    let note = folder.join("Notes/Emberfall Rumours.md");
    let words = fs::read_to_string(&note).unwrap() + "\nThe bell rang twice at dusk.\n";
    outside::write(&note, &words).unwrap();
    shell.press("ctrl-z");
    assert!(!states(&mut shell, CASTER).contains("Frightened"));
    assert!(!shell.has_text(|text| text.contains(&refusal)));
    assert_eq!(fs::read_to_string(&note).unwrap(), words);
}

fn change_run_file(shell: &mut Shell, path: &std::path::Path) -> String {
    let text = fs::read_to_string(path).unwrap() + "\n";
    outside::write(path, &text).unwrap();
    shell.type_in(HERO, "1");
    shell.press("enter");
    assert!(shell.poll_until(100, |shell| shell.read_run(Run::has_disk_conflict)));
    text
}

#[test]
fn a_refused_fight_write_keeps_the_named_retry_for_each_direction() {
    use std::os::unix::fs::PermissionsExt;

    let mut shell = Shell::new("run-history-retry", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let path = run_path(&mut shell);
    let folder = path.parent().unwrap();
    let access = fs::metadata(folder).unwrap().permissions();
    let full = hp(&mut shell, CASTER);
    enter(&mut shell, CASTER, "4");
    wait_for_fight_save(&mut shell);
    for (key, act, refused, after) in [
        ("ctrl-z", "Undo", "was not undone", full),
        ("ctrl-shift-z", "Redo", "was not redone", full - 4),
    ] {
        let before = state(&mut shell);
        let saved = fs::read(&path).unwrap();
        shell.update(|root, window, cx| window.focus(&root.focus, cx));
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
        shell.press(key);
        fs::set_permissions(folder, access.clone()).unwrap();
        shell.expect_contains(refused);
        shell.press(key);
        let label = format!("{act}: 4 damage to {CASTER}");
        shell.expect_words(&format!("Use “{label}” to try again."));
        shell.expect_contains(refused);
        expect_file_retry(&mut shell, &path, refused);
        shell.capture_step(&format!("run-history-retry__{}", act.to_lowercase()));
        assert_eq!(state(&mut shell), before);
        assert_eq!(fs::read(&path).unwrap(), saved);
        shell.click(&label);
        assert_eq!(hp(&mut shell, CASTER), after);
        assert!(!shell.has_text(|text| text.contains(refused)));
        shell.expect_no_target("Open folder", "the manual retry succeeded");
        let written = fs::read(&path).unwrap();
        assert_ne!(written, saved);
        assert_eq!(
            state(&mut shell),
            serde_json::from_slice::<serde_json::Value>(&written).unwrap()["state"]
        );
    }
}

fn expect_file_retry(shell: &mut Shell, path: &std::path::Path, cause: &str) {
    assert!(shell.has_text(|text| text.contains(RUN) && text.contains(cause)));
    shell.expect_contains(path.file_name().unwrap().to_str().unwrap());
    assert!(!shell.has_text(|text| text.contains("Splat will try to save again.")));
    shell.expect_unclipped("Open folder");
    let before = shell.read(|root| root.opened_files.len());
    shell.click("Open folder");
    let url = crate::gui::kit::file::file_url(path.parent().unwrap()).unwrap();
    assert_eq!(
        shell.read(|root| root.opened_files[before..].to_vec()),
        [url]
    );
}

#[test]
fn an_ordinary_save_failure_stays_until_the_file_is_writable() {
    let roster = crate::gui::harness::layouts("run-save-retry", Seed::Campaign, save_retry);
    expect_roster_growth(roster);
}

fn save_retry(shell: &mut Shell) -> gpui::Size<gpui::Pixels> {
    use std::os::unix::fs::PermissionsExt;

    shell.update_app(|app| {
        read_fights(app);
        app.encounters.set_folder(
            crate::encounter_settings::CombatFolder::Runs,
            "Table fights",
        );
        app.encounters
            .note_act(crate::encounters::NoteAct::MoveRuns);
    });
    open_saved(shell, RUN);
    let path = run_path(shell);
    let folder = path.parent().unwrap();
    assert_eq!(folder, shell.campaign().path.join("Table fights"));
    let saved = fs::read(&path).unwrap();
    let current = turn(shell);
    let access = fs::metadata(folder).unwrap().permissions();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o555)).unwrap();
    shell.type_in(HERO, "1");
    shell.press("enter");
    let failed = shell.poll_until(100, |shell| {
        shell.read_run(|run| run.save_problem().is_some())
    });
    shell.expect_contains(&format!("Splat could not save {RUN}."));
    shell.expect_contains(path.file_name().unwrap().to_str().unwrap());
    shell.expect_unclipped("Open folder");
    shell.capture_step("run-save-retry__no-permission");
    let room = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
    shell.click("Open folder");
    let url = crate::gui::kit::file::file_url(folder).unwrap();
    assert_eq!(shell.read(|root| root.opened_files.clone()), [url]);
    assert_eq!(turn(shell), current);
    const RETRY: &str = "Splat will try to save again.";
    let dismiss = shell.has_target("Dismiss");
    let retry = shell.has_text(|words| words.contains(RETRY));
    let advice = shell.has_text(|words| {
        words.contains("Give your user account permission to change the file and its folder.")
    });
    let still = on_run(shell, |run| {
        run.fix(crate::encounter_run::notes::Fix::Dismiss);
        run.save_problem()
    });
    fs::set_permissions(folder, access).unwrap();
    assert!(
        failed && advice,
        "name the failed save and how to restore write access"
    );
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert!(
        !dismiss && retry,
        "the warning must explain the retry and have no Dismiss"
    );
    assert!(
        still.is_some(),
        "another notice cannot dismiss a failed save"
    );
    assert!(shell.poll_until(100, |shell| !shell.read_run(Run::needs_save)));
    let written = fs::read(&path).unwrap();
    assert_ne!(written, saved);
    assert_eq!(
        state(shell),
        serde_json::from_slice::<serde_json::Value>(&written).unwrap()["state"]
    );
    assert_eq!(shell.read_run(Run::save_problem), None);
    assert!(!shell.has_text(|text| text.contains(RETRY)));
    shell.expect_no_target("Open folder", "the save recovered");
    room
}

fn expect_roster_growth(roster: crate::gui::harness::Layout<gpui::Size<gpui::Pixels>>) {
    assert!(roster.minimum.height < roster.narrow.height);
    assert!(roster.compact.height < roster.desktop.height);
    assert!(roster.desktop.height < roster.tall.height);
    assert!(roster.narrow.width < roster.desktop.width);
    assert!(roster.tall.width < roster.full_4k.width);
}

#[test]
fn a_changed_run_file_asks_before_replacing_it() {
    use crate::gui::theme::{HAIRLINE_WIDTH, L};

    let roster = crate::gui::harness::layout(
        "run-replace",
        Seed::Campaign,
        |shell| {
            open_saved(shell, RUN);
            let path = run_path(shell);
            let outside = change_run_file(shell, &path);
            shell.click(REPLACE_FIGHT);
            shell.settle();
            assert_eq!(fs::read_to_string(&path).unwrap(), outside, "it asks first");
        },
        |shell| {
            // The probe measures inside each frame. Measure the gap between the frames.
            let [copy, replace] = ["Save as a new file", REPLACE_FIGHT]
                .map(|name| shell.expect_unclipped(name).dilate(HAIRLINE_WIDTH));
            assert_eq!(replace.left() - copy.right(), L);
            shell.expect_contains("You cannot undo this.");
            shell.expect_focus(Query::menu("Cancel"));
            let replace = shell.expect_unclipped(Query::menu("Replace file"));
            let path = run_path(shell);
            let name = path.file_name().unwrap().to_string_lossy();
            let why = format!("{name} changed on disk. Choose how to keep this fight.");
            assert!(
                shell.texts().iter().any(|(words, at)| {
                    *words == why
                        && replace.contains(&at.origin)
                        && replace.contains(&at.bottom_right())
                }),
                "the menu needs the whole filename and reason: {why}"
            );
            shell.read(|root| root.pages.run.roster_scroll.bounds().size)
        },
    );
    expect_roster_growth(roster);
}

/// Every way out of a fight whose file changed keeps the file and the fight.
#[test]
fn a_changed_run_file_is_kept_at_every_close() {
    let mut shell = Shell::new("run-edge-states", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let path = run_path(&mut shell);
    let changed = change_run_file(&mut shell, &path);
    let trace = format!("\u{2212}1 HP for {HERO}");
    shell.expect_unclipped(Query::under("run-roster", &trace));
    shell.capture("run-edge-states__06-changed-on-disk__1200x800");
    // The folder went: nothing is written, and the fight stays open with the reason.
    shell.click_through(&["Fight menu", "Pause fight"]);
    let lost = format!("loses everything since the last save: 1 damage to {HERO}.");
    shell.expect_contains(&lost);
    let directory = path.parent().unwrap();
    let moved = directory.with_file_name("Moved runs");
    sessions::move_run_outside(directory, &moved);
    shell.click("id:run-close-save-new");
    shell.expect_contains("could not save a new file");
    shell.expect_contains("put it back");
    assert!(!shell.has_text(|line| line.contains("Choose its new place")));
    assert!(!shell.read_run(|run| {
        run.notes()
            .iter()
            .any(|note| note.words.contains("could not save a new file"))
    }));
    shell.capture_step("run-edge-states__06b-missing-folder");
    assert!(shell.read_run(|run| run.has_disk_conflict() && run.closing()));
    sessions::move_run_outside(&moved, directory);
    shell.press("escape");
    shell.expect_contains("could not save a new file");
    shell.click(REPLACE_FIGHT);
    shell.settle();
    assert!(shell.read_run(Run::has_disk_conflict), "Replace asks first");
    shell.press("escape");
    shell.expect_focus(REPLACE_FIGHT);
    shell.click(REPLACE_FIGHT);
    splat_campaign::file_batch::fail_read(Some(&path));
    shell.click(Query::menu("Replace file"));
    splat_campaign::file_batch::fail_read(None);
    shell.settle();
    shell.expect_contains("Fix the run folder");
    shell.expect_focus(REPLACE_FIGHT);
    shell.expect_unclipped("Save as a new file");
    expect_file_retry(&mut shell, &path, "Fix the run folder");
    shell.capture("run-edge-states__07-replace-failed__1200x800");
    assert!(shell.read_run(Run::has_disk_conflict));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        changed,
        "no automatic retry"
    );
    shell.choose_menu(REPLACE_FIGHT, "Replace file");
    shell.expect_focus("Amount");
    assert!(!shell.read_run(Run::has_disk_conflict));
    shell.expect_no_target("Open folder", "the replacement succeeded");

    let first = change_run_file(&mut shell, &path);
    shell.click("Save as a new file");
    let copy = run_path(&mut shell);
    assert!(copy != path && copy.exists());
    let second = change_run_file(&mut shell, &copy);
    shell.click_through(&[
        "Fight menu",
        "Pause fight",
        "id:run-close-save-new",
        "Pause now",
    ]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    assert_eq!(fs::read_to_string(&copy).unwrap(), second);
    for path in [&path, &copy] {
        shell.expect_unclipped(&*format!("id:resume:{}", path.display()));
    }
    for words in ["Changed on disk", "Copy 1", "Copy 2"] {
        assert!(shell.has_text(|text| text.contains(words)), "{words}");
    }
    shell.capture("run-edge-states__09-saved-new-run-and-closed__1200x800");

    // The window's own close asks the same, and writes one copy with the last turn.
    let mut shell = Shell::new("run-close-copy", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let (path, campaign) = (run_path(&mut shell), shell.campaign().id);
    let text = change_run_file(&mut shell, &path);
    let left = hp(&mut shell, HERO);
    let files = || fs::read_dir(path.parent().unwrap()).unwrap().count();
    let before = files();
    assert!(!shell.close_window());
    shell.expect_contains(&format!("since the last save: 1 damage to {HERO}."));
    shell.capture("run-close-copy__01-changed-file__1200x800");
    assert!(shell.click_to_close("id:close-save-new"));
    assert_eq!(
        (fs::read_to_string(&path).unwrap(), files()),
        (text, before + 1)
    );
    let runs = fs::read_dir(path.parent().unwrap()).unwrap();
    let mut runs = runs.filter_map(|run| Run::open(&run.unwrap().path(), campaign).ok());
    assert!(runs.any(|run| run.rows()[index_in(&run, HERO)].hp() == Some(left)));
}

/// Words that no act has used survive a pause, a failed draft and a crash, on their own row.
#[test]
fn unsent_words_stay_with_their_row() {
    let mut shell = Shell::new("run-pause-draft", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click(CASTER);
    shell.type_in(EFFECT, "Warded");
    shell.click("Next turn");
    let now = turn(&mut shell);
    shell.click(HERO);
    assert_eq!(typed(&mut shell, HERO, Field::Effect), None);
    shell.type_in("Amount", "7");
    let outcome = "The ferry  crossed at dawn";
    let id = shell.read_run(Run::id);
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.type_text(outcome);
    shell.press("escape");
    shell.click_through(&["Fight menu", "Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    let fight = shell.read_app(|app| app.encounters.paused_run().unwrap().path.clone());
    let moved = fight.with_extension("moved");
    sessions::move_run_outside(&fight, &moved);
    shell.update_app(read_fights);
    assert!(shell.read_app(|app| app.encounters.saved_files().with_id(id).next().is_none()));
    let menu = "id:rail-saved-drafts-trigger";
    let prefix = "Review outcome “The ferry";
    shell.click(menu);
    assert!(
        names().iter().any(|name| name.starts_with(prefix)),
        "a missing fight must still offer its outcome"
    );
    let review = shell.target_starting(prefix);
    assert!(review.contains(&format!("Fight file unavailable · {id}")));
    shell.click_through(&[&review, "Copy draft"]);
    assert_eq!(shell.clipboard_text().as_deref(), Some(outcome));
    shell.click_through(&["Discard draft", "id:close-draft-review", menu]);
    assert!(
        names()
            .iter()
            .any(|name| name.starts_with("Review effect “Warded"))
    );
    assert!(!names().iter().any(|name| name.starts_with(prefix)));
    shell.click("Discarded drafts");
    shell.click_starting("Undo discard of outcome");
    shell.click_through(&[menu, &review, "Copy draft"]);
    assert_eq!(shell.clipboard_text().as_deref(), Some(outcome));
    shell.click("id:close-draft-review");
    assert!(!fight.exists() && !shell.read_app(|app| app.encounters.has_run()));
    sessions::move_run_outside(&moved, &fight);
    shell.update_app(read_fights);
    // The rail keeps one line for the paused fight. It leads to the fight, also with another
    // encounter open for editing.
    shell.show_page(Page::Encounters);
    shell.type_in("New encounter", "Ashfall Crossing");
    shell.show_page(Page::Timeline);
    shell.click("2 drafts");
    shell.click_starting(&format!("{RUN} · Paused fight"));
    shell.click(&format!("id:resume:{}", fight.display()));
    shell.advance_clock(std::time::Duration::from_secs(3));
    shell.settle();
    assert_eq!(turn(&mut shell), now, "the saved turn comes back");
    assert_eq!(
        shell.read_run(Run::current),
        Some(shell.read_run(Run::key_row))
    );
    let warded = Some("Warded".to_owned());
    assert_eq!(typed(&mut shell, CASTER, Field::Effect), warded);
    assert!(shell.read_run(|run| run.outcome.as_str() == outcome));
    shell.advance_clock(std::time::Duration::from_secs(3));
    let mut shell = shell.restart("run-pause-draft", Exit::Crash);
    shell.click_through(&["Encounters", "id:run-strip-back"]);
    assert_eq!(typed(&mut shell, CASTER, Field::Effect), warded);
    shell.expect_words(&format!("Not applied: 7 damage for {HERO}."));

    // The draft cannot be saved: the close says whose words would go, and goes to them.
    let mut shell = Shell::new("run-pause-draft", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.block_campaign_drafts();
    let key = row(&mut shell, HERO).key;
    on_run(&mut shell, |run| {
        run.type_in(&key, Field::Note, "Hold here")
    });
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.expect_contains("could not save this fight’s draft");
    shell.expect_contains(&format!("note for {HERO}"));
    shell.expect_unclipped("Pause and lose changes");
    shell.capture("run-pause-draft__01-draft-not-saved__1200x800");
    shell.click("Back to fight");
    shell.show_page(Page::Timeline);
    shell.press("ctrl-q");
    shell.expect_unclipped("Close without saving");
    shell.click(&*format!("Go back to note for {HERO} in Run"));
    shell.press("end");
    shell.type_text(" please");
    shell.press("enter");
    assert!(row(&mut shell, HERO).notes.ends_with("Hold here please"));
    assert_eq!(typed(&mut shell, HERO, Field::Note), None);
    // The note shows on the row and in the head of the card, and a press opens its field.
    shell.click_through(&["Close Edit", CASTER, HERO]);
    let note = shell.target_starting(&*format!("Note on {HERO}: "));
    shell.expect_unclipped(&*note);
    shell.capture("run-pause-draft__02-note-on-the-row__1200x800");
    shell.click(&format!("Read the note on {HERO}"));
    assert_eq!(panel(&mut shell), Panel::Record);
    shell.click_through(&["Fight menu", "Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
}

#[test]
fn ended_fight_notes_can_be_reviewed_without_continuing() {
    let name = "run-ended-notes";
    let mut shell = Shell::new(name, Seed::Campaign);
    sessions::new_session_on_page(&mut shell, "Ford");
    let session = shell.selected_session().unwrap();
    open_saved(&mut shell, RUN);
    let id = shell.read_run(Run::id);
    let path = run_path(&mut shell);
    let words = "Unpaid contract  ·  ask the courier";
    let other = "Keep the seal";
    let effect = "Ward  until the bell";
    let arrival = "Mill guard\nCount: 2\nHP: 19\nAC: 14\nInitiative: 9x\nSide: Enemies";
    shell.click(CASTER);
    shell.type_in(EFFECT, effect);
    shell.click(HERO);
    shell.press("ctrl-g");
    shell.type_text("Mill guard");
    shell.click("Make up “Mill guard”");
    shell.type_in("New creature count", "2");
    shell.type_in("New creature HP", "19");
    shell.type_in("New creature AC", "14");
    shell.type_in("New creature initiative total", "9x");
    shell.click(HERO);
    for (who, text) in [(HERO, words), (CASTER, other)] {
        shell.scroll_into_view(who);
        shell.right_click(who);
        shell.click(Query::menu("Note"));
        shell.type_text(text);
        shell.click("Close Edit");
    }
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.press("enter");
    wait_for_fight_save(&mut shell);
    assert!(shell.read_run(Run::ended));
    let result = state(&mut shell);
    let menu = "id:rail-saved-drafts-trigger";
    let copy = |shell: &mut Shell, prefix: &str, text: &str| {
        shell.click(menu);
        assert!(
            names().iter().any(|name| name.starts_with(prefix)),
            "the rail must still offer {prefix}"
        );
        shell.click_starting(prefix);
        shell.expect_unclipped("Copy draft");
        shell.click("Copy draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(text));
    };
    shell.click(menu);
    let review = format!("Review note for {HERO}");
    assert!(
        names().iter().any(|name| name.starts_with(&review)),
        "an ended fight must still offer review of the unfinished note"
    );
    shell.click_starting(&review);
    shell.capture_step("run-ended-notes__01-review");
    shell.click("Copy draft");
    assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    shell.click("Discard draft");
    assert_eq!(typed(&mut shell, HERO, Field::Note), None);
    assert_eq!(
        typed(&mut shell, CASTER, Field::Note).as_deref(),
        Some(other)
    );
    shell.click_starting("Undo discard of note");
    assert_eq!(typed(&mut shell, HERO, Field::Note).as_deref(), Some(words));
    let creature = format!("Review new creature “Mill guard” · {RUN}");
    copy(
        &mut shell,
        &format!("Review effect for {CASTER} · {RUN}"),
        effect,
    );
    shell.click("Discard draft");
    assert_eq!(typed(&mut shell, CASTER, Field::Effect), None);
    assert_eq!(
        typed(&mut shell, CASTER, Field::Note).as_deref(),
        Some(other)
    );
    shell.click_starting("Undo discard of effect");
    assert_eq!(
        typed(&mut shell, CASTER, Field::Effect).as_deref(),
        Some(effect)
    );
    copy(&mut shell, &creature, arrival);
    shell.capture_step("run-ended-notes__02-arrival");
    shell.click("Discard draft");
    assert!(!shell.read_run(|run| run.ad_hoc.has_input()));
    shell.click_starting("Undo discard of new creature");
    assert_eq!(shell.read_run(|run| run.ad_hoc.total.clone()), "9x");
    assert_eq!(state(&mut shell), result);
    shell.click("Close fight");
    shell.settle();
    let saved = fs::read(&path).unwrap();
    copy(&mut shell, "Review note “Unpaid contract", words);
    shell.click("id:close-draft-review");
    let closed_effect = "Review effect “Ward";
    copy(&mut shell, closed_effect, effect);
    shell.click("id:close-draft-review");
    copy(&mut shell, &creature, arrival);
    shell.click("id:close-draft-review");
    // A moved file leaves its drafts here. Use the Timeline link without resuming a fight.
    splat_campaign::file_batch::remove_read(&path, &saved).unwrap();
    shell.update_app(read_fights);
    assert!(shell.read_app(|app| app.encounters.saved_files().with_id(id).next().is_none()));
    let owner = format!("{RUN} · Fight file unavailable · {id}");
    for (prefix, text) in [
        ("Review note “Unpaid contract", words),
        (closed_effect, effect),
        ("Review new creature “Mill guard”", arrival),
    ] {
        shell.click(menu);
        let label = shell.target_starting(prefix);
        assert!(label.contains(&owner), "{label}");
        shell.click(&label);
        shell.click("Copy draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(text));
        shell.click("id:close-draft-review");
    }
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert!(!path.exists());
    outside::write(&path, &saved).unwrap();
    shell.update_app(read_fights);
    shell.update_app(|app| app.timeline.add_long_rest(session));
    let mut shell = shell.reopen(name);
    shell.expect_index();
    assert_eq!(
        shell.read_app(|app| crate::timeline::can_continue(Some(app.timeline.events()), id)),
        Err(crate::timeline::ContinueFault::LaterPlay)
    );
    for (prefix, text, undo) in [
        (closed_effect, effect, "Undo discard of effect"),
        (
            "Review new creature “Mill guard”",
            arrival,
            "Undo discard of new creature",
        ),
    ] {
        copy(&mut shell, prefix, text);
        shell.click_through(&["Discard draft", "id:close-draft-review", menu]);
        assert!(!names().iter().any(|name| name.starts_with(prefix)));
        shell.click("Discarded drafts");
        shell.click_starting(undo);
        copy(&mut shell, prefix, text);
        shell.click("id:close-draft-review");
    }
    copy(&mut shell, "Review note “Unpaid contract", words);
    shell.click_through(&["Discard draft", "id:close-draft-review"]);
    copy(&mut shell, "Review note “Keep the seal", other);
    shell.click_through(&["id:close-draft-review", menu, "Discarded drafts"]);
    shell.click_starting("Undo discard of note");
    copy(&mut shell, "Review note “Unpaid contract", words);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_eq!(
        fs::read(&path).unwrap(),
        saved,
        "review changed the fight or its log"
    );
    shell.click("id:close-draft-review");

    // The same form in a later fight belongs to that fight, including through Undo.
    start(&mut shell, SHRINE);
    on_run(&mut shell, |run| {
        for row in 0..run.rows().len() {
            run.run_command(Command::Initiative(row, Some(row as i64)));
        }
        run.begin_on(None);
        run.made_up("West gate guard");
        run.ad_hoc.hp = "11".into();
        run.close_arrivals();
    });
    assert_eq!(phase(&mut shell), Phase::Running);
    let later = state(&mut shell);
    copy(&mut shell, closed_effect, effect);
    shell.click("id:close-draft-review");
    copy(&mut shell, &creature, arrival);
    shell.click("Discard draft");
    shell.click_starting("Undo discard of new creature");
    copy(&mut shell, &creature, arrival);
    assert!(shell.read_run(|run| run.ad_hoc.query == "West gate guard" && run.ad_hoc.hp == "11"));
    assert_eq!(state(&mut shell), later);
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn correct_makes_one_step_of_one_typed_value() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click_through(&[CASTER, "Edit"]);
    assert_eq!(panel(&mut shell), Panel::Record);
    let counts = |shell: &mut Shell| shell.read_run(|run| (run.step_count(), run.log_len()));
    let (steps, lines) = counts(&mut shell);
    shell.replace_in("Current HP", "9");
    assert_eq!(
        counts(&mut shell),
        (steps, lines),
        "no step while the DM types"
    );
    shell.press("enter");
    assert_eq!(hp(&mut shell, CASTER), 9);
    assert_eq!(counts(&mut shell), (steps + 1, lines + 1));
    // The stepper starts from the typed words.
    shell.replace_in("Current HP", "19");
    shell.press("up");
    assert_eq!(hp(&mut shell, CASTER), 20);
    assert_eq!(counts(&mut shell), (steps + 2, lines + 2));
    shell.click("id:run-undo");
    assert_eq!(hp(&mut shell, CASTER), 9);
    shell.replace_in("Current HP", "14");
    shell.click("Increase Current HP");
    assert_eq!(hp(&mut shell, CASTER), 15);
    shell.press("ctrl-z");
    assert_eq!(hp(&mut shell, CASTER), 9, "the words and the press are one");
    shell.replace_in("Short note for Ember Cultist", "Green");
    shell.press("escape");
    let empty = "Hint for Short note for Ember Cultist: Red base";
    shell.expect_target(empty, "Escape clears it");
    enter(&mut shell, "Short note for Ember Cultist", "Blue");
    whole(
        &mut shell,
        &[
            "Name of Ember Cultist · Blue",
            "Selected: Ember Cultist · Blue",
        ],
    );
    let at = index(&mut shell, CASTER);
    play(&mut shell, Command::Damage(at, 1));
    assert!(last_log(&mut shell).contains("Ember Cultist · Blue"));
    shell.capture("encounter-run__09c-tag-on-the-row__1200x800");

    // Escape puts a typed number back, and then it closes Edit.
    let was = hp(&mut shell, CASTER);
    shell.replace_in("Current HP", "3");
    shell.press("escape");
    assert_eq!(
        (panel(&mut shell), hp(&mut shell, CASTER)),
        (Panel::Record, was)
    );
    shell.press("escape");
    assert_eq!(
        (panel(&mut shell), hp(&mut shell, CASTER)),
        (Panel::Reference, was)
    );

    // Death saves act on their row on any turn.
    enter(&mut shell, PLAYER, "=0");
    let saves = |shell: &mut Shell| {
        let p = row(shell, PLAYER);
        (p.successes, p.failures)
    };
    shell.click_through(&["Saved 1 of 3", "Failed 1 of 3", "Next turn", PLAYER]);
    assert_eq!(saves(&mut shell), (1, 1));
    // The last full circle takes itself back.
    shell.click("Failed 1 of 3");
    assert_eq!(saves(&mut shell), (1, 0));
    shell.click("id:run-undo");
    shell.click("Saved 3 of 3");
    assert_eq!(saves(&mut shell), (3, 1));
    let hero = index(&mut shell, PLAYER);
    shell.expect_contains("Stable");
    shell.click("id:run-undo");
    assert_eq!(saves(&mut shell), (1, 1));

    // The die says what it means, and Enter marks it. Undo asks again.
    on_run(&mut shell, |run| {
        run.fixture_state().random = Random::controlled([1])
    });
    on_run(&mut shell, |run| run.page.show(Panel::Log));
    shell.click("Roll a death save");
    assert_eq!(panel(&mut shell), Panel::Reference, "the answer shows");
    assert_eq!(saves(&mut shell), (1, 1), "the die marks nothing");
    let verdict = shell.expect_unclipped("2 failures");
    shell.expect_unclipped("Mark");
    let roll = format!("{PLAYER} · Rolled 1");
    shell.expect_unclipped(roll.as_str());
    shell.capture("run-death-saves__01-rolled__1200x800");
    shell.press("enter");
    assert_eq!(saves(&mut shell), (1, 3));
    shell.expect_contains("Dead");
    shell.expect_unclipped(roll.as_str());
    let out = |shell: &mut Shell| shell.read_run(|run| !run.rows()[hero].takes_turns());
    assert!(out(&mut shell), "the dead have no turn");
    shell.capture("run-death-saves__02-dead__1200x800");
    shell.press("ctrl-z");
    assert_eq!((saves(&mut shell), out(&mut shell)), ((1, 1), false));
    assert_eq!(shell.expect_unclipped("2 failures"), verdict);

    // A hit at 0 HP offers its failed save in the row.
    enter(&mut shell, PLAYER, "4");
    let mark = format!("Mark 1 failed death save for {PLAYER}");
    shell.expect_unclipped(&*mark);
    shell.expect_unclipped(roll.as_str());
    shell.capture("run-death-saves__03-hit-at-0__1200x800");
    shell.click(&*mark);
    assert_eq!(saves(&mut shell), (1, 2));
    assert!(!shell.has_target(&mark));
    shell.click("id:run-undo");

    // With a second target the counts say whose they are.
    enter(&mut shell, SABLE, "=0");
    shell.click(PLAYER);
    shell.expect_unclipped("Roll a death save");
    ctrl_click(&mut shell, SABLE);
    whole(&mut shell, &["Selected: 2 targets"]);
    shell.scroll_into_view("Saved 2 of 3");
    let owner = shell.expect_text(Query::from("Death saves: Iselle Marrowind"));
    let counts = shell.expect_unclipped("Saved 2 of 3");
    assert!(owner.bottom() <= counts.top());
    shell.click("Saved 2 of 3");
    assert_eq!(saves(&mut shell), (2, 1));
}

#[test]
fn the_sheet_uses_the_bonus_that_setup_rolls() {
    let mut shell = Shell::sized("run-sheet-bonus", Seed::Campaign, 1200., 1600.);
    start(&mut shell, SHRINE);
    let player = index(&mut shell, PLAYER);
    let original = row(&mut shell, PLAYER).initiative_bonus.unwrap();
    assert_ne!(original, 7);
    let show = |shell: &mut Shell, bonus| {
        on_run(shell, |run| {
            run.select(player);
            run.page.show(Panel::Reference);
        });
        shell.settle();
        shell.expect_words(&format!("Initiative: {}", crate::design::signed(bonus)));
    };
    play(&mut shell, Command::Bonus(player, Some(7)));
    show(&mut shell, 7);
    on_run(&mut shell, Run::undo);
    show(&mut shell, original);
    play(&mut shell, Command::Bonus(player, Some(7)));
    play(&mut shell, Command::RollInitiative(player));
    assert!(last_log(&mut shell).contains(" + 7 = "));
    let mut shell = shell.reopen("run-sheet-bonus");
    show(&mut shell, 7);
}

#[test]
fn setup_starts_round_one_and_undo_brings_it_back() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    start(&mut shell, SHRINE);
    shell.expect_unclipped(Query::under("run-setup-session", "No session"));
    shell.expect_contains("No session");
    assert_eq!(shell.explicit_play(), None);
    shell.capture("encounter-run__12-run-setup__1200x800");
    let blocked = |shell: &mut Shell| shell.read_run(Run::setup_blocked);
    assert!(blocked(&mut shell).unwrap().contains("need initiative"));
    let roll = format!("Roll for {PLAYER}");
    shell.click(&roll);
    assert!(row(&mut shell, PLAYER).initiative.is_some());
    shell.expect_no_target(&roll, "the player has a number");
    on_run(&mut shell, Run::undo);
    shell.press("ctrl-r");
    let npcs = |run: &Run| {
        let npcs = run.rows().iter().filter(|p| p.npc);
        npcs.map(|p| p.initiative).collect::<Vec<_>>()
    };
    assert!(shell.read_run(npcs).iter().all(Option::is_some));
    shell.capture("encounter-run__13-npc-initiative-rolled__1200x800");
    let late = HERO;
    let at = index(&mut shell, late);
    play(&mut shell, Command::Presence(at, false));
    let member = row(&mut shell, late).definition.id.to_string();
    let here = format!("Here: {late}");
    on_run(&mut shell, |run| run.type_in(&member, Field::Total, "19x"));
    shell.click(&here);
    assert!(!row(&mut shell, late).present);
    shell.expect_contains(&format!("Initiative for {late}: Enter a whole number"));
    on_run(&mut shell, |run| run.type_in(&member, Field::Total, "+19"));
    shell.click(&here);
    assert_eq!(row(&mut shell, late).initiative, Some(19));
    on_run(&mut shell, Run::undo);
    on_run(&mut shell, |run| {
        assert_eq!(
            run.take_typed(&member, Field::Total).as_deref(),
            Some("+19")
        );
    });
    let players = [PLAYER, "Kestrel Dunmoor", "Oren Thistlewick", SABLE];
    for (name, total) in players.iter().zip(["19", "21", "11", "x"]) {
        shell.type_in(&format!("Initiative for {name}"), total);
    }
    shell.press("enter");
    assert!(
        blocked(&mut shell)
            .unwrap()
            .contains("whole initiative total")
    );
    shell.press("ctrl-a 1 3 enter");
    assert_eq!(blocked(&mut shell), None);
    let begin_focused = |shell: &mut Shell| {
        shell.read_root_window(|root, window, _| {
            let begin = root.pages.run.begin_focus.as_ref();
            begin.is_some_and(|begin| begin.is_focused(window))
        })
    };
    assert!(begin_focused(&mut shell), "Enter goes on to Start round 1");

    // A tie keeps both arrows, and after a move the next Enter starts the fight.
    let order = |shell: &mut Shell| {
        shell.read_run(|run| {
            let order = run.state().order.iter();
            Vec::from_iter(order.map(|row| run.rows()[*row].name.clone()))
        })
    };
    let steps = shell.read_run(Run::step_count);
    enter(&mut shell, &format!("Initiative for {SABLE}"), "11");
    let was = order(&mut shell);
    let at = |names: &[String], name: &str| names.iter().position(|one| one == name).unwrap();
    let (first, last) = match at(&was, SABLE) < at(&was, "Oren Thistlewick") {
        true => (SABLE, "Oren Thistlewick"),
        false => ("Oren Thistlewick", SABLE),
    };
    shell.expect_unclipped(&format!("Move {first} before the tie"));
    shell.expect_unclipped(&format!("Move {last} after the tie"));
    shell.click(&format!("Move {last} before {first}"));
    let now = order(&mut shell);
    assert!(at(&now, last) < at(&now, first), "{now:?}");
    shell.expect_unclipped(&format!("Move {last} before the tie"));
    assert!(begin_focused(&mut shell), "a move goes on to Start round 1");
    shell.capture("encounter-run__13c-tie-moved__1200x800");
    on_run(&mut shell, |run| {
        while run.step_count() > steps {
            run.undo();
        }
    });

    // One row's menu: heal, tag, score, rolled HP. Each is a step with its own words.
    let max = row(&mut shell, PLAYER).max_hp.unwrap();
    let at = index(&mut shell, PLAYER);
    play(&mut shell, Command::Health(at, Some(max - 8), Some(max)));
    let menu = format!("More actions for {PLAYER}");
    shell.choose_menu(&menu, "Heal");
    shell.type_text("1.5");
    shell.press("enter");
    assert_eq!(hp(&mut shell, PLAYER), max - 8);
    let heal = format!("Heal {PLAYER} by");
    shell.press("escape");
    shell.expect_target(&format!("Hint for {heal}: Amount"), "Escape clears it");
    enter(&mut shell, &heal, "20");
    assert_eq!(hp(&mut shell, PLAYER), max);
    shell.click(&menu);
    enter(&mut shell, "Short note", "Red base");
    shell.expect_words("Note: Red base");
    let undo = format!("Undo: short note on {PLAYER}");
    shell.click(&undo);
    shell.expect_unclipped(&format!("Redo: short note on {PLAYER}"));
    shell.capture("encounter-run__13b-setup-undo-redo__1200x800");
    let (npc, score, dice) = shell.read_run(|run| {
        let p = run.rows().iter().find(|p| p.npc).unwrap();
        let dice = crate::encounter_run::start::hp_dice(p).unwrap();
        (p.name.clone(), 10 + p.initiative_bonus.unwrap(), dice)
    });
    let here = format!("Here: {npc}");
    let count = shell.read_run(|run| run.state().order.len());
    shell.expect_bounds(&here, "the row");
    shell.right_click(&npc);
    shell.click(Query::menu("Remove from fight"));
    shell.expect_no_target(&here, "the row left the setup");
    shell.expect_bounds(&format!("PARTICIPANTS {}", count - 1), "one row less");
    shell.press("ctrl-z");
    shell.expect_bounds(&here, "Undo brings the row back");
    shell.expect_bounds(&format!("PARTICIPANTS {count}"), "with its place");
    // Shift+F10 again opens the menu of the next row on screen, not of the chosen one and not of
    // the next one by initiative: here the last on screen goes first.
    let all = drawn(&mut shell, "Here: ");
    on_run(&mut shell, |run| {
        for row in 0..count {
            run.run_command(Command::Initiative(row, Some(row as i64)));
        }
        assert!(run.state().order.iter().copied().eq((0..count).rev()));
    });
    // The sheet has not got the healed HP of this one, so it stays.
    shell.right_click(PLAYER);
    shell.click(Query::menu("Remove from fight"));
    shell.expect_words(&format!(
        "Send or settle the D&D Beyond changes for {PLAYER} first."
    ));
    assert_eq!(drawn(&mut shell, "Here: "), all);
    for keys in ["shift-f10 end enter", "delete"] {
        let mut left = all.clone();
        shell.click(&format!("Initiative for {}", all[2]));
        shell.press("tab");
        for step in 0..2 {
            shell.press(keys);
            left.remove(2);
            assert_eq!(drawn(&mut shell, "Here: "), left, "{keys}, {step}");
        }
        on_run(&mut shell, |run| (0..2).for_each(|_| run.undo()));
        assert_eq!(drawn(&mut shell, "Here: "), all);
    }
    on_run(&mut shell, |run| (0..count).for_each(|_| run.undo()));
    shell.right_click(&npc);
    shell.click(&format!("Initiative score ({score})"));
    assert_eq!(row(&mut shell, &npc).initiative, Some(score));
    shell.expect_unclipped("Undo: initiative by score for 2 × Ember Cultist");
    let second = "Ember Cultist 2";
    let at = index(&mut shell, second);
    play(&mut shell, Command::Bonus(at, Some(5)));
    shell.right_click(second);
    shell.expect_no_target("Initiative score (15)", "the two scores differ");
    shell.click(Query::menu("Initiative score"));
    assert_eq!(row(&mut shell, second).initiative, Some(15));
    assert_eq!(row(&mut shell, &npc).initiative, Some(score));
    shell.press("ctrl-z ctrl-z");
    shell.right_click(&npc);
    shell.click(&format!("Rolled HP ({dice})"));
    shell.expect_words("Rolled HP");
    shell.click("Undo: rolled HP for 2 × Ember Cultist");
    shell.click("Redo: rolled HP for 2 × Ember Cultist");
    shell.click_through(&["Roll NPC initiative another way", "Individually"]);
    assert!(begin_focused(&mut shell));

    // `Next turn` comes under the pointer. A double click ends no turn.
    let at = shell.expect_unclipped("Start round 1").center();
    shell.click_at_count(at, 1);
    assert_eq!(phase(&mut shell), Phase::Running);
    assert!(shell.expect_unclipped("Next turn").contains(&at));
    let begun = shell.read_run(Run::step_count);
    shell.click_at_count(at, 2);
    assert_eq!(shell.read_run(Run::step_count), begun, "a double click");
    let fights = |shell: &mut Shell| {
        let id = shell.read_run(Run::id);
        shell.read_app(|app| {
            let events = app.timeline.events().iter();
            let mine = events.filter(|event| event.run == Some(id));
            mine.cloned().collect::<Vec<_>>()
        })
    };
    let event = fights(&mut shell)[0].id.clone();
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{event}"));
    shell.replace_in("Title", "The shrine at dusk");
    shell.press("ctrl-s");
    shell.click("id:run-strip-back");
    play(&mut shell, Command::Note(0, "Redo after Begin".into()));
    let outcome = "The guard offered passage";
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.type_text(outcome);
    shell.press("escape");
    assert!(shell.read_run(|run| run.outcome.as_str() == outcome));
    let fought = state(&mut shell);
    let [one, two, other] = [PLAYER, &*npc, SABLE].map(|name| index(&mut shell, name));
    on_run(&mut shell, |run| {
        run.select(one);
        run.toggle_target(two);
    });
    assert_eq!(shell.read_run(Run::subjects).len(), 2);
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("ctrl-z ctrl-z");
    assert_eq!(phase(&mut shell), Phase::Setup);
    let setup = state(&mut shell);
    shell.click("id:rail-saved-drafts-trigger");
    assert!(
        names()
            .iter()
            .any(|name| name.starts_with("Review outcome · ")),
        "Setup must let the DM read the draft before starting the round"
    );
    shell.click_starting("Review outcome · ");
    shell.expect_unclipped("Copy draft");
    shell.capture_step("run-setup__review-outcome");
    shell.click_through(&["Copy draft", "id:close-draft-review"]);
    assert_eq!(shell.clipboard_text().as_deref(), Some(outcome));
    assert_eq!(state(&mut shell), setup);
    shell.click(&format!("Detail of {SABLE}"));
    let subjects = shell.read_run(Run::subjects);
    assert_eq!(subjects, [other], "Setup has no second target");
    shell.press("ctrl-shift-z ctrl-shift-z");
    assert_eq!(state(&mut shell), fought);
    shell.open_draft("outcome · Run");
    assert!(shell.read_run(|run| run.ending() && run.outcome.as_str() == outcome));
    shell.type_text("Revised");
    assert!(shell.read_run(|run| run.outcome.as_str() == "Revised"));
    shell.press("ctrl-a backspace escape");
    assert_eq!(state(&mut shell), fought);
    let events = fights(&mut shell);
    assert_eq!((events.len(), &*events[0].title), (1, "The shrine at dusk"));

    // The late player arrives with a total, and Undo keeps the turn.
    let now = turn(&mut shell);
    shell.click("Add to fight");
    shell.press("escape");
    enter(&mut shell, &format!("Initiative total for {late}"), "23");
    let there = |shell: &mut Shell| {
        let p = row(shell, late);
        (p.present, p.initiative, turn(shell))
    };
    assert_eq!(there(&mut shell), (true, Some(23), now.clone()));
    shell.click("id:run-undo");
    assert_eq!(there(&mut shell), (false, None, now.clone()));
    let key = row(&mut shell, late).definition.id.to_string();
    shell.read_run(|run| assert_eq!(run.typed(&key, Field::Total), Some("23")));
    // The menu starts at a right-click. At the button it ends with the column, below the pointer.
    let at = shell.expect_unclipped(late).center();
    shell.right_click(late);
    let item = shell.expect_unclipped(Query::menu("Mark present"));
    let from = item.left() - at.x;
    assert!(px(0.0) <= from && from < px(20.0), "{item:?} from {at:?}");
    shell.capture("run-absent-player__06-menu-at-right-click__1200x800");
    shell.press("escape");
    let key = row(&mut shell, late).key;
    shell.hint_at(at, "");
    let more = shell.expect_unclipped(&*format!("id:run-row-more-{key}"));
    shell.click_at(more.center());
    let item = shell.expect_unclipped(Query::menu("Mark present"));
    let sides = item.left()..item.right() + px(20.0);
    assert!(sides.contains(&more.center().x), "{item:?} from {more:?}");
    shell.capture("run-absent-player__07-menu-at-button__1200x800");
    shell.click(Query::menu("Mark present"));
    assert_eq!(there(&mut shell), (true, Some(23), now.clone()));
    shell.click("id:run-undo");
    on_run(&mut shell, |run| {
        assert_eq!(run.typed(&member, Field::Total), Some("23"));
        run.select(run.row_of(&key).unwrap());
    });
    shell.press("alt-a");
    assert_eq!(there(&mut shell), (true, Some(23), now.clone()));
    shell.click("id:run-undo");
    on_run(&mut shell, |run| {
        assert_eq!(run.take_typed(&member, Field::Total).as_deref(), Some("23"));
        run.toggle_turns(run.row_of(&key).unwrap());
    });
    shell.click(&format!("No initiative for {late}"));
    shell.type_text("20");
    shell.press("enter");
    assert_eq!(there(&mut shell), (true, Some(20), now));
    shell.capture("run-absent-player__05-initiative-set-in-combat__1200x800");
    // In the smallest window the button stands near the right edge, and the menu stays in the window.
    shell.resize(960., 640.);
    let at = shell.scroll_into_view(late);
    shell.hint_at(at, "");
    let more = shell.expect_unclipped(&*format!("id:run-row-more-{key}"));
    shell.click_at(more.center());
    shell.expect_unclipped(Query::menu("Conditions"));
    shell.capture("run-absent-player__08-menu-at-the-edge__960x640");
}

fn wait_for_fight_save(shell: &mut Shell) {
    shell.advance_clock(std::time::Duration::from_secs(3));
    shell.settle();
    assert!(!shell.read_run(Run::needs_save));
}

fn fight_timeline(
    shell: &mut Shell,
) -> (
    Option<crate::timeline::RunFact>,
    Vec<crate::timeline::Event>,
    Vec<u8>,
) {
    shell.read_app(|app| {
        let book = &app.timeline;
        (
            book.open_fight.clone(),
            book.events().to_vec(),
            fs::read(book.path().unwrap()).unwrap(),
        )
    })
}

fn expect_copy_advice(shell: &mut Shell, path: &std::path::Path) {
    let original = path.file_name().unwrap().to_string_lossy();
    shell.expect_contains(&format!("Keep {original} here."));
    shell.expect_contains("Move Twin.json out of this folder");
    shell.expect_unclipped("Open folder");
}

/// Keep the results open while a second file arrives, both in Run and in History.
fn continue_waits_for_one_file(shell: &mut Shell) {
    wait_for_fight_save(shell);
    let path = run_path(shell);
    let copy = path.with_file_name("Twin.json");
    let bytes = fs::read(&path).unwrap();
    let id = shell.read_run(Run::id);
    let before = fight_timeline(shell);
    let refresh = |shell: &mut Shell| {
        shell.update_app(|app| app.check_files());
        shell.settle();
    };
    let retry = |shell: &mut Shell| {
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fight_timeline(shell), before);
        splat_campaign::file_batch::remove_read(&copy, &bytes).unwrap();
        refresh(shell);
        shell.expect_unclipped("Continue fight");
        if shell.page() == Page::Run {
            shell.expect_no_target("Open folder", "only one save remains");
        }
    };
    let results = shell.page() == Page::Run;
    if results {
        outside::write(&copy, &bytes).unwrap();
        refresh(shell);
        assert!(shell.read_app(|app| app.encounters.saved_files().duplicate_on_disk(id)));
        shell.expect_no_target("Continue fight", "both files are already known");
        shell.expect_words("Keep one file for this fight.");
        expect_copy_advice(shell, &path);
        shell.capture("run-loot__09-two-saves__960x1080");
        retry(shell);
    }
    // The next copy arrives after the last draw. The click itself must check the folder.
    let press = shell.expect_unclipped("Continue fight").center();
    outside::write(&copy, &bytes).unwrap();
    shell.click_at(press);
    wait_for_fight_save(shell);
    assert!(
        shell.read_run(Run::ended),
        "a late copy must leave the fight ended"
    );
    if results {
        shell.expect_words("Keep one file for this fight.");
        expect_copy_advice(shell, &path);
    } else {
        shell.expect_contains("Keep one file for this fight.");
        shell.capture("run-continue__03-copy-in-history__1200x800");
    }
    retry(shell);
}

#[test]
fn a_restart_checks_the_fight_even_when_its_old_filename_is_in_use() {
    crate::hermetic::closed::repeatable_uuids(1);
    let (home, world) = crate::gui::harness::open_fixture("run-reused-path", Seed::Campaign);
    let mut previous = world.app();
    super::tests_open::resume_saved(&mut previous, RUN);
    let state = previous.ui_state_now(Default::default(), None, Default::default());
    assert!(previous.ui_store.save(&state));
    drop(previous);
    let open = state.open_run.unwrap();
    let path = open.path;
    let id = open.owner.0;
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    file["name"] = "Second crossing".into();
    let edited = serde_json::to_vec(&file).unwrap();
    outside::write(&path, &edited).unwrap();
    let mut same = world.app();
    same.restore();
    let run = same.encounters.run().unwrap();
    assert_eq!(run.id(), id);
    assert_eq!(run.name, "Second crossing", "an edit keeps the owner");
    drop(same);

    let moved = path.with_file_name("Renamed.json");
    sessions::move_run_outside(&path, &moved);
    file["id"] = crate::hermetic::new_uuid().to_string().into();
    let other = serde_json::to_vec(&file).unwrap();
    outside::write(&path, &other).unwrap();
    let mut shell = Shell::over(world.app(), home, gpui::size(px(1200.), px(800.)));
    assert!(
        !shell.read_app(|app| app.encounters.has_run()),
        "wrong fight reopened"
    );
    assert_eq!(shell.page(), Page::Encounters);
    shell.expect_contains(path.file_name().unwrap().to_str().unwrap());
    shell.expect_contains("now holds a different fight");
    assert_eq!(
        shell.read_app(|app| app.encounters.listed.clone()),
        Some(crate::encounters::Listed::Fight(moved.clone(), Some(id)))
    );
    assert_eq!(fs::read(&path).unwrap(), other);
    assert_eq!(fs::read(&moved).unwrap(), edited);
    shell.capture_step("run-reused-path__original-selected");
    shell.press("enter");
    assert_eq!(shell.read_run(Run::id), id);
    assert_eq!(run_path(&mut shell), moved);
}

#[test]
fn a_restored_fight_checks_its_folder_before_the_campaign_loads() {
    // Reopen a real result from the saved window, before the first campaign read returns.
    crate::hermetic::closed::repeatable_uuids(1);
    let (home, world) = crate::gui::harness::open_fixture("run-restored", Seed::History);
    let mut previous = world.app();
    let active = read_fights(&mut previous);
    let rows = previous.encounters.saved_files();
    let saves = rows.len();
    let row = rows
        .iter()
        .find(|row| row.encounter == "Goblin Crossing")
        .unwrap();
    let path = row.path.clone();
    previous.encounters.restore_run(&path, &active);
    let state = previous.ui_state_now(Default::default(), None, Default::default());
    assert!(previous.ui_store.save(&state));
    drop(previous);

    let mut app = world.app();
    app.encounters.hold_reads = true;
    let mut shell = Shell::over(app, home, gpui::size(px(960.), px(640.)));
    assert_eq!(shell.page(), Page::Run);
    assert!(shell.read_run(Run::ended));
    assert!(!shell.read_app(|app| app.encounters.is_read()));
    let saved = fs::read(&path).unwrap();
    let copy = path.with_file_name("Twin.json");
    let id = shell.read_run(Run::id);
    let ink = crate::gui::theme::colors().result;
    let act = |shell: &mut Shell| {
        shell.click("Continue fight");
        if shell.has_target("Play again") {
            shell.click("Play again");
        }
        wait_for_fight_save(shell);
    };
    let refused = |shell: &mut Shell| {
        let before = fight_timeline(shell);
        act(shell);
        assert!(
            shell.read_run(Run::ended),
            "a restored fight must check its own save"
        );
        assert_eq!(fight_timeline(shell), before);
        assert_eq!(run_path(shell), path);
    };
    outside::write(&copy, &saved).unwrap();
    let reads = splat_combat::encounter_run::body_reads;
    let before = reads();
    refused(&mut shell);
    assert_eq!(
        reads() - before,
        saves + 1,
        "each save and the new copy once"
    );
    shell.capture_message("run-restored__01-two-saves", ink.warning, |line| {
        line.contains("Keep one file for this fight.")
    });
    expect_copy_advice(&mut shell, &path);
    shell.click("Open folder");
    let url = crate::gui::kit::file::file_url(path.parent().unwrap()).unwrap();
    assert_eq!(shell.read(|root| root.opened_files.clone()), [url]);
    assert_eq!(fs::read(&path).unwrap(), saved);
    // Only the other path still has this ID. Never switch to it.
    splat_campaign::file_batch::remove_read(&path, &saved).unwrap();
    refused(&mut shell);
    assert!(!path.exists());
    let name = path.file_name().unwrap().to_string_lossy();
    shell.capture_message("run-restored__02-original-moved", ink.warning, |line| {
        line.contains(&*name) && line.contains("Put the original file back")
    });
    let mut other: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    other["id"] = crate::hermetic::new_uuid().to_string().into();
    let other = serde_json::to_vec(&other).unwrap();
    outside::write(&path, &other).unwrap();
    refused(&mut shell);
    shell.expect_contains("Put the original file back");
    assert_eq!(fs::read(&copy).unwrap(), saved);
    splat_campaign::file_batch::remove_read(&path, &other).unwrap();
    outside::write(&path, b"{").unwrap();
    refused(&mut shell);
    shell.capture_message("run-restored__03-unreadable", ink.error, |line| {
        line.contains(&*name) && line.contains("Fix the file")
    });
    splat_campaign::file_batch::remove_read(&path, b"{").unwrap();
    sessions::move_run_outside(&copy, &path);
    let folder = path.parent().unwrap();
    let moved = folder.with_file_name("Moved runs");
    sessions::move_run_outside(folder, &moved);
    refused(&mut shell);
    shell.capture_message("run-restored__04-folder", ink.error, |line| {
        line.contains("Splat cannot find the run folder") && line.contains("put it back")
    });
    assert!(!shell.has_text(|line| line.contains("Choose its new place")));
    outside::write(folder, b"not a folder").unwrap();
    refused(&mut shell);
    shell.capture_message("run-restored__05-unreadable-folder", ink.error, |line| {
        line.contains("Splat cannot read the run folder")
    });
    shell.expect_contains("Restore access to this folder");
    assert!(!shell.has_text(|line| line.contains("choose another folder")));
    splat_campaign::file_batch::remove_read(folder, b"not a folder").unwrap();
    sessions::move_run_outside(&moved, folder);

    // A save from another campaign with this ID must not block the one that belongs here.
    let mut foreign: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    foreign["campaign"] = crate::hermetic::new_uuid().to_string().into();
    let foreign = serde_json::to_vec(&foreign).unwrap();
    outside::write(&copy, &foreign).unwrap();
    act(&mut shell);
    assert_eq!(phase(&mut shell), Phase::Running);
    assert!(!shell.read_app(|app| app.encounters.is_read()));
    splat_campaign::file_batch::remove_read(&copy, &foreign).unwrap();
    let playing = fs::read(&path).unwrap();
    let before = reads();
    shell.click("Undo: continue fight");
    wait_for_fight_save(&mut shell);
    assert!(shell.read_run(Run::ended));
    assert_eq!(reads(), before, "Undo needs no folder read");
    let saved = fs::read(&path).unwrap();
    // The same path now holds a late copy of this fight. The campaign is still loading.
    let timeline = fight_timeline(&mut shell);
    outside::write(&copy, &saved).unwrap();
    shell.press("ctrl-shift-z");
    wait_for_fight_save(&mut shell);
    assert!(
        shell.read_run(Run::ended),
        "Redo must check the open folder"
    );
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(fs::read(&copy).unwrap(), saved);
    assert_eq!(fight_timeline(&mut shell), timeline);
    shell.expect_contains("Keep one file for this fight.");
    expect_copy_advice(&mut shell, &path);
    shell.capture_step("run-restored__06-redo-before-load");
    splat_campaign::file_batch::remove_read(&copy, &saved).unwrap();
    shell.press("ctrl-shift-z");
    wait_for_fight_save(&mut shell);
    assert_eq!(phase(&mut shell), Phase::Running);
    assert_eq!(fs::read(&path).unwrap(), playing);
    assert!(!shell.read_app(|app| app.encounters.is_read()));
    shell.click("Undo: continue fight");
    wait_for_fight_save(&mut shell);
    assert_eq!(fs::read(&path).unwrap(), saved);

    // A failed first read must not prevent a valid retry in the fight's own folder.
    let settings = active.path.join("Campaign.md");
    let words = fs::read(&settings).unwrap();
    outside::write(&settings, "---\nsplat_id: [\n---\n").unwrap();
    shell.update_and_notify(|root| root.app.encounters.hold_reads = false);
    shell.settle();
    assert!(shell.read_app(|app| !app.encounters.is_read() && !app.encounters.busy()));
    outside::write(&copy, &saved).unwrap();
    refused(&mut shell);
    shell.expect_contains("Keep one file for this fight.");
    splat_campaign::file_batch::remove_read(&copy, &saved).unwrap();
    assert_eq!(fs::read(&path).unwrap(), saved);
    let other = path.with_file_name("Unrelated.json");
    outside::write(&other, b"{").unwrap();
    act(&mut shell);
    assert_eq!(phase(&mut shell), Phase::Running);
    assert!(!shell.has_text(|line| line.contains("Keep one file for this fight.")));
    let played = splat_combat::encounter_run::read_saved(&path, active.id).unwrap();
    assert_eq!(played.id, id);
    assert_eq!(played.state.phase, Phase::Running);
    assert_eq!(fs::read(&other).unwrap(), b"{");
    outside::write(settings, words).unwrap();
    shell.update_and_notify(|root| root.app.encounters.reload());
    shell.settle();
    assert!(shell.read_app(|app| app.encounters.is_read()));
    assert_eq!(phase(&mut shell), Phase::Running);
}

#[test]
fn an_ending_can_be_left_taken_back_and_closed() {
    let mut shell = Shell::new("run-continue", Seed::Campaign);
    sessions::new_session_on_page(&mut shell, "Riverside");
    open_saved(&mut shell, RUN);
    shell.click(HERO);
    shell.type_in("Amount", "7");
    shell.click(CASTER);
    // A step before the end, which a second Undo would take back.
    give(&mut shell, CASTER, "Prone");
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.type_text("Fled");
    let back = shell.expect_unclipped("Back to fight");
    assert!(back.right() <= shell.expect_unclipped("id:run-end-confirm").left());
    shell.press("escape");
    assert!(shell.read_run(|run| !run.ending() && run.outcome.as_str() == "Fled" && !run.ended()));
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    shell.expect_contains("Outcome: Fled");
    whole(&mut shell, &["Add rewards", "Close fight", "Copy log"]);
    shell.capture("run-continue__02-ended-undo-is-the-way-on__1200x800");
    let xp = shell.read_run(|run| run.rewards().xp_words());
    shell.click("Copy rewards");
    assert_eq!(shell.clipboard_text(), Some(xp));
    // Nothing can be applied now. The Undo brings the number back, and the keyboard to Amount.
    assert!(!shell.read_run(Run::has_inputs));
    // Undo belongs to this open fight, even when a sync has copied the file.
    wait_for_fight_save(&mut shell);
    let path = run_path(&mut shell);
    let copy = path.with_file_name("Twin.json");
    let ended = fs::read(&path).unwrap();
    outside::write(&copy, &ended).unwrap();
    shell.update_app(|app| app.check_files());
    shell.settle();
    shell.expect_no_target("Continue fight", "the newest step is the ending");
    shell.click("Undo: end fight");
    assert_eq!(phase(&mut shell), Phase::Running);
    splat_campaign::file_batch::remove_read(&copy, &ended).unwrap();
    shell.update_app(|app| app.check_files());
    shell.expect_words(&format!("Not applied: 7 damage for {HERO}."));
    let steps = shell.read_run(Run::step_count);
    shell.press("enter");
    let after = shell.read_run(Run::step_count);
    assert!(steps > 0 && after == steps, "not a second Undo");
    shell.type_text("4");
    assert_eq!(amount(&mut shell), "4");
    shell.press("backspace");
    shell.click_through(&[
        "Fight menu",
        "End fight…",
        "id:run-end-confirm",
        "Fight menu",
        "View encounters",
    ]);
    shell.click_starting("History ");
    let row = unique_name(|name| name.starts_with("id:history-open:"));
    shell.click(&row.expect("the ended fight"));
    continue_waits_for_one_file(&mut shell);
    shell.click("Continue fight");
    assert_eq!(phase(&mut shell), Phase::Running);
    let words = "The envoys  agreed to a truce";
    shell.click_through(&["Fight menu", "End fight…"]);
    shell.type_text(words);
    shell.press("escape");
    shell.update_and_notify(crate::gui::SplatRoot::checkpoint);
    assert!(shell.read_run(|run| !run.ending() && run.outcome.as_str() == words));
    // Here Undo of the ending remains available even when Redo of Continue must wait.
    shell.click("Undo: continue fight");
    wait_for_fight_save(&mut shell);
    shell.expect_unclipped("Undo: end fight");
    let ended = fs::read(&path).unwrap();
    let recorded = state(&mut shell);
    let review = |shell: &mut Shell| {
        shell.expect_contains("Outcome: Fled");
        assert!(shell.read_run(|run| run.drafts().iter().any(|(label, _)| label == "outcome")));
        shell.click("id:rail-saved-drafts-trigger");
        let prefix = format!("Review outcome · {RUN}");
        assert!(
            names().iter().any(|name| name.starts_with(&prefix)),
            "the new outcome must be available beside the saved ending"
        );
        shell.click_starting(&prefix);
        shell.expect_unclipped("Copy draft");
        shell.click("Copy draft");
        assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    };
    review(&mut shell);
    shell.capture_step("run-continue__05-review-outcome");
    shell.click("id:close-draft-review");
    assert_eq!(fs::read(&path).unwrap(), ended);
    outside::write(&copy, &ended).unwrap();
    shell.click("Redo: continue fight");
    wait_for_fight_save(&mut shell);
    assert!(
        shell.read_run(Run::ended),
        "only Undo of the ending can go on"
    );
    shell.expect_words("Keep one file for this fight.");
    expect_copy_advice(&mut shell, &path);
    shell.expect_unclipped("Undo: end fight");
    shell.capture_step("run-continue__04-redo-beside-undo");
    splat_campaign::file_batch::remove_read(&copy, &ended).unwrap();
    shell.press("ctrl-shift-z");
    assert_eq!(phase(&mut shell), Phase::Running);
    assert!(shell.read_run(|run| run.outcome.as_str() == words));
    shell.click_through(&["Fight menu", "Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    assert_ne!(shell.page(), Page::Run);

    // Quit with the continued fight open. Sync then puts its earlier ending back.
    open_saved(&mut shell, RUN);
    wait_for_fight_save(&mut shell);
    assert!(shell.read_run(|run| run.outcome.as_str() == words && !run.ended()));
    let size = shell.size();
    assert!(shell.close_window());
    assert_ne!(fs::read(&path).unwrap(), ended);
    outside::write(&path, &ended).unwrap();
    let mut shell = shell.restart_after_close("run-continue", size);
    shell.show_page(Page::Run);
    assert_eq!(run_path(&mut shell), path);
    assert_eq!(state(&mut shell), recorded);
    review(&mut shell);
    shell.click("Discard draft");
    shell.click_starting("Undo discard of outcome");
    assert_eq!(state(&mut shell), recorded);
    shell.click("Close fight");
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    let closed = fs::read(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&closed).unwrap();
    assert_eq!(saved["state"], recorded);
    shell.click("id:rail-saved-drafts-trigger");
    shell.click_starting("Review outcome “The envoys");
    shell.click("Copy draft");
    assert_eq!(shell.clipboard_text().as_deref(), Some(words));
    assert_eq!(
        fs::read(path).unwrap(),
        closed,
        "review left the Log intact"
    );
}

#[test]
fn the_strip_runs_the_fight_from_other_pages() {
    let mut shell = Shell::new("run-long-names", Seed::Campaign);
    let rail = shell.expect_unclipped("id:nav-Encounters");
    open_saved(&mut shell, RUN);
    let current = turn(&mut shell).unwrap();
    let at = shell.read_run(|run| run.state().order[(run.state().cursor + 1) % run.rows().len()]);
    let total = row(&mut shell, &current).initiative.unwrap();
    for words in ["Bless 10 rounds".into(), format!("Lair action at {total}")] {
        play(&mut shell, Command::Condition(at, words));
    }
    let bearer = shell.read_run(|run| run.rows()[at].name.clone());
    let both = format!("Bless 10 · Lair action at {total}");
    shell.show_page(Page::Library);
    crate::gui::pages::library::tests::loaded(&mut shell);
    assert_eq!(shell.expect_unclipped("id:nav-Encounters"), rail);
    shell.expect_no_target("id:run-strip-undo", "it takes back only a Next turn");
    shell.press("ctrl-z");
    shell.expect_contains(". Press again to undo.");
    assert_eq!(states(&mut shell, &bearer), both);
    let next = shell.expect_unclipped("id:run-strip-next-turn");
    shell.click("id:run-strip-next-turn");
    assert_ne!(turn(&mut shell).unwrap(), current);
    assert_eq!(shell.expect_unclipped("id:run-strip-next-turn"), next);
    let reminder = shell.read_run(|run| run.turn_reminders().unwrap().full);
    assert!(reminder.contains(&format!(": Lair action at {total} · ")));
    shell.expect_unclipped(&reminder);
    shell.capture("run-long-names__03-reminder-on-strip__1200x800");
    shell.show_page(Page::Run);
    assert_eq!(shell.read_run(|run| run.page.panel), Panel::Reference);
    shell.expect_unclipped(&reminder);
    shell.capture("run-long-names__04-reminder-in-the-fight__1200x800");
    shell.show_page(Page::Library);
    shell.press("ctrl-z");
    assert_eq!(
        turn(&mut shell).unwrap(),
        current,
        "the strip can undo a turn"
    );
    shell.press("ctrl-shift-z ctrl-shift-z");
    let day = shell.add_day_to_undo();
    shell.click("id:run-strip-undo");
    assert_eq!(turn(&mut shell).unwrap(), current);
    shell.press("ctrl-z");
    shell.expect_contains("Timeline · ");
    assert_eq!(turn(&mut shell).unwrap(), current);
    assert!(shell.read_app(|app| app.timeline.position(&day).is_some()));
    shell.press("ctrl-z");
    assert!(shell.read_app(|app| app.timeline.position(&day).is_none()));
    shell.press("ctrl-shift-z");
    shell.expect_contains("Timeline · Added “Day 1”. Press again to redo.");
    assert!(shell.read_app(|app| app.timeline.position(&day).is_none()));
    shell.press("ctrl-shift-z");
    assert!(shell.read_app(|app| app.timeline.position(&day).is_some()));
    assert_eq!(turn(&mut shell).unwrap(), current);
    shell.press("ctrl-shift-z");
    shell.expect_contains("next turn");
    assert_eq!(turn(&mut shell).unwrap(), current);
    shell.press("ctrl-shift-z");
    assert_ne!(turn(&mut shell).unwrap(), current);
    shell.click("id:run-strip-undo");
    assert_eq!(states(&mut shell, &bearer), both);
    connected(&mut shell);
    on_run(&mut shell, |run| {
        run.simulate_sync_state(SABLE, SyncState::Error)
    });
    shell.click("id:run-strip-conflict");
    assert_eq!(
        (shell.page(), panel(&mut shell)),
        (Page::Run, Panel::Record)
    );
    assert_eq!(selected(&mut shell), SABLE);
    // A fight goes back to the page it was opened from, also after a crash.
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.show_page(Page::Sessions);
    shell.click("Encounters");
    shell.click_starting("id:resume:");
    shell.show_page(Page::Timeline);
    let mut shell = shell.restart("run-long-names", Exit::Crash);
    shell.click_through(&["Fight menu", "View encounters", "id:run-strip-back"]);
    assert_eq!(turn(&mut shell).unwrap(), current);
}

/// The resumed fight has the id, the count of steps and the count of lines of the one before.
#[test]
fn the_log_of_a_resumed_fight_has_its_own_lines() {
    let mut shell = Shell::new("run-log-resumed", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let shows = |shell: &mut Shell, name: &str| {
        let line = format!("Add {name} on {HERO}.");
        assert_eq!(last_log(shell), line);
        shell.click("Log");
        shell.expect_unclipped("Copy log");
        shell.expect_words(&line);
    };
    give(&mut shell, HERO, "Deafened");
    shows(&mut shell, "Deafened");
    shell.click("Close Log");
    shell.click("id:run-undo");
    shell.click_through(&["Fight menu", "Pause fight"]);
    assert!(!shell.read_app(|app| app.encounters.has_run()));
    open_saved(&mut shell, RUN);
    give(&mut shell, HERO, "Blinded");
    shows(&mut shell, "Blinded");
    let old = format!("Add Deafened on {HERO}.");
    assert!(!shell.visible_words().any(|words| words == old));
}

#[test]
fn choose_the_session_file_for_rewards_and_undo_from_world() {
    let mut shell = Shell::sized("run-reward-folders", Seed::Loot, 960., 1080.);
    sessions::new_session_on_page(&mut shell, "Harbor");
    let first = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    let south = sessions::south_session(&mut shell);
    let name = crate::sessions::path_name(&first.path);
    let root = format!("Session 1: Harbor ({name})");
    let target = format!("Session 1: Harbor (South/{name})");
    let read = || [&first.path, &south.path].map(|path| fs::read(path).unwrap());
    let before = read();
    open_saved(&mut shell, crate::fixtures::RUN_VAULT);
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    shell.update_app(|app| {
        let id = app.encounters.run().unwrap().id();
        let event = app.timeline.of_run(id).next().unwrap().1.id.clone();
        app.timeline.edit_event(&event, |event| {
            event.move_run_to(first.id);
            event.record_play(Some(south.id), 10);
        });
        app.timeline.save();
    });
    shell.click("Session for rewards");
    shell.expect_unclipped(Query::menu(&root));
    shell.expect_unclipped(Query::menu(&target));
    shell.capture_step("run-reward-folders__choose");
    shell.click(Query::menu(&target));
    let value = shell.expect_unclipped("Session for rewards value");
    assert_eq!(shell.drawn_in(value), target);
    shell.capture_step("run-reward-folders__chosen");
    shell.click("Add rewards");
    let added = read();
    assert_eq!(added[0], before[0]);
    assert_ne!(added[1], before[1]);
    let words = shell.read_app(|app| {
        app.sessions
            .acts
            .newest_first()
            .next()
            .unwrap()
            .words
            .clone()
    });
    assert!(
        words.contains("2 loot lines were marked as not rolled."),
        "{words}"
    );
    shell.click("World");
    shell.press("ctrl-z");
    shell.expect_contains(&format!("{target} · Rewards for"));
    assert_eq!(read(), added, "the first press only names the change");
    shell.press("ctrl-z");
    assert_eq!(read(), before);

    shell.show_page(Page::Run);
    shell.settle();
    shell.expect_words("2 loot lines ready");
    shell.click("Add rewards");
    assert_eq!(read(), added);
    let broken = "---\nsession_id: [\n---\n";
    outside::write(&south.path, broken).unwrap();
    shell.refresh_sessions();
    shell.settle();
    shell.expect_unclipped("Session for rewards");
    shell.click("Session for rewards");
    shell.click(Query::menu(&root));
    let warning = format!("Splat cannot check for rewards in {target}.");
    shell.expect_words(&warning);
    shell.expect_unclipped("Add rewards");
    let check_warning = |shell: &mut Shell| {
        let at = shell.expect_text(Query::from(&warning));
        assert_eq!(shell.drawn_in(at), warning);
        at.size.height
    };
    let mut view = |width, height| {
        shell.resize(width, height);
        if height == 640. {
            shell.click("Show loot and rewards");
        }
        shell.expect_unclipped("Add rewards");
        shell.capture_step("run-reward-folders__unchecked");
        let room = shell.read(|root| root.pages.run.final_scroll.bounds().size);
        (check_warning(&mut shell), room.height)
    };
    let narrow = view(960., 1080.);
    let compact = view(1200., 800.);
    let desktop = view(1920., 1080.);
    let tall = view(1920., 2160.);
    let full = view(3840., 2160.);
    let minimum = view(960., 640.);
    let line = px(crate::gui::theme::Type::Small.line());
    assert_eq!(narrow.0, line * 2., "the full session path wraps");
    assert_eq!(minimum.0, narrow.0);
    assert_eq!([compact.0, desktop.0, tall.0, full.0], [line; 4]);
    assert!(minimum.1 < narrow.1 && desktop.1 < tall.1);
    shell.resize(960., 1080.);
    outside::write(&south.path, &added[1]).unwrap();
    shell.refresh_sessions();
    shell.settle();
    assert!(!shell.shows_text(&warning));
    shell.expect_no_target("Add rewards", "the South file already has these rewards");
    shell.expect_unclipped("Add another copy");
    let link = format!("Rewards already in {target}");
    shell.expect_unclipped(&link);
    shell.capture_step("run-reward-folders__already-recorded");
    shell.click(&link);
    assert_eq!(shell.selected_session(), Some(south.id));
    assert_eq!(read(), added);

    // History finds the award in the note, even after the choice and Undo have expired.
    let mut shell = shell.restart("run-reward-folders", Exit::Crash);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.click_starting("History ");
    shell.click_starting("id:history-open:");
    shell.scroll_into_view("Session for rewards");
    let value = shell.expect_unclipped("Session for rewards value");
    assert_eq!(shell.drawn_in(value), target);
    shell.choose_menu("Session for rewards", &root);
    shell.scroll_into_view(&link);
    shell.expect_no_target("Add rewards", "History also knows about the other note");
    shell.expect_unclipped("Add another copy");
    shell.expect_unclipped(&link);
    shell.capture_step("run-reward-folders__history");
    // Close the awarded note so History can only check its file.
    shell.update_and_notify(|root| root.app.sessions.select(Some(first.id)));
    outside::write(&south.path, broken).unwrap();
    shell.refresh_sessions();
    shell.settle();
    shell.scroll_into_view("Add rewards");
    shell.expect_words(&warning);
    shell.expect_no_target(&link, "History cannot confirm the award");
    shell.capture_step("run-reward-folders__history-unchecked");
    check_warning(&mut shell);
    outside::write(&south.path, &added[1]).unwrap();
    shell.refresh_sessions();
    shell.settle();
    shell.scroll_into_view(&link);
    shell.expect_unclipped(&link);
    assert_eq!(read(), added);
}

#[test]
fn loot_and_xp_go_to_the_session_note_and_back() {
    let mut shell = Shell::new("run-loot", Seed::Loot);
    sessions::new_session_on_page(&mut shell, "Below the lake");
    let note = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    let read = || fs::read_to_string(&note.path).unwrap();
    let before = read();
    open_saved(&mut shell, crate::fixtures::RUN_VAULT);
    on_run(&mut shell, |run| {
        run.setup_details.push_str("\n- Roll missing\n")
    });
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    shell.capture("run-loot__02-ended-with-loot__1200x800");
    shell.expect_words("2 lines ready, 3 rolls · 1 line needs a table");
    shell.click("Roll all");
    shell.expect_no_target("Roll all", "only the missing table is left");
    let loot = |shell: &mut Shell| shell.read_run(|run| run.state().loot.clone());
    let rolled = loot(&mut shell);
    assert_eq!(rolled.values().map(Vec::len).sum::<usize>(), 3);
    shell.capture("run-loot__03-loot-rolled__1200x800");
    shell.click("Veilglass Lantern");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Veilglass Lantern")
    );
    shell.click("Add rewards");
    let written = read();
    assert!(written.contains("120 gp") && written.contains("XP "));
    shell.expect_no_target("Add rewards", "already recorded");
    shell.expect_flush("id:run-rewards-copy", "Copy rewards");
    shell.capture("run-loot__05-rewards-written__1200x800");
    shell.press("ctrl-z");
    assert!(
        loot(&mut shell) == rolled && read() == before,
        "rewards went last"
    );
    shell.click("Add rewards");
    // Loot and the note have their own Undo.
    shell.click("Undo: 3 loot rolls");
    assert!(loot(&mut shell).is_empty() && read() == written);
    shell.expect_words("The session note differs from the fight.");
    shell.press("ctrl-shift-z");
    assert!(loot(&mut shell) == rolled && read() == written);
    shell.click("Undo: 3 loot rolls");
    shell.click("Roll all");
    let again = loot(&mut shell);
    assert!(!again.is_empty());
    shell.press("ctrl-z");
    assert!(loot(&mut shell).is_empty() && read() == written);
    shell.press("ctrl-z");
    assert!(loot(&mut shell).is_empty() && read() == before);
    let redo = shell.read_run(|run| run.redo_label().unwrap());
    shell.click(&redo);
    assert_eq!(loot(&mut shell), again);
    assert_eq!(read(), before);
    // Each of the two takes the place of the other. A double click does the act one time.
    let at = shell.expect_unclipped("Add rewards").center();
    shell.click_at_count(at, 1);
    let added = read();
    assert!(added != before && shell.expect_unclipped("Undo add rewards").contains(&at));
    shell.click_at_count(at, 2);
    assert_eq!(read(), added, "a double click on Add rewards");
    shell.click_at_count(at, 1);
    assert!(read() == before && shell.expect_unclipped("Add rewards").contains(&at));
    shell.click_at_count(at, 2);
    assert_eq!(read(), before, "a double click on Undo add rewards");
    shell.click_through(&["Include XP", "Add rewards"]);
    let written = read();
    assert!(written.contains("120 gp") && !written.contains("XP "));
    shell.expect_words("Recorded · No XP");
    // History knows the block after a crash; its Undo ended with the app.
    let mut shell = shell.restart("run-loot", Exit::Crash);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.click("id:encounters-sections-History");
    shell.click_starting("id:history-open:");
    shell.scroll_into_view("Copy rewards");
    shell.click("Copy rewards");
    let copied = shell.clipboard_text().unwrap();
    assert!(copied.contains("Vault key") && copied.contains("missing (not rolled)"));
    shell.expect_no_target("Add rewards", "the block is recognised");
    shell.expect_no_target("Undo add rewards", "Undo ends with the app");
    assert_eq!(read(), written);

    // A fight of two sessions asks which one; a standing creature keeps its loot.
    let mut shell = Shell::sized("run-rewards", Seed::Loot, 960., 1080.);
    sessions::new_session_on_page(&mut shell, "First hall");
    let first = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    sessions::new_session(&mut shell, "Second hall");
    let second = shell.selected_session();
    open_saved(&mut shell, crate::fixtures::RUN_VAULT);
    enter(&mut shell, "Vault Guard", "+1");
    shell.click_through(&["Fight menu", "End fight…", "id:run-end-confirm"]);
    shell.update_app(|app| {
        let id = app.encounters.run().unwrap().id();
        let event = app.timeline.of_run(id).next().unwrap().1.id.clone();
        app.timeline.edit_event(&event, |event| {
            event.move_run_to(first.id);
            event.record_play(second, 10);
        });
    });
    shell.expect_no_target("Add rewards", "choose a session first");
    shell.click("Session for rewards");
    shell.click(&first.label());
    shell.expect_unclipped("Add rewards");
    shell.click("Roll 2 × gems for Sunken Vault");
    let vault = loot(&mut shell);
    assert_eq!(vault.len(), 1);
    shell.expect_unclipped("Undo: 2 loot rolls on gems for Sunken Vault");
    shell.click_through(&["1 creature still carries loot", "Roll gems for Vault Guard"]);
    shell.expect_words("Included in rewards");
    let both = loot(&mut shell);
    assert_eq!(both.len(), 2);
    let guard = "Undo: loot roll on gems for Vault Guard";
    shell.expect_unclipped(guard);
    shell.show_page(Page::Party);
    shell.press("ctrl-z");
    shell.expect_contains("Run · loot roll on gems for Vault Guard. Press again to undo.");
    assert_eq!(loot(&mut shell), both);
    shell.press("ctrl-z");
    assert_eq!(loot(&mut shell), vault);
    shell.press("ctrl-shift-z");
    shell.expect_contains("Run · loot roll on gems for Vault Guard. Press again to redo.");
    assert_eq!(loot(&mut shell), vault);
    shell.press("ctrl-shift-z");
    assert_eq!(loot(&mut shell), both);
    shell.show_page(Page::Run);
    shell.settle();
    shell.expect_words("Included in rewards");
    let participant = row(&mut shell, "Vault Guard");
    let place = crate::encounter_run::loot::place(&participant.key, 1);
    let rolled = both.get(&place).unwrap().first().unwrap();
    shell.expect_words(&rolled.text);
    shell.expect_unclipped("1 creature still carries loot");
    assert!(!shell.shows_text("Vault key"));
    shell.capture("run-loot__08-standing__960x1080");
    shell.click("Copy loot");
    assert!(shell.has_target("Copied"));
    assert!(
        shell
            .clipboard_text()
            .unwrap()
            .contains("**Vault Guard**\n- ")
    );
    continue_waits_for_one_file(&mut shell);
    // `Next turn` comes under the pointer. A double click ends no turn.
    shell.resize(1920., 1080.);
    let go_on = shell.expect_unclipped("Continue fight");
    let at = gpui::point(go_on.right() - px(16.0), go_on.center().y);
    shell.click_at_count(at, 1);
    assert!(shell.expect_unclipped("Next turn").contains(&at));
    let steps = shell.read_run(Run::step_count);
    shell.click_at_count(at, 2);
    let after = shell.read_run(Run::step_count);
    assert_eq!(after, steps, "a double click on Continue fight");

    // A copy can arrive between Undo and Redo, even after the first press away from Run.
    wait_for_fight_save(&mut shell);
    let path = run_path(&mut shell);
    let copy = path.with_file_name("Twin.json");
    let playing = fs::read(&path).unwrap();
    for via in ["button", "key", "hidden"] {
        shell.click("Undo: continue fight");
        wait_for_fight_save(&mut shell);
        let ended = fs::read(&path).unwrap();
        let timeline = fight_timeline(&mut shell);
        let redo = shell.expect_unclipped("Redo: continue fight").center();
        let step = shell.read_run(|run| run.next_action(true).unwrap().id);
        if via == "hidden" {
            shell.show_page(Page::Party);
            shell.press("ctrl-shift-z");
            shell.expect_contains("Run · continue fight. Press again to redo.");
        }
        outside::write(&copy, &ended).unwrap();
        if via == "button" {
            shell.click_at(redo);
        } else {
            shell.press("ctrl-shift-z");
        }
        wait_for_fight_save(&mut shell);
        assert!(
            shell.read_run(Run::ended),
            "Redo by {via} must wait for one file"
        );
        assert_eq!(fs::read(&path).unwrap(), ended, "{via}");
        assert_eq!(fs::read(&copy).unwrap(), ended, "{via}");
        assert_eq!(fight_timeline(&mut shell), timeline, "{via}");
        assert_eq!(
            shell.read_run(|run| run.next_action(true).map(|action| action.id)),
            Some(step)
        );
        shell.expect_contains("Keep one file for this fight.");
        if via == "hidden" {
            assert_eq!(
                shell.read(|root| root.undo.notice.clone()).as_deref(),
                Some("Keep one file for this fight.")
            );
            shell.capture_step("run-loot__11-redo-away-from-run");
            shell.show_page(Page::Run);
        } else if via == "button" {
            shell.capture_step("run-loot__10-redo-two-saves");
        }
        // Removing the other file is enough. The retry checks the folder again.
        splat_campaign::file_batch::remove_read(&copy, &ended).unwrap();
        shell.press("ctrl-shift-z");
        wait_for_fight_save(&mut shell);
        assert_eq!(phase(&mut shell), Phase::Running);
        assert_eq!(fs::read(&path).unwrap(), playing);
        assert_eq!(
            shell.read_run(|run| run.next_action(false).unwrap().id),
            step
        );
    }

    // Sync records a later rest just before Redo. The Timeline poll has not seen it yet.
    shell.click("Undo: continue fight");
    wait_for_fight_save(&mut shell);
    let ended = fs::read(&path).unwrap();
    let book = shell.read_app(|app| app.timeline.path().unwrap().to_owned());
    let (open, mut events, original) = fight_timeline(&mut shell);
    let mut rest =
        crate::timeline::Event::new("rest".into(), crate::timeline::Kind::LongRest, second);
    rest.played_order = crate::timeline::next_order(&events);
    events.push(rest);
    let later = crate::timeline::formats::render(&events, &Default::default());
    outside::write(&book, &later).unwrap();
    shell.press("ctrl-shift-z");
    wait_for_fight_save(&mut shell);
    assert!(shell.read_run(Run::ended), "Redo must check the Timeline");
    assert_eq!(fs::read(&path).unwrap(), ended);
    assert_eq!(
        fight_timeline(&mut shell),
        (open, events, later.into_bytes())
    );
    shell.expect_contains("a later fight or rest was played");
    // The key leaves the keyboard on Undo. Neither hint may hide the reason below it.
    let undo = shell.bounds("id:run-undo").unwrap();
    assert!(
        shell
            .unique_text(|words, at| words == guard && !at.intersects(&undo))
            .is_some_and(|(_, hint)| hint.bottom() <= undo.top())
    );
    shell.capture_step("run-loot__12-redo-after-rest");
    shell.press("tab");
    let redo = shell.bounds("id:run-redo").unwrap();
    assert!(
        shell
            .text_bounds(|words| words == "Redo: continue fight")
            .is_some_and(|hint| hint.bottom() <= redo.top())
    );
    shell.capture_step("run-loot__13-redo-hint");
    // In a narrow header the outcome has a row of its own.
    for (width, height) in [(960., 640.), (1920., 1080.)] {
        shell.resize(width, height);
        for (id, words, capture) in [
            ("id:run-undo", guard, "run-loot__14-undo-hover"),
            (
                "id:run-redo",
                "Redo: continue fight",
                "run-loot__15-redo-hover",
            ),
        ] {
            let button = shell.expect_unclipped(id);
            shell.hint_at(button.center(), words);
            shell.expect_contains("a later fight or rest was played");
            shell.capture_step(capture);
            assert!(
                shell
                    .unique_text(|text, at| text == words && !at.intersects(&button))
                    .is_some_and(|(_, hint)| hint.top() >= px(0.) && hint.bottom() <= button.top()),
                "{words} on hover must stay above the button at {width} × {height}"
            );
        }
    }
    outside::write(&book, original).unwrap();
    shell.click("id:run-redo");
    wait_for_fight_save(&mut shell);
    assert_eq!(phase(&mut shell), Phase::Running);
    assert_eq!(fs::read(path).unwrap(), playing);
}

#[test]
fn closing_with_two_sheet_conflicts_names_both_review_links() {
    let views = crate::gui::harness::layout(
        "run-close-sheet-conflicts",
        Seed::Campaign,
        |shell| {
            connected(shell);
            open_saved(shell, RUN);
            on_run(shell, |run| {
                run.simulate_sync_conflict(HERO);
                run.simulate_sync_conflict(PLAYER);
            });
            shell.screen_reader();
            assert!(!shell.close_window());
        },
        |shell| {
            let advice = "Choose which values to keep, or close and choose next time.";
            assert_eq!(
                shell.visible_words().filter(|line| line == advice).count(),
                1
            );
            let links = [HERO, PLAYER].map(|name| {
                let line = format!("{name} has values that differ from the sheet.");
                shell.expect_words(&line);
                shell.expect_no_target(&line, "the explanation is plain text");
                let review = format!("Review {name}");
                shell.accessible("Link", &review);
                shell.expect_unclipped(&review)
            });
            assert!(!links[0].intersects(&links[1]));
            whole(shell, &["Close now", "id:close-stay"]);
            let roster = shell.read(|root| root.pages.run.roster_scroll.bounds().size);
            (roster, links[0].size)
        },
    );
    // The prompt fits at minimum size. More space goes to the fight behind it.
    expect_roster_growth(views.map(|view| view.0));
    assert_eq!(views.minimum.1, views.compact.1);
    assert_eq!(views.compact.1, views.desktop.1);
    assert_eq!(views.desktop.1, views.full_4k.1);
}

#[test]
fn a_sync_conflict_waits_for_the_dm() {
    let mut shell = Shell::new("run-sync-conflict", Seed::Campaign);
    connected(&mut shell);
    open_saved(&mut shell, RUN);
    // A cast is under way: the review puts it aside, deals nothing and offers it again.
    shell.click(CASTER);
    shell.click_starting("Ember Burst");
    shell.click(WOLF);
    let roll = shell.expect_unclipped("Roll damage").center();
    shell.click_at_count(roll, 1);
    let lines = shell.read_run(Run::log_len);
    shell.click_at_count(roll, 2);
    let after = shell.read_run(Run::log_len);
    assert_eq!(after, lines, "a double click on Roll damage");
    on_run(&mut shell, |run| run.simulate_sync_conflict(HERO));
    shell.capture("run-sync-conflict__02-conflict-with-nothing-expanded__1200x800");
    let left = hp(&mut shell, WOLF);
    shell.show_page(Page::Library);
    shell.click("id:run-strip-conflict");
    assert!(shell.read_run(|run| run.armed().is_none() && run.amount().is_empty()));
    assert_eq!(
        (hp(&mut shell, WOLF), selected(&mut shell)),
        (left, HERO.into())
    );
    shell.expect_unclipped("Resume Ember Burst");
    shell.capture("run-sync-conflict__05-conflict-panel__1200x800");
    assert!(!shell.close_window());
    shell.expect_contains("Choose which values to keep, or close and choose next time.");
    shell.capture("run-sync-conflict__03-close-with-pending-sync__1200x800");
    whole(&mut shell, &["Close now", "id:close-stay"]);
    shell.expect_unclipped(&format!("Review {HERO}"));
    shell.click("id:close-stay");
    // Each link returns from another page to the participant that it names.
    on_run(&mut shell, |run| run.simulate_sync_conflict(PLAYER));
    for name in [PLAYER, HERO] {
        shell.show_page(Page::Library);
        assert!(!shell.close_window());
        shell.expect_words(&format!("{name} has values that differ from the sheet."));
        shell.click(&format!("Review {name}"));
        assert_eq!(shell.page(), Page::Run);
        assert_eq!(selected(&mut shell), name);
    }
    on_run(&mut shell, |run| {
        run.simulate_sync_state(PLAYER, SyncState::Off)
    });
    let sync_of = |shell: &mut Shell, name: &str| {
        shell.read_run(|run| {
            run.syncs()
                .get(&index_in(run, name))
                .map(|sync| sync.state())
        })
    };
    assert_eq!(sync_of(&mut shell, HERO), Some(SyncState::Conflict));
    let choice = conflict_choice(&mut shell, HERO, "hp", true);
    shell.click(&choice);
    assert_ne!(sync_of(&mut shell, HERO), Some(SyncState::Conflict));
    shell.click("Resume Ember Burst");
    assert!(shell.read_run(|run| run.armed().is_some() && !run.amount().is_empty()));

    // A changed sheet says what changed and what Undo lost; the next turn ends the notice.
    on_run(&mut shell, |run| run.simulate_connection = true);
    shell.click_through(&["Fight menu", "Start combat sync"]);
    let before = hp(&mut shell, HERO);
    let place = shell.bounds(HERO);
    on_run(&mut shell, |run| run.simulate_read(HERO, 3));
    let notice = format!("{HERO}’s sheet changed: HP {before} → {}.", before - 3);
    shell.expect_contains(&notice);
    shell.expect_contains("Undo no longer takes back");
    assert_eq!(shell.bounds(HERO), place, "a notice moves no row");
    shell.click("Next turn");
    assert!(!shell.has_text(|text| text.contains(&notice)));

    // A spell slot is only here: a close, a stop and a new start keep it until the DM chooses.
    let sheet = serde_json::json!({
        "id": 11, "canEdit": true, "removedHitPoints": 0, "temporaryHitPoints": 0,
        "spellSlots": [{"level": 1, "used": 1}]
    });
    select(&mut shell, HERO);
    let slots = |shell: &mut Shell, local: bool| {
        on_run(shell, |run| {
            let max = run.rows()[run.page.selected].max_hp.unwrap();
            let sync = run.sync_editor(run.page.selected).unwrap();
            sync.simulate_sheet(11, max, &sheet);
            if local {
                let mut slots = sync.values()["slots"].clone();
                slots["level1"] = 2.into();
                sync.set_group("slots", slots);
                sync.stop();
                sync.start();
                sync.simulate_sheet(11, max, &sheet);
            }
        });
    };
    slots(&mut shell, true);
    assert_eq!(sync_of(&mut shell, HERO), Some(SyncState::Conflict));
    let loss = format!("Closing loses unconfirmed changes for {HERO} (Spell slots).");
    assert!(!shell.close_window());
    shell.expect_words(&loss);
    shell.expect_no_target("Close now", "the slot is not saved");
    shell.click_through(&[
        "id:close-editor-0",
        "Fight menu",
        "Stop sync",
        "id:confirm-stop-sync",
    ]);
    assert_eq!(sync_of(&mut shell, HERO), Some(SyncState::NotSent));
    shell.click_through(&["Fight menu", "Pause fight"]);
    shell.expect_words(&loss);
    shell.click_through(&["Back to fight", "Fight menu", "Start combat sync"]);
    slots(&mut shell, false);
    let choice = conflict_choice(&mut shell, HERO, "slots", true);
    shell.click_through(&[&format!("Review conflict for {HERO}"), &choice]);
    assert_eq!(shell.read_run(Run::sync_loss), None);
}

#[test]
fn a_linked_player_plays_from_the_sheet() {
    let mut shell = Shell::sized("run-sync-states", Seed::Campaign, 1200.0, 1600.0);
    connected(&mut shell);
    open_saved(&mut shell, RUN);
    shell.wait_until("the party's sheets", |root| {
        !root.app.party.reader.sheets.is_empty()
    });
    // In a narrow window the facts under the tabs wrap, and no line of them starts with a dot.
    shell.click(PLAYER);
    shell.resize(960.0, 640.0);
    let texts = shell.texts();
    let fact = |start: &str| {
        let mut texts = texts.iter();
        let found = texts.find(|(words, _)| words.contains(start));
        found.unwrap_or_else(|| panic!("no {start:?} among {texts:?}"))
    };
    let (own, wrapped) = fact("HP from this fight");
    assert!(!own.trim_start().starts_with('·'), "{own:?} at {wrapped:?}");
    let above = fact("Last read").1;
    assert!(above.bottom() <= wrapped.top(), "{above:?} {wrapped:?}");
    let off = "Combat sync off";
    let roster = shell.read(|root| root.pages.run.roster_scroll.bounds());
    let states = || texts.iter().filter(|(word, _)| word == off);
    assert!(
        states().any(|(_, at)| at.right() <= roster.right()),
        "roster sync state"
    );
    assert!(
        states().any(|(_, at)| at.left() > roster.right()),
        "sheet sync state"
    );
    shell.capture("run-sync-states__07-facts-of-the-sheet__960x640");
    let selected = shell.read_run(|run| run.page.selected);
    shell.update_app(|app| {
        let mut record = app.party.sheet("9100002").unwrap().clone();
        record.source.fetched_at += 2 * 3600;
        record.source.raw_fetched_at += 2 * 3600;
        app.party.take_read(record);
    });
    shell.settle();
    shell.expect_words("Last read 1 h ago");
    assert_eq!(shell.read_run(|run| run.page.selected), selected);
    shell.resize(1200.0, 1600.0);
    on_run(&mut shell, |run| run.simulate_connection = true);
    shell.click_through(&["Fight menu", "Start combat sync"]);
    on_run(&mut shell, |run| {
        run.simulate_sync_state(PLAYER, SyncState::Matching)
    });
    assert!(!shell.shows_text(off), "sync started");
    shell.expect_words("Matched at last read");
    shell.click_through(&[PLAYER, "Edit"]);
    let before = hp(&mut shell, PLAYER);
    let at = shell.expect_unclipped("Decrease Current HP");
    let finish = on_run(&mut shell, |run| {
        run.sync_editor(run.page.selected).unwrap().hold_read()
    });
    shell.expect_words("Reading…");
    assert_eq!(shell.expect_unclipped("Decrease Current HP"), at);
    on_run(&mut shell, |run| {
        finish(run.sync_editor(run.page.selected).unwrap());
    });
    shell.click("Decrease Current HP");
    assert_eq!(hp(&mut shell, PLAYER), before - 1);
    let row = index(&mut shell, PLAYER);
    let removed = row_max(&mut shell) - before + 1;
    shell.read_run(|run| {
        assert_eq!(
            run.syncs()[&row].values()["hp"]["removedHitPoints"],
            removed
        );
    });
    shell.capture("run-sync-states__05-correct-sync-editor__1200x1600");
    shell.screen_reader();
    shell.click_through(&["Sheet conditions", "Exhaustion"]);
    shell.expect_accessible_toggle("CheckBox", "Exhaustion 1", "True");
    shell.click("Exhaustion 1");

    // The death saves are the fight's. At 0 HP they show once, in the head, and move no tab.
    shell.click("Close Edit");
    on_run(&mut shell, |run| {
        let sheet = std::sync::Arc::make_mut(run.sheet.as_mut().unwrap());
        sheet.initial.death_saves = splat::character::DeathSaves {
            successes: 2,
            failures: 2,
        };
    });
    let saves = |shell: &mut Shell| {
        let words = shell.visible_words();
        let words = words.map(|words| words.replace('\u{a0}', " "));
        Vec::from_iter(words.filter(|words| words.starts_with("Death saves")))
    };
    assert_eq!(saves(&mut shell), [""; 0], "the fight has none marked");
    play(&mut shell, Command::DeathSaves(row, 1, 2));
    let tab = shell.expect_unclipped("id:run-sheet-pages-Actions");
    let marked = "Death saves: Successes 1 · Failures 2";
    assert_eq!(saves(&mut shell), [marked]);
    let max = Some(row_max(&mut shell));
    play(&mut shell, Command::Health(row, Some(0), max));
    assert_eq!(saves(&mut shell), [""; 0]);
    shell.expect_unclipped("Saved 1 of 3");
    shell.expect_unclipped("Roll a death save");
    assert_eq!(shell.expect_unclipped("id:run-sheet-pages-Actions"), tab);
    play(&mut shell, Command::Health(row, Some(before - 1), max));
    assert_eq!(saves(&mut shell), [""; 0], "HP above 0 ends them");

    // The sheet rolls into the run's Log, by mouse and by key.
    let check = shell.read_run(|run| run.sheet.as_ref().unwrap().stat("strength_modifier"));
    let lines = shell.read_run(Run::log_len);
    shell.click(&format!(
        "Strength {}",
        crate::design::signed(check.unwrap())
    ));
    shell.press("tab tab space");
    assert_eq!(shell.read_run(Run::log_len), lines + 2);
    let line = last_log(&mut shell);
    assert!(
        line.contains(PLAYER) && line.contains("Dexterity"),
        "{line}"
    );
    on_run(&mut shell, |run| {
        let sheet = run.sheet.as_mut().unwrap();
        crate::gui::pages::party::tests::add_cantrip(std::sync::Arc::make_mut(sheet));
    });
    shell.click("id:run-sheet-pages-Spells");
    shell.expect_words("Spell text leaves out higher levels and this character’s own bonuses.");
    crate::gui::pages::party::tests::read_cantrip(&mut shell);
    shell.click("Fire Bolt");
    shell.expect_words("Hurl a mote of fire at a creature or object.");
    shell.expect_words("A cloud of ash rises.");
    // Undo keeps what it takes back, and never shows a part of a number.
    shell.expect_unclipped("id:run-undo");
    shell.expect_unclipped("Undo: HP set to 26/38 on Iselle Marrowind");
    let shown = shell.target_starting("label:HP set to 26/38, Iselle");
    assert!(
        !shown.trim_end_matches('…').ends_with(char::is_numeric),
        "{shown}"
    );
    shell.expect_unclipped(&*shown);
    shell.capture("run-sync-states__06-two-spells__1200x1600");
    shell.click("id:run-sheet-pages-Actions");
    let attack = shell.read_run(|run| run.chips(run.panel_row())[0].clone());
    crate::gui::pages::party::tests::tab_to_entry(&mut shell, &attack.label);
    shell.press("shift-f10 escape space");
    assert!(shell.read_run(|run| {
        run.armed_view()
            .is_some_and(|view| view.link == attack.link)
    }));
    shell.press("escape");

    // A rest waits for its reply: a close and a stop both name it.
    shell.click("Edit");
    on_run(&mut shell, |run| {
        run.simulate_sync_state(PLAYER, SyncState::Matching)
    });
    let rest = crate::combat_sync::SheetAction::LongRest {
        reset_max_hp_bonus: false,
        reduce_exhaustion: false,
    };
    on_run(&mut shell, |run| {
        run.sync_editor(row).unwrap().request(rest)
    })
    .unwrap();
    assert!(!shell.close_window());
    shell.expect_contains("sheet action for Iselle Marrowind");
    shell.click_through(&[
        "id:close-stay",
        "Fight menu",
        "Stop sync",
        "id:confirm-stop-sync",
    ]);
    let dropped = "Sync stopped. The long rest did not go to D&D Beyond.";
    shell.expect_words(dropped);
    shell.click(HERO);
    assert!(!shell.shows_text(dropped), "the result stays with its row");
    shell.click_through(&[PLAYER, "Dismiss this message"]);
    assert!(!shell.shows_text(dropped));
}

fn row_max(shell: &mut Shell) -> i64 {
    row(shell, PLAYER).max_hp.unwrap()
}

fn result_below_arrivals(shell: &mut Shell) {
    let id = shell.read_run(|run| super::panel::body_id(run, Panel::Groups, run.page.selected));
    let panel = shell.read(|root| root.pages.run.panel_scroll(&id).bounds());
    let result = shell.expect_unclipped("Window results");
    let search = shell.expect_unclipped("Find a creature or a group");
    assert!(
        result.left() >= panel.left()
            && result.right() <= panel.right()
            && result.top() > search.bottom(),
        "{result:?} outside {panel:?} or over {search:?}"
    );
}

#[test]
fn late_players_of_one_name_keep_their_files_and_totals() {
    let views = crate::gui::harness::layouts("run-party-files", Seed::Campaign, |shell| {
        let files = ["Ash.md", "Oak.md"];
        let mut ids = [1, 2].map(|n| splat::character::stable_id(&format!("visual:member:{n}")));
        ids.sort();
        let (_, sheet) = splat_party::members::new_note(&splat_party::members::Form {
            name: "Mira".into(),
            level: "2".into(),
            armor_class: "14".into(),
            max_hp: "12".into(),
            ..Default::default()
        })
        .unwrap();
        let original = crate::content_workspace::note_id(&sheet)
            .unwrap()
            .to_string();
        for (file, id) in files.into_iter().zip(ids) {
            let text = sheet.replace(&original, &id.to_string());
            let path = format!("Characters/{file}");
            crate::test_support::write_note_fixture(&shell.campaign().path, &path, None, &text)
                .unwrap();
        }
        start(shell, SHRINE);
        let who = "Mira · Ash.md and Mira · Oak.md";
        shell.expect_words(&format!("{who} are not in this fight."));
        shell.expect_unclipped(&format!("Add {who} to this fight"));
        shell.screen_reader();
        shell.press("ctrl-g escape");
        for file in files {
            let field = format!("Initiative total for Mira · {file}");
            let add = format!("Add Mira · {file} to the initiative list");
            whole(shell, &[&field, &add]);
            shell.accessible("TextInput", &field);
            shell.accessible("Button", &add);
            shell.expect_words(&format!("Not in this fight · {file}"));
            let detail = shell
                .text_bounds(|text| text == format!("Not in this fight · {file}"))
                .unwrap();
            let drawn = shell.drawn_in(detail);
            assert!(
                drawn.contains(&format!("Not in this fight · {file}")),
                "{drawn}"
            );
        }
        let id = shell.read_run(|run| super::panel::body_id(run, Panel::Groups, run.page.selected));
        let room = shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size);
        shell.capture_layout("run-party-files");
        let field = "Initiative total for Mira · Oak.md";
        if shell.size().width == px(1200.) {
            enter(shell, field, "x");
            shell.expect_contains("Initiative for Mira · Oak.md: Enter a whole number");
        }
        enter(shell, field, "17");
        shell.read_run(|run| {
            let row = run.rows().last().unwrap();
            assert_eq!((row.definition.id, row.initiative), (ids[1], Some(17)));
        });
        shell.expect_unclipped("Add Mira · Ash.md to this fight");
        enter(shell, "Initiative total for Mira · Ash.md", "19");
        assert_eq!(shell.read_run(Run::undo_label), "Undo: add Mira 2");
        result_below_arrivals(shell);
        shell.right_click("Mira 2");
        shell.expect_words("Mira 2 · Characters/Ash.md");
        shell.capture_layout("run-party-files-setup-menu");
        shell.press("escape");
        on_run(shell, |run| {
            for index in 0..run.rows().len() {
                if run.rows()[index].initiative.is_none() {
                    run.run_command(Command::Initiative(index, Some(index as i64)));
                }
            }
            run.run_command(Command::Begin);
        });
        assert_eq!(phase(shell), Phase::Running);
        shell.right_click("Mira");
        shell.expect_words("Mira · Characters/Oak.md");
        shell.capture_layout("run-party-files-live-menu");
        shell.press("escape");
        on_run(shell, |run| {
            let oak = run
                .rows()
                .iter()
                .position(|p| p.definition.id == ids[1])
                .unwrap();
            run.run_command(Command::Tag(oak, "Blue".into()));
        });
        shell.right_click("Mira");
        shell.expect_words("Mira · Blue · Characters/Oak.md");
        shell.capture_layout("run-party-files-tagged-menu");
        room
    });
    assert!(views.minimum.height < views.narrow.height);
    assert!(
        views.compact.height < views.desktop.height && views.desktop.height < views.tall.height
    );
    assert!(
        views.compact.width < views.desktop.width && views.desktop.width <= views.full_4k.width
    );
}

#[test]
fn a_group_joins_at_its_total_by_key_and_by_drag() {
    let mut shell = Shell::new("run-arrivals", Seed::Groups);
    open_saved(&mut shell, RUN);
    shell.click("Add to fight");
    shell.press("escape");
    shell.expect_words("0 of 4 shown");
    shell.expect_words("Find a group in the search above.");
    let (first, second) = ("Goblin Wave", "Rival Team");
    for (name, shown) in [(first, 1), (second, 2)] {
        shell.type_in("Find a creature or a group", name);
        shell.press("enter");
        shell.expect_words(&format!("{shown} of 4 shown"));
        shell.expect_contains("Search above for more.");
    }
    assert!(names().iter().any(|name| name.contains("Fight after: ")));
    shell.capture("run-arrivals__01-groups-with-fight-after__1200x800");
    let tie = row(&mut shell, WOLF).initiative.unwrap();
    let total = format!("Initiative total for {first}");
    let before = count(&mut shell);
    // The file changed: the total and the keyboard stay, and the next Enter adds the group.
    let path = run_path(&mut shell);
    let saved = fs::read(&path).unwrap();
    shell.type_in(&total, &tie.to_string());
    outside::write(&path, b"outside").unwrap();
    shell.press("enter");
    assert!(shell.read_run(Run::has_disk_conflict) && count(&mut shell) == before);
    outside::write(&path, saved).unwrap();
    shell.press("enter");
    let after = count(&mut shell);
    assert!(after > before);
    let mover = unique_name(|name| name.starts_with(&format!("Move {first} before ")));
    let undo = shell.expect_unclipped("id:run-undo");
    assert!(
        undo.size.width > gpui::px(190.0),
        "its name shows whole: {undo:?}"
    );
    shell.capture("run-arrivals__02-tie-move__1200x800");
    shell.click(&mover.expect("the tie offers Move"));
    assert!(last_log(&mut shell).starts_with("Move "));

    enter(&mut shell, &format!("Initiative total for {second}"), "x");
    let waiting = shell.target_starting(&format!("{second} cannot join now"));
    assert!(
        !shell.drag_starts(&waiting),
        "a waiting group does not drag"
    );
    assert!(shell.read_run(|run| run.error.is_some()) && count(&mut shell) == after);
    shell.replace_in(&format!("Initiative total for {second}"), "3");
    let grip = shell.target_starting(&format!("Drag {second} to the initiative list"));
    let (from, to) = (
        shell.bounds(&grip).unwrap().center(),
        shell.bounds(HERO).unwrap().center(),
    );
    shell.hold_and_move(from, to);
    shell.press("escape");
    shell.release(to);
    assert_eq!(count(&mut shell), after, "Escape ends the drag");
    shell.drag_target(&grip, HERO);
    assert!(count(&mut shell) > after);
    shell.press("ctrl-z");
    assert_eq!(count(&mut shell), after, "the group leaves whole");
    let key = shell.read_run(|run| {
        let groups = run.groups.as_ref().unwrap();
        groups
            .iter()
            .find(|group| group.name == second)
            .unwrap()
            .id
            .to_string()
    });
    shell.read_run(|run| assert_eq!(run.typed(&key, Field::Total), Some("3")));
    shell.click("id:run-redo");
    shell.type_in(&format!("Initiative total for {second}"), "8");
    shell.press("escape");
    on_run(&mut shell, Run::undo);
    shell.read_run(|run| assert_eq!(run.typed(&key, Field::Total), Some("")));

    // Two groups of one name keep their folders, and each its own total.
    let north = splat::character::stable_id("visual:group:goblin-wave-north");
    let fields = format!(
        "splat_id: {north}\nsplat_kind: encounter_group\nsplat_name: {first}\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 2\n"
    );
    note(
        &mut shell,
        &format!("Encounter Groups/North/{first}.md"),
        &fields,
    );
    open_saved(&mut shell, RUN);
    shell.click("Add to fight");
    shell.press("escape");
    for _ in 0..2 {
        shell.type_in("Find a creature or a group", "goblin wave");
        shell.press("down enter");
        shell.type_text("7");
    }
    let picked = shell.read_run(|run| run.arrival_offer.picks.clone());
    assert_eq!(picked.len(), 1);
    shell.expect_words("1 of 5 shown");
    let words = shell.read_run(|run| {
        run.typed(&picked[0].to_string(), Field::Total)
            .unwrap()
            .len()
    });
    assert_eq!(
        words, 2,
        "a group found again takes the keyboard in its one row"
    );
    shell.type_in("Find a creature or a group", "goblin wave");
    shell.press("enter");
    for folder in ["Encounter Groups", "Encounter Groups/North"] {
        shell.expect_unclipped(&format!("Initiative total for {first} · {folder}"));
    }
    shell.capture("run-arrivals__03-find-a-group__1200x800");

    // A group that cannot join leads to its repairs, and a new name to its editor.
    shell.type_in("Find a creature or a group", "Lost Patrol");
    shell.press("enter");
    shell.click("id:run-arrival-fault-0-0");
    assert_eq!(shell.page(), Page::Campaign);
    shell.show_page(Page::Run);
    shell.click("id:run-arrival-fault-0-1");
    assert_eq!(open_group(&mut shell).as_deref(), Some("Lost Patrol"));
    shell.show_page(Page::Run);
    shell.click("Find a creature or a group");
    shell.type_text("Ash Pack");
    shell.click("Make a group with this name");
    assert_eq!(open_group(&mut shell).as_deref(), Some("Ash Pack"));
}

#[test]
fn undo_of_a_long_group_name_keeps_the_folder() {
    let views = crate::gui::harness::layouts("run-group-files", Seed::Campaign, |shell| {
        let name = "Watchers of the Abandoned Mill by the Bridge at the Edge of the Marsh";
        let [north, _] = ["North", "South"].map(|folder| {
            let id = splat::character::stable_id(&format!("visual:group:watch:{folder}"));
            let path = format!("Encounter Groups/{folder}/{name}.md");
            let fields = format!(
                "splat_id: {id}\nsplat_kind: encounter_group\nsplat_name: {name}\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 2\n"
            );
            note(shell, &path, &fields);
            id
        });
        sessions::new_session_on_page(shell, "The crossing");
        open_saved(shell, RUN);
        shell.screen_reader();
        shell.press("ctrl-g escape");
        let check_session = |shell: &mut Shell| {
            let redo = shell.expect_unclipped("id:run-redo");
            if shell.size().width >= px(1920.) {
                assert!(
                    shell.drawn_words().iter().any(|(words, at)| {
                        words == "Bridge Ambush · Session 1: The crossing"
                            && at.left() >= redo.right()
                            && (redo.top()..redo.bottom()).contains(&at.center().y)
                    }),
                    "the destination fits beside Redo"
                );
            }
            redo
        };
        let redo = check_session(shell);
        shell.capture_layout("run-group-files-session");
        on_run(shell, |run| {
            run.type_in(&north.to_string(), Field::Total, "23");
            run.add_group_from_panel(north);
        });
        assert_eq!(check_session(shell), redo, "adding a group moved Redo");
        let label = format!("Undo: add {name} · Encounter Groups/North");
        assert!(last_log(shell).contains(&format!("{name} · Encounter Groups/North joined")));
        assert_eq!(shell.read_run(Run::undo_label), label);
        shell.accessible("Button", &label);
        let undo = shell.expect_unclipped("id:run-undo");
        let shown = shell.drawn_in(undo);
        assert!(
            shown.contains("add Wat") && shown.contains("North"),
            "{shown}"
        );
        shell.capture_layout("run-group-files");
        if shell.size().width == px(960.) && shell.size().height == px(640.) {
            assert!(
                shell.drawn_words().iter().any(|(text, _)| text == "STATES"),
                "the final heading can use the space above the menu"
            );
        }
        result_below_arrivals(shell);
        shell.expect_unclipped(CASTER);
        if shell.size().width == px(960.) && shell.size().height == px(640.) {
            shell.tab_into("id:run-undo", 80);
            shell.expect_contains(&label);
            shell.press("tab");
        }
        shell.hint_at(undo.center(), &label);
        let id = shell.read_run(|run| super::panel::body_id(run, Panel::Groups, run.page.selected));
        let room = shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size);
        // Repeat with the group visible. Click the last name while the result is
        // still on screen, without scrolling it clear or dismissing the result.
        if shell.size().height <= px(800.) {
            shell.click("id:run-undo");
            shell.press("ctrl-g escape");
            on_run(shell, |run| assert!(run.pick_group(north)));
            let group = format!("{name} · Encounter Groups/North");
            if shell.size().height == px(640.) {
                shell.click(&format!("Add {group} to the initiative list"));
            } else {
                shell.click(&format!("Initiative total for {group}"));
                shell.press("enter");
            }
            assert_eq!(shell.read_run(Run::undo_label), label);
            result_below_arrivals(shell);
            let last = shell.expect_unclipped(&format!("Name of {CASTER}"));
            shell.click_at(last.center());
            assert_eq!(selected(shell), CASTER);
        }
        (shown.len(), room)
    });
    assert!(views.minimum.0 < views.desktop.0 && views.desktop.0 <= views.full_4k.0);
    assert!(views.minimum.1.height < views.narrow.1.height);
    assert!(
        views.compact.1.height < views.desktop.1.height
            && views.desktop.1.height < views.tall.1.height
    );
}

#[test]
fn arrivals_count_only_the_groups_this_encounter_can_find() {
    let mut shell = Shell::new("run-arrivals-owner", Seed::Campaign);
    let id = splat::character::stable_id("visual:group:shrine-reserve");
    let owner = splat::character::stable_id("visual:encounter:Shrine of Cinders");
    let fields = format!(
        "splat_id: {id}\nsplat_kind: encounter_group\nsplat_name: Shrine Reserve\nsplat_encounter_group:\n  side: enemies\n  encounter: {{id: {owner}}}\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 2\n"
    );
    note(&mut shell, "Encounter Groups/Shrine Reserve.md", &fields);
    open_saved(&mut shell, RUN);
    let hint = "Add an encounter group or a creature (Ctrl+G)";
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Button", "Add to fight")["description"],
        hint
    );
    shell.click("Add to fight");
    shell.press("escape");
    shell.expect_words("All groups belong to other encounters.");
    assert!(!shell.shows_text(hint));
    assert_eq!(
        shell.accessible("Button", "Add to fight")["description"],
        "Add to fight"
    );
    assert!(!shell.shows_text("Find a group in the search above."));
    shell.capture("run-arrivals-owner__01-other-encounter__1200x800");

    start(&mut shell, SHRINE);
    shell.click("Add to fight");
    shell.press("escape");
    shell.expect_words("1 of 1 shown");
    shell.expect_words("Drag a group to the roster, or use Add.");
    let total = shell.expect_unclipped("Initiative total for Shrine Reserve");
    shell.capture("run-arrivals-owner__02-own-group__1200x800");
    shell.hint_at(total.center(), "Blank rolls initiative");

    // Nobody in the second group can join. A blank field cannot roll for them.
    let lost = splat::character::stable_id("visual:group:shrine-lost");
    let gone = splat::character::stable_id("visual:group:missing-creature");
    let fields = format!(
        "splat_id: {lost}\nsplat_kind: encounter_group\nsplat_name: West Scouts\nsplat_encounter_group:\n  side: enemies\n  encounter: {{id: {owner}}}\n  members:\n  - creature: {{id: {gone}}}\n    count: 1\n"
    );
    note(&mut shell, "Encounter Groups/West Scouts.md", &fields);
    let reason = shell.read_run(|run| {
        run.arrival_offer
            .get(&lost)
            .unwrap()
            .problem
            .clone()
            .unwrap()
    });
    let total = shell.expect_unclipped("Initiative total for West Scouts");
    shell.hint_at(total.center(), "");
    shell.expect_contains(&format!("Cannot join now: {reason}"));
    assert!(!shell.shows_text("Blank rolls initiative"));
    shell.capture_step("run-arrivals-owner__03-blocked-total");
}

/// The name in the group editor on screen.
fn open_group(shell: &mut Shell) -> Option<String> {
    shell.expect_target("id:group-save", "the group editor");
    shell.read_app(|app| Some(app.encounters.all_groups().next()?.name.clone()))
}

/// Write a note of the campaign with these fields, as the DM's editor would.
fn note(shell: &mut Shell, relative: &str, fields: &str) {
    let text = splat::content::formats::fixture(relative, fields, "").unwrap();
    shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        crate::test_support::write_note_fixture(&campaign.path, relative, None, &text).unwrap();
        read_fights(&mut root.app);
    });
}

pub(crate) const HOUND_ATTACKS: [&str; 2] = ["Frost Bite", "Ember Bite"];

pub(crate) fn twin_hounds(shell: &mut Shell) -> [uuid::Uuid; 2] {
    hounds(shell, "")
}

pub(crate) fn hounds(shell: &mut Shell, initiative: &str) -> [uuid::Uuid; 2] {
    let ids = [1, 2].map(|n| splat::character::stable_id(&format!("visual:note:twin-hound-{n}")));
    for (at, id) in ids.iter().enumerate() {
        let fields = format!(
            "splat_id: {id}\nsplat_kind: creature\nsplat_name: Twin Hound\nsplat_creature: {{size: medium, type: beast}}\nsplat_stats:\n  max_hp: {{value: 9}}\n  armor_class: {{value: 12}}\n{initiative}"
        );
        let relative = format!("Notes/Twin Hound {at}.md");
        let body = format!(
            "## Actions\n\n**{}.** Hit: 3 piercing damage.\n",
            HOUND_ATTACKS[at]
        );
        let text = splat::content::formats::fixture(&relative, &fields, &body).unwrap();
        crate::test_support::write_note_fixture(&shell.campaign().path, &relative, None, &text)
            .unwrap();
    }
    shell.update_app(read_fights);
    ids
}

fn hound_choices(shell: &mut Shell) {
    for at in 0..2 {
        let file = format!("Twin Hound {at}.md");
        shell.expect_words(&file);
        let label = shell.target_starting(&format!("Twin Hound · {file} · "));
        shell.expect_unclipped(&label);
        shell.accessible("ListBoxOption", &label);
    }
}

#[test]
fn matching_creatures_keep_their_files_in_the_list_and_form() {
    let views = crate::gui::harness::layouts("run-hound-files", Seed::Groups, |shell| {
        open_saved(shell, RUN);
        let ids = twin_hounds(shell);
        shell.screen_reader();
        shell.press("ctrl-g");
        shell.type_text("twin hound");
        hound_choices(shell);
        shell.capture_layout("run-hound-files-list");
        shell.press("enter");
        let picked = shell.read_run(|run| run.ad_hoc.picked.as_ref().unwrap().entry.id);
        let at = ids.iter().position(|id| *id == picked).unwrap();
        shell.expect_contains(&format!("Twin Hound {at}.md"));
        shell.expect_unclipped("Discard creature…");
        shell.capture_layout("run-hound-files-form");
        shell.click("Discard creature…");
        shell.expect_unclipped(Query::menu("Discard creature and edits"));
        shell.capture_layout("run-hound-files-discard");
        shell.press("down enter");
        assert!(!shell.read_run(|run| run.ad_hoc.has_input()));
        shell.type_text("twin hound");
        hound_choices(shell);
        shell.press("escape");
        shell.read(|root| root.pages.run.roster_scroll.bounds().size)
    });
    assert!(views.minimum.height < views.narrow.height);
    assert!(
        views.compact.height < views.desktop.height && views.desktop.height < views.tall.height
    );
    assert!(
        views.compact.width < views.desktop.width && views.desktop.width <= views.full_4k.width
    );
}

#[test]
fn a_creature_is_found_or_made_up_and_joins() {
    const FIELD: &str = "Find a creature or a group";
    let mut shell = Shell::new("run-add-creature", Seed::Groups);
    open_saved(&mut shell, RUN);
    // Before the DM types, the search shows this encounter's groups and who fights now.
    shell.press("ctrl-g");
    assert!(shell.has_text(|words| words.contains("Another Cinder Wolf")));
    shell.capture("run-add-creature__01-before-a-word__1200x800");
    shell.type_text("Ghost of the Mill");
    shell.click("Make up “Ghost of the Mill”");
    shell.expect_contains("Type its HP");
    shell.capture("run-add-creature__02-arrivals-made-up-needs-hp__1200x800");
    // The unfinished creature waits while the DM plays.
    shell.click(CASTER);
    assert_eq!(panel(&mut shell), Panel::Reference);
    shell.press("ctrl-g");
    shell.type_text("22");
    shell.type_in("New creature AC", "14");
    shell.type_in("New creature initiative total", "9x");
    let before = count(&mut shell);
    shell.press("enter");
    shell.expect_contains("Enter a whole number");
    assert_eq!(count(&mut shell), before);
    shell.press("backspace");
    shell.click("Add Ghost of the Mill");
    shell.expect_contains("Ghost of the Mill joins at 9.");
    let ghost = row(&mut shell, "Ghost of the Mill");
    assert_eq!(
        (ghost.hp(), ghost.armor_class, ghost.initiative),
        (Some(22), Some(14), Some(9))
    );
    // The new row has a still mark.
    shell.expect_unclipped("New in the fight: Ghost of the Mill");
    shell.capture("run-add-creature__04-arrivals-made-up-added__1200x800");

    // Undo gives back the entire entry. Reset keeps the name, discard ends only this draft.
    shell.click("id:run-undo");
    shell.press("ctrl-g");
    shell.click("Reset to defaults");
    let key = row(&mut shell, HERO).key;
    on_run(&mut shell, |run| {
        run.type_in(&key, Field::Effect, "Held at the gate")
    });
    let owner = format!("run/{}", shell.read_run(Run::id));
    let draft = splat_content::recovery::key::run(&owner, "arrival");
    assert!(crate::unsaved::tests::checkpoint(&mut shell, &draft).is_some());
    shell.click("Discard creature…");
    shell.press("enter");
    assert_eq!(
        shell.read_run(|run| run.ad_hoc.query.clone()),
        "Ghost of the Mill"
    );
    shell.click_through(&["Discard creature…", "Discard creature and edits"]);
    assert!(crate::unsaved::tests::checkpoint(&mut shell, &draft).is_none());
    shell.type_text("West gate");
    shell.expect_unclipped("Make up “West gate”");
    // Escape clears the search first. Close the picker before pressing Redo.
    shell.press("escape");
    assert!(shell.has_target("Search creatures and groups"));
    shell.press("escape");
    assert!(!shell.has_target("Search creatures and groups"));
    shell.click("id:run-redo");
    assert_eq!(count(&mut shell), before + 1);
    shell.click("id:run-undo");
    assert_eq!(count(&mut shell), before);
    assert!(!shell.read_run(|run| run.ad_hoc.has_input()));
    assert_eq!(
        typed(&mut shell, HERO, Field::Effect).as_deref(),
        Some("Held at the gate")
    );
    on_run(&mut shell, |run| run.take_typed(&key, Field::Effect));
    shell.click("id:run-redo");

    // Two creatures of one name are two choices, and the DM's fields stay when they choose.
    let ids = twin_hounds(&mut shell);
    shell.screen_reader();
    // A click opens the search as Ctrl+G does.
    let mut found = [("Add to fight", "enter"), (FIELD, "down enter")].map(|(opens, keys)| {
        shell.click(opens);
        shell.type_text("twin hound");
        hound_choices(&mut shell);
        shell.press(keys);
        shell.read_run(|run| run.ad_hoc.picked.as_ref().unwrap().entry.id)
    });
    // A sync that adds a creature moves no choice of the open search.
    shell.click(FIELD);
    shell.type_text("twin hound");
    shell.press("down");
    let fields = format!(
        "splat_id: {}\nsplat_kind: creature\nsplat_name: Ash Mole\nsplat_creature: {{size: small, type: beast}}\nsplat_stats:\n  max_hp: {{value: 3}}\n",
        splat::character::stable_id("visual:note:ash-mole")
    );
    note(&mut shell, "Notes/Ash Mole.md", &fields);
    shell.press("enter");
    let picked = shell.read_run(|run| run.ad_hoc.picked.as_ref().unwrap().entry.id);
    assert_eq!(picked, found[1]);
    let at = ids.iter().position(|id| *id == picked).unwrap();
    let file = format!("Twin Hound {at}.md");
    shell.expect_contains(&file);
    found.sort();
    let mut ids = ids;
    ids.sort();
    assert_eq!(found, ids);
    assert_eq!(shell.read_run(Run::creature_add).hp_hint, "9");
    shell.replace_in("New creature count", "2");
    shell.type_in("New creature initiative total", "9");
    let before = count(&mut shell);
    shell.expect_words("Add 2 × Twin Hound");
    let add = format!("Add 2 × Twin Hound · {file}");
    shell.accessible("Button", &add);
    shell.click(&add);
    assert_eq!(count(&mut shell), before + 2);
    shell.read_run(|run| {
        assert_eq!(
            run.undo_label(),
            format!("Undo: add 2 × Twin Hound · {file}")
        );
        let line = run.state().log.last().unwrap();
        assert!(
            line.contains(&file) && line.contains("Twin Hound 1, Twin Hound 2"),
            "{line}"
        );
        for row in &run.rows()[before..] {
            assert_eq!(row.definition.id, picked);
            assert!(row.definition.body.contains(HOUND_ATTACKS[at]));
        }
    });

    // The search reads an index: a key does not read 100,000 names, a still frame none.
    use splat_content::matching::{DOCUMENTS_TOKENISED, NAMES_TESTED};
    let mimics = (1..100_000).map(|n| format!("Mimic {n}"));
    let all = mimics.chain(["Quill 9".to_owned()]).collect::<Vec<_>>();
    shell.update_app(|app| app.encounters.simulate_run_creatures(all.into_iter()));
    let work =
        || DOCUMENTS_TOKENISED.with(std::cell::Cell::get) + NAMES_TESTED.with(std::cell::Cell::get);
    shell.press("ctrl-g");
    let before = work();
    shell.type_text("quill 9");
    let searched = work();
    shell.frame_cost(3);
    assert!(work() == searched && searched - before < 1_000);
    shell.press("enter");
    assert!(shell.has_target("Add Quill 9") || shell.has_target("Add 2 × Quill 9"));

    // A short Undo label must keep the number even when the name cannot fit.
    shell.resize(960., 640.);
    let long = "Ghost of the Abandoned Mill by the Bridge at the Edge of the Marsh";
    on_run(&mut shell, |run| {
        for _ in 0..2 {
            run.made_up(long);
            run.ad_hoc.reset_overrides();
            run.ad_hoc.hp = "12".into();
            run.ad_hoc.total = "9".into();
            run.add_creature_from_form();
        }
    });
    assert_eq!(
        shell.read_run(Run::undo_label),
        format!("Undo: add {long} 2")
    );
    let undo = shell.expect_unclipped("id:run-undo");
    let shown = shell.drawn_in(undo);
    assert!(
        shown.contains("add Gho") && shown.contains("… 2"),
        "{shown}"
    );
    let action = format!("Move {long} 2 before {long}");
    let rooms = [
        (960., 640.),
        (960., 1080.),
        (1200., 800.),
        (1920., 1080.),
        (1920., 2160.),
        (3840., 2160.),
    ]
    .map(|(width, height)| {
        shell.resize(width, height);
        let button = shell.expect_unclipped(&action);
        shell.expect_unclipped(&format!("label:{action}"));
        let words = shell.drawn_in(button);
        assert!(words.starts_with("Move Ghost"), "{words}");
        assert!(words.contains(" 2 before Ghost"), "{words}");
        shell.accessible("Button", &action);
        shell.capture_step("run-add-creature__05-numbered-undo");
        let id = shell.read_run(|run| super::panel::body_id(run, Panel::Groups, run.page.selected));
        shell.read(|root| root.pages.run.panel_scroll(&id).bounds().size)
    });
    assert!(rooms[0].height < rooms[1].height && rooms[2].height < rooms[3].height);
    assert!(rooms[0].width < rooms[3].width && rooms[3].width <= rooms[5].width);
    shell.resize(960., 640.);
    shell.tab_into(&action, 80);
    shell.expect_contains(&action);
    shell.press("tab");
    let button = shell.expect_unclipped(&action);
    shell.hint_at(button.center(), &action);
    shell.click(&action);
    assert!(last_log(&mut shell).starts_with("Move "));
}

#[test]
fn an_ambiguous_turn_keeps_the_effect_in_its_field() {
    let mut shell = Shell::new("run-ambiguous-turn", Seed::Campaign);
    open_saved(&mut shell, RUN);
    // Saved fights can already have these names. Do not silently pick the first.
    on_run(&mut shell, |run| {
        for (old, name) in [(WOLF, "Red wolf"), (OTHER, "Red Wolf")] {
            let at = index_in(run, old);
            run.fixture_state().participants[at].name = name.into();
        }
    });
    let words = "Slowed 1 round, end of Red Wolf’s turn";
    shell.click(CASTER);
    shell.press("e");
    shell.type_text(words);
    shell.press("enter");
    assert_eq!(
        typed(&mut shell, CASTER, Field::Effect).as_deref(),
        Some(words)
    );
    shell.expect_contains("More than one participant is named Red Wolf.");
    assert!(!states(&mut shell, CASTER).contains("Slowed"));
}

#[test]
fn effects_and_counters_act_on_their_own_row() {
    let mut shell = Shell::new("run-effects", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.screen_reader();
    for selected in [WOLF, OTHER] {
        shell.click(selected);
        for name in [WOLF, OTHER] {
            shell.accessible("Button", &format!("More actions for {name}"));
        }
    }
    give(&mut shell, CASTER, "Legendary actions 3 uses");
    give(&mut shell, WOLF, "Fire Breath recharge 5-6");
    let spend = format!("Spend one use of Legendary actions of {CASTER}");
    // A counter in the row leaves the prepared hit ready.
    shell.click(HERO);
    ctrl_click(&mut shell, SABLE);
    shell.type_in(&format!("Half damage for {HERO}"), "9");
    let held = aim(&mut shell);
    shell.click(&spend);
    assert!(states(&mut shell, CASTER).contains("Legendary actions 2 of 3"));
    assert_eq!(aim(&mut shell), held);
    shell.press("ctrl-a backspace");
    shell.click(CASTER);
    shell.press("shift-f10");
    shell.expect_unclipped("Legendary actions · Spend one use (2 of 3 left)");
    shell.capture("run-effects__02b-row-menu__1200x800");
    shell.press("enter");
    shell.click(&spend);
    assert!(states(&mut shell, CASTER).contains("0 of 3"));
    shell.click(&format!(
        "No use of Legendary actions of {CASTER} is left: open its menu"
    ));
    shell.press("enter");
    assert!(states(&mut shell, CASTER).contains("3 of 3"));
    shell.replace_in("Dice", "2d8");
    shell.click("Mark Fire Breath spent");
    let lines = shell.read_run(Run::log_len);
    shell.click("Roll the recharge of Fire Breath");
    assert!(shell.read_run(Run::log_len) > lines);
    assert_eq!(shell.read_run(|run| run.dice.clone()), "2d8");
    shell.capture("run-effects__02-effects-on-rows__1200x800");

    // An effect line keeps its words until they read, and Enter gives the keyboard back.
    shell.click(CASTER);
    shell.press("e");
    shell.type_text("Bless 10 rounds, end of Zorblin’s turn");
    shell.press("enter");
    shell.expect_words("No one in this fight is named Zorblin.");
    shell.press("ctrl-a");
    shell.type_text("Bless 10 rounds");
    shell.click(HERO);
    assert_eq!(
        typed(&mut shell, CASTER, Field::Effect).as_deref(),
        Some("Bless 10 rounds")
    );
    shell.click(CASTER);
    let field = format!("id:run-effect-{}", row(&mut shell, CASTER).key);
    shell.click(&field);
    // Enter ends the act, and the next letter is a key of the fight again. A digit in the empty
    // field goes to Amount.
    shell.press("enter c");
    let open = shell.read_run(|run| run.page.effect_open.clone());
    let words = typed(&mut shell, CASTER, Field::Effect);
    assert_eq!(
        (open, words, panel(&mut shell)),
        (None, None, Panel::Conditions)
    );
    shell.press("escape e");
    shell.type_text("Haste");
    let second = typed(&mut shell, CASTER, Field::Effect);
    shell.press("escape");
    let words = (second, typed(&mut shell, CASTER, Field::Effect));
    assert_eq!(words, (Some("Haste".to_owned()), None));
    shell.press("e 4");
    let open = shell.read_run(|run| run.page.effect_open.clone());
    assert_eq!((amount(&mut shell), open), ("4".to_owned(), None));
    assert!(states(&mut shell, CASTER).contains("Bless 10"));
    assert!(!states(&mut shell, HERO).contains("Bless"));
    shell.press("backspace");

    // Conditions: a toggle, a timed one on another's clock, exhaustion to its end.
    shell.click("id:run-dock-conditions");
    shell.click("Frightened");
    shell.capture("encounter-run__07-condition-added__1200x800");
    let said = shell.read_run(|run| run.state().log.last().unwrap().clone());
    assert!(
        said.starts_with("Add Frightened on ") && !said.contains(':'),
        "{said}"
    );
    give(
        &mut shell,
        HERO,
        &format!("Hexed 10 rounds, end of {CASTER}’s turn"),
    );
    shell.click("Exhaustion");
    for _ in 0..6 {
        shell.click("Raise exhaustion");
    }
    assert!(states(&mut shell, CASTER).contains("Exhaustion (6)"));
    shell.expect_unclipped("label:Exhaustion 6");
    shell.expect_accessible_toggle("Button", "Exhaustion 6", "True");
    shell.capture("encounter-run__exhaustion__1200x800");
    shell.click("Lower exhaustion");
    assert!(states(&mut shell, CASTER).contains("Exhaustion (5)"));
    shell.expect_unclipped("label:Exhaustion 5");
    shell.expect_accessible_toggle("Button", "Exhaustion 5", "True");
    while turn(&mut shell).as_deref() != Some(CASTER) {
        shell.click("Next turn");
    }
    shell.click("Next turn");
    assert!(states(&mut shell, HERO).contains("Hexed 9"));
    shell.click(HERO);
    shell.expect_contains(&format!("goes down at the end of {CASTER}’s turn"));

    // A rule is a card at the row: the hit stays in Amount, and the next key goes on.
    give(&mut shell, WOLF, "Blinded");
    shell.type_in(HERO, "9");
    let held = aim(&mut shell);
    let still = ["Amount", HERO].map(|name| shell.expect_unclipped(name));
    shell.click("Rule: Blinded");
    let card = shell.expect_unclipped("Link card");
    let rule = "Attacks Affected. Attack rolls against you have Advantage, and your attack rolls have Disadvantage.";
    let rule = shell.text_bounds(|words| words == rule).unwrap();
    assert!(rule.size.height >= px(30.0) && card.contains(&rule.bottom_right()));
    let data = |words: String| {
        ["Original layout", "mechanic"]
            .iter()
            .any(|it| words.contains(it))
    };
    assert!(
        !shell.visible_words().any(data),
        "only the words of the rule"
    );
    shell.capture("run-effects__05-rule-card__1200x800");
    assert_eq!(
        still,
        ["Amount", HERO].map(|name| shell.expect_unclipped(name))
    );
    shell.press("escape");
    shell.expect_no_target("Link card", "Escape ends the card");
    assert!(!shell.lookup_open() && aim(&mut shell) == held);
    shell.click("Rule: Blinded");
    shell.press("a");
    shell.expect_no_target("Link card", "any key ends the card");
    // Lookup itself has the head of the card above it, with Amount in its place.
    shell.right_click(WOLF);
    shell.click(Query::menu("Read Blinded"));
    assert!(shell.lookup_open());
    let beside = shell.expect_unclipped("Amount");
    let (x, y) = (
        beside.left() - still[0].left(),
        beside.top() - still[0].top(),
    );
    assert!(
        x.abs() <= gpui::px(12.0) && y.abs() <= gpui::px(4.0),
        "{x:?} {y:?}"
    );
    assert_eq!(
        shell.expect_unclipped(HERO).size.height,
        still[1].size.height
    );
    shell.press("escape");
    assert!(!shell.lookup_open() && aim(&mut shell) == held);
    shell.press("ctrl-a backspace");
    shell.click_through(&["id:run-dock-conditions", CASTER, "Cast Ashfall"]);
    let on = |shell: &mut Shell| row(shell, CASTER).conc_spell().map(str::to_owned);
    assert_eq!(on(&mut shell).as_deref(), Some("Ashfall"));
    let steps = shell.read_run(Run::step_count);
    shell.click("Cast Ashfall");
    assert_eq!(
        shell.read_run(Run::step_count),
        steps,
        "the same spell is no step"
    );
    shell.click("id:run-undo");
    assert_eq!(on(&mut shell), None);
    // Alt+S casts for the keyboard's row, and the panel stays on the other one.
    shell.click(HERO);
    for _ in 0..shell.read_run(|run| run.rows().len()) {
        shell.press("ctrl-down");
    }
    shell.press("alt-s");
    assert_eq!(on(&mut shell).as_deref(), Some("Ashfall"));

    // The Log copies oldest first, and says so until the Log changes.
    shell.click("Log");
    shell.click("Copy log");
    let log = shell.read_run(|run| run.state().log.join("\n"));
    assert!(shell.clipboard_text().unwrap().ends_with(&log) && shell.has_target("Copied"));
    on_run(&mut shell, |run| run.roll_dice("1d1+3").unwrap());
    assert!(!shell.has_target("Copied"));

    // A press on a rule's card reaches no row under it.
    give(&mut shell, PLAYER, "Unconscious");
    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    shell.click(CASTER);
    let now = |shell: &mut Shell| {
        let armed = shell.read_run(|run| (run.armed().is_some(), run.log_len(), run.page.selected));
        (armed, aim(shell))
    };
    let held = now(&mut shell);
    shell.click("Rule: Blinded");
    let card = shell.expect_unclipped("Link card");
    let under = shell.expect_unclipped(OTHER);
    let at = gpui::point(card.center().x, under.center().y);
    assert!(card.contains(&at) && under.contains(&at));
    shell.click_at(at);
    assert_eq!(now(&mut shell), held);
    shell.expect_unclipped("Link card");
    shell.press("escape");
    assert_eq!(now(&mut shell), held);
    // A control outside it works at the first press.
    shell.click_through(&["Rule: Blinded", "Log"]);
    shell.expect_no_target("Link card", "a press outside ends the card");
    assert_eq!(panel(&mut shell), Panel::Log);
    // While an attack waits for its target, the words of a row are a part of the target.
    let words = shell.expect_unclipped("Rule: Blinded").center();
    shell.press("ctrl-1");
    shell.click_at(words);
    let wolf = index(&mut shell, WOLF);
    let struck = shell.read_run(|run| (run.strike().is_some(), run.targets()));
    assert_eq!(struck, (true, vec![wolf]), "the row is the target");
    shell.expect_no_target("Link card", "no rule opens");
    on_run(&mut shell, Run::disarm);
    // A long rule scrolls to its end in the smallest window.
    shell.resize(960.0, 640.0);
    shell.click("Rule: Unconscious");
    let end = |shell: &mut Shell| {
        let card = shell.expect_unclipped("Link card");
        let last = shell.text_bounds(|words| words.starts_with("The menu of the row opens it"));
        last.is_some_and(|last| card.contains(&last.bottom_left()))
    };
    assert!(!end(&mut shell), "the rule is longer than its card");
    shell.press("pagedown pagedown pagedown");
    assert!(end(&mut shell));
    shell.capture("run-effects__06-long-rule__960x640");
    // Escape on the heading of a form closes the form, and Notes stay.
    shell.press("escape");
    shell.resize(1920.0, 1080.0);
    shell.press("ctrl-j");
    for (opens, form) in [("Add to fight", Panel::Groups), ("Edit", Panel::Record)] {
        shell.click(opens);
        if form == Panel::Groups {
            shell.press("escape");
        }
        assert_eq!(panel(&mut shell), form);
        let close = shell.expect_unclipped(&*format!("Close {opens}"));
        let reached = (0..40).any(|_| {
            shell.press("shift-tab");
            crate::gui::kit::probe::focused().is_some_and(|(at, _)| at == close)
        });
        assert!(reached, "{opens}");
        shell.press("escape");
        assert_ne!(panel(&mut shell), form, "{opens}");
        assert!(shell.notes_open(), "{opens}");
    }
}

/// A total that does not read stays in its field. A press elsewhere drops the field.
#[test]
fn a_typed_initiative_is_refused_kept_or_dropped() {
    let mut shell = Shell::new("run-effects", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let at = index(&mut shell, CASTER);
    let total = |shell: &mut Shell| shell.read_run(|run| run.total_text(at));
    let was = total(&mut shell);
    shell.click(&format!("Change initiative for {CASTER}"));
    shell.insert_text("1 8");
    shell.press("enter 9");
    assert_eq!(
        (total(&mut shell), amount(&mut shell)),
        ("1 89".into(), String::new())
    );
    shell.expect_unclipped(&format!("{CASTER} · Enter a whole number."));
    shell.press("escape");
    assert_eq!(total(&mut shell), was);
    shell.click(&format!("Change initiative for {CASTER}"));
    shell.type_text("98");
    shell.click(HERO);
    assert_eq!(total(&mut shell), was);
    shell.right_click(CASTER);
    shell.click(Query::menu("Edit"));
    enter(&mut shell, &format!("Initiative for {CASTER}"), "30");
    assert_eq!(row(&mut shell, CASTER).initiative, Some(30));

    // Enter gave the number to the fight, so Ctrl+Z from the field takes back that act. A refused
    // number is still the field's own.
    let field = format!("Initiative for {CASTER}");
    let told = |shell: &mut Shell| (row(shell, CASTER).initiative, total(shell));
    let before = (was.parse().ok(), was);
    shell.expect_focus(&field);
    shell.press("ctrl-z");
    assert_eq!(told(&mut shell), before, "Undo from the field after Enter");
    shell.expect_focus(&field);
    shell.press("ctrl-shift-z");
    assert_eq!(told(&mut shell), (Some(30), "30".into()));
    enter(&mut shell, &field, "3x");
    shell.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(told(&mut shell), (Some(30), "30".into()), "refused");

    // Leaving a number sets it too.
    let extra = "Temporary HP";
    let was = row(&mut shell, CASTER).temporary_hp;
    shell.replace_in(extra, "23");
    shell.press("tab");
    assert_eq!(row(&mut shell, CASTER).temporary_hp, 23);
    shell.click(extra);
    shell.press("ctrl-z");
    assert_eq!(
        row(&mut shell, CASTER).temporary_hp,
        was,
        "Undo after the leave"
    );

    // A roll has no Undo, so the field keeps its edits, and the key takes back no older act.
    shell.replace_in(extra, "23");
    shell.press("tab");
    let lines = shell.read_run(Run::log_len);
    shell.replace_in("Dice", "2d6");
    shell.press("enter");
    assert!(shell.read_run(Run::log_len) > lines);
    shell.press("ctrl-z");
    assert_eq!(row(&mut shell, CASTER).temporary_hp, 23, "the older act");
    let dice = shell.read_run(|run| run.dice.clone());
    assert_ne!(dice, "2d6", "the field steps back");
}

/// The states, in small letters, and the HP of the creature that the panel names.
fn row_now(shell: &mut Shell) -> (String, Option<i64>) {
    let name = shell.read_run(|run| run.rows()[run.page.selected].name.clone());
    (states(shell, &name).to_lowercase(), row(shell, &name).hp())
}

/// Where the keyboard is after an act.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Stays,
    Amount,
    Note,
    Roster,
    /// The act cannot start there, with the reason.
    Never(&'static str),
}

/// Each place that can have the keyboard, by each way to act on the fight. Notes is open beside it.
/// The DM acts at once, so no frame of the test stands between the way to the place and the act.
#[test]
fn an_act_leaves_the_keyboard_where_the_dm_uses_it() {
    use Then::{Amount, Never, Note, Roster, Stays};
    const OWN: Then = Never("the key is the panel's own");
    const GONE: Then = Never("the field stands where the buttons were");
    const PAGE: Then = Never("the key applies a number that waits, and none does");
    // Enter, a button of the card, Ctrl+Enter, Ctrl+Z, Ctrl+Shift+Z.
    let table = [
        ("Amount", "3", [Amount, Amount, Amount, Amount, Amount]),
        ("the note", "", [OWN, Note, Stays, OWN, OWN]),
        ("Lookup", "", [OWN, Stays, Stays, Stays, Stays]),
        ("Trackers", "", [OWN, Stays, Stays, Stays, Stays]),
        ("the roster", "", [PAGE, Roster, Roster, Roster, Roster]),
        ("Escape", "", [PAGE, Roster, Roster, Roster, Roster]),
        ("a button", "", [Amount, Amount, Amount, Amount, Amount]),
        ("Current HP", "9", [Stays, Amount, Amount, Stays, Stays]),
        ("Temporary HP", "4", [Stays, Amount, Amount, Stays, Stays]),
        ("Short note", "Red", [Stays, Amount, Amount, Stays, Stays]),
        ("Note", "Holds it", [Stays, Amount, Amount, Stays, Stays]),
        ("a total", "15", [Stays, Amount, Amount, Stays, Stays]),
        (
            "a total in its row",
            "16",
            [Amount, Amount, Amount, Stays, Stays],
        ),
        ("Effect", "slow", [Amount, GONE, Amount, Stays, Stays]),
        (
            "Other effect",
            "hasty",
            [Stays, Amount, Amount, Stays, Stays],
        ),
        ("the conditions", "", [Amount, Amount, Amount, Stays, Stays]),
        (
            "Short note after the note",
            "Blue",
            [Stays, Note, Note, Stays, Stays],
        ),
        (
            "Current HP after the roster",
            "8",
            [Stays, Roster, Roster, Stays, Stays],
        ),
        (
            "the conditions after the roster",
            "",
            [Roster, Roster, Roster, Stays, Stays],
        ),
        (
            "a button after the roster",
            "",
            [PAGE, Roster, Roster, Roster, Roster],
        ),
    ];
    let mut shell = Shell::sized("keyboard-after-an-act", Seed::Campaign, 1920.0, 1080.0);
    open_saved(&mut shell, RUN);
    shell.press("ctrl-j");
    shell.click_through(&["New session", "Create session", "Back to fight"]);
    let focus = |shell: &mut Shell| shell.read_window(Window::focused);
    let done = |shell: &mut Shell| shell.read_run(|run| (run.step_count(), run.current()));
    let mut wrong = Vec::new();
    for (row, typed, after) in table {
        let acts = ["enter", "press", "ctrl-enter", "ctrl-z", "ctrl-shift-z"];
        for (act, then) in acts.into_iter().zip(after) {
            if let Never(_) = then {
                continue;
            }
            // A step for Ctrl+Z, and one for Ctrl+Shift+Z.
            on_run(&mut shell, |run| {
                run.page.show(Panel::Reference);
                run.run_command(Command::Condition(index_in(run, HERO), "Bless".into()));
                let key = run.rows()[index_in(run, CASTER)].key.clone();
                run.type_in(&key, Field::Tag, &row[..row.len().min(12)]);
                if act == "ctrl-shift-z" {
                    run.undo();
                }
            });
            if !shell.notes_open() {
                shell.press("ctrl-j");
            }
            shell.click(CASTER);
            shell.press("ctrl-a backspace");
            let (place, before) = row.split_once(" after ").unwrap_or((row, ""));
            if place == "the note" || before == "the note" {
                shell.update_and_notify(|root| root.app.sessions.return_focus_to_note());
            }
            if place == "the roster" || before == "the roster" {
                let blank = sessions::run_blank(&mut shell);
                shell.click_at(blank);
            }
            let (note, was) = (focus(&mut shell), done(&mut shell));
            let mut at = None;
            shell.hurry(|shell| {
                match place {
                    "Amount" | "the note" | "the roster" => {}
                    "Escape" => shell.press("escape"),
                    "Lookup" => shell.press("ctrl-k"),
                    "Trackers" => shell.press("ctrl-t"),
                    "a button" if before.is_empty() => shell.press("5 tab"),
                    "a button" => shell.press("tab"),
                    "Effect" => shell.press("e"),
                    "a total in its row" => {
                        shell.click(&format!("Change initiative for {CASTER}"));
                    }
                    "the conditions" => {
                        shell.click("id:run-dock-conditions");
                        shell.press("down");
                    }
                    "Other effect" => {
                        shell.press("c");
                        shell.click(place);
                    }
                    "a total" => shell.click("Edit"),
                    "Short note" => {
                        shell.click_through(&["Edit", &format!("Short note for {CASTER}")]);
                    }
                    _ => shell.click_through(&["Edit", place]),
                }
                at = focus(shell);
                match act {
                    "press" => {
                        let edits = shell.has_target("Set short note");
                        shell.click(match place {
                            "the conditions" | "Other effect" => "Prone",
                            _ if edits => "Set short note",
                            _ => "id:run-dock-conc",
                        });
                    }
                    "enter" => {
                        if !typed.is_empty() {
                            shell.press("ctrl-a");
                            shell.type_text(typed);
                        }
                        shell.press(act);
                    }
                    _ => shell.press(act),
                }
            });
            let now = focus(&mut shell);
            let names = shell.focused_names();
            let there = match then {
                Stays if act == "press" => names.iter().any(|name| name.starts_with("Concentrat")),
                Stays => now == at,
                Note => now == note,
                Roster => shell.read_root_window(|root, window, _| {
                    let list = root.pages.run.roster_focus.as_ref();
                    root.focus.is_focused(window)
                        || list.is_some_and(|list| list.is_focused(window))
                }),
                _ => names.iter().any(|name| name == "Amount"),
            };
            let acted = done(&mut shell) != was;
            if !acted || !there {
                let kept = now == at;
                wrong.push(format!(
                    "{row}, {act}: {then:?}, acted {acted}, kept {kept}, now {names:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // Escape leaves Amount for the note, and the turn after it at once leaves the DM there.
    on_run(&mut shell, |run| run.page.show(Panel::Reference));
    if !shell.notes_open() {
        shell.press("ctrl-j");
    }
    let on_turn = shell.read_run(|run| run.current().unwrap());
    let others = [WOLF, OTHER, CASTER].into_iter();
    let mut others = others.filter(|name| index(&mut shell, name) != on_turn);
    let other = others.next().unwrap();
    drop(others);
    shell.click(other);
    shell.hurry(|shell| {
        shell.press("3 enter escape ctrl-enter");
        shell.type_text("he dies");
    });
    let note = sessions::note_words(&mut shell);
    assert!(note.contains("he dies"), "a turn after Escape: {note}");

    // An act on the strip of another page asks for no place in the fight: the DM comes back to the
    // line of the note. With no panel beside the fight, a turn goes to Amount.
    for (act, words) in [
        ("id:run-strip-next-turn", "rain"),
        ("id:run-strip-undo", "hail"),
    ] {
        shell.click(CASTER);
        shell.expect_focus("Amount");
        shell.show_page(Page::World);
        shell.click(act);
        shell.update_and_notify(|root| root.app.sessions.return_focus_to_note());
        shell.type_text(words);
        shell.show_page(Page::Run);
        shell.type_text(" falls");
        let note = sessions::note_words(&mut shell);
        assert!(note.contains(&format!("{words} falls")), "{act}: {note}");
    }
    shell.press("ctrl-j");
    assert!(!shell.notes_open());
    for acts in [&["next-turn"][..], &["next-turn", "undo"]] {
        shell.show_page(Page::World);
        for act in acts {
            shell.click(&format!("id:run-strip-{act}"));
        }
        shell.show_page(Page::Run);
        shell.expect_focus("Amount");
    }
}

#[test]
fn keys_go_to_the_pane_that_has_them() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    let mut now = turn(&mut shell);
    let mut moves = |shell: &mut Shell, wanted: bool, why: &str| {
        let next = turn(shell);
        assert_eq!(next != now, wanted, "{why}");
        now = next;
    };
    // Ctrl+Enter is the next turn from each panel beside the fight, and the keyboard stays there.
    // A wide window has room to show the key.
    shell.resize(3840.0, 2160.0);
    let key = |shell: &mut Shell| {
        let next = shell.bounds("Next turn").unwrap();
        let key = shell.text_bounds(|words| words == "Ctrl+Enter");
        assert!(
            key.is_some_and(|key| next.contains(&key.center())),
            "the key shows"
        );
    };
    shell.screen_reader();
    shell.press("ctrl-k");
    key(&mut shell);
    let hint = |shell: &mut Shell| shell.accessible("Button", EFFECT)["description"].clone();
    assert_eq!(
        hint(&mut shell),
        "Pin words to this row, such as Bless 10 rounds"
    );
    shell.type_text("fire");
    shell.press("ctrl-enter");
    moves(&mut shell, true, "from the search of Lookup");
    shell.type_text("ball");
    assert_eq!(shell.lookup_query(), "fireball");
    shell.press("enter tab ctrl-enter");
    moves(&mut shell, true, "from the text of Lookup");
    shell.press("ctrl-t ctrl-enter");
    moves(&mut shell, true, "from Trackers");
    key(&mut shell);
    shell.resize(1200.0, 800.0);
    shell.press("ctrl-k");
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("ctrl-enter");
    moves(&mut shell, true, "from the page beside Lookup");
    assert!(shell.lookup_open());
    // E opens Effect in the head beside Lookup, and the keyboard goes there from Amount.
    shell.click("Amount");
    shell.type_text("9");
    assert_eq!(
        hint(&mut shell),
        "Pin words to this row, such as Bless 10 rounds (E)"
    );
    let held = aim(&mut shell);
    let (from, before) = (shell.read_window(Window::focused), row_now(&mut shell));
    shell.press("e");
    assert_ne!(shell.read_window(Window::focused), from, "Effect has it");
    shell.type_text("slow");
    shell.press("enter");
    let after = row_now(&mut shell);
    assert_eq!(after.1, before.1, "Enter deals nothing");
    assert!(!before.0.contains("slow") && after.0.contains("slow"));
    assert_eq!(aim(&mut shell), held);
    shell.click("Amount");
    shell.press("ctrl-a backspace");
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    assert!(shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open());
    assert!(shell.read_root_window(|root, window, _| root.focus.is_focused(window)));
    // F6 goes to the panel beside the roster and back to the same control.
    shell.click(CASTER);
    let focus = |shell: &mut Shell| shell.read_window(Window::focused);
    let control = focus(&mut shell);
    shell.press("f6");
    assert_ne!(focus(&mut shell), control);
    shell.press("shift-f6");
    assert_eq!(focus(&mut shell), control);
    shell.press("f1");
    assert!(shell.shows_text("Shift+F10 or Menu"));
    shell.press("escape");

    // With no note in the panel, the DM's words go nowhere. They are no commands of the fight.
    shell.press("ctrl-j");
    shell.expect_words("No session yet.");
    let steps = shell.read_run(Run::step_count);
    for place in ["the page", "Damage"] {
        if place == "Damage" {
            shell.click("Amount");
            shell.press("tab");
            shell.expect_focus(place);
        } else {
            let blank = sessions::run_blank(&mut shell);
            shell.click_at(blank);
        }
        let before = (aim(&mut shell), panel(&mut shell));
        assert_eq!(
            hint(&mut shell),
            "Pin words to this row, such as Bless 10 rounds"
        );
        shell.type_text("he came if a");
        assert_eq!((aim(&mut shell), panel(&mut shell)), before, "{place}");
        let open = shell.read_run(|run| run.page.effect_open.clone());
        assert_eq!(
            (open, shell.read_run(Run::step_count)),
            (None, steps),
            "{place}"
        );
    }
    // A letter with Alt is still a key of the fight.
    let temp = |shell: &mut Shell| row(shell, CASTER).temporary_hp;
    shell.click(CASTER);
    shell.replace_in("Amount", "50");
    shell.press("alt-t");
    assert_eq!(temp(&mut shell), 50, "Alt+T with no note");
    on_run(&mut shell, Run::undo);
    shell.press("ctrl-enter");
    moves(&mut shell, true, "from Notes with no note");
    // Beside a note, an act leaves the keyboard where the DM used it.
    shell.click_through(&["New session", "Create session", "Back to fight"]);
    if !shell.notes_open() {
        shell.press("ctrl-j");
    }
    shell.update_and_notify(|root| root.app.sessions.gv_note_set("## What happened\n\n"));
    shell.press("ctrl-end");
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("ctrl-down");
    shell.type_text("c");
    assert!(sessions::note_words(&mut shell).ends_with('c'));
    shell.press("backspace");
    let words = sessions::note_words(&mut shell);
    shell.click(CASTER);
    shell.replace_in("Amount", "50");
    shell.press("alt-t");
    assert_eq!(temp(&mut shell), 50, "Alt+T beside a note");
    shell.expect_focus("Amount");
    shell.press("ctrl-z");
    assert_eq!(temp(&mut shell), 0, "Ctrl+Z is the fight's");
    let left = hp(&mut shell, CASTER);
    shell.press("ctrl-a 3 enter 4 enter");
    assert_eq!(hp(&mut shell, CASTER), left - 7, "two amounts");
    shell.press("5 shift-enter 6");
    assert_eq!(hp(&mut shell, CASTER), left - 2, "Heal");
    shell.click("Damage");
    assert_eq!(hp(&mut shell, CASTER), left - 8, "a press on the button");
    shell.expect_focus("Amount");
    // A wide window has room for Conditions and the note.
    shell.resize(1920.0, 1080.0);
    shell.press("c space");
    assert_eq!(
        panel(&mut shell),
        Panel::Conditions,
        "C is a key of the fight"
    );
    let first = states(&mut shell, CASTER);
    shell.press("space");
    assert_ne!(states(&mut shell, CASTER), first, "Space again on it");
    let condition = focus(&mut shell);
    shell.press("ctrl-z");
    assert_eq!(states(&mut shell, CASTER), first, "Ctrl+Z from the list");
    assert_eq!(focus(&mut shell), condition);
    shell.press("escape");
    shell.expect_focus("Amount");
    shell.resize(1200.0, 800.0);
    shell.press("ctrl-enter");
    moves(&mut shell, true, "from Amount");
    shell.expect_focus("Amount");
    assert_eq!(sessions::note_words(&mut shell), words);
    // The words of the DM in the roster still go to the note, also after a turn.
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("ctrl-enter");
    moves(&mut shell, true, "from the roster");
    shell.type_text("n");
    shell.press("enter");
    shell.type_text("/");
    moves(&mut shell, false, "a letter beside Notes is the note's");
    let now = sessions::note_words(&mut shell);
    assert!(now.contains("What happened\n\nn\n"), "{now:?}");
    shell.expect_bounds("Link picker", "the link picker is open");
    shell.click("Next turn");
    moves(&mut shell, false, "the press closes the picker first");
    shell.click("Next turn");
    moves(&mut shell, true, "the next press moves the turn");
    // Ctrl+Enter goes on from the note. Its words and its caret stay.
    shell.press("ctrl-end");
    shell.type_text("Rai");
    let words = sessions::note_words(&mut shell);
    assert!(words.ends_with("Rai"), "{words}");
    shell.press("ctrl-enter");
    moves(&mut shell, true, "Ctrl+Enter moves the turn from the note");
    assert_eq!(sessions::note_words(&mut shell), words);
    shell.type_text("n");
    assert_eq!(sessions::note_words(&mut shell), format!("{words}n"));
    // After a pick the DM goes on: the key moves the turn, and the new link stays closed.
    shell.type_text(" [[cinder wolf");
    shell.press("enter");
    let words = sessions::note_words(&mut shell);
    assert!(words.ends_with("Rain [[Cinder Wolf]]"), "{words}");
    shell.press("ctrl-enter");
    moves(&mut shell, true, "Ctrl+Enter after a pick moves the turn");
    assert!(shell.notes_open() && !shell.lookup_open());
    assert_eq!(sessions::note_words(&mut shell), words);
    // A lookup can cover a note without ending the edit. Undo still belongs to that note.
    assert!(shell.read_run(Run::has_undo));
    let steps = shell.read_run(Run::step_count);
    for close in ["escape", "ctrl-w", "Close Lookup"] {
        assert!(sessions::note_has_keyboard(&mut shell, true));
        shell.press("ctrl-end");
        shell.type_text(".");
        assert_eq!(sessions::note_words(&mut shell), format!("{words}."));
        shell.press("ctrl-k");
        shell.expect_focus(crate::lookup::SEARCH_NAME);
        shell.expect_unclipped("Notes (waiting)");
        match close {
            "Close Lookup" => shell.click(close),
            _ => shell.press(close),
        }
        shell.expect_unclipped("Note text");
        let in_note = sessions::note_has_keyboard(&mut shell, true);
        shell.press("ctrl-z");
        shell.settle();
        assert_eq!(
            shell.read_run(Run::step_count),
            steps,
            "{close} undid a turn"
        );
        assert!(in_note, "{close} left the keyboard outside the note");
        assert_eq!(sessions::note_words(&mut shell), words, "{close}");
    }
    // In the link Ctrl+Enter opens Lookup. X11 can send another down before release.
    shell.press("ctrl-end left left left");
    shell.key_down("ctrl-enter");
    assert!(shell.lookup_open());
    shell.expect_entry("Cinder Wolf", "the link under the caret");
    moves(&mut shell, false, "Ctrl+Enter follows the link");
    shell.key_down("ctrl-enter");
    shell.key_up("ctrl-enter");
    moves(&mut shell, false, "held Ctrl+Enter must not move the turn");
    shell.press("ctrl-j ctrl-end");
    // A deliberate move to the fight while Lookup is open must survive its close.
    shell.press("ctrl-k");
    shell.click("Amount");
    shell.expect_focus("Amount");
    shell.press("ctrl-w");
    shell.expect_unclipped("Note text");
    shell.expect_focus("Amount");
    // The rail can close an edited note without keeping the next key.
    shell.click("id:nav-notes");
    shell.expect_focus("Amount");
    shell.press("ctrl-j ctrl-end");
    shell.type_text(" at dusk");
    shell.click("id:nav-notes");
    shell.expect_focus("Amount");
    shell.press("ctrl-j");
    assert!(sessions::note_words(&mut shell).ends_with(" at dusk"));
    // The click on a target gives the keyboard to Amount, so F and H record its save.
    shell.click(CASTER);
    shell.press("ctrl-2");
    shell.click(HERO);
    let keys = "1 target. Click more. Brannoch Vale: F failed, H saved.";
    shell.expect_words(keys);
    // The hint names no key that is a letter for the note.
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    assert!(!shell.shows_text(keys));
    shell.click("Amount");
    shell.expect_words(keys);
    shell.press("f");
    let failed = shell.read_run(|run| run.save_ruled(index_in(run, HERO)));
    assert!(failed, "F is a key of the fight beside Notes");
    shell.expect_focus("Amount");
    // Escape puts the save aside, and the next words are still the note's.
    shell.press("escape");
    assert!(shell.read_run(|run| run.armed().is_none()));
    let fight = |shell: &mut Shell| {
        let effect = shell.read_run(|run| run.page.effect_open.clone());
        (aim(shell), panel(shell), effect)
    };
    let before = fight(&mut shell);
    let goes = |shell: &mut Shell, words: &str, from: &str| {
        shell.type_text(words);
        let note = sessions::note_words(shell);
        assert!(note.contains(words), "from {from}: {note}");
        assert_eq!(fight(shell), before, "from {from}");
    };
    goes(&mut shell, "cole", "the page");
    // A button is no command for a letter.
    shell.click("Amount");
    shell.press("tab");
    shell.expect_focus("Damage");
    goes(&mut shell, "escaped", "a button");
    // Escape leaves Amount for the note in each state of the fight, and does what it did there.
    shell.resize(1920.0, 1080.0);
    let on_turn = shell.read_run(|run| run.current().unwrap());
    let other = [WOLF, OTHER].into_iter();
    let other = other.filter(|name| index(&mut shell, name) != on_turn);
    let other = Vec::from_iter(other)[0];
    let escape = |shell: &mut Shell, words: &str, from: &str| {
        shell.press("escape");
        let before = fight(shell);
        shell.type_text(words);
        let note = sessions::note_words(shell);
        assert!(note.contains(words), "from {from}: {note}");
        assert_eq!(fight(shell), before, "from {from}");
    };
    shell.click(other);
    shell.press("3 enter");
    shell.expect_focus("Amount");
    escape(&mut shell, "he dies", "a creature that is not on turn");
    shell.click(other);
    shell.type_text("4");
    // A number or a sign that begins outside Amount is a part of the words.
    escape(&mut shell, "2 chased", "a number");
    let waits = shell.read_run(|run| run.unapplied(index_in(run, other)));
    assert_eq!(waits.as_deref(), Some("4 damage"), "the number waits");
    on_run(&mut shell, |run| run.settle_unapplied(None, false));
    shell.click_through(&["Log", "Amount"]);
    escape(&mut shell, "- they came", "Amount beside the Log");
    shell.click("Amount");
    shell.press("escape");
    let aims = fight(&mut shell);
    shell.press("2 space c");
    let note = sessions::note_words(&mut shell);
    assert!(note.contains("2 c"), "the space bar: {note}");
    assert_eq!(fight(&mut shell), aims, "the space bar aims at nothing");
    // The DM takes back a number that began in the list: the keyboard stays in Amount, and the next
    // words are still for the note.
    let begins = |shell: &mut Shell, keys: &str, left: &str| {
        shell.click("Amount");
        shell.press("escape");
        shell.press(keys);
        shell.expect_focus("Amount");
        let now = shell.read_run(|run| (run.amount().to_owned(), run.amount_is_words()));
        assert_eq!(now, (left.to_owned(), true), "after {keys}");
    };
    let ends = |shell: &mut Shell, words: &str, whole: &str| {
        let acts = |shell: &mut Shell| {
            let ((targets, halves, _), panel, effect) = fight(shell);
            (targets, halves, panel, effect)
        };
        let before = acts(shell);
        shell.hurry(|shell| shell.type_text(words));
        let note = sessions::note_words(shell);
        assert!(note.contains(whole), "{whole}: {note}");
        assert_eq!(acts(shell), before, "{whole}");
    };
    begins(&mut shell, "3 backspace", "");
    ends(&mut shell, "they left", "they left");
    begins(&mut shell, "3 backspace 4", "4");
    ends(&mut shell, " rats", "4 rats");
    let here = |run: &Run| (run.state().here().count(), run.step_count());
    let before = shell.read_run(here);
    begins(&mut shell, "1 2 ctrl-a delete delete", "");
    assert_eq!(shell.read_run(here), before, "Delete is a key of the field");
    shell.press("ctrl-z");
    assert_eq!(shell.read_run(|run| run.amount().to_owned()), "12");
    assert_eq!(shell.read_run(here), before, "Ctrl+Z is a key of the field");
    // The field selects again what it had selected.
    shell.press("end");
    ends(&mut shell, " came", "12 came");
    // A key that goes to a target makes it a number of the fight.
    shell.click("Amount");
    shell.press("escape 8 ctrl-down space");
    let targets = shell.read_run(Run::targets);
    assert_eq!(targets.len(), 2, "Space adds the target");
    let lives = |shell: &mut Shell| {
        let life = |run: &Run, row: &usize| run.rows()[*row].hp().unwrap();
        shell.read_run(|run| Vec::from_iter(targets.iter().map(|row| life(run, row))))
    };
    let before = lives(&mut shell);
    shell.press("enter");
    let after = lives(&mut shell);
    assert!(
        before.iter().zip(&after).all(|(was, now)| now < was),
        "8 damage"
    );
    on_run(&mut shell, Run::undo);
    shell.press("ctrl-a backspace");
    shell.click(CASTER);
    shell.press("ctrl-2");
    escape(&mut shell, "a fire", "an action with no target");
    // A button borrows the keyboard, and Ctrl+Z leaves it in Amount: a letter is the fight's.
    let words = sessions::note_words(&mut shell);
    let in_amount = |shell: &mut Shell, from: &str| {
        shell.press("c");
        assert_eq!(panel(shell), Panel::Conditions, "{from}");
        shell.press("escape");
        shell.expect_focus("Amount");
    };
    begins(&mut shell, "3 backspace", "");
    shell.click("Amount");
    in_amount(&mut shell, "a press into the empty Amount");
    shell.press("5");
    in_amount(&mut shell, "a number that began in Amount");
    assert_eq!(shell.read_run(|run| run.amount().to_owned()), "5");
    shell.press("ctrl-a backspace");
    in_amount(&mut shell, "a number that began in Amount and is gone");
    shell.click(other);
    shell.click("Concentrate");
    in_amount(&mut shell, "a button of the card");
    shell.press("ctrl-enter ctrl-z");
    in_amount(&mut shell, "Ctrl+Z of a turn");
    shell.press("ctrl-shift-z");
    in_amount(&mut shell, "Ctrl+Shift+Z");
    shell.press("ctrl-z");
    moves(&mut shell, false, "Undo of the same turn");
    assert_eq!(sessions::note_words(&mut shell), words);
    escape(&mut shell, "rain", "Amount after Ctrl+Z");
    shell.resize(1200.0, 800.0);
    // On a link the key is the note's.
    let link = "## What happened\n\n[[No such note]]";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(link));
    shell.press("ctrl-end left left left ctrl-enter");
    moves(&mut shell, false, "Ctrl+Enter opens the link at the caret");
    shell.expect_bounds("Choose existing", "a link to no note asks");
    shell.press("ctrl-enter");
    moves(&mut shell, false, "the picker of the note has the keyboard");
    shell.press("escape escape escape");
    assert!(!shell.notes_open());
    shell.press("ctrl-enter");
    moves(&mut shell, true, "Ctrl+Enter works after Notes");
    let blank = sessions::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("3 backspace");
    assert!(shell.read_run(Run::amount_is_words), "it began outside");
    shell.press("c");
    assert_eq!(panel(&mut shell), Panel::Conditions, "with Notes closed");
    shell.press("escape");

    // One press on Amount closes the values of a filter and takes the keyboard.
    shell.press("ctrl-k");
    shell.type_text("type:");
    let values = shell.has_target("Type choices") || shell.shows_text("No matching values.");
    assert!(values, "the values of the filter show");
    shell.click("Amount");
    shell.type_text("9");
    assert_eq!(aim(&mut shell).2, "9", "the search does not get the number");
    // The key from the note leaves the number on its creature, as the key on the page does.
    shell.press("ctrl-j ctrl-end enter ctrl-enter");
    moves(
        &mut shell,
        true,
        "Ctrl+Enter from the note, with a number that waits",
    );
    let waits = shell.read_run(|run| run.unapplied_note());
    assert!(waits.is_some_and(|words| words.contains("9 damage for")));

    // A press in Trackers takes the keyboard there. Undo takes the act that its result names.
    race_in_play(&mut shell);
    let clock = |shell: &mut Shell| value(shell, "race_clock", None);
    shell.press("ctrl-t");
    shell.click(CASTER);
    shell.click("Enter room");
    shell.expect_focus("Enter room");
    shell.expect_unclipped("Undo: Enter room");
    assert_eq!(clock(&mut shell), 10);
    shell.press("ctrl-z");
    assert_eq!(clock(&mut shell), 0, "the act on screen needs one press");
    moves(&mut shell, false, "the fight stays");
    shell.press("ctrl-shift-z");
    assert_eq!(clock(&mut shell), 10);
    // The latest act goes first, also when it is a turn.
    shell.click("Next turn");
    moves(&mut shell, true, "a turn after the tracker");
    shell.click("Find a tracker");
    shell.press("ctrl-z");
    moves(&mut shell, true, "Undo of the turn from Trackers");
    assert_eq!(clock(&mut shell), 10);
    shell.press("ctrl-z");
    moves(&mut shell, false, "then the tracker");
    assert_eq!(clock(&mut shell), 0);
    shell.press("ctrl-shift-z ctrl-shift-z");
    moves(&mut shell, true, "Redo of both");
    assert_eq!(clock(&mut shell), 10);
    // From the roster the keys are the fight's, and in the note they are the note's.
    shell.click("Enter room");
    shell.click(CASTER);
    shell.press("ctrl-z");
    moves(&mut shell, true, "Undo from the roster");
    assert_eq!(clock(&mut shell), 20);
    // With Trackers hidden, the first press names the act.
    shell.press("ctrl-k ctrl-z");
    shell.expect_contains("Press again to undo.");
    assert_eq!(clock(&mut shell), 20);
    shell.press("ctrl-z");
    assert_eq!(clock(&mut shell), 10);
    moves(&mut shell, false, "Undo from Lookup");
    shell.press("ctrl-j ctrl-end");
    let words = sessions::note_words(&mut shell);
    shell.type_text("x");
    shell.press("ctrl-z");
    assert_eq!(sessions::note_words(&mut shell), words);
    moves(&mut shell, false, "Undo in the note");
    assert_eq!(clock(&mut shell), 10);
}
