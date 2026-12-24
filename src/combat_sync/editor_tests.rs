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

/// The slots of a character with two casting classes have no pool in the import.
#[test]
fn a_slot_and_a_use_without_a_pool_keep_their_control() {
    let mut record = crate::test_support::sheets::HEROES[0].snapshot().unwrap();
    record.source.raw = json!({
        "spellSlots": [{"level": 1, "used": 2}, {"level": 2, "used": 0}],
        "actions": {"class": [{"id": 9, "entityTypeId": 55, "name": "Second Wind", "limitedUse": {"maxUses": 3, "numberUsed": 2}}]}
    });
    let words = |steps: Vec<Step>| {
        let words = steps
            .iter()
            .map(|step| format!("{} {}", step.label, step.words()));
        words.collect::<Vec<_>>()
    };
    let slot = |spent| format!("Spell slots, level 1 {spent} spent, limit unknown");
    let mut sync = read(true);
    assert_eq!(
        words(sync.other_pools(&record)),
        [slot(1), "Second Wind 2 of 3 left".to_owned()]
    );
    let step = sync.other_pools(&record).remove(0);
    let value = SheetValue::Uses(step.key.clone(), step.field);
    assert_eq!(sync.steps(&value), std::slice::from_ref(&step));
    // Without a connection the last import has them, with what the DM changed since.
    let unread = CombatSync::default();
    assert_eq!(
        words(unread.other_pools(&record)),
        [slot(2), "Second Wind 1 of 3 left".to_owned()]
    );
    sync.step(&step, 3);
    sync.stop();
    assert_eq!(words(sync.other_pools(&record))[0], slot(3));
    for (key, name) in [("spell_slots_1", "Level 1"), ("feature_9", "Second Wind")] {
        let pool = serde_json::from_value(json!({"name": name, "max": 3})).unwrap();
        record
            .definition
            .splat_resources
            .insert(key.to_owned(), pool);
    }
    assert!(sync.other_pools(&record).is_empty(), "the import has them");
}

#[test]
fn the_editor_lists_every_value_the_panel_steps() {
    let sync = read(true);
    let editor = sync.editor().expect("a read");
    assert_eq!(sync.edit_blocker("hp"), None);
    let current = life_step(&editor, "Current HP");
    assert_eq!(
        (current.value, current.note.as_deref()),
        (58, Some("of 62"))
    );
    assert!(editor.inspiration == Some(true));
    assert_eq!(life_step(&editor, "Maximum HP modifier").value, 0);
    assert_eq!(
        section(&editor, "section-limited")[0].1[0].note.as_deref(),
        Some("of 3 left")
    );
    assert_eq!(editor.exhaustion.as_ref().map(|s| s.value), Some(2));
    let slots = &section(&editor, "section-slots")[0].1;
    assert_eq!(
        slots.len(),
        1,
        "only a spent level is known without a capacity"
    );
    assert_eq!(slots[0].value, 1);
    assert_eq!(slots[0].note.as_deref(), Some("spent, limit unknown"));
    assert_eq!(section(&editor, "section-currency")[0].1.len(), 5);
    let (_, wand) = &section(&editor, "section-inventory")[0];
    assert_eq!(
        wand.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Wand of Web quantity", "Wand of Web charges"]
    );
    assert_eq!(wand[1].note.as_deref(), Some("of 3 left"));
    assert_eq!(
        section(&editor, "section-companions")[0].1[0]
            .note
            .as_deref(),
        Some("of 5 HP on average")
    );
}

/// The DM reads and sets what is left. The sheet gets what is spent.
#[test]
fn every_limited_count_is_what_is_left() {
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
    remote.record = Some(record.into());
    let pact = json!({"level1":0, "level2":0, "level3":0, "level4":0, "level5":0});
    remote.groups.insert("pact".into(), pact.clone());
    sync.desired.insert("pact".into(), pact);
    let editor = sync.editor().unwrap();
    let slots = &section(&editor, "section-slots")[0].1;
    assert_eq!(slots.len(), 3);
    let uses = &section(&editor, "section-limited")[0].1;
    let charges = &section(&editor, "section-inventory")[0].1[1..];
    let steps = slots.iter().chain(uses).chain(charges);
    let known = [
        ("Spell slots, level 1", 4, 3),
        ("Spell slots, level 2", 2, 2),
        ("Pact slots, level 3", 1, 1),
        ("Second Wind", 3, 2),
        ("Charges", 3, 2),
    ];
    assert_eq!(steps.clone().count(), known.len());
    for (step, (label, max, left)) in steps.zip(known) {
        assert_eq!((step.label.as_str(), step.value), (label, left));
        assert_eq!(step.range, 0..=max, "{label}");
        assert_eq!(step.note, Some(format!("of {max} left")));
        for (asked, left) in [(max + 9, max), (0, 0), (1, 1)] {
            sync.step(step, asked);
            assert_eq!(sync.values()[&step.key][step.field], max - left, "{label}");
        }
    }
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
    sync.set(&Field::Condition(4, ""), 0);
    assert!(sync.values()["conditions"].get("4").is_none());
    sync.set(&Field::Condition(1, ""), 1);
    assert!(sync.values()["conditions"].get("1").is_some());
    sync.set(&Field::Inspiration, 0);
    assert_eq!(sync.values()["inspiration"]["inspiration"], false);
}

#[test]
fn a_read_only_sheet_changes_nothing() {
    let mut sync = read(false);
    let editor = sync.editor().unwrap();
    assert_eq!(sync.edit_blocker("hp"), Some(READ_ONLY));
    sync.step(&life_step(&editor, "Current HP"), 10);
    sync.set(&Field::Inspiration, 0);
    sync.set(&Field::Condition(1, ""), 1);
    assert!(!sync.dirty());
    sync.open_rest(true);
    assert!(sync.form.is_none());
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
    sync.open_rest(false);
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
    second.open_rest(true);
    second.recover_party_rest(&mut drafts, 22, 7);
    drafts.restart();
    sync = read(true);
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert_eq!(dice(&sync), Some(4));
    sync.form = None;
    sync.recover_party_rest(&mut drafts, 11, 7);
    drafts.restart();
    sync.recover_party_rest(&mut drafts, 11, 7);
    assert!(sync.form.is_none());
    second = read(true);
    second.recover_party_rest(&mut drafts, 22, 7);
    assert!(matches!(second.form, Some(SheetAction::LongRest { .. })));
    // A typed amount that is no number survives too, and nothing goes while it stands.
    sync.open_rest(false);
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
    sync.form = None;
    sync.open_rest(true);
    assert_eq!(sync.take_rest(), Ok(()));
    assert_eq!(
        sync.form_blocker(),
        Some("Wait for the current sheet read.")
    );
}
