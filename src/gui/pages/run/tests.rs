//! The run's screenshots and interaction tests. Captures are named after the scenarios' steps
//! (`encounter-run__04-participant-selected__1200x800`), so they pair with the reference
//! captures.
use super::test_open::{open_saved, start};
use crate::Page;
use crate::encounter_run::{Command, Panel, Phase};
use crate::fixtures::{GROUP_GOBLINS, RUN, Seed};
use crate::gui::harness::{Query, Shell};
use crate::gui::kit::probe::names;
use crate::gui::theme::{Type, TypeFace as _};
use gpui::px;

pub(super) fn current_name(shell: &mut Shell) -> Option<String> {
    shell.read_app(|app| {
        let run = app.encounters.run()?;
        run.current()
            .map(|at| run.state().participants[at].name.clone())
    })
}

fn participant(shell: &mut Shell, name: &str) -> crate::encounter_run::Participant {
    shell.read_app(|app| {
        app.encounters
            .run()
            .and_then(|run| {
                run.state()
                    .participants
                    .iter()
                    .find(|p| p.name == name)
                    .cloned()
            })
            .unwrap_or_else(|| panic!("no participant {name}"))
    })
}

fn toggle_target(shell: &mut Shell, name: &str) {
    let at = shell.bounds(name).unwrap().center();
    shell.click_at_with(
        at,
        gpui::Modifiers {
            control: true,
            ..Default::default()
        },
    );
}

fn fight_input(shell: &mut Shell) -> (usize, Option<usize>, String, usize) {
    shell.read_run(|run| {
        (
            run.page.selected(),
            run.current(),
            run.amount().to_owned(),
            run.step_count(),
        )
    })
}

/// The live run: Next turn by click and by key, a selection, damage typed in Amount, a
/// condition and its Undo.
#[test]
fn encounter_run_live() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.update_app(|app| {
        if let Some(run) = app.encounters.run_mut() {
            run.simulate_fresh_live_history();
        }
    });
    shell.capture("encounter-run__02-live-with-no-history__1200x800");
    let before = current_name(&mut shell);
    shell.click("Next turn");
    let after = current_name(&mut shell);
    assert!(
        before.is_some() && before != after,
        "Next turn moves the turn: {before:?} then {after:?}"
    );
    shell.capture("encounter-run__03-next-turn__1200x800");

    // A click selects a row; the keyboard goes to Amount, so digits and Enter damage it.
    shell.click("Ember Cultist");
    assert_eq!(
        shell.read_run(|run| { run.state().participants[run.page.selected()].name.clone() }),
        "Ember Cultist"
    );
    shell.capture("encounter-run__04-participant-selected__1200x800");
    let hp = participant(&mut shell, "Ember Cultist").hp().unwrap();
    shell.type_text("=5");
    shell.press("shift-enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp));
    assert!(shell.read_run(|run| run.amount() == "=5" && run.amount_refusal().is_some()));
    shell.press("escape");
    assert!(shell.read_run(|run| run.amount().is_empty() && run.amount_refusal().is_none()));
    shell.expect_unclipped("Selected: Ember Cultist");
    shell.type_text("7");
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    shell.capture("encounter-run__05-hp-changed__1200x800");
    let hint = |shell: &mut Shell| {
        let undo = shell.expect_unclipped("id:run-undo");
        shell.texts().into_iter().find_map(|(words, bounds)| {
            (undo.contains(&bounds.center()) && matches!(words.as_str(), "U" | "Ctrl+Z"))
                .then_some(words)
        })
    };
    let amount = hint(&mut shell);
    shell.click("Dice");
    let dice = hint(&mut shell);
    shell.update_and_notify(|root| {
        root.app.encounters.run_mut().unwrap().page.focus =
            Some(crate::encounter_run::FocusTarget::Roster)
    });
    let roster = hint(&mut shell);
    assert_eq!(
        (amount.as_deref(), dice.as_deref(), roster.as_deref()),
        (Some("U"), None, Some("Ctrl+Z")),
        "show only a working fight Undo shortcut"
    );
    shell.click("Amount");
    let undo = shell.expect_unclipped("id:run-undo");
    shell.click("id:run-undo");
    let redo = shell.read_run(|run| run.redo_label().expect("damage to redo"));
    let button = shell.expect_unclipped(&redo);
    assert!(
        button.intersect(&undo).is_empty(),
        "Redo {button:?} replaced Undo {undo:?}"
    );
    assert_eq!(shell.expect_unclipped("id:run-undo").right(), undo.right());
    shell.capture("encounter-run__05a-redo__1200x800");
    shell.click(&redo);
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    shell.click("Ember Cultist");
    // A leading sign is the verb, and a sum is its total: +3 heals, 1+2 deals 3. Words that
    // do not read stay in Amount, and the dock says why.
    shell.type_text("+3");
    let heal = shell.expect_unclipped("Heal");
    assert!(
        shell
            .texts()
            .iter()
            .any(|(text, rect)| text == "Enter" && heal.contains(&rect.center())),
        "Enter follows the plus sign"
    );
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 4));
    shell.type_text("1+2");
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    shell.type_text("5-");
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    assert_eq!(shell.read_run(|run| run.amount().to_owned()), "5-");
    let refused = |shell: &mut Shell| {
        shell.has_text(|text| text.contains("Splat cannot read \u{201c}5-\u{201d}."))
    };
    assert!(
        refused(&mut shell),
        "the dock says why: {:?}",
        shell.texts()
    );
    shell.capture("encounter-run__05b-amount-refused__1200x800");
    shell.press("backspace backspace");
    assert!(!refused(&mut shell), "the reason ends with its words");
    let card = shell.expect_unclipped("Init +1").top();
    shell.type_text("3");
    for text in ["+5", "-7", "−7", "=20"] {
        shell.update(|root, window, cx| window.focus(&root.focus, cx));
        shell.type_text(text);
        assert_eq!(
            shell.read_run(|run| run.amount().to_owned()),
            text,
            "sign outside Amount"
        );
    }
    assert!(shell.shows_text("Enter sets current HP."));
    assert_eq!(shell.expect_unclipped("Init +1").top(), card);
    shell.press("ctrl-a backspace");
    // Pasted words stay as they are, and Enter refuses what does not read: a point, a space
    // inside a number, a digit of another script. No HP and no step change.
    let steps = shell.read_app(|app| app.encounters.run().unwrap().step_count());
    for pasted in ["1.5", "1 2", "\u{ff11}2"] {
        shell.update(|_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(pasted.into()));
        });
        shell.press("ctrl-v enter");
        assert_eq!(
            shell.read(|root| root.app.encounters.run().unwrap().amount().to_owned()),
            pasted,
            "the words as pasted"
        );
        assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
        assert_eq!(
            shell.read(|root| root.app.encounters.run().unwrap().step_count()),
            steps
        );
        shell.press("ctrl-a backspace");
    }
    // The ½ mark acts on the mark only: the targets stay, and only its row's half changes.
    let other = shell.read_run(|run| {
        run.state()
            .order
            .iter()
            .map(|i| run.state().participants[*i].name.clone())
            .find(|name| name != "Ember Cultist")
            .unwrap()
    });
    toggle_target(&mut shell, &other);
    let targets = |shell: &mut Shell| {
        shell.read_run(|run| {
            (
                run.page.also().clone(),
                run.page.halved().clone(),
                run.page.selected(),
            )
        })
    };
    let (also, _, selected) = targets(&mut shell);
    assert_eq!(also.len(), 1, "Ctrl+click adds {other} as a target");
    // The mark has its own place in the row: it covers neither the initiative nor the name.
    let mark = shell.bounds("Half damage for Ember Cultist").unwrap();
    shell.screen_reader();
    let half = |shell: &mut Shell| {
        shell.accessible("CheckBox", "Half damage for Ember Cultist")["toggled"].clone()
    };
    assert_eq!(half(&mut shell), "False");
    let number = shell.bounds("Initiative of Ember Cultist").unwrap();
    let name = shell.bounds("Name of Ember Cultist").unwrap();
    for (covered, under) in [("the initiative", number), ("the name", name)] {
        assert!(
            !mark.intersects(&under),
            "the ½ mark is clear of {covered}: {mark:?} and {under:?}"
        );
    }
    shell.drag(mark.center(), name.center());
    assert_eq!(
        targets(&mut shell),
        (also.clone(), Default::default(), selected),
        "a press released outside the half mark cannot select its row"
    );
    shell.click("Half damage for Ember Cultist");
    assert_eq!(
        targets(&mut shell),
        (also.clone(), [selected].into(), selected),
        "the mark halves its row and keeps the targets"
    );
    assert_eq!(half(&mut shell), "True");
    shell.click("Half damage for Ember Cultist");
    assert_eq!(half(&mut shell), "False");
    assert_eq!(targets(&mut shell), (also, Default::default(), selected));
    shell.type_in("Half damage for Ember Cultist", "9");
    toggle_target(&mut shell, &other);
    let preview = shell.shows_text("Enter deals 4 damage to Ember Cultist.");
    shell.press("enter");
    let hit = participant(&mut shell, "Ember Cultist").hp();
    shell.press("u");
    assert_eq!(
        (preview, hit, participant(&mut shell, "Ember Cultist").hp()),
        (true, Some(hp - 11), Some(hp - 7)),
        "the surviving share is previewed, dealt once and undone"
    );
    shell.press("escape");
    shell.click("Ember Cultist");
    // The keyboard does the same: Ctrl+Up moves the keyboard's row and keeps the selection,
    // Space takes that row in or out of the targets, and H gives it half.
    let key_row = |shell: &mut Shell| shell.read_run(|run| run.key_row());
    shell.press("ctrl-up");
    let row = key_row(&mut shell);
    assert_ne!(row, selected, "Ctrl+Up moves the keyboard's row");
    let row_name = shell.read_run(|run| run.state().participants[row].name.clone());
    shell.expect_bounds(
        &format!("Keyboard on {row_name}"),
        "the roster marks the keyboard's row",
    );
    shell.capture("encounter-run__04b-keyboard-row__1200x800");
    assert_eq!(
        targets(&mut shell),
        (Default::default(), Default::default(), selected)
    );
    shell.press("space h");
    assert_eq!(
        targets(&mut shell),
        ([row].into(), [row].into(), selected),
        "Space adds the row, H halves it"
    );
    shell.press("9 c down space");
    let owner = participant(&mut shell, &row_name).shown_name();
    assert!(
        shell.shows_text(&format!("Conditions for {owner}")),
        "the heading names the keyboard row"
    );
    let deafened = participant(&mut shell, &row_name)
        .conditions
        .iter()
        .any(|c| c.name() == "Deafened");
    let pending = fight_input(&mut shell);
    shell.press("i n t");
    assert_eq!(
        fight_input(&mut shell),
        pending,
        "letters in Conditions cannot advance the turn or spend Amount"
    );
    shell.press("g space");
    let grappled = participant(&mut shell, &row_name)
        .conditions
        .iter()
        .any(|c| c.name() == "Grappled");
    shell.press("escape e");
    let recipient = shell.read_run(|run| run.page.effect_open().map(str::to_owned));
    assert_eq!(
        (
            deafened,
            grappled,
            recipient,
            targets(&mut shell),
            fight_input(&mut shell).2
        ),
        (
            true,
            true,
            Some(participant(&mut shell, &row_name).key),
            ([row].into(), [row].into(), selected),
            "9".to_owned()
        ),
        "grid and effect keys edit the outlined row and preserve pending damage"
    );
    shell.press("escape escape space");
    assert_eq!(
        targets(&mut shell),
        (Default::default(), Default::default(), selected)
    );
    let row_state = |shell: &mut Shell| {
        shell.read_run(|run| {
            let p = &run.state().participants[row];
            (p.concentrates(), p.present)
        })
    };
    let (on, here) = row_state(&mut shell);
    shell.press("shift-c");
    assert_eq!(
        row_state(&mut shell),
        (!on, here),
        "Shift+C changes the keyboard row"
    );
    shell.press("shift-c shift-a");
    assert_eq!(
        row_state(&mut shell),
        (on, !here),
        "Shift+A changes the keyboard row"
    );
    shell.press("shift-a");
    assert_eq!(row_state(&mut shell), (on, here));
    shell.click("Ember Cultist");
    // Shift+C marks concentration; damage makes its save due, and Shift+F10 opens the row's
    // menu, where the DM records it. +2 heals the damage back.
    let conc = |shell: &mut Shell| participant(shell, "Ember Cultist").concentrates();
    shell.press("shift-c");
    assert!(conc(&mut shell), "Shift+C marks concentration");
    shell.type_text("2");
    shell.press("enter");
    let due = |shell: &mut Shell| shell.read_run(|run| run.conc_save_dc(selected));
    assert!(due(&mut shell).is_some(), "the damage made a save due");
    // The DC on the row records the save: with no Constitution save in its stat block, it
    // opens the row's menu, as Shift+F10 does. The DM's targets, ½ marks and Amount stay.
    let at = shell.bounds(&other).unwrap().center();
    shell.click_at_with(
        at,
        gpui::Modifiers {
            control: true,
            ..Default::default()
        },
    );
    shell.type_in("Half damage for Ember Cultist", "9");
    let work = |shell: &mut Shell| {
        let amount = shell.read_run(|run| run.amount().to_owned());
        (targets(shell), amount)
    };
    let kept = work(&mut shell);
    assert_eq!(
        (kept.0.0.len(), kept.0.1.len(), kept.1.as_str()),
        (1, 1, "9")
    );
    shell.click("Record the concentration save of Ember Cultist");
    shell.expect_bounds("Save made", "the DC opens the row menu");
    shell.press("escape");
    assert!(!shell.has_target("Save made"));
    assert_eq!(work(&mut shell), kept, "the menu keeps the DM's work");
    shell.press("ctrl-a backspace");
    shell.click("Half damage for Ember Cultist");
    shell.click_at_with(
        at,
        gpui::Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(
        targets(&mut shell),
        (Default::default(), Default::default(), selected)
    );
    // While the menu is open, no run key acts behind it: Ctrl+Z (the menu passes Ctrl keys on)
    // undoes nothing, and Enter picks the menu's choice with the keyboard (Save made) and deals
    // nothing from Amount.
    let before = participant(&mut shell, "Ember Cultist").hp();
    shell.type_text("6");
    shell.press("shift-f10");
    shell.expect_bounds("Save made", "the row menu is open");
    shell.press("ctrl-z");
    assert_eq!(
        participant(&mut shell, "Ember Cultist").hp(),
        before,
        "no Undo behind the menu"
    );
    // F1 opens no Keys panel over the menu: the menu and its pending choice stay.
    shell.press("f1");
    assert!(
        !shell.read_window(crate::gui::keys::open),
        "no Keys panel over the row menu"
    );
    assert!(
        shell.bounds("Save made").is_some() && due(&mut shell).is_some(),
        "F1 kept the row menu and its pending save"
    );
    shell.press("enter");
    shell.expect_no_target("Save made", "the choice closed the menu");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), before);
    assert!(conc(&mut shell), "the save is made, concentration stays");
    shell.press("ctrl-a backspace");
    assert_eq!(shell.read_run(|run| run.conc_save_dc(selected)), None);
    shell.type_text("+2");
    shell.press("enter shift-c");
    assert!(!conc(&mut shell));
    // T replaces temporary HP with the amount; Shift+A marks absent and present again.
    shell.type_text("4");
    shell.press("t");
    assert_eq!(participant(&mut shell, "Ember Cultist").temporary_hp, 4);
    shell.type_text("0");
    shell.press("t shift-a");
    assert!(!participant(&mut shell, "Ember Cultist").present);
    shell.press("shift-a");
    assert!(participant(&mut shell, "Ember Cultist").present);
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    // C opens Conditions with the keyboard on its first toggle.
    shell.press("c");
    assert!(
        shell.read_root_window(|root, window, _| root
            .pages
            .run
            .conditions_focus
            .first()
            .is_some_and(|handle| handle.is_focused(window))),
        "C puts the keyboard in Conditions"
    );
    shell.press("escape");
    shell.click("Ember Cultist");

    // Conditions: the dock opens the tab; a toggle adds one; U takes it back.
    shell.click("id:run-dock-conditions");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    shell.capture("encounter-run__06-condition-tab__1200x800");
    shell.click("Cinder Wolf 1");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    shell.click("Ember Cultist");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    shell.click("Frightened");
    assert!(
        participant(&mut shell, "Ember Cultist")
            .conditions
            .iter()
            .any(|c| c.name() == "Frightened"),
        "the toggle adds Frightened"
    );
    shell.capture("encounter-run__07-condition-added__1200x800");
    // F6 on the live run: from a roster control to the Conditions panel beside it, and back to
    // that same control.
    let pane = |shell: &mut Shell| {
        shell.read_window(|window, _| crate::gui::kit::pane_step::keyboard_pane(window))
    };
    let focused = |shell: &mut Shell| shell.read_window(gpui::Window::focused);
    shell.click("Ember Cultist");
    let (roster, control) = (pane(&mut shell), focused(&mut shell));
    assert!(
        roster.is_some() && control.is_some(),
        "a roster control has the keyboard: {roster:?}"
    );
    shell.press("f6");
    assert_eq!(
        pane(&mut shell).as_deref(),
        Some("column-run_panel"),
        "F6 goes from the roster to the Conditions panel"
    );
    shell.press("shift-f6");
    assert!(
        pane(&mut shell) == roster && focused(&mut shell) == control,
        "Shift+F6 goes back to the roster control it left"
    );
    shell.press("ctrl-up space");
    assert_eq!(
        shell.read_run(|run| run.page.also().len()),
        1,
        "Space targets the keyboard row after F6 returns"
    );
    shell.press("space");
    assert!(shell.read_run(|run| run.page.also().is_empty()));
    let frightened = |shell: &mut Shell| {
        participant(shell, "Ember Cultist")
            .conditions
            .iter()
            .any(|c| c.name() == "Frightened")
    };
    // #1020: Undo checks the run's file before the roster. A sync changes the file: U refuses,
    // says why in the run's footer, and changes nothing.
    let (file, folder) = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        let campaign = app.campaigns.active_campaign().unwrap();
        (run.path().unwrap().to_path_buf(), campaign.path)
    });
    let mut synced: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    synced["name"] = "Bridge Ambush from the sync".into();
    let synced = serde_json::to_vec_pretty(&synced).unwrap();
    let name = file
        .strip_prefix(&folder)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    shell.outside_change_of(&name, &synced, {
        let (file, synced) = (file.clone(), synced.clone());
        move |_| std::fs::read(&file).is_ok_and(|bytes| bytes == synced)
    });
    shell.press("u");
    assert!(frightened(&mut shell), "the refused Undo keeps the roster");
    assert_eq!(
        std::fs::read(&file).unwrap(),
        synced,
        "the file keeps the sync's bytes"
    );
    let refusal = "Nothing was undone for add Frightened on Ember Cultist. The run file changed on \
                   disk. Choose how to keep this run first.";
    assert!(
        shell.has_text(|text| text.contains(refusal)),
        "the reason shows in the run's footer: {:?}",
        shell.texts()
    );
    shell.capture("encounter-run__07b-undo-refused-file-changed__1200x800");
    // The DM keeps this run; then an unrelated note changes on disk (B), and Undo of the
    // condition (A) works: A goes, B's bytes and the earlier damage stay.
    shell.click("Replace the file with this fight");
    let rumours = "Notes/Emberfall Rumours.md";
    let unrelated = format!(
        "{}\nThe bell rang twice at dusk.\n",
        std::fs::read_to_string(folder.join(rumours)).unwrap()
    );
    shell.outside_change_of(rumours, unrelated.as_bytes(), |root| {
        root.app.lookup.index().is_some_and(|index| {
            index
                .at_path(rumours)
                .is_some_and(|at| index.items[at].entry.body.contains("rang twice"))
        })
    });
    shell.press("u");
    assert!(!frightened(&mut shell), "U undoes the condition");
    assert!(
        !shell.has_text(|text| text.contains(refusal)),
        "the refusal ended with its attempt"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(rumours)).unwrap(),
        unrelated,
        "the unrelated note keeps its bytes"
    );
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 7));
    shell.capture("encounter-run__08-undo__1200x800");

    // N is Next turn while nothing else has the keyboard.
    let before = current_name(&mut shell);
    shell.press("escape n");
    let after = current_name(&mut shell);
    assert_ne!(before, after, "N moves the turn");
    shell.capture("encounter-run__09-next-turn-by-keyboard__1200x800");

    // Correct: the well keeps the DM's words while they type, so a cleared Current HP and a
    // new number are one step, one Log line and one Undo step, on Enter.
    shell.click("Ember Cultist");
    shell.click("Correct");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Record);
    shell.click("Correct");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
    shell.click("Correct");
    let counts =
        |shell: &mut Shell| shell.read_run(|run| (run.step_count(), run.state().log.len()));
    let (steps, lines) = counts(&mut shell);
    shell.click("Current HP");
    shell.press("end backspace backspace backspace backspace");
    shell.type_text("9");
    assert_eq!(
        counts(&mut shell),
        (steps, lines),
        "no step while the DM types"
    );
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(9));
    assert_eq!(
        counts(&mut shell),
        (steps + 1, lines + 1),
        "one step and one Log line for the typed number"
    );
    // Both a key and a click apply the number on screen as one command.
    for key in [true, false] {
        let (steps, lines) = counts(&mut shell);
        shell.replace_in("Current HP", "19");
        if key {
            shell.press("up");
        } else {
            shell.click("Increase Current HP");
        }
        assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(20));
        assert_eq!(counts(&mut shell), (steps + 1, lines + 1));
        shell.click("id:run-undo");
        assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(9));
    }
    // A tag in combat: Correct's Tag sets it by one step, and the roster shows it with the
    // name, clear of the initiative.
    shell.type_in("Tag for Ember Cultist", "Blue");
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").tag, "Blue");
    let tagged = shell.bounds("Name of Ember Cultist · Blue");
    let number = shell.bounds("Initiative of Ember Cultist").unwrap();
    assert!(
        tagged.is_some_and(|tagged| !tagged.intersects(&number)),
        "the row shows the tag: {tagged:?}"
    );
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        let revision = run.revision().revision();
        let cultist = run
            .fixture_state()
            .participants
            .iter_mut()
            .find(|p| p.name == "Ember Cultist")
            .unwrap();
        let entry = std::sync::Arc::make_mut(&mut cultist.definition);
        entry.fields.get_mut("splat_creature").unwrap()["senses_text"] =
            "Darkvision 60 ft., Passive Perception 17".into();
        assert_ne!(
            run.revision().revision(),
            revision,
            "a changed participant invalidates the roster"
        );
    });
    let accessible = row_words(&mut shell, "Ember Cultist · Blue");
    assert!(accessible.contains("Passive Perception 17"), "{accessible}");
    shell.capture("encounter-run__09c-tag-on-the-row__1200x800");
    // The tag shows wherever the row's name does (`Participant::shown_name`): the dock, the
    // Log, and the turn strip that the header and the DM screen's run tile read.
    shell.expect_bounds("Selected: Ember Cultist · Blue", "the dock shows the tag");
    let (line, current) = shell.update(|root, _, cx| {
        let run = root.app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Ember Cultist")
            .unwrap();
        run.run_command(Command::Damage(at, 1));
        let line = run.state().log.last().cloned().unwrap_or_default();
        let current = run.current().unwrap();
        run.run_command(Command::Tag(current, "Green".into()));
        cx.notify();
        (line, run.strip().current)
    });
    assert!(
        line.starts_with("Ember Cultist · Blue: "),
        "the Log: {line}"
    );
    assert!(
        current.is_some_and(|name| name.ends_with(" · Green")),
        "the strip names the current row with its tag"
    ); // The header's turn heading, as drawn, names the current row with its tag.
    shell.settle();
    let drawn: Vec<String> = names()
        .into_iter()
        .filter(|name| name.starts_with("Turn heading: "))
        .collect();
    assert!(
        drawn.len() == 1 && drawn[0].ends_with(" · Green"),
        "the heading shows the tag: {drawn:?}"
    );

    // Correct a death save after a different turn has started. Undo must
    // put back just that count, leaving the turn and the other count intact.
    shell.click("Close Correct");
    shell.type_in("Iselle Marrowind", "=0");
    shell.press("enter");
    shell.click("Add a death save success");
    shell.click("Add a death save failure");
    shell.click("Next turn");
    let turn = current_name(&mut shell);
    shell.click_through(&["Iselle Marrowind", "Correct"]);
    let saves = |shell: &mut Shell| {
        let p = participant(shell, "Iselle Marrowind");
        (p.successes, p.failures)
    };
    assert_eq!(saves(&mut shell), (1, 1));
    shell.scroll_into_view("Decrease Failures");
    shell.click("Decrease Failures");
    assert_eq!(saves(&mut shell), (1, 0));
    shell.click("id:run-undo");
    assert_eq!(saves(&mut shell), (1, 1));
    assert_eq!(current_name(&mut shell), turn);
    shell.scroll_into_view("Successes");
    shell.replace_in("Successes", "3");
    shell.press("enter");
    assert_eq!(saves(&mut shell), (3, 1));
}

/// The live run at the smallest window.
#[test]
fn encounter_run_small() {
    let mut shell = Shell::small("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.update_app(|app| {
        if let Some(run) = app.encounters.run_mut() {
            run.simulate_fresh_live_history();
        }
    });
    shell.capture("encounter-run__02-live-with-no-history__960x640");
    // The dock's second line at the smallest window: Amount's refusal, then an attack's offer.
    shell.type_in("Ember Cultist", "5-");
    shell.press("enter");
    let reason = shell.read_run(|run| run.amount_refusal().unwrap().to_owned());
    let refusal = shell.expect_unclipped(&reason);
    assert!(
        refusal.size.height >= Type::Small.line_px() * 2.0,
        "the full Amount hint wraps inside the panel: {refusal:?}"
    );
    shell.capture("encounter-run__05b-amount-refused__960x640");
    let conditions = shell.expect_unclipped("Conditions for this participant");
    shell.press("backspace backspace");
    shell.type_text("=20");
    shell.press("e");
    shell.type_text("Marked");
    shell.expect_unclipped("Effect");
    assert!(shell.shows_text("Enter sets current HP."));
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
    assert!(shell.read_run(|run| {
        run.effect_fields
            .values()
            .any(|field| field.words == "Marked")
    }));
    shell.press("escape");
    shell.click("Ember Cultist");
    shell.press("ctrl-a backspace");
    shell.update_app(|app| {
        app.encounters.run_mut().unwrap().offer_for_test(10);
    });
    assert!(shell.has_target("If it hits: put 10 damage in Amount"));
    for name in ["Damage", "Heal", "Replace temporary HP"] {
        shell.expect_unclipped(name);
    }
    assert_eq!(
        shell.expect_unclipped("Conditions for this participant"),
        conditions
    );
    shell.expect_unclipped("Concentrate");
    shell.expect_unclipped("Effect: words for this row");
    shell.capture("encounter-run__05c-hit-offer__960x640");
    shell.press("e");
    shell.type_text("Marked");
    assert!(shell.has_target("Effect"));
    assert!(shell.read_run(|run| {
        run.effect_fields
            .values()
            .any(|field| field.words == "Marked")
    }));
    shell.press("escape");
    shell.press("i");
    assert_eq!(
        shell.read_run(|run| run.amount().to_owned()),
        "10",
        "I puts the offer in Amount"
    );
    // Redo beside Undo at the smallest window: after one Undo, a whole target clear of Next turn.
    shell.press("enter");
    shell.update_app(|app| app.encounters.run_mut().unwrap().undo());
    let redo = shell.read_app(|app| app.encounters.run().unwrap().redo_label());
    let redo = shell
        .bounds(&redo.expect("a step to redo"))
        .expect("Redo shows beside Undo");
    let next = shell.bounds("Next turn").expect("Next turn");
    assert!(
        redo.size.height >= px(24.0),
        "Redo is a whole target: {redo:?}"
    );
    assert!(
        redo.intersect(&next).is_empty(),
        "Redo is clear of Next turn: {redo:?} {next:?}"
    );
    shell.click("Conditions for this participant");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    shell.capture("encounter-run__08b-redo__960x640");

    // The Keys panel lists the run's key table first at the narrowest window (the app's keys
    // follow it), and Escape closes it.
    shell.click("Keys");
    assert!(
        shell.shows_text("Shift+F10 or Menu"),
        "the panel names the row menu's keys"
    );
    shell.capture("encounter-run__09b-keys-panel__960x640");
    shell.press("escape");
    assert!(
        shell
            .texts()
            .iter()
            .all(|(text, _)| text != "Shift+F10 or Menu"),
        "Escape closes the Keys panel"
    );
    shell.click("Conditions for this participant");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);

    // Cast at the smallest window: Tab reaches it and scrolls it into the stat block's view,
    // and Enter casts. Undo, then S casts it from the keyboard too. A longer stat block puts
    // Cast below the panel's edge: the tile above it, revealed by its own Tab, ends at the edge.
    shell.update(|root, _, cx| {
        let run = root.app.encounters.run_mut().unwrap();
        let row = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Ember Cultist")
            .unwrap();
        let mut entry = (*run.state().participants[row].definition).clone();
        let long = "Ash Shroud. Smoke hangs around the cultist and drifts with it. ".repeat(12);
        entry.body = entry
            .body
            .replacen("Spellcasting.", &format!("{long}\n\nSpellcasting."), 1)
            .into();
        run.fixture_state().participants[row].definition = std::sync::Arc::new(entry);
        cx.notify();
    });
    let hidden = crate::gui::kit::probe::find_in_view("Cast Ashfall").is_none_or(|(cast, view)| {
        view.size.height < cast.size.height || cast.top() >= view.bottom()
    });
    assert!(hidden, "Cast starts out of view");
    let focused = format!("{}Cast Ashfall", crate::gui::kit::markdown::FOCUSED);
    let mut presses = 0;
    while crate::gui::kit::probe::find_in_view(&focused).is_none() {
        assert!(presses < 120, "Tab reaches Cast Ashfall");
        shell.press("tab");
        presses += 1;
    }
    let (cast, view) = crate::gui::kit::probe::find_in_view(&focused).unwrap();
    assert!(
        // Its whole height is seen (a quiet button hangs its padding into the gutter).
        view.top() <= cast.top() && cast.bottom() <= view.bottom(),
        "Tab scrolls Cast into view: {cast:?} in {view:?}"
    );
    let ember = |shell: &mut Shell| {
        participant(shell, "Ember Cultist")
            .conc_spell()
            .map(str::to_owned)
    };
    assert_eq!(ember(&mut shell), None);
    shell.press("enter");
    assert_eq!(ember(&mut shell).as_deref(), Some("Ashfall"), "Enter casts");
    shell.update_and_notify(|root| root.app.encounters.run_mut().unwrap().undo());
    assert_eq!(ember(&mut shell), None);
    let blank = crate::gui::pages::sessions::tests::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("s");
    assert_eq!(ember(&mut shell).as_deref(), Some("Ashfall"), "S casts");
    shell.screen_reader();
    let on = shell.accessible("Button", "Concentrating");
    assert_eq!(on["toggled"], "True");
    assert!(
        on["description"]
            .as_str()
            .unwrap()
            .starts_with("Clear concentration")
    );
    shell.click("Concentrating");
    let off = shell.accessible("Button", "Concentrate");
    assert_eq!(off["toggled"], "False");
    assert!(
        off["description"]
            .as_str()
            .unwrap()
            .starts_with("Mark concentration")
    );
    assert_eq!(ember(&mut shell), None);
}

/// Setup: rows with their initiative, Roll NPCs, Begin combat waits for initiative, and typed
/// totals let it begin (scenario `encounter-run` steps 12 and 13).
#[test]
fn encounter_run_setup() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    start(&mut shell, "Encounters/Shrine of Cinders.md");
    assert_eq!(
        shell.read_run(|run| run.state().phase.clone()),
        Phase::Setup
    );
    shell.expect_bounds("View encounters", "leave setup without closing it");
    shell.capture("encounter-run__12-run-setup__1200x800");
    let reason = shell.read_run(|run| run.setup_blocked());
    assert!(reason.is_some_and(|reason| reason.contains("need initiative")));
    // Ctrl+R rolls them as Roll NPCs does, from a row's initiative field too.
    shell.press("ctrl-r");
    let npcs_rolled = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| p.npc)
            .all(|p| p.initiative.is_some())
    });
    assert!(npcs_rolled, "Roll NPCs rolls every NPC");
    assert!(shell.shows_text("Shared roll"));
    shell.capture("encounter-run__13-npc-initiative-rolled__1200x800");
    // Each player's total, typed in their row's field.
    let players: Vec<String> = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .filter(|p| p.initiative.is_none())
            .map(|p| p.name.clone())
            .collect()
    });
    for (at, name) in players.iter().enumerate() {
        shell.click(&format!("Initiative for {name}"));
        shell.type_text(&format!("{}", 10 + at));
    }
    // Enter after the last total puts the keyboard on Begin combat, one Enter from the fight.
    shell.press("enter");
    assert!(
        shell.read_root_window(|root, window, _| root
            .pages
            .run
            .begin_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))),
        "Enter goes on to Begin combat"
    );
    let first_field = format!("Initiative for {}", players[0]);
    let total = participant(&mut shell, &players[0]).initiative;
    shell.click(&first_field);
    shell.press("ctrl-a");
    shell.insert_text("1.5");
    shell.press("enter");
    assert_eq!(participant(&mut shell, &players[0]).initiative, total);
    assert!(shell.read_run(|run| {
        run.setup_blocked()
            .unwrap()
            .contains("whole initiative total")
    }));
    shell.press("ctrl-a");
    shell.insert_text(&total.unwrap().to_string());
    assert_eq!(shell.read_run(|run| run.setup_blocked()), None);
    // Correct: a negative initiative bonus is typed from its sign.
    let first = players[0].clone();
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == first)
            .unwrap();
        run.select(at);
        run.page.show(Panel::Record);
    });
    if participant(&mut shell, &players[0])
        .initiative_bonus
        .is_none()
    {
        shell.click("Set Initiative bonus");
    }
    shell.click("Initiative bonus");
    shell.press("ctrl-a backspace");
    shell.type_text("-1");
    shell.press("enter");
    assert_eq!(
        participant(&mut shell, &players[0]).initiative_bonus,
        Some(-1)
    );
    assert_eq!(shell.read_run(|run| run.setup_blocked()), None);
    // A short rest before combat: the row menu's Heal puts the keyboard in Correct's Heal, and
    // Enter heals by the amount, by the run's one step, up to the maximum. Words typed for
    // another row stay its own, and Undo takes the heal back.
    let (a, b) = (players[0].clone(), players[1].clone());
    let max = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let at = |name: &str| {
            run.state()
                .participants
                .iter()
                .position(|p| p.name == name)
                .unwrap()
        };
        let (a, b) = (at(&a), at(&b));
        let max = run.state().participants[a].max_hp.unwrap();
        run.run_command(Command::Health(a, Some(max - 8), Some(max)));
        run.select(b);
        run.page.show(Panel::Record);
        max
    });
    shell.settle();
    shell.click(&format!("Heal {b} by"));
    shell.type_text("3");
    shell.choose_menu(&format!("More actions for {a}"), "Heal");
    shell.type_text("5");
    shell.capture("encounter-run__12c-setup-heal__1200x800");
    shell.press("enter");
    let b_key = participant(&mut shell, &b).key;
    assert_eq!(
        (
            participant(&mut shell, &a).hp(),
            shell.read_run(|run| run.heal_fields.clone())
        ),
        (Some(max - 3), [(b_key, "3".to_owned())].into()),
        "Heal heals {a} by 5, and {b}'s words stay"
    );
    let undo = |shell: &mut Shell| shell.read_run(|run| run.undo_label());
    assert_eq!(undo(&mut shell), format!("Undo: 5 healing to {a}"));
    // Words that are not a whole number, and a heal at full HP, change nothing: not HP, not
    // the log, not the last Undo step. The footer says why.
    let refused = |shell: &mut Shell, words: &str| {
        let log = shell.read_run(|run| run.state().log.len());
        let (hp, step) = (participant(shell, &a).hp(), undo(shell));
        shell.click(&format!("Heal {a} by"));
        shell.press("ctrl-a backspace");
        shell.type_text(words);
        shell.press("enter");
        assert_eq!(
            (
                participant(shell, &a).hp(),
                shell.read_run(|run| run.state().log.len()),
                undo(shell),
                shell.read_run(|run| run.error.is_some()),
            ),
            (hp, log, step, true),
            "{words:?} heals nothing"
        );
    };
    refused(&mut shell, "1.5");
    shell.press("ctrl-a backspace");
    shell.type_text("20");
    shell.press("enter");
    assert_eq!(
        participant(&mut shell, &a).hp(),
        Some(max),
        "a heal stops at the maximum"
    );
    refused(&mut shell, "4");
    // Shift+F10 opens the keyboard's row's Setup menu, as it opens the row menu in combat.
    shell.click(&a);
    shell.press("shift-f10");
    let menu = shell.read_run(|run| run.state().participants[run.key_row()].key.clone());
    assert!(
        shell.read_window(|window, cx| crate::gui::kit::menu::is_open(
            &super::setup::row_menu_id(&menu),
            window,
            cx
        )),
        "Shift+F10 opens the Setup row menu"
    );
    shell.press("escape");
    shell.click(&format!("Undo: 20 healing to {a}"));
    assert_eq!(
        participant(&mut shell, &a).hp(),
        Some(max - 3),
        "Undo takes it back"
    );
    // A tag to match a miniature: the row menu's Tag puts the keyboard in Correct's Tag, and
    // Enter sets it by one step. The row shows it, the log says it, and Undo takes it away.
    // A DM note typed for another row and not added stays that row's own: it neither moves
    // to the tagged row nor ends with the tag's step.
    shell.click(&a);
    shell.update_app(|app| app.encounters.run_mut().unwrap().page.show(Panel::Record));
    shell.type_in("DM note", "Watch the door");
    let first = a.clone();
    let a = b.clone();
    shell.click(&format!("More actions for {a}"));
    shell.type_in("Tag", "Red base");
    shell.press("enter");
    let shows =
        |shell: &mut Shell, words: &str| shell.texts().iter().any(|(text, _)| text == words);
    assert_eq!(
        (
            participant(&mut shell, &a).tag,
            shows(&mut shell, "Tag: Red base"),
            undo(&mut shell),
        ),
        ("Red base".to_owned(), true, format!("Undo: tag on {a}")),
        "Tag tags {a}, and the row shows it"
    );
    let first_key = participant(&mut shell, &first).key;
    assert_eq!(
        shell.read(|root| root.app.encounters.run().unwrap().note_fields.clone()),
        [(first_key, "Watch the door".to_owned())].into(),
        "{first}'s unsent note stays {first}'s, and {a}'s note field is empty"
    );
    assert!(
        shell
            .read(|root| root
                .app
                .encounters
                .run()
                .unwrap()
                .state()
                .log
                .last()
                .cloned())
            .is_some_and(|line| line.contains("Tagged “Red base”")),
        "the log says it"
    );
    shell.click(&format!("Undo: tag on {a}"));
    assert_eq!(
        participant(&mut shell, &a).tag,
        "",
        "Undo takes the tag away"
    );
    let ready = shell
        .text_bounds(|words| words.starts_with("Everyone is ready"))
        .expect("the ready line");
    let undo_label = undo(&mut shell);
    let undo_at = shell.expect_unclipped(&undo_label);
    let redo_at = shell.expect_unclipped(&format!("Redo: tag on {a}"));
    shell.capture("encounter-run__13b-setup-undo-redo__1200x800");
    assert!(
        ready.bottom() <= undo_at.top()
            && undo_at.top() == redo_at.top()
            && undo_at.right() <= redo_at.left(),
        "Undo and Redo share a row below the ready line: {ready:?} {undo_at:?} {redo_at:?}"
    );
    // A creature group's start, from any of its rows' menu: its initiative score for every
    // row of it, then HP rolled from the stat block's dice, each row its own roll.
    let (npc, score, dice) = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        let p = run.state().participants.iter().find(|p| p.npc).unwrap();
        (
            p.name.clone(),
            10 + p.initiative_bonus.unwrap(),
            crate::encounter_run::start::hp_dice(p).unwrap(),
        )
    });
    let group = |shell: &mut Shell| {
        shell.read_app(|app| {
            let run = app.encounters.run().unwrap();
            let at = run
                .state()
                .participants
                .iter()
                .position(|p| p.name == npc)
                .unwrap();
            crate::encounter_run::start::creature_rows(run.state(), at)
                .into_iter()
                .map(|i| run.state().participants[i].clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(group(&mut shell).len() > 1, "{npc} has a group");
    shell.right_click(&npc);
    shell.expect_unclipped("NPC");
    shell.expect_unclipped("Normal roll");
    shell.capture("encounter-run__12d-setup-creature-menu__1200x800");
    // The same menu in the narrowest window: whole inside it, and clear of the panel's
    // splitter.
    let mut small = Shell::sized("encounter-run-narrow", Seed::Campaign, 960.0, 1080.0);
    start(&mut small, "Encounters/Shrine of Cinders.md");
    small.click(&format!("More actions for {npc}"));
    small.capture("encounter-run__12d-setup-creature-menu__960x1080");
    let splitter = small.bounds("Resize fight panel column");
    for item in [
        format!("Initiative score ({score})"),
        format!("Rolled HP ({dice})"),
        "NPC".to_owned(),
        "Advantage".to_owned(),
        "Normal roll".to_owned(),
        "Disadvantage / surprised".to_owned(),
    ] {
        let at = small.expect_unclipped(&item);
        assert!(
            at.right() <= px(960.0) && splitter.is_none_or(|bar| !at.intersects(&bar)),
            "{item} is whole and clear of the splitter: {at:?} {splitter:?}"
        );
    }
    small.press("escape");
    small.press("ctrl-k");
    assert!(small.lookup_open() && small.read_run(|run| run.page.hide_panel()));
    small.click("Prep");
    assert!(!small.lookup_open());
    assert_eq!(small.read_run(|run| run.page.panel()), Panel::Encounter);
    small.expect_bounds("id:run-back-to-creature", "the requested panel is visible");
    small.click("Brannoch Vale");
    assert_eq!(small.read_run(|run| run.page.panel()), Panel::Reference);
    small.capture("encounter-run__12e-setup-card__960x1080");
    // Both copies fit on one line with Roll, even when the name has the keyboard.
    let player = small.expect_unclipped("Initiative for Brannoch Vale");
    for name in ["Ember Cultist 1", "Ember Cultist 2"] {
        let label = small.expect_unclipped(name);
        let roll = small.expect_unclipped(&format!("Roll for {name}"));
        let field = small.expect_unclipped(&format!("Initiative for {name}"));
        let absent = small.expect_unclipped(&format!("Here: {name}"));
        let menu = small.expect_unclipped(&format!("More actions for {name}"));
        assert_eq!(label.size.height, roll.size.height, "{name} wraps");
        assert_eq!(field.left(), player.left());
        assert!(label.right() <= roll.left() && roll.right() <= field.left());
        assert!(absent.right() <= menu.left());
        small.click(&format!("Initiative for {name}"));
        small.press("shift-tab shift-tab");
        let focused = small.expect_unclipped(name);
        assert_eq!(
            focused.center(),
            label.center(),
            "focus keeps the name in place"
        );
        assert!(
            crate::gui::kit::probe::focused()
                .is_some_and(|(focus, _)| focused.contains(&focus.center()))
        );
    }
    let skill = small
        .text_bounds(|words| words == "Animal Handling:")
        .expect("skill name");
    let nature = small
        .text_bounds(|words| words == "Nature:")
        .expect("the next column starts with its skill label");
    let roll = small.expect_bounds("Nature +0", "the skill roll in the next column");
    assert!(
        skill.right() < nature.left() && nature.right() <= roll.left(),
        "skill name {skill:?} must clear the next label {nature:?} and its roll {roll:?}"
    );
    let skill_marks: Vec<_> = small
        .texts()
        .into_iter()
        .filter(|(word, _)| word == "Proficient")
        .collect();
    // At this width each mark wraps below its label. Check both columns,
    // including the second column's marks before its roll.
    for start in [skill.left(), nature.left()] {
        assert!(
            skill_marks.iter().any(|(_, bounds)| bounds.left() == start),
            "a proficiency label in the column at {start:?}: {skill_marks:?}"
        );
    }
    assert!(
        skill_marks.iter().all(|(_, bounds)| {
            (bounds.left() == skill.left() && bounds.right() < nature.left())
                || (bounds.left() == nature.left() && bounds.right() < roll.left())
        }),
        "proficiency labels stay within their own columns: {skill_marks:?}"
    );
    // Shift+Tab from initiative lands on the player's name. The menu
    // belongs to the focused row while the previous sheet is still open.
    small.click("Initiative for Iselle Marrowind");
    small.press("shift-tab");
    let key = participant(&mut small, "Iselle Marrowind").key;
    small.press("shift-f10");
    assert!(
        small.read_window(|window, cx| crate::gui::kit::menu::is_open(
            &super::setup::row_menu_id(&key),
            window,
            cx
        )),
        "the menu belongs to the focused participant"
    );
    small.press("escape");
    small.click("Log");
    assert_eq!(small.read_run(|run| run.page.panel()), Panel::Log);
    small.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        for row in 0..run.state().participants.len() {
            run.run_command(Command::Initiative(row, Some(row as i64 + 1)));
        }
    });
    let tied_field = "Initiative for Iselle Marrowind";
    let same = participant(&mut small, "Brannoch Vale")
        .initiative
        .unwrap()
        .to_string();
    let field_before = small.expect_unclipped(tied_field);
    small.replace_in(tied_field, &same);
    small.expect_unclipped("2 tied");
    let names = ["Brannoch Vale", "Iselle Marrowind"];
    let first = if small.has_target("Move Brannoch Vale after Iselle Marrowind") {
        0
    } else {
        1
    };
    let (a, b) = (names[first], names[1 - first]);
    small.click(&format!("Move {a} after {b}"));
    let moved = small.shows_text(&format!("2 tied · {b} → {a}"));
    small.click(&format!("Move {a} before {b}"));
    assert!(
        moved && small.shows_text(&format!("2 tied · {a} → {b}")),
        "ties follow both arrow moves"
    );
    assert_eq!(
        small.expect_unclipped(tied_field),
        field_before,
        "the tie count keeps the field in place"
    );
    drop(small);
    for (w, h) in [(3840, 2160), (1920, 1080)] {
        let mut wide = Shell::sized("encounter-run-wide", Seed::Campaign, w as f32, h as f32);
        start(&mut wide, "Encounters/Shrine of Cinders.md");
        if w == 3840 {
            // A saved narrow panel leaves most of a full screen to the roster.
            wide.update(|_, _, cx| {
                crate::gui::kit::edge::set_column_width("run_setup_panel", Some(480.0), cx);
                cx.notify();
            });
        }
        let reading = wide.expect_unclipped("Run reading column");
        assert!(
            wide.texts()
                .iter()
                .any(|(line, bounds)| line == "Prep" && reading.contains(&bounds.center()))
        );
        wide.capture(&format!("encounter-run__12-run-setup__{w}x{h}"));
        let name = wide.expect_unclipped("Iselle Marrowind");
        let setup = name.size.width;
        let roll = wide.expect_unclipped("Roll NPC initiative").left();
        open_saved(&mut wide, RUN);
        wide.capture(&format!("encounter-run__12e-live-columns__{w}x{h}"));
        let live = wide.expect_unclipped("Name of Iselle Marrowind").size.width;
        let amount = wide.expect_unclipped("Amount").left();
        assert!(
            roll.max(amount) < px(1920.0),
            "keep the main actions in reach of the roster, roll {roll:?}, amount {amount:?}"
        );
        assert!(
            setup.max(live) <= px(432.0),
            "keep AC beside the names at {w} px, setup {setup:?}, live {live:?}"
        );
        if w == 3840 {
            let column = wide.expect_unclipped("Run reading column");
            let bite = wide.target_starting("Bite");
            let card = wide.expect_unclipped(&bite);
            assert!(column.left() > card.right());
            // A probe starts just inside the left border.
            assert_eq!(
                column.size.width + crate::gui::theme::HAIRLINE_WIDTH,
                crate::gui::theme::PANEL_MAX_WIDTH
            );
            let latest = wide.read_run(|run| run.state().log.last().unwrap().clone());
            assert!(
                wide.texts()
                    .iter()
                    .any(|(line, rect)| { line == &latest && column.contains(&rect.center()) }),
                "the newest log entry is beside the card"
            );
            assert!(!wide.has_target("Copy log"));
            wide.click("Log");
            let copy = wide.expect_unclipped("Copy log");
            assert!(column.contains(&copy.center()));
            assert_eq!(crate::gui::kit::probe::find_all("Copy log").len(), 1);
            assert_eq!(wide.expect_unclipped(&bite), card);
            let close = wide.expect_unclipped("Close Log");
            assert!(column.contains(&close.center()));
            wide.click("Ember Cultist");
            wide.expect_unclipped("Selected: Ember Cultist");
            assert_eq!(wide.expect_unclipped("Copy log"), copy);
            wide.click("Cinder Wolf 2");
            wide.click("Close Log");
            assert!(wide.shows_text("Recent log"));
            wide.click("Prep");
            assert_eq!(wide.expect_unclipped("Close Prep"), close);
            assert!(
                wide.texts()
                    .iter()
                    .any(|(line, rect)| { line == "Prep" && column.contains(&rect.center()) }),
                "Prep uses the same reading column"
            );
            assert!(!wide.has_target("Copy log"));
            assert_eq!(wide.expect_unclipped(&bite), card);
            wide.click("Ember Cultist");
            assert_eq!(wide.expect_unclipped("Close Prep"), close);
            wide.press("escape");
            assert!(wide.shows_text("Recent log"));
        }
        wide.click_through(&["End fight…", "id:run-end-confirm"]);
        assert!(wide.shows_text("No outcome recorded"));
        wide.capture(&format!("encounter-run__12f-ended-columns__{w}x{h}"));
        let undo = wide.expect_unclipped("id:run-undo");
        assert!(
            undo.right() - name.left() <= px(2080.0),
            "the ended header stays with the roster: {undo:?}"
        );
    }
    shell.click(&format!("Initiative score ({score})"));
    assert!(
        group(&mut shell).iter().all(|p| p.initiative == Some(score)
            && p.initiative_by == crate::encounter_run::start::InitiativeBy::Score),
        "every row of {npc} takes the score {score}"
    );
    shell.click(&format!("More actions for {npc}"));
    shell.click(&format!("Rolled HP ({dice})"));
    let rolled = group(&mut shell);
    let (low, high) = splat::execution::dice::Dice::parse(&dice).unwrap().range();
    assert!(
        rolled
            .iter()
            .all(|p| p.hp_by == crate::encounter_run::start::HpBy::Rolled
                && p.hp() == p.max_hp
                && p.max_hp.is_some_and(|hp| (low.max(1)..=high).contains(&hp))),
        "each row of {npc} rolls {dice}"
    );
    assert!(
        shows(&mut shell, "Rolled HP"),
        "the row says its HP is rolled"
    );
    shell.click(&format!("Undo: rolled HP for {npc}"));
    shell.click(&format!("Undo: initiative by score for {npc}"));
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.heal_fields.clear();
        run.page.show(Panel::Record);
    });
    // Every row has an initiative: each says its place in the order.
    let order: Vec<String> = shell.read_run(|run| {
        run.state()
            .order
            .iter()
            .map(|&index| run.state().participants[index].name.clone())
            .collect()
    });
    for (at, name) in order.iter().enumerate() {
        let place = crate::encounter_run::view::ordinal(at + 1);
        shell.expect_bounds(
            &format!("Place of {name}: {place}"),
            &format!("{name} is {place}"),
        );
    }
    let first_here = format!("Here: {}", order[0]);
    shell.click(&first_here);
    shell.expect_bounds(
        &format!("Place of {}: 1st", order[1]),
        "only those present get a turn",
    );
    shell.click(&first_here);
    // A player who is not here, with no HP yet: Begin allows it, and the fight saves and reads
    // again (one rule, `State::unfit_for_combat`).
    let late = players[1].clone();
    let path = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == late)
            .unwrap();
        run.run_command(Command::Health(at, None, None));
        run.run_command(Command::Presence(at, false));
        run.path().unwrap().to_path_buf()
    });
    shell.click("Start round 1");
    let phase = |shell: &mut Shell| {
        shell.read(|root| root.app.encounters.run().unwrap().state().phase.clone())
    };
    assert_eq!(phase(&mut shell), Phase::Running);
    // The title and the block ID belong to the DM even when the fight goes
    // back to Setup. Redo fills in the same event on disk.
    let fight = |shell: &mut Shell| {
        shell.read_app(|app| {
            let run = app.encounters.run().unwrap().id();
            let mut events = app
                .timeline
                .events()
                .iter()
                .filter(|event| event.run == Some(run));
            let event = events
                .next()
                .expect("the fight has a Timeline event")
                .clone();
            assert!(events.next().is_none(), "only one event for this run");
            event
        })
    };
    let id = fight(&mut shell).id;
    shell.click("Timeline");
    shell.click(&format!("id:timeline-row-{id}"));
    shell.replace_in("Title", "The shrine at dusk");
    shell.press("ctrl-s");
    let renamed = fight(&mut shell);
    assert_eq!(renamed.title, "The shrine at dusk");
    shell.click("id:run-strip-back");
    // Undo of Begin combat leaves the run in Setup, and Redo is there too: by its control
    // beside Undo and by Ctrl+Shift+Z, two Redos put back the fight and the step after it.
    let fought = shell.update(|root, window, cx| {
        let run = root.app.encounters.run_mut().unwrap();
        run.run_command(Command::Note(0, "Redo after Begin".into()));
        window.focus(&root.focus, cx);
        serde_json::to_value(root.app.encounters.run().unwrap().state()).unwrap()
    });
    shell.press("u u");
    assert_eq!(
        phase(&mut shell),
        Phase::Setup,
        "U twice undoes Begin combat"
    );
    let kept = fight(&mut shell);
    assert_eq!(kept.id, id);
    assert_eq!(kept.title, renamed.title);
    assert!(kept.result.is_empty());
    let redo = shell.read_app(|app| app.encounters.run().unwrap().redo_label());
    let redo = redo.expect("Begin combat to redo");
    shell.expect_bounds(&redo, "Setup shows Redo beside Undo");
    shell.press("ctrl-shift-z");
    assert_eq!(
        phase(&mut shell),
        Phase::Running,
        "Redo begins the fight again"
    );
    assert_eq!(fight(&mut shell), renamed);
    shell.press("ctrl-shift-z");
    assert_eq!(
        shell
            .read(|root| serde_json::to_value(root.app.encounters.run().unwrap().state()).unwrap()),
        fought,
        "a second Redo puts back the step after it"
    );
    let reopen = |shell: &mut Shell| {
        shell.click_through(&["Pause fight"]);
        assert!(!shell.read_app(|app| app.encounters.has_run()));
        shell.update(|root, _, cx| {
            let campaign = root.app.campaigns.active_campaign().unwrap();
            root.app.encounters.open_saved_run(&path, &campaign);
            root.show_page(Page::Run, cx);
        });
        assert!(
            shell.read_app(|app| app.encounters.has_run()),
            "the run reads again"
        );
    };
    reopen(&mut shell);
    // On arrival, Correct's two fields take the values one at a time, then Shift+A.
    shell.click(&late);
    shell.update_app(|app| app.encounters.run_mut().unwrap().page.show(Panel::Record));
    shell.click_through(&["Set Current HP", "Current HP"]);
    shell.press("ctrl-a backspace");
    shell.type_text("9");
    shell.press("enter");
    shell.click_through(&["Set Maximum HP", "Maximum HP"]);
    shell.press("ctrl-a backspace");
    shell.type_text("20");
    shell.press("enter");
    shell.click(&late);
    shell.press("shift-a");
    let arrived = participant(&mut shell, &late);
    assert_eq!(
        (arrived.hp(), arrived.max_hp, arrived.present),
        (Some(9), Some(20), true)
    );
    reopen(&mut shell);
    let arrived = participant(&mut shell, &late);
    assert_eq!(
        (arrived.hp(), arrived.max_hp, arrived.present),
        (Some(9), Some(20), true)
    );
}

/// End fight, its outcome, the ended view, its Undo; then Close fight.
#[test]
fn run_end_undo_and_close() {
    let mut shell = Shell::new("run-continue", Seed::Campaign);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Riverside");
    open_saved(&mut shell, RUN);
    shell.click_through(&["End fight…"]);
    assert!(shell.read_run(|run| run.ending()));
    shell.type_text("Fled");
    let keep = shell.expect_unclipped("Back to fight");
    assert!(keep.right() <= shell.expect_unclipped("id:run-end-confirm").left());
    shell.press("escape");
    assert!(shell.read_run(|run| !run.ending() && run.outcome == "Fled" && !run.ended()));
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    assert!(matches!(
        shell.read_run(|run| run.state().phase.clone()),
        Phase::Ended { outcome } if outcome == "Fled"
    ));
    assert!(shell.shows_text("Outcome: Fled"));
    shell.expect_unclipped("Add rewards");
    shell.expect_bounds("View encounters", "leave the result open");
    shell.expect_unclipped("Copy log");
    shell.click("Close Log");
    shell.settle();
    shell.expect_no_target("Copy log", "an explicit collapse survives a new frame");
    shell.click("Log");
    shell.expect_unclipped("Copy log");
    shell.capture("run-continue__02-ended-undo-is-the-way-on__1200x800");
    // The ended view says the fight's XP line, as Add rewards counts it, with nothing to enter.
    let xp = shell.read_run(|run| run.rewards().xp_words());
    assert!(xp.starts_with("XP "), "{xp}");
    assert!(
        shell.shows_text(&xp),
        "the ended view shows its XP line: {xp}"
    );
    shell.click("Copy rewards");
    assert_eq!(shell.clipboard_text(), Some(xp), "copy an XP-only ending");
    shell.click("Undo: end fight");
    assert_eq!(
        shell.read_run(|run| run.state().phase.clone()),
        Phase::Running
    );
    // A run that cannot close quietly (here its file changed on disk) asks first; Back to fight
    // and Escape, the safe choice, keep the run at every opening.
    let conflict = |shell: &mut Shell, on: bool| {
        shell.update_and_notify(|root| {
            root.app
                .encounters
                .run_mut()
                .unwrap()
                .fixture_disk_conflict(on);
        });
    };
    conflict(&mut shell, true);
    let closing = |shell: &mut Shell| {
        shell.read_app(|app| app.encounters.run().is_some_and(|run| run.closing()))
    };
    for keep in ["Back to fight", "escape", "Back to fight"] {
        shell.click_through(&["Pause fight"]);
        assert!(closing(&mut shell), "Pause fight asks first");
        assert!(shell.has_target("Back to fight"), "{:?}", names());
        if keep == "escape" {
            shell.press("escape");
        } else {
            shell.click(keep);
        }
        assert!(!closing(&mut shell), "{keep} closes the dialog");
        assert!(
            shell.read_app(|app| app.encounters.has_run()),
            "{keep} keeps the run"
        );
        assert_eq!(shell.page(), Page::Run);
    }
    conflict(&mut shell, false);
    shell.click_through(&["Pause fight"]);
    assert!(
        shell.read_app(|app| !app.encounters.has_run()),
        "Pause fight saves the fight in one step"
    );
    assert_ne!(shell.page(), Page::Run);

    // The fight itself can save even when the local draft cannot.
    drop(shell);
    let mut blocked = Shell::new("run-pause-draft", Seed::Campaign);
    open_saved(&mut blocked, RUN);
    blocked.block_campaign_drafts();
    blocked.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.note_fields
            .insert(run.state().participants[0].key.clone(), "Hold here".into());
    });
    blocked.click_through(&["Pause fight"]);
    assert!(closing(&mut blocked));
    assert!(blocked.has_text(|text| text.contains("could not save this fight’s draft")));
    let participant = blocked.read_run(|run| run.state().participants[0].shown_name());
    assert!(blocked.has_text(|text| text.contains(&format!("DM note for {participant}"))));
    blocked.capture("run-pause-draft__01-draft-not-saved__1200x800");
    blocked.click("Back to fight");
    assert!(blocked.read_run(|run| run.page.panel() == Panel::Record && run.page.selected() == 0));
    assert!(blocked.read_run(|run| run.note_fields.values().any(|words| words == "Hold here")));
    blocked.press("end");
    blocked.type_text(" please");
    blocked.press("enter");
    blocked.type_text("Next line");
    assert!(
        blocked.read_run(|run| {
            let p = &run.state().participants[0];
            p.notes.ends_with("Hold here please")
                && run
                    .note_fields
                    .get(&p.key)
                    .is_some_and(|words| words == "Next line")
        }),
        "Back to fight restores the DM note and Enter starts another"
    );
    blocked.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.note_fields
            .insert(run.state().participants[1].key.clone(), "Other".into());
    });
    let second = blocked.read_run(|run| run.state().participants[1].shown_name());
    blocked.show_page(crate::Page::Timeline);
    blocked.press("ctrl-q");
    blocked.expect_unclipped(&format!("Fight · DM note for {participant}"));
    blocked.expect_no_target("Keep drafts and close", "the local write failed");
    blocked.capture("run-pause-draft__02-quit__1200x800");
    blocked.click(&format!("Fight · DM note for {second}"));
    blocked.press("end");
    blocked.type_text(" note");
    assert!(
        blocked.read_run(|run| {
            let people = &run.state().participants;
            run.note_fields[&people[0].key] == "Next line"
                && run.note_fields[&people[1].key] == "Other note"
        }),
        "quit returns to the chosen participant’s field"
    );
    blocked.click_through(&["Pause fight", "Pause and lose changes"]);
    assert!(!blocked.read_app(|app| app.encounters.has_run()));

    // The same recovery choice in both dialogs writes one copy. Read its
    // warning before closing, without offering another copy of it.
    drop(blocked);
    let mut copies = Shell::new("run-copy-warning", Seed::Campaign);
    open_saved(&mut copies, RUN);
    let changed = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            run.changed();
            run.fixture_disk_conflict(true);
        });
    };
    // The page footer behind the dialog also shows the warning.
    let warning = |shell: &mut Shell, choice: &str| {
        shell.bounds(choice).is_some_and(|button| {
            shell.texts().iter().any(|(line, bounds)| {
                bounds.bottom() <= button.top() && line.contains("the system did not confirm it")
            })
        })
    };
    changed(&mut copies);
    copies.click("Pause fight");
    splat_campaign::file_batch::fail_folder_sync(true);
    copies.click("id:run-close-save-new");
    splat_campaign::file_batch::fail_folder_sync(false);
    let pause = closing(&mut copies)
        && warning(&mut copies, "Pause now")
        && !copies.has_target("id:run-close-save-new");
    copies.capture("run-copy-warning__01-pause__1200x800");
    copies.press("escape");
    changed(&mut copies);
    let ask = !copies.close_window() && warning(&mut copies, "id:close-save-new");
    splat_campaign::file_batch::fail_folder_sync(true);
    let stayed = !copies.click_to_close("id:close-save-new");
    splat_campaign::file_batch::fail_folder_sync(false);
    let mut close = false;
    if stayed {
        copies.settle();
        copies.capture("run-copy-warning__02-close__1200x800");
        close = warning(&mut copies, "Keep running")
            && !copies.has_target("id:close-save-new")
            && copies.click_to_close("Close now");
    }
    assert_eq!(
        [pause, ask, close],
        [true; 3],
        "pause and window close show the written copy warning"
    );
    drop(copies);

    // Retry uses the same checked save even without another edit.
    let mut retry = Shell::new("run-retry-folder", Seed::Campaign);
    open_saved(&mut retry, RUN);
    splat_campaign::file_batch::fail_folder_sync(true);
    retry.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.changed();
        run.save().unwrap();
    });
    retry.click("Retry save");
    splat_campaign::file_batch::fail_folder_sync(false);
    retry.click("Retry save");
    retry.expect_no_target("Retry save", "confirmed retry clears the folder warning");
    drop(retry);

    // Only Lookup has work for this fresh setup. Its form needs the copy's ID.
    let mut setup = Shell::new("run-close-pending-join", Seed::Campaign);
    setup.expect_index();
    let npc = crate::gui::pages::lookup::tests::world_entry(
        &mut setup,
        "NPCs/Bridge Warden.md",
        "Bridge Warden",
        "npc",
        "",
    );
    setup.reload_index(Some(npc));
    start(&mut setup, "Encounters/Shrine of Cinders.md");
    let path = setup.read_run(|run| run.path().unwrap().to_owned());
    setup.press("ctrl-k");
    setup.type_text("Bridge Warden");
    setup.click("Add Bridge Warden to the fight");
    setup.click("Stat block");
    setup.type_text("Guard");
    setup.press("enter");
    setup.type_in("Initiative", "19");
    splat_campaign::file_batch::outside::write(&path, b"outside").unwrap();
    setup.press("enter");
    setup.click("Close Lookup");
    setup.click("Close fight");
    setup.click("Save as a new file and close");
    let kept = setup.update_app(|app| {
        let campaign = app.campaigns.active_campaign().unwrap();
        app.encounters
            .refresh_now(&campaign, app.campaigns.modules());
        !app.encounters.has_run()
            && app
                .encounters
                .saved_runs()
                .iter()
                .any(|run| run.setup && run.label.starts_with("Copy 1") && run.path != path)
    });
    assert!(kept, "the pending reader form keeps the fresh setup copy");
    open_saved(&mut setup, "Copy 1");
    setup.press("ctrl-k");
    setup.type_text("Bridge Warden");
    let pending = setup.read_app(|app| {
        let index = app.lookup.index().unwrap();
        let item = &index.items[index.position(npc).unwrap()];
        let campaign = app.campaigns.active_campaign();
        let run = app.encounters.run().unwrap();
        run.state().phase == Phase::Setup
            && !run
                .state()
                .participants
                .iter()
                .any(|p| p.name == "Bridge Warden")
            && app
                .lookup
                .reader
                .join_view(item, &index, campaign.as_ref())
                .is_some_and(|form| {
                    form.initiative == "19"
                        && form
                            .stat_block
                            .is_some_and(|(_, name)| name.starts_with("Guard"))
                })
    });
    assert!(
        pending,
        "reopening the setup copy keeps Guard and 19 unsubmitted"
    );
}

/// The strip stays available beside a second task at all supported sizes.
#[test]
fn strip_and_creation_layout() {
    let views = crate::gui::harness::layout(
        "run-library-create",
        Seed::Campaign,
        |shell| {
            let item = shell.expect_unclipped("id:nav-Encounters");
            open_saved(shell, RUN);
            shell.read_window(|window, _| {
                let ty = Type::Name;
                let room = super::measure::width(window, ty, "Kestrel… 12");
                let label = super::measure::fit_name(window, ty, "Kestrelfeatherstorm 12", room);
                assert!(label.starts_with('K') && label.ends_with("… 12"), "{label}");
                assert!(super::measure::width(window, ty, &label) <= room);
            });
            let landmarks = |shell: &mut Shell| {
                let undo = shell.expect_unclipped("id:run-undo");
                (
                    undo.top(),
                    undo.right(),
                    shell.read(|root| root.pages.run.roster_scroll.bounds().top()),
                )
            };
            let before = landmarks(shell);
            let next = shell.read_run(|run| run.strip().next.unwrap());
            assert!(
                shell.has_text(|s| s.starts_with("Next: ")
                    && s.contains(next.split_whitespace().next().unwrap())),
                "the next participant stays on the notice line: {next}"
            );
            shell.update_and_notify(|root| {
                let run = root.app.encounters.run_mut().unwrap();
                run.run_command(Command::Condition(
                    run.current().unwrap(),
                    "Bless 10 rounds".into(),
                ));
            });
            let reminder = shell.read_run(|run| run.turn_reminders().unwrap().2);
            shell.expect_unclipped(&reminder);
            if shell.size().width >= px(1920.0) {
                let words = format!("Next: {next}");
                assert!(shell.has_text(|s| s == words), "a wide reminder keeps Next");
            }
            assert_eq!(
                landmarks(shell),
                before,
                "a reminder moved Undo or the roster"
            );
            shell.click("id:run-undo");
            assert_eq!(landmarks(shell), before);

            assert_eq!(
                shell.expect_unclipped("id:nav-Encounters"),
                item,
                "starting a fight keeps the rail in place"
            );
            if shell.size().width >= crate::gui::theme::RAIL_WIDE_FROM {
                assert_eq!(
                    shell.read_root_window(|root, window, cx| root.rail_width(window, cx)),
                    crate::gui::theme::RAIL_WIDE_WIDTH
                );
            }
            shell.show_page(Page::Library);
            assert_eq!(
                shell.expect_unclipped("id:nav-Encounters"),
                item,
                "leaving the fight keeps the rail in place"
            );
            crate::gui::pages::library::tests::loaded(shell);
            shell.type_in("id:library-new", "Night heron");
        },
        |shell| {
            shell.expect_primary("Create entry");
            shell.expect_unclipped("Create entry");
            shell.expect_unclipped("Next turn");
            let field = shell.expect_unclipped("id:library-new-name");
            let search = shell.expect_unclipped("id:library-search");
            (
                shell.whole_rows("library-row-"),
                field.size.width + search.size.width,
            )
        },
    );
    assert!(
        views.minimum.0 > 0
            && views.narrow.0 > views.minimum.0
            && views.desktop.0 > views.compact.0
            && views.tall.0 > views.desktop.0
            && views.full_4k.0 >= views.tall.0,
        "more whole entries with height: {views:?}"
    );
    assert!(
        views.desktop.1 > views.narrow.1
            && views.desktop.1 > views.compact.1
            && views.full_4k.1 >= views.tall.1,
        "more room for the search and name until their reading limits: {views:?}"
    );
}

/// On another page the strip keeps the turn; Next turn there moves it, and Back to fight returns.
#[test]
fn run_strip_on_another_page() {
    const LONG_NAME: &str = "Seraphina Thornwood-Ashgrave of the Ninth Bell";
    let mut shell = Shell::new("run-long-names", Seed::Campaign);
    let nav = shell.expect_bounds("id:nav-Encounters", "the rail before opening a fight");
    open_saved(&mut shell, RUN);
    shell.expect_primary("Next turn");
    // Repeat a roll and correct a mistake without sending Enter to a pending amount.
    shell.click("Ember Cultist");
    shell.replace_in("Amount", "7");
    let before = participant(&mut shell, "Ember Cultist").hp();
    for dice in ["bad", "1d1+3"] {
        shell.replace_in("Dice", dice);
        let focus = shell.read_window(gpui::Window::focused).unwrap();
        let lines = shell.read_run(|run| run.state().log.len());
        shell.press("enter enter");
        assert!(
            shell.read_window(|window, _| focus.is_focused(window)),
            "repeat roll keeps Dice focused for {dice}"
        );
        assert_eq!(participant(&mut shell, "Ember Cultist").hp(), before);
        assert_eq!(shell.read_run(|run| run.amount().to_owned()), "7");
        if dice == "bad" {
            let reason = shell.read_run(|run| run.dice_error.clone().unwrap());
            let fault = shell.expect_unclipped(&reason);
            assert!(fault.left() >= shell.expect_unclipped("Roll dice").right());
        } else {
            assert!(shell.read_run(|run| run.dice_error.is_none()));
        }
        assert_eq!(
            shell.read_run(|run| run.state().log.len()) - lines,
            if dice == "bad" { 0 } else { 2 }
        );
    }
    shell.click("Amount");
    shell.press("ctrl-a backspace");
    let turn = current_name(&mut shell);
    let round = shell.read_run(|run| run.state().round);
    for back in ["View encounters", "id:nav-Encounters"] {
        shell.click(back);
        assert_eq!(shell.page(), Page::Encounters);
        shell.expect_no_target("id:nav-run", "Run belongs to Encounters");
        shell.click("id:run-strip-back");
        assert_eq!(shell.page(), Page::Run);
        assert_eq!(current_name(&mut shell), turn);
        assert_eq!(shell.read_run(|run| run.state().round), round);
        assert_eq!(
            shell.expect_bounds("id:nav-Encounters", "same rail item"),
            nav
        );
    }
    // Iselle, next up, has a long name and an effect, and the Library is read before the strip is
    // seen there.
    shell.update_app(|app| {
        app.encounters
            .simulate_rename("Iselle Marrowind", LONG_NAME)
    });
    shell.click(LONG_NAME);
    shell.press("e");
    shell.type_text("Bless 10 rounds");
    shell.press("enter");
    shell.press("ctrl-down");
    assert!(shell.read_run(|run| run.keyboard_mark().is_some()));
    shell.show_page(Page::Library);
    crate::gui::pages::library::tests::loaded(&mut shell);
    shell.capture("run-long-names__02-long-name-on-the-strip__1200x800");
    shell.type_in("id:library-new", "Night heron");
    shell.capture("run-long-names__02a-strip-and-entry__1200x800");
    shell.click("id:library-new-cancel");
    // The newest step is the Bless, not a Next turn: the strip offers no Undo for it.
    shell.expect_no_target(
        "id:run-strip-undo",
        "the strip's Undo takes back only a Next turn",
    );
    let before = current_name(&mut shell);
    let controls = ["id:run-strip-back", "id:run-strip-next-turn"];
    let positions = controls.map(|id| shell.expect_bounds(id, "before Undo and reminders"));
    shell.click("id:run-strip-next-turn");
    assert_ne!(before, current_name(&mut shell));
    assert!(shell.read_run(
        |run| run.current() == Some(run.key_row()) && run.key_row() == run.page.selected()
    ));
    assert_eq!(
        positions,
        controls.map(|id| shell.expect_bounds(id, "with Undo and reminders"))
    );
    shell.expect_unclipped("Undo turn");
    let reminders = shell.read_run(|run| run.turn_reminders().expect("Bless on this turn").2);
    shell.expect_unclipped(&reminders);
    shell.screen_reader();
    shell.accessible("Button", &reminders);
    assert!(
        shell.has_text(|words| words.starts_with("Seraphina Thornwood-Ashgrave")),
        "the current name uses the room before the reminder"
    );
    shell.capture("run-long-names__03-reminder-on-strip__1200x800");
    // The strip is its Undo's scope: Ctrl+Z with the keyboard on Next turn presses it.
    shell.press("ctrl-z");
    assert_eq!(before, current_name(&mut shell), "Ctrl+Z in the strip");
    shell.expect_no_target(&reminders, "Undo goes back to the previous turn");
    shell.click("id:run-strip-next-turn");
    assert_ne!(before, current_name(&mut shell));
    // The strip's Undo is the run's: it takes back that Next turn, and the Bless set before it
    // (another step of the DM's) stays.
    shell.click("id:run-strip-undo");
    assert_eq!(
        before,
        current_name(&mut shell),
        "the strip's Undo takes back its Next turn"
    );
    assert!(
        shell.read_run(|run| run
            .state()
            .participants
            .iter()
            .any(|p| p.name == LONG_NAME && p.conditions.iter().any(|c| c.name() == "Bless"))),
        "the earlier step stays"
    );
    shell.click("id:run-strip-next-turn");
    assert_ne!(before, current_name(&mut shell));
    shell.click("Back to fight");
    assert_eq!(shell.page(), Page::Run);
    shell.click("Amount");
    shell.press("ctrl-down");
    assert!(shell.read_run(|run| run.keyboard_mark().is_some()));
    shell.press("escape");
    assert!(shell.read_run(
        |run| run.current() == Some(run.key_row()) && run.key_row() == run.page.selected()
    ));
    shell.update(|_, _, cx| {
        crate::gui::kit::edge::set_column_width("navigation", Some(180.0), cx);
        cx.notify();
    });
    assert_eq!(
        shell.read_root_window(|root, window, cx| root.rail_width(window, cx)),
        px(180.0),
        "the fight keeps the dragged rail width"
    );
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
        app.encounters
            .simulate_sync_state("Sable Harrowgate", crate::combat_sync::SyncState::Error);
    });
    shell.expect_unclipped("id:run-review-sync-error");
    shell.click("id:run-review-sync-error");
    assert!(shell.read_run(|run| run.page.panel() == Panel::Record
        && run.state().participants[run.page.selected()].name == "Sable Harrowgate"));
    shell.click("Close Correct");
    shell.click("Encounters");
    shell.expect_unclipped("id:run-strip-sync-error");
    shell.click("id:run-strip-sync-error");
    assert_eq!(shell.page(), Page::Run);
    assert!(
        shell.read_run(|run| run.page.panel() == Panel::Record
            && run.state().participants[run.page.selected()].name == "Sable Harrowgate"),
        "the error opens Correct for the affected character"
    );
    // A turn can tick down another participant’s effect, beside a long conflict and Undo.
    let mut shell = Shell::sized("run-long-names", Seed::Campaign, 960., 1080.);
    open_saved(&mut shell, RUN);
    shell.update_app(|app| {
        app.encounters.simulate_rename("Brannoch Vale", LONG_NAME);
        app.encounters.simulate_sync_conflict(LONG_NAME);
        let run = app.encounters.run_mut().unwrap();
        let wolf = run.current().unwrap();
        run.run_command(Command::Condition(
            wolf,
            "Hold Person 10 rounds, end of Iselle Marrowind’s turn".into(),
        ));
    });
    shell.show_page(Page::Encounters);
    shell.click("id:run-strip-next-turn");
    let reminder = shell.read_run(|run| {
        run.turn_reminders()
            .expect("the target’s clock follows Iselle")
            .2
    });
    assert!(
        reminder.contains("Cinder Wolf 2: Hold Person"),
        "{reminder}"
    );
    for name in [
        &*reminder,
        "id:run-strip-undo",
        "id:run-strip-next-turn",
        "id:run-strip-conflict",
    ] {
        shell.expect_unclipped(name);
    }
    shell.capture("run-long-names__04-reminder-and-conflict__960x1080");
    shell.click("id:run-strip-undo");
    shell.expect_no_target(&reminder, "Undo returns to the wolf");

    // The wolves have the same actions. Check which one the shortcut actually arms.
    shell.click("Back to fight");
    for _ in 0..shell.read_run(|run| run.state().order.len()) {
        if current_name(&mut shell).as_deref() == Some("Cinder Wolf 1") {
            break;
        }
        shell.click("Next turn");
    }
    for undo in ["button", "ctrl-z"] {
        shell.show_page(Page::Library);
        shell.click("id:run-strip-next-turn");
        if undo == "button" {
            shell.click("Undo turn");
        } else {
            shell.press(undo);
        }
        shell.click("Back to fight");
        shell.press("ctrl-1");
        shell.read_run(|run| {
            let turn = run.current().unwrap();
            assert_eq!(
                (run.key_row(), run.panel_row(), run.armed().map(|a| a.actor)),
                (turn, turn, Some(turn)),
                "the restored actor takes Ctrl+1 after {undo}"
            );
        });
        shell.click("Stop");
    }
    shell.click_through(&["Next turn", "Ember Cultist", "id:run-undo"]);
    assert!(
        shell.has_target("Selected: Ember Cultist"),
        "Undo keeps a deliberate selection"
    );
    shell.click("Next turn");
    shell.type_text("7");
    shell.click("id:run-undo");
    assert_eq!(
        shell.read_run(|run| (
            run.state().participants[run.key_row()].name.clone(),
            run.amount().to_owned()
        )),
        ("Cinder Wolf 2".to_owned(), "7".to_owned()),
        "Undo leaves a prepared amount on its owner"
    );
}

/// The ended view with loot to roll; Roll all rolls it.
#[test]
fn run_loot() {
    let mut shell = Shell::new("run-loot", Seed::Loot);
    crate::gui::pages::sessions::tests::new_session_on_page(&mut shell, "Below the lake");
    let note = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
    let read = || std::fs::read_to_string(&note.path).unwrap();
    let before = read();
    // The fixture's run with loot, by name: the first saved run depends on when the list is read.
    open_saved(&mut shell, crate::fixtures::RUN_VAULT);
    shell.capture("run-loot__01-loot-on-the-card__1200x800");
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.setup_details.push_str("\n- Roll missing\n");
    });
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    shell.capture("run-loot__02-ended-with-loot__1200x800");
    // Two rolls for the encounter and one for the guard. The missing table waits.
    let unrolled = shell.read_run(|run| {
        let holders: Vec<_> = run.holders().into_iter().filter(|h| h.open).collect();
        run.unrolled(&holders).ready.len()
    });
    assert_eq!(unrolled, 2);
    let pending = shell.read_run(|run| run.rewards().not_rolled);
    assert_eq!(pending, 3);
    assert!(shell.shows_text(&format!(
        "Add rewards will mark {pending} loot lines as not rolled."
    )));
    assert!(shell.shows_text("2 lines ready, 3 rolls · 1 line needs a table"));
    shell.expect_unclipped("Roll all");
    shell.click("Roll all");
    shell.read_run(|run| {
        assert_eq!(run.state().loot.len(), unrolled);
        assert_eq!(run.state().loot.values().map(Vec::len).sum::<usize>(), 3);
    });
    shell.expect_no_target("Roll all", "only the missing table is left");
    assert!(shell.shows_text("1 line needs a table"));
    let rolled = shell.read_run(|run| run.state().loot.clone());
    shell.capture("run-loot__03-loot-rolled__1200x800");
    shell.click("Veilglass Lantern");
    assert!(shell.lookup_open(), "a reward opens beside the result");
    assert_eq!(
        shell.lookup_entry_name().as_deref(),
        Some("Veilglass Lantern")
    );
    assert_eq!(shell.page(), Page::Run);
    shell.capture("run-loot__04-item-in-lookup__1200x800");
    shell.expect_unclipped("Add rewards");
    shell.click("Add rewards");
    let written = read();
    assert!(
        written.contains("120 gp") && written.contains("XP "),
        "{written}"
    );
    shell.expect_no_target("Add rewards", "already recorded");
    shell.expect_unclipped("Undo add rewards");
    shell.expect_no_target("Open session note", "the recorded loot matches");
    shell.capture("run-loot__05-rewards-written__1200x800");
    let close = shell.expect_unclipped("Close fight");
    let undo = shell.expect_unclipped("id:run-undo");
    let resume = shell.expect_unclipped("Continue fight");
    assert!(
        close.bottom() <= undo.top() && undo.top() == resume.top() && undo.right() <= resume.left(),
        "give the ended title room beside Lookup: {close:?} {undo:?} {resume:?}"
    );
    shell.click("Undo: 3 loot rolls");
    assert!(shell.read_run(|run| run.ended() && run.state().loot.is_empty()));
    assert!(shell.shows_text("2 lines ready, 3 rolls · 1 line needs a table"));
    for key in [false, true] {
        let redo = shell.read_run(|run| run.redo_label().unwrap());
        shell.expect_unclipped(&redo);
        if key {
            shell.update(|root, window, cx| window.focus(&root.focus, cx));
            shell.press("ctrl-shift-z");
        } else {
            shell.click(&redo);
        }
        assert_eq!(shell.read_run(|run| run.state().loot.clone()), rolled);
        shell.click("Undo: 3 loot rolls");
        assert!(shell.read_run(|run| run.ended() && run.state().loot.is_empty()));
    }
    assert_eq!(read(), written, "loot changes leave recorded awards alone");
    shell.expect_unclipped("Open session note");
    assert!(shell.shows_text("The loot differs from the session note."));
    shell.click("Undo add rewards");
    assert_eq!(read(), before);
    shell.click("Add rewards");
    let unrolled = read();
    assert!(unrolled.contains("not rolled") && unrolled != written);
    shell.expect_no_target(
        "Open session note",
        "the current unrolled lines match again",
    );
    shell.click("Roll all");
    shell.expect_unclipped("Open session note");
    assert_eq!(read(), unrolled);
    let mut shell = shell.restart("run-loot", crate::gui::harness::Exit::Crash);
    crate::gui::pages::encounters::tests::ready(&mut shell);
    shell.click("id:encounters-sections-History");
    shell.click_starting("id:history-open:");
    assert!(shell.read_app(|app| app.encounters.history_open()));
    assert!(shell.shows_text("In notes"));
    shell.capture("run-loot__06-history-after-restart__1200x800");
    shell.scroll_into_view("Copy rewards");
    shell.click("Copy rewards");
    let copied = shell.clipboard_text().unwrap();
    assert!(
        copied.contains("XP ")
            && copied.contains("120 gp")
            && copied.contains("Vault key")
            && copied.contains("missing (not rolled)"),
        "History copies saved rewards: {copied}"
    );
    shell.expect_no_target("Add rewards", "restart recognises the existing block");
    shell.expect_no_target("Undo add rewards", "Undo ends on restart");
    assert_eq!(read(), unrolled);
    shell.click("Open session note");
    assert_eq!(shell.page(), Page::Sessions);
    assert_eq!(shell.read_app(|app| app.sessions.selected()), Some(note.id));
    assert_eq!(read(), unrolled);
}

#[test]
fn run_loot_history_layout() {
    let views = crate::gui::harness::layout(
        "run-loot-history",
        Seed::Loot,
        |shell| {
            open_saved(shell, crate::fixtures::RUN_VAULT);
            shell.click_through(&["End fight…", "id:run-end-confirm", "Close fight"]);
            crate::gui::pages::encounters::tests::ready(shell);
            shell.click("id:encounters-sections-History");
            shell.click_starting("id:history-open:");
            shell.scroll_into_view("Copy rewards");
        },
        |shell| {
            shell.expect_unclipped("Copy rewards");
            let size = shell.expect_unclipped("Selected encounter pane").size;
            let event = shell.read_app(|app| {
                app.timeline
                    .events()
                    .iter()
                    .find(|e| e.title == "Sunken Vault")
                    .unwrap()
                    .id
                    .clone()
            });
            shell.scroll_into_view("Open in Timeline");
            shell.click("Open in Timeline");
            assert_eq!(
                shell.read_app(|app| app.timeline_page.selected.clone()),
                Some(event),
                "open the unassigned fight's own event"
            );
            size
        },
    );
    assert!(
        views.compact.height < views.desktop.height && views.desktop.height < views.full_4k.height,
        "a taller History pane shows more of the log beside rewards"
    );
}

#[test]
fn run_loot_by_keyboard_beside_lookup() {
    for width in [960, 1920] {
        let mut shell = Shell::sized("run-rewards", Seed::Loot, width as f32, 1080.);
        crate::gui::pages::sessions::tests::new_session_on_page(
            &mut shell,
            "The vaulted halls below the lake",
        );
        let note = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
        let before = std::fs::read_to_string(&note.path).unwrap();
        crate::gui::pages::sessions::tests::new_session(&mut shell, "The submerged door");
        let next = shell.read_app(|app| app.sessions.gv_selected_note().unwrap().clone());
        let untouched = std::fs::read_to_string(&next.path).unwrap();
        open_saved(&mut shell, crate::fixtures::RUN_VAULT);
        shell.click_through(&["End fight…", "id:run-end-confirm", "Veilglass Lantern"]);
        assert!(shell.lookup_open());
        shell.update_app(|app| {
            let id = app.encounters.run().unwrap().id();
            let event = app
                .timeline
                .run_events()
                .of_run(id)
                .next()
                .unwrap()
                .1
                .id
                .clone();
            app.timeline.edit_event(&event, |event| {
                event.move_run_to(note.id);
                event.record_play(Some(next.id), 10);
            });
            app.timeline.save();
        });
        shell.expect_no_target(
            "Add rewards",
            "choose one of the fight’s two sessions first",
        );
        shell.click("Choose session");
        shell.capture(&format!("run-rewards__00-choose__{width}x1080"));
        shell.click(&note.label());
        let copy = shell.expect_unclipped("Copy loot");
        shell.click("Copy loot");
        assert_eq!(shell.expect_unclipped("Copied"), copy);
        assert_eq!(shell.expect_unclipped("Copy loot"), copy);
        use crate::gui::pages::party::tests::tab_to_entry;
        shell.expect_unclipped("Add rewards");
        tab_to_entry(&mut shell, "Add rewards");
        shell.capture(&format!("run-rewards__01-add__{width}x1080"));
        shell.press("enter");
        assert!(
            std::fs::read_to_string(&note.path)
                .unwrap()
                .contains("120 gp")
        );
        shell.click("Copy loot");
        shell.expect_unclipped("Undo add rewards");
        tab_to_entry(&mut shell, "Undo add rewards");
        shell.capture(&format!("run-rewards__02-undo__{width}x1080"));
        shell.press(if width == 960 { "space" } else { "ctrl-z" });
        assert_eq!(std::fs::read_to_string(&note.path).unwrap(), before);
        shell.click_through(&["Include XP", "Add rewards"]);
        let loot_only = std::fs::read_to_string(&note.path).unwrap();
        assert!(
            loot_only.contains("120 gp")
                && !loot_only.contains("XP ")
                && shell.shows_text("Recorded · No XP"),
            "the XP choice controls the award and stays visible"
        );
        assert!(
            !shell.shows_text("Recorded · No XP. XP differs from the fight."),
            "omitting XP is deliberate"
        );
        shell.click("Undo add rewards");
        assert!(shell.lookup_open());
        assert_eq!(std::fs::read_to_string(&next.path).unwrap(), untouched);
        assert_eq!(shell.selected_session(), Some(next.id));
        assert_eq!(shell.page(), Page::Run);

        // The same result belongs to this fight even when it moves to History.
        shell.click("Add rewards");
        shell.click("Close fight");
        crate::gui::pages::encounters::tests::ready(&mut shell);
        shell.click("id:encounters-sections-History");
        shell.click_starting("id:history-open:");
        shell.scroll_into_view("Undo add rewards");
        shell.click("Copy rewards");
        tab_to_entry(&mut shell, "Undo add rewards");
        shell.press(if width == 960 { "ctrl-z" } else { "space" });
        assert!(
            std::fs::read_to_string(&note.path).unwrap() == before
                && std::fs::read_to_string(&next.path).unwrap() == untouched
                && shell.has_target("Add rewards"),
            "History Undo restores only the award"
        );
    }
}

#[test]
fn run_loot_only_standing() {
    let mut shell = Shell::sized("run-loot", Seed::Loot, 960., 1080.);
    open_saved(&mut shell, crate::fixtures::RUN_VAULT);
    shell.update_app(|app| app.encounters.run_mut().unwrap().setup_details.clear());
    shell.click("Vault Guard");
    shell.type_text("+1");
    shell.press("enter");
    shell.click_through(&["End fight…", "id:run-end-confirm"]);
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Keep this".into()));
    });
    shell.expect_unclipped("Copy loot");
    shell.expect_no_target("Add rewards", "this fight has no session");
    shell.click("Copy loot");
    assert_eq!(shell.clipboard_text().as_deref(), Some("Keep this"));
    assert!(!shell.has_target("Copied"));
    shell.screen_reader();
    assert_eq!(
        shell.accessible("Button", "Copy loot")["description"],
        "Creatures still standing keep their unrolled loot."
    );
    shell.click("1 creature still carries loot");
    shell.capture("run-loot__08-standing__960x1080");
    shell.click_through(&["Roll gems for Vault Guard", "Copy loot"]);
    let line = crate::encounter_run::loot::place("actor_guard", 1);
    let gem = shell.read_run(|run| run.state().loot[&line][0].text.clone());
    let copied = format!("**Vault Guard**\n- {gem}");
    assert!(
        shell.shows_text("Included in rewards"),
        "identify the standing guard’s roll"
    );
    assert_eq!(shell.clipboard_text().unwrap(), copied);
    assert!(shell.has_target("Copied"));
    shell.click("id:run-undo");
    assert!(!shell.has_target("Copied"));
    shell.click("Copy loot");
    assert_eq!(shell.clipboard_text().unwrap(), copied);
}

/// The fixture's saved run, signed in, with the party's sheets read.
fn signed_in_run(shell: &mut Shell) {
    shell.update_app(|app| {
        app.settings.simulate(crate::settings::Account::Connected);
    });
    open_saved(shell, RUN);
    shell.wait_until("the party's sheets", |root| {
        let reader = &root.app.party.reader;
        !reader.loading() && !reader.sheets.is_empty()
    });
}

/// The roster row's accessible name (`row_name`: its name, HP, state words and sync state).
fn row_words(shell: &mut Shell, name: &str) -> String {
    shell.settle();
    crate::gui::kit::probe::unique_name(|words| words.starts_with(&format!("{name}, ")))
        .unwrap_or_else(|| panic!("no row {name}"))
}

/// Three reminders on one turn that start with the same words (T20.4, case D).
const REMINDERS: [&str; 3] = [
    "Wis save DC 15 (Hold Person) on its turn",
    "Wis save DC 15 (Hold Person) ends 10 rounds",
    "Wis save DC 15 (Hold Monster) on its turn",
];

/// Both the visible count and the full name belong to this button.
fn three_reminders(current: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    let name = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with(&format!("Reminders for {current}"))
    })?;
    let bounds = crate::gui::kit::probe::find(&name)?;
    crate::gui::kit::probe::find_all("3")
        .into_iter()
        .find(|seen| *seen == bounds)
}

fn sync_of(shell: &mut Shell, name: &str) -> Option<splat_party::combat_sync::SyncState> {
    shell.read_app(|app| {
        let run = app.encounters.run()?;
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == name)?;
        run.syncs().get(&at).map(|sync| sync.state())
    })
}

/// The HP comparison for this participant.
pub(super) fn conflict_choice(shell: &mut Shell, who: &str, use_sheet: bool) -> String {
    conflict_choice_for(shell, who, "hp", use_sheet)
}

/// A sheet can have several conflicts at once. A choice belongs to a character and a group.
fn conflict_choice_for(shell: &mut Shell, who: &str, key: &str, use_sheet: bool) -> String {
    shell.read_run(|run| {
        let index = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == who)
            .unwrap();
        let row = run.syncs()[&index]
            .conflict_rows()
            .into_iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| {
                panic!(
                    "{who} has no {key} conflict: {:?}",
                    run.syncs()[&index].conflict_keys()
                )
            });
        format!(
            "{who} · {} · {}",
            row.title,
            if use_sheet {
                row.use_label
            } else {
                row.keep_label
            }
        )
    })
}

/// A conflict on a row, its choices in the panel, and Use D&D Beyond values settling it
/// (scenario `run-sync-conflict`).
#[test]
fn run_sync_conflict() {
    use splat_party::combat_sync::SyncState;
    let mut shell = Shell::new("run-sync-conflict", Seed::Campaign);
    signed_in_run(&mut shell);
    shell.capture("run-sync-conflict__01-run-before-conflict__1200x800");
    shell.update_app(|app| {
        app.encounters.simulate_sync_conflict("Brannoch Vale");
    });
    shell.capture("run-sync-conflict__02-conflict-with-nothing-expanded__1200x800");
    // 03: closing the app with the sync unsettled warns, names the character, and offers to
    // review the conflict.
    let closes = shell.update(|root, window, cx| root.should_close(window, cx));
    assert!(!closes, "the app stays open while the conflict waits");
    assert!(
        shell.shows_text("Brannoch Vale has a sync conflict")
            && shell.has_target("Review conflict")
            && shell.has_target("Keep running"),
        "the close prompt names the conflict: {:?}",
        crate::gui::kit::probe::names()
    );
    shell.capture("run-sync-conflict__03-close-with-pending-sync__1200x800");
    shell.expect_unclipped("Close now");
    assert!(shell.shows_text("Choose which HP to keep, or close and choose next time."));
    // 04: Review conflict closes the prompt and selects the character.
    shell.click("Review conflict");
    shell.expect_no_target("Keep running", "the close prompt is gone");
    assert_eq!(
        shell.read_run(|run| { run.state().participants[run.page.selected()].name.clone() }),
        "Brannoch Vale",
        "Review conflict selects the character"
    );
    shell.capture("run-sync-conflict__04-review-conflict-from-app-close__1200x800");
    shell.click_through(&["Pause fight"]);
    assert!(
        shell.expect_unclipped("Back to fight").right()
            < shell.expect_unclipped("Pause now").left()
    );
    shell.press("enter");
    assert!(
        shell.read_run(|run| !run.closing()),
        "Enter keeps the fight running"
    );
    // From another page the strip shows the conflict and its Next turn still acts, then the DM goes
    // back to the run and opens the conflict on its row.
    let before = current_name(&mut shell);
    shell.show_page(Page::Library);
    // The strip's link (`kit::status_link`) names its words as its target; it stands in view.
    let (link, view) = crate::gui::kit::probe::find_in_view("Sync conflict: Brannoch Vale")
        .expect("the strip shows the conflict");
    assert!(
        view.contains(&link.center()),
        "the strip’s conflict link {link:?} is in view {view:?}"
    );
    shell.click("id:run-strip-next-turn");
    assert_ne!(
        current_name(&mut shell),
        before,
        "the strip's Next turn acts"
    );
    shell.click_through(&["Back to fight", "Brannoch Vale"]);
    assert_eq!(
        sync_of(&mut shell, "Brannoch Vale"),
        Some(SyncState::Conflict)
    );
    shell.capture("run-sync-conflict__05-conflict-panel__1200x800");
    let choice = conflict_choice(&mut shell, "Brannoch Vale", true);
    shell.click(&choice);
    assert_ne!(
        sync_of(&mut shell, "Brannoch Vale"),
        Some(SyncState::Conflict)
    );
    shell.capture("run-sync-conflict__06-conflict-resolved__1200x800");
    shell.click("Ember Cultist");
    shell.click_starting("Ember Burst");
    shell.click("Cinder Wolf 1");
    shell.click("Roll damage");
    shell.update_app(|app| {
        app.encounters.simulate_sync_conflict("Brannoch Vale");
        app.encounters.simulate_sync_conflict("Iselle Marrowind");
    });
    let lines = shell.read_run(|run| run.log_len());
    let mark = shell.expect_unclipped("Review conflict for Iselle Marrowind");
    assert!(
        shell
            .unique_text(
                |text, seen| matches!(text, "Conflict" | "Fix") && mark.contains(&seen.center())
            )
            .is_some(),
        "one conflict mark and its label on the roster"
    );
    shell.click("Review conflict for Iselle Marrowind");
    let use_iselle = conflict_choice(&mut shell, "Iselle Marrowind", true);
    shell.expect_unclipped(&use_iselle);
    shell.read_run(|run| {
        assert_eq!(run.log_len(), lines, "review does not roll");
        assert!(run.armed().is_none() && run.amount().is_empty() && run.page.also().is_empty());
        assert_eq!(run.key_row(), run.page.selected());
        assert_eq!(
            run.state().participants[run.panel_row()].name,
            "Iselle Marrowind"
        );
    });
    shell.click(&use_iselle);
    shell.click("Resume Ember Burst");
    shell.click("Cinder Wolf 2");
    for (name, half) in [("Cinder Wolf 1", true), ("Cinder Wolf 2", false)] {
        if shell.read_run(|run| {
            run.page
                .halved()
                .iter()
                .any(|&i| run.state().participants[i].name == name)
        }) != half
        {
            shell.click(&format!("Half damage for {name}"));
        }
    }
    let pending = |shell: &mut Shell| {
        shell.read_run(|run| {
            let rows = run
                .targets()
                .into_iter()
                .map(|i| (i, run.takes_half(i), run.row_badge(i)))
                .collect::<Vec<_>>();
            let hp = run
                .state()
                .participants
                .iter()
                .map(|p| (p.hp(), p.temporary_hp))
                .collect::<Vec<_>>();
            (
                run.log_len(),
                run.save_caster(),
                rows,
                run.amount().to_owned(),
                hp,
            )
        })
    };
    let before = pending(&mut shell);
    shell.show_page(Page::Library);
    shell.click("id:run-strip-conflict");
    shell.press("enter");
    shell.capture("run-sync-conflict__06b-interrupted__1200x800");
    shell.click("Resume Ember Burst");
    assert_eq!(
        pending(&mut shell),
        before,
        "resume restores both rulings without rolling or dealing damage"
    );
    shell.click("Review conflict for Brannoch Vale");
    let choice = conflict_choice(&mut shell, "Brannoch Vale", true);
    shell.click(&choice);

    // The reviewed cast requires all its participants, even its second target.
    shell.right_click("Cinder Wolf 2");
    shell.click(Query::menu("Mark absent"));
    assert!(
        !shell.has_target("Resume Ember Burst"),
        "an absent participant cannot receive the interrupted cast"
    );
    shell.click("id:run-undo");
    shell.expect_unclipped("Resume Ember Burst");

    // 07: with a connection, Start combat sync turns sync on for the whole party, and every party row
    // says its state.
    const PARTY: [&str; 5] = [
        "Brannoch Vale",
        "Iselle Marrowind",
        "Kestrel Dunmoor",
        "Oren Thistlewick",
        "Sable Harrowgate",
    ];
    shell.update_app(|app| app.encounters.simulate_connection());
    shell.click("Start combat sync");
    for name in PARTY {
        // The state word drawn in the row, not only its accessible name.
        let row = shell.expect_bounds(name, "the party row");
        assert!(
            shell.texts().iter().any(|(text, seen)| {
                (text == "Reading sheet…" || text == "Matched at last read")
                    && row.contains(&seen.center())
            }),
            "{name}’s row draws its sync state"
        );
        let words = row_words(&mut shell, name);
        assert!(
            words.ends_with(", Reading sheet…") || words.ends_with(", Matched at last read"),
            "{name}’s row says its sync state: {words:?}"
        );
    }
    shell.expect_bounds("Stop sync", "sync can be stopped");
    shell.capture("run-sync-conflict__07-party-sync-on__1200x800");

    // 08: a sheet read takes the character's Undo step away, and the notice under the roster
    // says so, with what changed; no row moves.
    if shell.has_target("Dismiss this message") {
        shell.click("Dismiss this message");
    }
    let rows = |shell: &mut Shell| PARTY.map(|name| shell.bounds(name));
    let rows_before = rows(&mut shell);
    let hp = participant(&mut shell, "Brannoch Vale").hp().expect("HP");
    let notice = format!(
        "Brannoch Vale’s sheet changed: HP {hp} → {} · 1 Undo step removed",
        hp - 3
    );
    assert!(!shell.shows_text(&notice));
    shell.update_app(|app| app.encounters.simulate_read("Brannoch Vale", 3));
    assert!(
        shell.shows_text(&notice),
        "the notice says {notice:?}: {:?}",
        shell.texts()
    );
    assert_eq!(rows(&mut shell), rows_before, "a notice moves no row");
    shell.capture("run-sync-conflict__08-undo-boundary-for-one-character__1200x800");
    // A new run action clears the notice.
    shell.click("Next turn");
    assert!(
        !shell.has_target("Resume Ember Burst"),
        "the next turn ends the interrupted action"
    );
    assert!(
        !shell.shows_text(&notice),
        "the next turn clears the notice"
    );
    shell.click("Stop sync");
    if shell.has_target("id:confirm-stop-sync") {
        shell.click("id:confirm-stop-sync");
    }
    assert!(shell.read_run(|run| run.syncs().values().all(|sync| !sync.enabled)));

    // 09: a conflict on the current turn's row beside three reminders, with Lookup open: the
    // conflict and the reminder count both stay whole before Undo.
    let current = current_name(&mut shell).expect("a turn");
    let at = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .position(|p| p.name == current)
            .unwrap()
    });
    shell.click(&current);
    for words in REMINDERS {
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            run.run_command(Command::Condition(at, words.to_owned()));
        });
    }
    shell.update_app(|app| app.encounters.simulate_sync_conflict("Oren Thistlewick"));
    shell.press("ctrl-k");
    shell.type_text("hold person");
    let conflict =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Sync conflict: Oren"))
            .and_then(|name| shell.bounds(&name))
            .expect("the conflict on the header’s line");
    let undo = shell.expect_bounds("id:run-undo", "Undo");
    assert!(
        conflict.right() < undo.left(),
        "the conflict {conflict:?} ends before Undo {undo:?}"
    );
    shell.expect_no_target("Review", "the conflict’s words are its one review link");
    let visible = three_reminders(&current);
    assert!(
        visible.is_some_and(|at| at.left() > conflict.right() && at.right() < undo.left()),
        "three reminders fit beside the conflict and Undo"
    );
    shell.capture("run-sync-conflict__09-conflict-and-reminders-beside-lookup__1200x800");
    shell.click("id:run-turn-reminders");
    let open = |shell: &mut Shell| {
        shell.has_text(|line| line.starts_with("Reminders for ") && line.contains("Hold Monster"))
    };
    let mouse = open(&mut shell);
    shell.press("escape enter");
    assert!(
        mouse && open(&mut shell),
        "open the reminder list by mouse and keyboard"
    );
    shell.press("escape");
    // At 1920x1080 the count fits where the whole reminders do not: it shows whole between
    // the conflict and Undo.
    let mut wide = Shell::sized("run-sync-conflict", Seed::Campaign, 1920.0, 1080.0);
    signed_in_run(&mut wide);
    let current = current_name(&mut wide).expect("a turn");
    wide.update(|root, _, cx| {
        let run = root.app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == current)
            .unwrap();
        for words in REMINDERS {
            run.run_command(Command::Condition(at, words.to_owned()));
        }
        root.app
            .encounters
            .simulate_sync_conflict("Oren Thistlewick");
        cx.notify();
    });
    let reminders = three_reminders(&current).unwrap_or_else(|| {
        panic!(
            "the reminders show at 1920: {:?}",
            crate::gui::kit::probe::names()
        )
    });
    let conflict =
        crate::gui::kit::probe::unique_name(|name| name.starts_with("Sync conflict: Oren"))
            .and_then(|name| wide.bounds(&name))
            .expect("the conflict");
    let undo = wide.bounds("id:run-undo").expect("Undo");
    let count = wide.read_window(|window, _| super::header::reminder_button("3").width(window));
    assert!(
        crate::gui::kit::probe::layout::whole_label("3", reminders, || wide.settle()),
        "the count is fully visible inside the reminder button"
    );
    assert!(
        reminders.left() > conflict.right()
            && reminders.right() < undo.left()
            && reminders.size.width + px(1.) >= count,
        "the whole count {reminders:?} ({count:?}) stands between the conflict {conflict:?} and Undo {undo:?}"
    );
    // The same panel at 960x640.
    let mut small = Shell::small("run-sync-conflict", Seed::Campaign);
    signed_in_run(&mut small);
    small.update(|root, _, _| {
        root.app.encounters.simulate_sync_conflict("Brannoch Vale");
    });
    small.click("Brannoch Vale");
    small.capture("run-sync-conflict__05-conflict-panel__960x640");
    let choice = conflict_choice(&mut small, "Brannoch Vale", true);
    small.click(&choice);
    small.update_app(|app| app.encounters.simulate_connection());
    small.click("Start combat sync");
    // A slot edit survives a stop and a reconnect in memory only. Review must reach the
    // character even from Arrivals. Accepting the sheet's value ends the warning.
    let sheet = serde_json::json!({
        "id": 11, "canEdit": true, "removedHitPoints": 0, "temporaryHitPoints": 0,
        "spellSlots": [{"level": 1, "used": 1}]
    });
    small.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let row = run.page.selected();
        let sync = run.sync_editor(row).unwrap();
        let max = sync.max_hp().unwrap();
        sync.simulate_sheet(11, max, &sheet);
        let mut slots = sync.values()["slots"].clone();
        slots["level1"] = 2.into();
        sync.set_group("slots", slots);
        sync.stop();
        sync.start();
        sync.simulate_sheet(11, max, &sheet);
        run.page.show(Panel::Groups);
    });
    assert_eq!(
        sync_of(&mut small, "Brannoch Vale"),
        Some(SyncState::Conflict)
    );
    assert!(!small.close_window());
    let loss = "Closing loses unconfirmed changes for Brannoch Vale (Spell slots).";
    assert!(
        small.shows_text(loss),
        "{:?}",
        small.visible_words().collect::<Vec<_>>()
    );
    small.expect_unclipped("Close and lose changes");
    small.expect_no_target("Close now", "the slot is not saved");
    assert!(!small.has_text(|words| words.contains("choose next time")));
    small.capture("run-sync-conflict__10-slot-loss__960x640");
    small.click("Review conflict");
    let use_slots = conflict_choice_for(&mut small, "Brannoch Vale", "slots", true);
    small.expect_unclipped(&use_slots);
    small.click_through(&["Stop sync", "id:confirm-stop-sync"]);
    assert_eq!(
        sync_of(&mut small, "Brannoch Vale"),
        Some(SyncState::NotSent)
    );
    small.click_through(&["Pause fight"]);
    assert!(small.shows_text(loss));
    small.click_through(&["Back to fight", "Start combat sync"]);
    assert_eq!(
        sync_of(&mut small, "Brannoch Vale"),
        Some(SyncState::FirstRead)
    );
    small.expect_no_target(&use_slots, "wait for a fresh read");
    small.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let row = run.page.selected();
        let max = run.state().participants[row].max_hp.unwrap();
        run.sync_editor(row)
            .unwrap()
            .simulate_sheet(11, max, &sheet);
    });
    small.click_through(&["Review conflict for Brannoch Vale", &use_slots]);
    small.read_run(|run| {
        assert_eq!(
            run.syncs()[&run.page.selected()].values()["slots"]["level1"],
            1
        );
        assert!(
            run.unsent_only_here_names().is_empty(),
            "{:?}",
            run.sync_loss()
        );
    });
}

/// Correct holds the same sync editor as the Party page: a press on − changes the sheet's HP in
/// the sync, the run takes it into the participant, and the Sheet tab shows the party sheet's
/// pages, whose numbers roll for this row.
#[test]
fn run_correct_sync_editor() {
    use splat_party::combat_sync::SyncState;
    let mut shell = Shell::sized("run-sync-states", Seed::Campaign, 1200.0, 1600.0);
    signed_in_run(&mut shell);
    shell.update_app(|app| app.encounters.simulate_connection());
    shell.click("Start combat sync");
    shell.update_app(|app| {
        app.encounters
            .simulate_sync_state("Iselle Marrowind", SyncState::Matching);
    });
    shell.click_through(&["Iselle Marrowind", "Correct"]);
    shell.expect_no_target(
        "Sync this sheet with D&D Beyond",
        "Correct follows the whole fight",
    );
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Record);
    shell.expect_no_target("Clear Current HP", "a participant in combat needs HP");
    shell.expect_no_target(
        "Clear Maximum HP",
        "a participant in combat needs maximum HP",
    );
    assert_eq!(
        crate::gui::kit::probe::find_all("Decrease Current HP").len(),
        1
    );
    assert!(shell.shows_text("Current HP syncs with Iselle Marrowind on D&D Beyond."));
    let controls = |shell: &mut Shell| {
        ["Read now", "Decrease Current HP", "Increase Current HP"]
            .map(|name| shell.expect_unclipped(name))
    };
    let positions = controls(&mut shell);
    let left = shell.expect_unclipped("Current HP").left();
    let aligned = [
        "Temporary HP",
        "Death save successes",
        "Death save failures",
        "Initiative for Iselle Marrowind",
    ]
    .map(|name| shell.expect_unclipped(name).left());
    assert_eq!(aligned, [left; 4], "Correct aligns linked values with HP");
    let finish = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        run.sync_editor(run.page.selected()).unwrap().hold_read()
    });
    assert!(shell.shows_text("Reading…"));
    assert_eq!(
        controls(&mut shell),
        positions,
        "a timed read moved Correct"
    );
    shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        finish(run.sync_editor(run.page.selected()).unwrap());
    });
    assert_eq!(controls(&mut shell), positions, "a reply moved Correct");
    let before = participant(&mut shell, "Iselle Marrowind")
        .hp()
        .expect("HP");
    shell.click("Decrease Current HP");
    let removed = shell.read_run(|run| {
        let at = run
            .state()
            .participants
            .iter()
            .position(|p| p.name == "Iselle Marrowind")
            .unwrap();
        run.syncs()[&at].values()["hp"]["removedHitPoints"].clone()
    });
    let max = participant(&mut shell, "Iselle Marrowind")
        .max_hp
        .expect("max HP");
    assert_eq!(removed, max - before + 1, "the sync holds the new HP");
    assert_eq!(
        participant(&mut shell, "Iselle Marrowind").hp(),
        Some(before - 1),
        "the run takes the sheet's new HP"
    );
    shell.capture("run-sync-states__05-correct-sync-editor__1200x1600");
    // Close Correct to return to the selected player’s sheet.
    shell.click("Close Correct");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Reference);
    shell.expect_bounds("id:run-sheet-pages-Overview", "the sheet's page tabs");
    shell.capture("party-from-run__02-sheet-beside-run__1200x1600");
    let (check, dex) = shell.read_run(|run| {
        let sheet = run.sheet.as_ref().expect("a linked sheet");
        (
            sheet.stat("strength_modifier"),
            sheet.stat("dexterity_modifier"),
        )
    });
    let check = check.expect("a sheet with a strength modifier");
    let log = shell.read_run(|run| run.state().log.len());
    shell.click(&format!("Strength {}", crate::design::signed(check)));
    assert_eq!(
        shell.read_run(|run| run.state().log.len()),
        log + 1,
        "the check rolls for this row, into the run's Log"
    );
    let dex = dex.expect("a sheet with a dexterity modifier");
    let number = format!("Dexterity {}", crate::design::signed(dex));
    shell.press("tab");
    let focused = crate::gui::kit::probe::focused().expect("Tab reaches the next roll");
    assert_eq!(
        focused.0,
        shell.expect_bounds(
            Query::under("run-check-dexterity", &number),
            "the Dexterity check"
        ),
        "Tab moves from Strength to Dexterity"
    );
    shell.press("space");
    assert_eq!(shell.read_run(|run| run.state().log.len()), log + 2);
    let line = shell.read_run(|run| run.state().log.last().unwrap().clone());
    assert!(
        line.contains("Iselle Marrowind") && line.contains("Dexterity"),
        "Space rolls Dexterity for Iselle: {line}"
    );
    shell.update_app(|app| {
        let sheet = app.encounters.run_mut().unwrap().sheet.as_mut().unwrap();
        crate::gui::pages::party::tests::add_cantrip(std::sync::Arc::make_mut(sheet));
    });
    shell.click("id:run-sheet-pages-Spells");
    shell.click_through(&["Filter spells", "Concentration"]);
    shell.type_in("Filter this page", "fire");
    shell.expect_no_target("Fire Bolt", "Concentration excludes a matching spell name");
    shell.replace_in("Filter this page", "ash");
    shell.expect_unclipped("Ash Veil");
    shell.expect_no_target("Fire Bolt", "Run applies both spell filters");
    shell.click("Clear spell filter");
    shell.expect_no_target("Clear spell filter", "the menu choice is gone");
    shell.expect_no_target("Fire Bolt", "clearing the choice keeps the search for ash");
    shell.expect_unclipped("Ash Veil");
    shell.click("Clear sheet search");
    shell.expect_unclipped("Fire Bolt");
    crate::gui::pages::party::tests::read_cantrip(&mut shell);
    shell.capture("party-from-run__04-cantrip__1200x1600");
    shell.click("Fire Bolt");
    assert!(shell.shows_text("Range: 120 ft"));
    assert!(shell.shows_text("Hurl a mote of fire at a creature or object."));
    shell.capture("party-from-run__04b-fire-bolt__1200x1600");
    shell.click("id:run-sheet-pages-Actions");
    let fire_bolt = shell.target_starting("Fire Bolt");
    let tile = shell.expect_unclipped(&fire_bolt);
    crate::gui::pages::reader::tests::rest_pointer(&mut shell, tile.center());
    shell.wait(crate::gui::kit::link_card::WAIT + std::time::Duration::from_millis(50));
    shell.expect_unclipped("Link card");
    assert!(shell.shows_text("Hurl a mote of fire at a creature or object."));
    assert!(shell.shows_text("Range: 120 ft"));
    assert!(shell.shows_text("Press to choose a target."));
    shell.capture("party-from-run__05-fire-bolt__1200x1600");
    assert!(shell.read_run(|run| run.armed().is_none()));
    shell.press("escape");
    let attack = shell.read_run(|run| run.chips(run.panel_row())[0].clone());
    crate::gui::pages::party::tests::tab_to_entry(&mut shell, &attack.label);
    shell.press("shift-f10");
    shell.expect_unclipped("Roll with disadvantage");
    shell.press("escape");
    assert!(
        shell.read_run(|run| run.armed().is_none()),
        "closing the sheet menu leaves the attack idle"
    );
    shell.press("space");
    assert!(
        shell.read_run(|run| {
            run.armed_view()
                .is_some_and(|view| view.link == attack.link)
        }),
        "Space still arms the focused sheet attack after Escape"
    );
    shell.capture("party-from-run__03-attack-armed__1200x1600");
    shell.press("escape");
    shell.click("id:run-sheet-pages-Overview");
    // A long rest waits for this row's sync, then the DM stops sync for the fight.
    // Correct's footer says the rest did not go; another row's Correct does not show
    // it; back on this row, Dismiss ends it there.
    shell.click("Correct");
    let at = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        run.state()
            .participants
            .iter()
            .position(|p| p.name == "Iselle Marrowind")
            .unwrap()
    });
    // A sync with nothing unsent, so the rest can wait for the next exchange.
    shell.update_app(|app| {
        app.encounters
            .simulate_sync_state("Iselle Marrowind", SyncState::Matching);
    });
    let queued = shell.update(|root, _, cx| {
        let sync = root
            .app
            .encounters
            .run_mut()
            .unwrap()
            .sync_editor(at)
            .unwrap();
        cx.notify();
        sync.request(splat_party::combat_sync::SheetAction::LongRest {
            reset_max_hp_bonus: false,
            reduce_exhaustion: false,
        })
    });
    assert_eq!(queued, Ok(()), "the rest waits for the next exchange");
    assert!(!shell.close_window(), "a rest still needs its reply");
    assert!(shell.has_text(|text| text.contains("sheet action for Iselle Marrowind")));
    shell.click("Keep running");
    shell.click("Stop sync");
    assert!(shell.has_text(|text| text.contains("Iselle Marrowind") && text.contains("long rest")));
    shell.click("id:confirm-stop-sync");
    assert!(
        shell.read_run(
            |run| run.syncs().len() == 5 && run.syncs().values().all(|sync| !sync.enabled)
        )
    );
    let dropped = "Sync stopped. The long rest did not go to D&D Beyond.";
    shell.expect_bounds(dropped, "Correct says the rest did not go");
    let other = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        run.state()
            .participants
            .iter()
            .find(|p| p.name != "Iselle Marrowind")
            .map(|p| p.name.clone())
            .unwrap()
    });
    shell.click(&other);
    assert_eq!(
        shell.read(|root| root.app.encounters.run().unwrap().page.panel()),
        Panel::Record
    );
    shell.expect_no_target(dropped, "the result stays with its row");
    shell.click("Iselle Marrowind");
    shell.expect_bounds(dropped, "back on its row, it shows again");
    shell.click("Dismiss this message");
    shell.expect_no_target(dropped, "Dismiss ends it");
}
/// `shell` with a second `Goblin Wave` in `Encounter Groups/North`, its run open on Arrivals:
/// the shell, then the two groups' ids, the first folder's, then North's.
fn arrivals_with_twin(mut shell: Shell) -> (Shell, uuid::Uuid, uuid::Uuid) {
    let north = splat::character::stable_id("visual:group:goblin-wave-north");
    shell.update(|root, _, _| {
        let campaign = root.app.campaigns.active_campaign().unwrap();
        let relative = format!("Encounter Groups/North/{GROUP_GOBLINS}.md");
        let fields = format!(
            "splat_id: {north}\nsplat_kind: encounter_group\nsplat_name: {GROUP_GOBLINS}\nsplat_encounter_group:\n  side: enemies\n  members:\n  - creature: {{key: 'dnd2024:creatures/goblin_warrior'}}\n    count: 2\n"
        );
        let text = splat::content::formats::fixture(&relative, &fields, "").unwrap();
        crate::test_support::write_note_fixture(&campaign.path, &relative, None, &text).unwrap();
    });
    open_saved(&mut shell, RUN);
    shell.click("Add to fight");
    let (panel, first) = shell.read_app(|app| {
        let run = app.encounters.run().unwrap();
        let first = run
            .groups
            .iter()
            .flat_map(|groups| groups.iter())
            .find(|group| group.name == GROUP_GOBLINS && group.id != north)
            .map(|group| group.id);
        (run.page.panel(), first)
    });
    assert_eq!(panel, Panel::Groups);
    (shell, first.expect("the first Goblin Wave"), north)
}

/// Arrivals: a group for any encounter is found in Find a group (`kit::Picker`), not listed.
/// Each chosen group's heading says the fight after it joins; a typed total and Enter add the
/// group; a total that ties a row gives the footer's Move, which moves the arrival before that
/// row; a group dragged to the initiative list joins as its Add does. At 960 × 1080, two groups
/// of one name are two rows, told apart by their folders, and Down, Enter chooses the second by
/// its id, with the keyboard in its total; Escape gives the keyboard back to the trigger.
#[test]
fn run_arrivals_add_tie_and_drag() {
    let mut shell = Shell::new("run-arrivals", Seed::Groups);
    open_saved(&mut shell, RUN);
    shell.click("Add to fight");
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Groups);
    shell.type_text("Hill giant");
    assert_eq!(
        shell.read_run(|run| run.ad_hoc.query.clone()),
        "Hill giant",
        "Add to fight focuses creature search"
    );
    shell.click("Ember Cultist");
    assert_eq!(
        shell.read_run(|run| run.page.panel()),
        Panel::Reference,
        "selecting a row restores its card"
    );
    let before = fight_input(&mut shell);
    shell.press("ctrl-g");
    assert_eq!(
        shell.read_run(|run| run.ad_hoc.query.clone()),
        "Hill giant",
        "the unfinished arrival survives selection"
    );
    shell.type_text("nu");
    assert_eq!(
        (
            shell.read_run(|run| run.ad_hoc.query.clone()),
            fight_input(&mut shell)
        ),
        ("Hill giantnu".to_owned(), before),
        "Ctrl+G sends N and U to search without changing the fight"
    );
    shell.press("ctrl-a backspace");
    assert!(
        shell.read_run(|run| run.ad_hoc.query.is_empty()),
        "Ctrl+G focuses the same search"
    );
    let groups: Vec<(String, usize)> = shell.read_run(|run| {
        run.groups
            .iter()
            .flat_map(|groups| groups.iter())
            .filter(|group| group.problem.is_none())
            .map(|group| {
                let count = group.members.iter().map(|m| m.count as usize).sum();
                (group.name.clone(), count)
            })
            .collect()
    });
    assert!(groups.len() >= 2, "two groups can join: {groups:?}");
    let (first, first_count) = groups[0].clone();
    shell.expect_no_target(
        &format!("Initiative total for {first}"),
        "a group for any encounter is found, not listed",
    );
    let search = "Find a group";
    for (name, _) in &groups[..2] {
        shell.click(search);
        shell.type_text(name);
        shell.press("enter");
    }
    assert!(
        names().iter().any(|name| name.contains("Fight after: ")),
        "a heading says the fight after its group joins: {:?}",
        names()
    );
    shell.capture("run-arrivals__01-groups-with-fight-after__1200x800");

    // A party member marked absent shows under `Party not in the fight`, and arrives by its
    // own press; every member present, the section goes.
    let absent = shell.update_app(|app| {
        let run = app.encounters.run_mut().unwrap();
        let at = run
            .state()
            .participants
            .iter()
            .position(crate::encounter_run::is_player)
            .unwrap();
        run.run_command(Command::Presence(at, false));
        run.state().participants[at].name.clone()
    });
    shell.settle();
    shell.capture("run-arrivals__01b-party-not-in-the-fight__1200x800");
    shell.click(&format!("Mark {absent} present"));
    assert!(participant(&mut shell, &absent).present, "{absent} arrives");
    shell.expect_no_target(
        &format!("Mark {absent} present"),
        "a member who is here is not offered",
    );

    // A total that ties a present row: Enter adds the group, and the footer offers the Move.
    let (before_count, tie) = shell.read_run(|run| {
        let tie = run
            .state()
            .participants
            .iter()
            .filter(|p| p.present)
            .find_map(|p| p.initiative)
            .expect("a row with initiative");
        (run.state().participants.len(), tie)
    });
    shell.click(&format!("Initiative total for {first}"));
    shell.type_text(&tie.to_string());
    let path = shell.read_run(|run| run.path().unwrap().to_owned());
    let saved = std::fs::read(&path).unwrap();
    let focus = shell.read_window(gpui::Window::focused).unwrap();
    splat_campaign::file_batch::outside::write(&path, b"outside").unwrap();
    shell.press("enter");
    assert!(
        shell.read_run(|run| run.has_disk_conflict())
            && shell.read_window(|window, _| focus.is_focused(window)),
        "refused panel Enter keeps initiative focus"
    );
    splat_campaign::file_batch::outside::write(&path, saved).unwrap();
    shell.press("enter");
    let after = shell.read_run(|run| run.state().participants.len());
    assert_eq!(after, before_count + first_count, "Enter adds {first}");
    let mover = crate::gui::kit::probe::unique_name(|name| {
        name.starts_with("Move ") && name.contains(" before ")
    })
    .unwrap_or_else(|| panic!("the tie offers Move: {:?}", names()));
    shell.capture("run-arrivals__02-tie-move__1200x800");
    shell.click(&mover);
    assert!(
        shell.read_run(|run| run
            .state()
            .log
            .last()
            .is_some_and(|line| line.contains(" moved before "))),
        "Move moves the arrival before the row it tied"
    );

    // A dragged group joins as its Add does.
    let (second, second_count) = groups[1].clone();
    shell.click(&format!("Initiative total for {second}"));
    shell.type_text("3");
    let before = shell.read_run(|run| run.state().participants.len());
    let row = shell.read_run(|run| run.state().participants[run.state().order[0]].name.clone());
    // Escape during the drag ends it: the release adds nothing.
    let grip = shell
        .bounds(&format!("Drag {second} to the initiative list"))
        .expect("the group's grip")
        .center();
    let list = shell.bounds(&row).expect("the initiative row").center();
    shell.hold_and_move(grip, list);
    assert!(shell.inspect(|cx| cx.has_active_drag()), "a drag held");
    shell.press("escape");
    assert!(
        !shell.inspect(|cx| cx.has_active_drag()),
        "Escape ends a held group drag"
    );
    shell.release(list);
    assert_eq!(
        shell.read_run(|run| run.state().participants.len()),
        before,
        "a drag ended by Escape adds nothing"
    );
    shell.drag_target(&format!("Drag {second} to the initiative list"), &row);
    assert_eq!(
        shell.read_run(|run| run.state().participants.len()),
        before + second_count,
        "a drop on the initiative list adds {second}"
    );

    // A group whose Add waits does not drag: no grab, no drag, and its name says why. Enter in
    // its total, the keyboard's Add, says the same reason and adds nothing.
    assert!(
        shell.drag_starts(&format!("Drag {second} to the initiative list")),
        "a group whose Add runs starts a drag"
    );
    shell.click(&format!("Initiative total for {first}"));
    shell.type_text("x");
    let waits = shell.read_run(|run| {
        let group = run
            .groups
            .iter()
            .flat_map(|groups| groups.iter())
            .find(|group| group.name == first)
            .unwrap();
        run.add_waits_words(group)
            .expect("a total that is not a number waits")
    });
    let blocked = format!("{first} cannot join now {waits}");
    shell.screen_reader();
    assert!(
        shell.accessible("Label", &blocked)["description"]
            .as_str()
            .is_some_and(|words| words.contains("Fight after: ")),
        "the handle names the reason and describes the fight after the group joins"
    );
    shell.expect_no_target(
        &format!("Drag {first} to the initiative list"),
        "a waiting group offers no drag",
    );
    assert!(
        !shell.drag_starts(&blocked),
        "a waiting group does not start a drag"
    );
    let count = shell.read_run(|run| run.state().participants.len());
    shell.click(&format!("Initiative total for {first}"));
    shell.press("enter");
    assert_eq!(
        shell.read_run(|run| { (run.state().participants.len(), run.error.clone()) }),
        (count, Some(waits)),
        "Enter says why the group waits"
    );

    // At the smallest window, two groups of one name: Down, Enter chooses the second by its
    // id, and its total takes the keyboard.
    let (mut shell, root_twin, north_twin) =
        arrivals_with_twin(Shell::sized("run-arrivals", Seed::Groups, 960.0, 1080.0));
    shell.click(search);
    shell.type_text("goblin wave");
    let rows = [
        format!("{GROUP_GOBLINS} · Encounter Groups"),
        format!("{GROUP_GOBLINS} · Encounter Groups/North"),
    ]
    .map(|name| {
        shell
            .bounds(&name)
            .map(|at| at.origin.y)
            .unwrap_or_else(|| panic!("{name} is a row: {:?}", names()))
    });
    shell.capture("run-arrivals__03-find-a-group__960x1080");
    let second = if rows[1] > rows[0] {
        north_twin
    } else {
        root_twin
    };
    shell.press("down enter");
    shell.type_text("7");
    assert_eq!(
        shell.read_app(|app| {
            let run = app.encounters.run().unwrap();
            let picked = run
                .arrival_offer
                .picks()
                .map(|group| group.id)
                .collect::<Vec<_>>();
            (picked, run.group_totals.get(&second).cloned())
        }),
        (vec![second], Some("7".to_owned())),
        "the second Goblin Wave is chosen by its id, and its total has the keyboard"
    );
    // Find a group finds a group that has a row: Enter moves the keyboard to that row, and the
    // group does not show twice.
    shell.click(search);
    shell.type_text("goblin wave");
    shell.press("down enter");
    shell.type_text("1");
    assert_eq!(
        shell.read(|root| {
            let run = root.app.encounters.run().unwrap();
            let shown = run.arrival_offer.items().iter().filter(|item| {
                matches!(item, crate::encounter_run::ArrivalItem::Group(group) if group.id == second)
            });
            (shown.count(), run.group_totals.get(&second).cloned())
        }),
        (1, Some("71".to_owned())),
        "a shown group found again takes the keyboard in its one row"
    );
    // Both chosen rows retain their own distinguishing folder.
    shell.click(search);
    shell.type_text("goblin wave");
    shell.press("enter");
    for folder in ["Encounter Groups", "North"] {
        let name = format!("{GROUP_GOBLINS} · {folder}");
        shell.expect_unclipped(&format!("Arrivals title of {name}"));
        shell.expect_unclipped(&format!("Initiative total for {name}"));
        shell.expect_unclipped(&format!("Add {name} to the initiative list"));
    }
    // Escape gives the keyboard back to the trigger: Enter opens it again.
    shell.click(search);
    shell.press("escape");
    shell.expect_no_target("Search groups", "Escape closed it");
    shell.press("enter");
    shell.expect_bounds("Search groups", "Enter on its trigger opened it");
    shell.type_text("Marsh Patrol");
    shell.expect_unclipped("New group “Marsh Patrol”");
    shell.press("enter");
    let created = shell.page() == Page::Encounters && shell.has_target("Group name");
    shell.click_through(&["Discard", "id:run-strip-back", search]);
    assert!(
        created && shell.has_target("New group “Marsh Patrol”"),
        "return after discard keeps the search that opened New group"
    );
}

/// Effects on rows: an effect typed in Conditions shows on its row's second
/// line, and U takes it back.
#[test]
fn run_effects_on_rows() {
    let mut shell = Shell::new("run-effects", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.click("Ember Cultist");
    let run_read = |shell: &mut Shell, read: fn(&crate::encounter_run::Run) -> String| {
        shell.read_app(|app| read(app.encounters.run().unwrap()))
    };
    // From the first frame, E opens the dock's Effect line while the dock has room for it.
    shell.press("e");
    assert_eq!(
        run_read(&mut shell, |run| run
            .page
            .effect_open()
            .unwrap_or_default()
            .to_owned()),
        participant(&mut shell, "Ember Cultist").key,
        "E opens the dock's Effect line"
    );
    shell.press("escape");
    // A row's effects act from the row: a count of uses spends one, a recharge is marked spent
    // and then rolled, each its own step in the Log.
    let at = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .position(|p| p.name == "Ember Cultist")
            .unwrap()
    });
    let add = |shell: &mut Shell, words: &'static str| {
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            run.run_command(Command::Condition(at, words.into()));
        });
    };
    let remove_last = |shell: &mut Shell| {
        shell.update_and_notify(|root| {
            let run = root.app.encounters.run_mut().unwrap();
            let last = run.state().participants[at].conditions.len() - 1;
            run.run_command(Command::RemoveCondition(at, last));
        });
    };
    add(&mut shell, "Legendary actions 3 uses");
    let words = |shell: &mut Shell| {
        participant(shell, "Ember Cultist")
            .conditions
            .iter()
            .map(crate::encounter_run::Condition::words)
            .collect::<Vec<_>>()
    };
    shell.click("Spend one use of Legendary actions of Ember Cultist");
    assert!(
        words(&mut shell).contains(&"Legendary actions 2 of 3".to_owned()),
        "the row's count spends a use: {:?}",
        words(&mut shell)
    );
    // The row menu has the same moves for the keyboard: Shift+F10, then Enter on the first.
    let has = |shell: &mut Shell, count: &str| words(shell).contains(&count.to_owned());
    let trigger = "More actions for Ember Cultist";
    shell.screen_reader();
    shell.expect_unclipped(trigger);
    assert_eq!(
        shell.accessible("Button", trigger)["expanded"],
        false,
        "the roster announces the closed row menu"
    );
    shell.click(trigger);
    assert_eq!(shell.accessible("Button", trigger)["expanded"], true);
    shell.expect_unclipped("Mark absent");
    assert!(shell.shows_text("Ember Cultist · Counters"));
    shell.expect_unclipped("Legendary actions · Spend one use (2 of 3 left)");
    shell.press("escape");
    assert_eq!(shell.accessible("Button", trigger)["expanded"], false);
    shell.press("shift-f10");
    assert_eq!(shell.accessible("Button", trigger)["expanded"], true);
    assert!(shell.has_target("Refill Legendary actions"));
    shell.press("enter");
    assert!(
        has(&mut shell, "Legendary actions 1 of 3"),
        "{:?}",
        words(&mut shell)
    );
    // At none left a press gives nothing back: it opens the menu, where Refill is.
    shell.click("Spend one use of Legendary actions of Ember Cultist");
    assert!(has(&mut shell, "Legendary actions 0 of 3"));
    shell.click("No use of Legendary actions of Ember Cultist is left: open its menu");
    assert!(
        has(&mut shell, "Legendary actions 0 of 3"),
        "the press spent nothing"
    );
    assert!(!shell.has_target("Legendary actions · Spend one use (0 of 3 left)"));
    shell.press("enter");
    assert!(
        has(&mut shell, "Legendary actions 3 of 3"),
        "Refill in the menu gives the uses back: {:?}",
        words(&mut shell)
    );
    remove_last(&mut shell);
    add(&mut shell, "Fire Breath recharge 5-6");
    shell.click("Mark Fire Breath spent");
    assert!(
        words(&mut shell).contains(&"Fire Breath spent".to_owned()),
        "the row's recharge is marked spent: {:?}",
        words(&mut shell)
    );
    // By the keyboard: Mark ready is second in the menu after the roll; Mark spent is first.
    shell.press("shift-f10 down enter");
    assert!(
        has(&mut shell, "Fire Breath ready"),
        "{:?}",
        words(&mut shell)
    );
    shell.press("shift-f10 enter");
    assert!(
        has(&mut shell, "Fire Breath spent"),
        "{:?}",
        words(&mut shell)
    );
    let lines = shell.read_run(|run| run.state().log.len());
    shell.click("Roll 1d6. 5–6 makes it ready");
    assert!(
        shell.read_run(|run| run.state().log.len()) > lines,
        "the recharge roll is in the Log"
    );
    // Copy log puts the run's name and its whole Log on the clipboard, oldest first, as the
    // Log tab shows them newest first.
    shell.update_and_notify(|root| {
        root.app.encounters.run_mut().unwrap().page.show(Panel::Log);
    });
    shell.click("Copy log");
    let (name, log) = shell.read_run(|run| (run.name.clone(), run.state().log.clone()));
    assert!(log.len() > 1, "a Log of several lines");
    let copied = shell.clipboard_text();
    assert_eq!(
        copied.as_deref(),
        Some(format!("{name}\n\n{}", log.join("\n")).as_str()),
        "oldest first"
    );
    let said = |shell: &mut Shell| shell.has_target("Copied");
    assert!(said(&mut shell), "Copied replaces Copy log");
    // A dock roll adds a line with no step: the clipboard no longer holds the whole Log.
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .run_mut()
            .unwrap()
            .roll_dice("1d1+3")
            .unwrap()
    });
    assert!(!said(&mut shell), "a new line ends it");
    shell.click("Copy log");
    assert!(said(&mut shell), "a new copy says it again");
    remove_last(&mut shell);
    assert!(!said(&mut shell), "the next step ends it");
    // An official condition on a row opens its rule in Lookup, beside the run.
    shell.press("ctrl-k");
    shell.expect_index();
    shell.press("escape");
    add(&mut shell, "Blinded");
    shell.click("Brannoch Vale");
    toggle_target(&mut shell, "Sable Harrowgate");
    shell.type_in("Half damage for Brannoch Vale", "9");
    let pending = |shell: &mut Shell| {
        shell.read_run(|run| {
            (
                run.targets(),
                run.page.halved().clone(),
                run.amount().to_owned(),
            )
        })
    };
    let before = pending(&mut shell);
    let health = |shell: &mut Shell| {
        ["Brannoch Vale", "Sable Harrowgate", "Ember Cultist"].map(|name| {
            let p = participant(shell, name);
            p.hp().unwrap() + p.temporary_hp
        })
    };
    let [first, second, owner] = health(&mut shell);
    shell.click("Rule: Blinded");
    assert!(shell.lookup_open(), "the rule opens in Lookup");
    shell.press("escape");
    let returned = (!shell.lookup_open(), pending(&mut shell));
    shell.press("enter");
    assert_eq!(
        (returned, health(&mut shell)),
        ((true, before), [first - 4, second - 9, owner]),
        "reading a rule keeps the split and leaves the owner out of the hit"
    );
    shell.press("u");
    shell.click("Ember Cultist");
    shell.press("shift-f10 end enter");
    let opened = shell.lookup_open();
    shell.press("escape");
    assert!(
        opened && !shell.lookup_open(),
        "read Blinded by keyboard and return"
    );
    remove_last(&mut shell);
    shell.click_through(&["Ember Cultist", "id:run-dock-conditions", "Other effect"]);
    shell.type_text("Shield of Faith");
    shell.press("enter");
    assert!(
        participant(&mut shell, "Ember Cultist")
            .conditions
            .iter()
            .any(|c| c.name().contains("Shield of Faith")),
        "the typed effect is on the row"
    );
    assert!(
        names()
            .iter()
            .any(|name| name.starts_with("Shield of Faith")),
        "the row's second line shows the effect: {:?}",
        names()
    );
    let shield = |names: Vec<String>| names.iter().any(|name| name.starts_with("Shield of Faith"));
    let blinded = |shell: &mut Shell| {
        participant(shell, "Ember Cultist")
            .conditions
            .iter()
            .any(|c| c.name().contains("Blinded"))
    };
    // The page has the keyboard (in Amount, Ctrl+Z and Ctrl+Shift+Z are the field's own).
    shell.update(|root, window, cx| window.focus(&root.focus, cx));
    shell.press("u");
    assert!(!shield(names()), "U takes the effect off the row");
    // The run's history keys leave the keyboard where it was, so they work in a row: U again
    // takes back the step before (Blinded's removal), and Ctrl+Shift+Z twice puts both back, in
    // order, with no move of the focus.
    shell.press("u");
    assert!(blinded(&mut shell), "a second U puts Blinded back");
    shell.press("ctrl-shift-z");
    assert!(
        !blinded(&mut shell),
        "Ctrl+Shift+Z redoes the older step first"
    );
    assert!(!shield(names()));
    shell.press("ctrl-shift-z");
    assert!(shield(names()), "Ctrl+Shift+Z again redoes the effect");
    // The Redo control beside Undo puts it back too, and then nothing is left to redo.
    shell.press("u");
    let redo = shell.read_app(|app| app.encounters.run().unwrap().redo_label());
    let redo = redo.expect("a step to redo");
    shell.expect_bounds(&redo, "Redo shows beside Undo");
    // In a text field, Ctrl+Shift+Z is the field's own Redo, not the run's.
    shell.type_in("Amount", "12");
    shell.press("ctrl-z");
    let amount =
        |shell: &mut Shell| shell.read_app(|app| app.encounters.run().unwrap().amount().to_owned());
    assert_eq!(
        amount(&mut shell),
        "",
        "Ctrl+Z in Amount takes back its typing"
    );
    shell.press("ctrl-shift-z");
    assert_eq!(
        amount(&mut shell),
        "12",
        "Ctrl+Shift+Z in Amount redoes its typing"
    );
    assert!(!shield(names()), "and not the run's step");
    shell.press("backspace backspace");
    shell.click(&redo);
    assert!(shield(names()), "the Redo control redoes the effect");
    shell.expect_no_target(&redo, "nothing left to redo");
    shell.press("u");
    assert!(!shield(names()));
    // The dock's Effect field belongs to its row:
    // its words wait while another row is selected, and Enter adds them to that row only.
    let cultist = participant(&mut shell, "Ember Cultist").key;
    let other = shell.read_run(|run| {
        run.state()
            .participants
            .iter()
            .find(|p| p.name != "Ember Cultist" && p.present)
            .unwrap()
            .name
            .clone()
    });
    let waiting = |shell: &mut Shell| {
        shell.read_run(|run| {
            run.effect_fields
                .get(&cultist)
                .map(|field| field.words.clone())
        })
    };
    shell.type_in(
        "Effect: words for this row",
        "Bless 10 rounds, end of Zorblin’s turn",
    );
    let focus = shell.read_window(gpui::Window::focused).unwrap();
    shell.press("enter");
    assert!(shell.read_window(|window, _| focus.is_focused(window)));
    assert!(shell.shows_text("No one in this fight is named Zorblin."));
    assert_eq!(
        waiting(&mut shell).as_deref(),
        Some("Bless 10 rounds, end of Zorblin’s turn")
    );
    shell.press("ctrl-a");
    shell.type_text("Bless 10 rounds");
    assert!(!shell.shows_text("No one in this fight is named Zorblin."));
    shell.click(&other);
    assert_eq!(waiting(&mut shell).as_deref(), Some("Bless 10 rounds"));
    let field = format!("id:run-effect-{cultist}");
    shell.expect_no_target(&field, "another row's dock has no open field");
    shell.click("Ember Cultist");
    shell.click(&field);
    let (selected, turn, _, history) = fight_input(&mut shell);
    shell.press("enter");
    shell.type_text("4");
    assert_eq!(
        fight_input(&mut shell),
        (selected, turn, "4".to_owned(), history + 1),
        "an accepted effect sends the next digit to Amount"
    );
    shell.press("escape");
    let blessed = |shell: &mut Shell, name: &str| {
        participant(shell, name)
            .conditions
            .iter()
            .any(|c| c.name().contains("Bless"))
    };
    assert!(blessed(&mut shell, "Ember Cultist"), "Enter adds the words");
    assert!(!blessed(&mut shell, &other), "to their own row only");
    assert_eq!(waiting(&mut shell), None);
    assert!(shell.read_run(|run| run.page.effect_open().is_none()));
    // Escape in the field drops its words and closes it (the root passes Escape on).
    shell.type_in("Effect: words for this row", "Haste");
    assert_eq!(waiting(&mut shell).as_deref(), Some("Haste"));
    shell.press("escape");
    assert_eq!(waiting(&mut shell), None, "Escape drops the field's words");
    assert!(shell.read_run(|run| run.page.effect_open().is_none()));
    assert!(
        !participant(&mut shell, "Ember Cultist")
            .conditions
            .iter()
            .any(|c| c.name().contains("Haste")),
        "Escape adds nothing"
    );
    // Escape in the Conditions tab's Other effect clears the same draft.
    assert_eq!(shell.read_run(|run| run.page.panel()), Panel::Conditions);
    shell.click("Other effect");
    shell.type_text("Haste");
    assert_eq!(waiting(&mut shell).as_deref(), Some("Haste"));
    shell.press("escape");
    assert_eq!(
        waiting(&mut shell),
        None,
        "Escape clears Other effect's words"
    );
    // Escape in the initiative field cancels its draft. Elsewhere the draft stays.
    let open_total = |shell: &mut Shell| shell.read_run(|run| run.inline_initiative(at));
    shell.screen_reader();
    shell.accessible("Button", "Change initiative for Ember Cultist");
    shell.click("Change initiative for Ember Cultist");
    assert!(
        open_total(&mut shell).is_some(),
        "the number opens its field"
    );
    let committed = participant(&mut shell, "Ember Cultist").initiative.unwrap();
    let before = fight_input(&mut shell);
    shell.insert_text("1 8");
    shell.press("enter");
    shell.type_text("9");
    assert_eq!(
        (
            shell.read_run(|run| run.total_text(at)),
            fight_input(&mut shell)
        ),
        ("1 89".to_owned(), before.clone()),
        "a refused total keeps the next digit"
    );
    shell.press("backspace");
    assert!(
        open_total(&mut shell).is_some(),
        "a pair of numbers is not a total"
    );
    assert_eq!(
        participant(&mut shell, "Ember Cultist").initiative,
        Some(committed)
    );
    shell.expect_unclipped("Ember Cultist · Enter a whole number.");
    shell.click("id:run-edit");
    shell.type_text("7");
    assert_eq!(
        (
            shell.read_run(|run| (run.correct_total_text(at), run.total_text(at))),
            fight_input(&mut shell)
        ),
        (("7".to_owned(), "1 8".to_owned()), before),
        "Correct takes the next digit while the roster keeps its rejected total"
    );
    shell.press("ctrl-a");
    shell.insert_text(&committed.to_string());
    shell.click("id:run-edit");
    shell.click("Amount");
    assert_eq!(
        shell
            .read_run(|run| run.total_draft(at).map(str::to_owned))
            .as_deref(),
        Some("1 8")
    );
    assert_eq!(amount(&mut shell), "");
    shell.press("escape");
    assert_eq!(
        shell.read_run(|run| run.total_text(at)),
        "1 8",
        "Escape in Amount keeps this row’s unfinished initiative"
    );
    let before = fight_input(&mut shell);
    shell.click("Initiative for Ember Cultist");
    shell.type_text("9");
    assert_eq!(
        (
            shell.read_run(|run| run.total_text(at).contains('9')),
            fight_input(&mut shell)
        ),
        (true, before),
        "a press in a rejected total belongs to the field"
    );
    shell.press("ctrl-a");
    shell.insert_text("99");
    assert_eq!(
        shell.read_run(|run| run.total_text(at)),
        "99",
        "a click back into initiative keeps the keyboard there"
    );
    assert_eq!(amount(&mut shell), "");
    shell.press("escape");
    assert!(
        !shell.read_run(|run| run.initiative_open()),
        "Escape closes the field"
    );
    shell.click("Change initiative for Ember Cultist");
    assert!(open_total(&mut shell).is_some());
    shell.insert_text("98");
    shell.click(&other);
    assert!(
        !shell.read_run(|run| run.initiative_open()),
        "a click away closes the field"
    );
    shell.right_click("Ember Cultist");
    shell.click(Query::menu("Correct"));
    shell.press("ctrl-c");
    assert_eq!(
        shell.clipboard_text(),
        Some(committed.to_string()),
        "Correct cannot inherit a dismissed roster edit"
    );
    assert_eq!(
        shell.read_run(|run| run.total_text(at)),
        "98",
        "the roster keeps its own draft"
    );
    shell.insert_text("1.5");
    shell.press("enter");
    assert!(shell.shows_text("Enter a whole number."));
    assert_eq!(
        participant(&mut shell, "Ember Cultist").initiative,
        Some(committed)
    );
    shell.press("ctrl-a");
    shell.insert_text(&committed.to_string());
    // Exhaustion moves one level a press, and a press at 6 says why it stops. Its Undo
    // arithmetic (one step a press) is the run's: `Run::step_exhaustion` and its model test.
    shell.click_through(&["Close Correct", "Ember Cultist", "id:run-dock-conditions"]);
    let level = |shell: &mut Shell| {
        participant(shell, "Ember Cultist")
            .conditions
            .iter()
            .find(|c| c.name().starts_with("Exhaustion"))
            .map(|c| crate::encounter_run::view::exhaustion_level(c.name()))
    };
    let steps = |shell: &mut Shell| shell.read_run(|run| run.step_count());
    shell.click("Exhaustion");
    assert_eq!(level(&mut shell), Some(1));
    for _ in 0..5 {
        shell.click("Raise exhaustion");
    }
    assert_eq!(level(&mut shell), Some(6));
    shell.screen_reader();
    shell.click("Raise exhaustion");
    assert_eq!(level(&mut shell), Some(6), "a press at 6 changes nothing");
    assert_eq!(
        shell.accessible("Button", "Raise exhaustion")["description"],
        "Exhaustion stops at 6."
    );
    shell.click("Lower exhaustion");
    assert_eq!(level(&mut shell), Some(5));

    // A concentration spell with no roll (Ashfall) has Cast under its tile in the stat block:
    // its caster concentrates on it, as one step with a Log line and Undo. An unrelated step
    // after it is its own.
    shell.update_and_notify(|root| {
        root.app
            .encounters
            .run_mut()
            .unwrap()
            .page
            .show(Panel::Reference)
    });
    let on = |shell: &mut Shell| {
        let p = participant(shell, "Ember Cultist");
        (p.concentrates(), p.conc_spell().map(str::to_owned))
    };
    assert_eq!(on(&mut shell), (false, None));
    shell.click("Cast Ashfall");
    assert_eq!(
        on(&mut shell),
        (true, Some("Ashfall".to_owned())),
        "Cast marks the caster"
    );
    let run = |shell: &mut Shell| {
        shell.read_app(|app| {
            let run = app.encounters.run().unwrap();
            (
                run.undo_label(),
                run.state().log.last().cloned().unwrap_or_default(),
            )
        })
    };
    let (label, line) = run(&mut shell);
    assert_eq!(label, "Undo: concentration on Ashfall for Ember Cultist");
    assert!(line.ends_with("Concentrating on Ashfall."), "{line}");
    let at_cast = steps(&mut shell);
    shell.click("Cast Ashfall");
    assert_eq!(
        steps(&mut shell),
        at_cast,
        "the same spell again is no step"
    );
    remove_last(&mut shell);
    assert_eq!(
        on(&mut shell).1.as_deref(),
        Some("Ashfall"),
        "an unrelated step keeps it"
    );
    shell.update_and_notify(|root| {
        let run = root.app.encounters.run_mut().unwrap();
        run.undo();
        run.undo();
    });
    assert_eq!(on(&mut shell), (false, None), "Undo takes the Cast back");

    // A counter takes a use, never the pending damage beside Lookup.
    add(&mut shell, "Luck 3 uses");
    shell.click("Brannoch Vale");
    toggle_target(&mut shell, "Sable Harrowgate");
    shell.type_in("Half damage for Brannoch Vale", "9");
    let ready = pending(&mut shell);
    let [first, second, owner] = health(&mut shell);
    shell.press("ctrl-k");
    let search = shell.read_window(gpui::Window::focused);
    shell.click("Spend one use of Luck of Ember Cultist");
    assert_eq!(
        shell.read_window(gpui::Window::focused),
        search,
        "the search regains focus"
    );
    shell.press("escape");
    let kept = pending(&mut shell);
    shell.press("enter");
    assert_eq!(
        (kept, health(&mut shell)),
        (ready, [first - 4, second - 9, owner]),
        "a counter leaves the split ready"
    );
}

/// The keyboard comes back to the run when Lookup or Notes close: the run's letters work again
/// once nothing else holds the keyboard.
#[test]
fn run_keys_after_lookup_and_notes() {
    let mut shell = Shell::new("encounter-run", Seed::Campaign);
    open_saved(&mut shell, RUN);
    shell.press("ctrl-k");
    assert!(shell.lookup_open(), "Ctrl+K opens Lookup");
    // Neither typing in Lookup nor pressing a letter on a Lookup control can act on the roster.
    let before = current_name(&mut shell);
    shell.press("n");
    assert_eq!(
        before,
        current_name(&mut shell),
        "N in Lookup's search is a word"
    );
    // Tab leaves the search for one of Lookup's controls, outside the run's page area.
    shell.press("tab");
    assert!(shell.lookup_open());
    shell.press("n");
    assert_eq!(
        before,
        current_name(&mut shell),
        "N on a Lookup control must not advance combat"
    );
    let blank = crate::gui::pages::sessions::tests::run_blank(&mut shell);
    shell.click_at(blank);
    shell.press("n");
    assert_ne!(
        before,
        current_name(&mut shell),
        "N moves the turn beside Lookup"
    );
    assert!(shell.lookup_open());
    shell.press("escape");
    assert!(!shell.lookup_open(), "Escape closes Lookup");
    let before = current_name(&mut shell);
    shell.press("n");
    assert_ne!(before, current_name(&mut shell), "N works after Lookup");
    shell.press("ctrl-j");
    assert!(shell.notes_open(), "Ctrl+J opens Notes");
    // The fixture has no session yet: words pasted beside "No session yet" go nowhere, not in
    // the note of a session made later.
    let blank = crate::gui::pages::sessions::tests::run_blank(&mut shell);
    shell.click_at(blank);
    assert!(shell.read_root_window(|root, window, _| root.focus.is_focused(window)));
    shell.update(|_, _, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "Pasted before a session".into(),
        ));
    });
    shell.press("ctrl-v");
    // Make one, then back to the run with Notes beside it: the new note holds exactly what its
    // template wrote.
    shell.click_through(&["New session", "Create session", "Back to fight"]);
    if !shell.notes_open() {
        shell.press("ctrl-j");
    }
    let path = shell
        .read_app(|app| app.sessions.gv_selected_note().map(|n| n.path.clone()))
        .expect("the new session's note");
    let file = std::fs::read_to_string(&path).expect("the note's file");
    let draft = crate::gui::pages::sessions::tests::note_words(&mut shell);
    // The panel's own fresh line under What happened is the only change to the file's words.
    let template = draft.replacen("## What happened\n\n\n\n", "## What happened\n\n", 1);
    assert!(
        !draft.contains("Pasted before") && file.ends_with(&template),
        "the new note is its template's, with no word pasted before it: {draft:?} {file:?}"
    );
    // Beside Notes a click on a row takes the keyboard for one number; after the step the
    // keyboard is the note's again, so the next letter is a word of the note.
    let hp = participant(&mut shell, "Ember Cultist").hp().unwrap();
    shell.type_in("Ember Cultist", "3");
    shell.press("enter");
    assert_eq!(participant(&mut shell, "Ember Cultist").hp(), Some(hp - 3));
    let turn = current_name(&mut shell);
    shell.type_text("n");
    assert_eq!(
        turn,
        current_name(&mut shell),
        "a letter beside Notes is the note's"
    );
    let words = shell.read_app(|app| {
        app.sessions
            .gv_note_words(&crate::gui::pages::sessions::NoteView::Panel)
    });
    assert!(
        words
            .as_ref()
            .is_some_and(|words| words.contains("What happened\n\nn\n")),
        "the keyboard went back to the note: {words:?}"
    );
    // The note's link picker open beside the run: a press on Next turn only closes the picker;
    // the next press moves the turn.
    shell.press("enter");
    shell.type_text("/");
    shell.expect_bounds("Link picker", "the link picker is open");
    let turn = current_name(&mut shell);
    shell.click("Next turn");
    shell.expect_no_target("Link picker", "the press closed the link picker");
    assert_eq!(
        turn,
        current_name(&mut shell),
        "the press that closed the link picker did not move the turn"
    );
    shell.click("Next turn");
    assert_ne!(
        turn,
        current_name(&mut shell),
        "the next press moves the turn"
    );
    shell.press("escape");
    assert!(shell.notes_open(), "the note editor gets the first Escape");
    assert!(
        shell.read_window(|window, _| window
            .context_stack()
            .iter()
            .any(|ctx| ctx.contains("NoteEscaped"))),
        "the edit ended with the keyboard still in Notes"
    );
    shell.press("escape");
    assert!(!shell.notes_open(), "the second Escape closes Notes");
    let before = current_name(&mut shell);
    shell.press("n");
    assert_ne!(before, current_name(&mut shell), "N works after Notes");

    // A letter in Amount takes the preceding characters to the note's caret.
    // An unbarred last cell ends at the same byte as the line.
    shell.press("ctrl-j");
    let table = "## What happened\n\nSignal | Post\n--- | ---\nHorn | North";
    shell.update_and_notify(|root| root.app.sessions.gv_note_set(table));
    shell.press("ctrl-home ctrl-end");
    assert!(
        shell.shows_text("Horn"),
        "the last cell is open in the grid"
    );
    shell.replace_in("Amount", "3|");
    shell.type_text("n");
    let written = format!("{table}3\\|n");
    let note = crate::gui::pages::sessions::tests::note_words;
    assert_eq!(
        note(&mut shell),
        written,
        "Amount keeps the word and its pipe in the last cell"
    );
    assert!(shell.shows_text("Horn"), "the table stays formatted");
    shell.press("ctrl-z");
    assert_eq!(note(&mut shell), table, "one step takes back the handoff");
    shell.press("ctrl-shift-z");
    assert_eq!(note(&mut shell), written);
    assert!(shell.shows_text("Horn"), "Redo keeps the table formatted");

    shell.press("escape escape");
    shell.click("Ember Cultist");
    shell.click_starting("Ember Burst");
    shell.click("Cinder Wolf 1");
    shell.click("Roll damage");
    let handoff = |shell: &mut Shell, word: &str| {
        let amount = shell.read_run(|run| run.amount().to_owned());
        shell.press("ctrl-j");
        shell.update_and_notify(|root| root.app.sessions.gv_note_set("## What happened\n\n"));
        shell.press("ctrl-end");
        shell.click("Amount");
        shell.type_text(word);
        assert_eq!(
            (note(shell), shell.read_run(|run| run.amount().to_owned())),
            (format!("## What happened\n\n{word}"), amount),
            "the note gets only {word}"
        );
    };
    handoff(&mut shell, "wolves");
    shell.press("escape escape");
    shell.click("Stop");
    shell.click("Ember Cultist");
    shell.click("5\u{a0}(1d6\u{a0}+\u{a0}2)");
    shell.click("id:run-transfer");
    let total = shell.read_run(|run| run.copyable_roll().unwrap());
    shell.click(&format!("Put {total} in Amount for Cinder Wolf 2"));
    handoff(&mut shell, "tracks");
    let copied = shell.read_run(|run| run.amount().to_owned());
    shell.click("Effect: words for this row");
    shell.type_text("Warded");
    shell.press("enter");
    shell.type_text("now");
    assert_eq!(
        (
            note(&mut shell),
            shell.read_run(|run| run.amount().to_owned())
        ),
        ("## What happened\n\ntracks\n\nnow".to_owned(), copied),
        "an effect returns to Notes without spending the result"
    );
}
