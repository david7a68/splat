use super::editor::*;
use super::*;
use serde_json::json;

fn read(can_edit: bool) -> CombatSync {
    let mut sync = CombatSync::default();
    sync.set_enabled(true);
    sync.keep_without_connection();
    sync.simulate_sheet(
        7,
        62,
        &json!({
            "id": 7, "canEdit": can_edit, "removedHitPoints": 4, "temporaryHitPoints": 5,
            "inspiration": true, "bonusHitPoints": 0,
            "deathSaves": {"successCount": 0, "failCount": 0},
            "conditions": [{"id": 4, "level": 2}],
            "spellSlots": [{"level": 1, "used": 1}],
            "actions":{"class":[{"id":9,"entityTypeId":55,"name":"Second Wind","limitedUse":{"maxUses":3,"numberUsed":1}}]},
            "currencies": {"cp": 12, "sp": 30, "ep": 0, "gp": 145, "pp": 2},
            "inventory": [
                {"id": 4, "quantity": 1, "limitedUse": {"maxUses": 3, "numberUsed": 1}, "definition": {"name": "Wand of Web"}}
            ],
            "creatures": [{"id": 5, "name": "Grit", "removedHitPoints": 2, "temporaryHitPoints": 0, "definition": {"name": "Mastiff", "averageHitPoints": 5}}],
            "classes": [{"id": 6, "level": 6, "hitDiceUsed": 2, "definition": {"name": "Fighter", "hitDice": 10}}]
        }),
    );
    sync
}

fn life_step(editor: &Editor, label: &str) -> Step {
    let step = editor.life.iter().find(|step| step.label == label);
    step.unwrap_or_else(|| panic!("no {label}")).clone()
}
fn section<'a>(editor: &'a Editor, id: &str) -> &'a [(String, Vec<Step>)] {
    let section = editor.sections.iter().find(|section| section.id == id);
    section.map_or(&[], |section| &section.things)
}

#[test]
fn the_editor_lists_every_value_the_panel_steps() {
    let sync = read(true);
    let editor = sync.editor().expect("a read");
    assert!(editor.writable);
    let current = life_step(&editor, "Current HP");
    assert_eq!(
        (current.value, current.note.as_deref()),
        (58, Some("of 62"))
    );
    assert!(editor.inspiration == Some(true));
    assert_eq!(life_step(&editor, "Maximum HP modifier").value, 0);
    assert_eq!(
        section(&editor, "section-limited")[0].1[0].note.as_deref(),
        Some("2 of 3 left")
    );
    assert_eq!(editor.exhaustion.as_ref().map(|s| s.value), Some(2));
    let slots = &section(&editor, "section-slots")[0].1;
    assert_eq!(
        sync.values()["slots"].as_object().unwrap().len(),
        9,
        "send the complete group"
    );
    assert_eq!(
        slots.len(),
        1,
        "only a spent level is known without a capacity"
    );
    assert_eq!(slots[0].note.as_deref(), Some("Limit unknown"));
    assert_eq!(section(&editor, "section-currency")[0].1.len(), 5);
    let (_, wand) = &section(&editor, "section-inventory")[0];
    assert_eq!(
        wand.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Wand of Web quantity", "Wand of Web charges spent"]
    );
    assert_eq!(wand[1].note.as_deref(), Some("of 3"));
    assert_eq!(
        section(&editor, "section-companions")[0].1[0]
            .note
            .as_deref(),
        Some("Stat block average 5 HP")
    );
}

#[test]
fn editable_slots_follow_the_sheet_pools() {
    let mut sync = read(true);
    let mut record = crate::test_support::sheets::HEROES[0].snapshot().unwrap();
    for (name, max) in [
        ("spell_slots_1", 4),
        ("spell_slots_2", 2),
        ("pact_slots_3", 1),
    ] {
        record.definition.splat_resources.insert(
            name.into(),
            serde_json::from_value(json!({"name": name, "max": max})).unwrap(),
        );
    }
    let remote = sync.remote.as_mut().unwrap();
    remote.attach(record);
    let pact = json!({"level1":0, "level2":0, "level3":0, "level4":0, "level5":0});
    remote.groups.insert("pact".into(), pact.clone());
    sync.desired.insert("pact".into(), pact);
    let editor = sync.editor().unwrap();
    let slots = &section(&editor, "section-slots")[0].1;
    assert_eq!(slots.len(), 3);
    for (step, (label, max, left)) in slots.iter().zip([
        ("Spell slots, level 1", 4, 3),
        ("Spell slots, level 2", 2, 2),
        ("Pact slots, level 3", 1, 1),
    ]) {
        assert_eq!(step.label, label);
        assert_eq!(step.range, 0..=max);
        assert_eq!(step.note, Some(format!("{left} of {max} left")));
        sync.step(step, 99);
    }
    assert_eq!(sync.values()["slots"]["level1"], 4);
    assert_eq!(sync.values()["slots"]["level2"], 2);
    assert_eq!(sync.values()["pact"]["level3"], 1);
    assert_eq!(
        section(&sync.editor().unwrap(), "section-slots")[0].1[0]
            .note
            .as_deref(),
        Some("0 of 4 left")
    );
}

#[test]
fn a_step_changes_one_value_and_keeps_to_its_range() {
    let mut sync = read(true);
    let editor = sync.editor().unwrap();
    sync.step(&life_step(&editor, "Current HP"), 50);
    assert_eq!(sync.values()["hp"]["removedHitPoints"], 12);
    assert!(sync.dirty());
    // Past the maximum, the stepper stops at it.
    sync.step(&life_step(&editor, "Current HP"), 80);
    assert_eq!(sync.values()["hp"]["removedHitPoints"], 0);
    let gold = section(&editor, "section-currency")[0].1[1].clone();
    sync.step(&gold, 146);
    assert_eq!(sync.values()["currency"]["gp"], 146);
    let exhaustion = editor.exhaustion.clone().unwrap();
    sync.step(&exhaustion, 9);
    assert_eq!(sync.values()["conditions"]["4"], 6);
    sync.set_condition(4, false);
    assert!(sync.values()["conditions"].get("4").is_none());
    sync.set_condition(1, true);
    assert!(sync.values()["conditions"].get("1").is_some());
    sync.set_inspiration(false);
    assert_eq!(sync.values()["inspiration"]["inspiration"], false);
}

#[test]
fn a_read_only_sheet_changes_nothing() {
    let mut sync = read(false);
    let editor = sync.editor().unwrap();
    assert!(!editor.writable);
    sync.step(&life_step(&editor, "Current HP"), 10);
    sync.set_inspiration(false);
    sync.set_condition(1, true);
    assert!(!sync.dirty());
    assert!(!sync.open_rest(true) && sync.form.is_none());
}

#[test]
fn restore_goes_once_with_the_chosen_amount_and_only_at_zero_hp() {
    for full in [true, false] {
        let mut sync = read(true);
        sync.open_restore();
        assert!(sync.form.is_none(), "not at 0 HP");
        sync.simulate_read(7, 62, 62);
        assert!(sync.take_rest().is_err());
        sync.open_restore();
        sync.form = Some(SheetAction::RestoreLife { full });
        sync.simulate_read(7, 62, 61);
        assert_eq!(sync.take_rest(), Err("The character is no longer at 0 HP."));
        sync.simulate_read(7, 62, 62);
        assert_eq!(sync.take_rest(), Ok(()));
        assert!(
            matches!(sync.action, ActionState::Queued(SheetAction::RestoreLife { full: chosen }) if chosen == full)
        );
        assert!(sync.take_rest().is_err());
    }
}

#[test]
fn an_unsent_rest_form_survives_a_close_with_its_sheet_and_campaign() {
    let dice = |sync: &CombatSync| match &sync.form {
        Some(SheetAction::ShortRest { hit_dice, .. }) => hit_dice.get(&6).copied(),
        _ => None,
    };
    let mut sync = read(true);
    assert!(sync.open_rest(false));
    sync.set_rest_dice(6, &Ok(9));
    let mut drafts = recovery::Drafts::new(Some(uuid::Uuid::new_v4()));
    sync.stop();
    assert!(
        sync.preparing_rest(),
        "an unfinished rest stays with its sheet"
    );
    sync.recover_party_rest(&mut drafts, 11, 7);
    drafts.restart();
    // The run, another character and a stopped sync cannot claim the saved form.
    sync = read(true);
    sync.recover_rest(&mut drafts, "run");
    assert!(sync.form.is_none());
    let mut other = read(true);
    other.remote.as_mut().unwrap().id = 8;
    other.recover_party_rest(&mut drafts, 11, 8);
    assert!(!other.preparing_rest());
    sync.stop();
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert!(!sync.preparing_rest());
    sync = read(true);
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert!(matches!(sync.action, ActionState::Idle));
    assert_eq!(dice(&sync), Some(4), "at most the dice left");
    sync.remote.as_mut().unwrap().hit_dice[0].used = 5;
    assert!(sync.take_rest().is_err(), "the sheet has fewer dice now");
    // The same character has a different rest in a second campaign.
    drafts.restart();
    let mut second = read(true);
    second.recover_party_rest(&mut drafts, 22, 7);
    assert!(!second.preparing_rest());
    assert!(second.open_rest(true));
    second.recover_party_rest(&mut drafts, 22, 7);
    drafts.restart();
    sync = read(true);
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert_eq!(dice(&sync), Some(4));
    sync.cancel_rest();
    sync.recover_party_rest(&mut drafts, 11, 7);
    drafts.restart();
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert!(sync.form.is_none());
    second = read(true);
    second.recover_party_rest(&mut drafts, 22, 7);
    assert!(matches!(second.form, Some(SheetAction::LongRest { .. })));
    // A typed amount that is no number survives too, and nothing goes while it stands.
    assert!(sync.open_rest(false));
    sync.set_rest_dice(6, &Ok(1));
    sync.set_rest_dice(6, &Err("12".into()));
    sync.recover_party_rest(&mut drafts, 11, 7);
    drafts.restart();
    sync = read(true);
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert_eq!(dice(&sync), None);
    assert_eq!(
        sync.take_rest(),
        Err("Correct the Hit Dice amounts or cancel this rest.")
    );
    sync.cancel_rest();
    assert!(sync.open_rest(true));
    assert_eq!(sync.take_rest(), Ok(()));
    assert_eq!(
        sync.form_blocker(),
        Some("Wait for the current sheet read.")
    );
}
