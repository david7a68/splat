#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
pub(super) fn sample() -> EntitySnapshot {
    let abilities = ["str", "dex", "con", "int", "wis", "cha"]
        .iter()
        .map(|name| json!({"name":name,"score":14,"modifier":2,"save":4}))
        .collect::<Vec<_>>();
    let skills=["Athletics","Acrobatics","Sleight of Hand","Stealth","Arcana","History","Investigation","Nature","Religion","Animal Handling","Insight","Medicine","Perception","Survival","Deception","Intimidation","Performance","Persuasion"].iter().map(|name|json!({"name":name,"modifier":5,"isProficient":true,"isExpert":false,"isHalfProficient":false,"isAdvantage":true,"isDisadvantage":false})).collect::<Vec<_>>();
    EntitySnapshot::from_beyond(json!({"id":123,"name":"Example","campaign":{"id":456},"race":{"sizeId":3,"creatureTypeId":11},"classes":[{"id":8,"level":1,"hitDiceUsed":0,"definition":{"name":"Wizard","spellRules":{"levelSpellSlots":[[],[2]]}}}],"spellSlots":[{"level":1,"used":1}],"inventory":[{"id":7,"quantity":2,"equipped":true,"isAttuned":true,"definition":{"id":8,"entityTypeId":9,"name":"Wand"}},{"id":10,"quantity":1,"equipped":false,"definition":{"id":8,"entityTypeId":9,"name":"Wand"}}],"notes":{"otherNotes":"preserved"},"actions":{"race":[{"id":10,"name":"Ability uses","limitedUse":{"maxUses":1,"statModifierUsesId":3,"operator":1,"useProficiencyBonus":true,"proficiencyBonusOperator":1,"numberUsed":2}}]}}),json!({"characterId":123,"name":"Example","campaign":{"id":456},"level":1,"armorClass":19,"proficiencyBonus":2,"initiativeBonus":7,"passivePerception":15,"passiveInsight":12,"passiveInvestigation":13,"abilities":abilities,"skills":skills,"hitPointInfo":{"maximum":25,"current":17,"temp":4},"deathSaveInfo":{"successCount":0,"failCount":0},"speeds":[{"name":"Walking","distance":40}],"race":{"name":"Goblin"},"classes":[],"attacks":[{"name":"Wand","toHit":7}],"castingInfo":{"saveDcs":[{"value":16,"sources":["Wizard"]}]},"inspiration":true}),"456","123",10,11).unwrap()
}
#[test]
fn supplied_totals_are_not_recomputed_and_source_data_is_lossless() {
    let s = sample();
    assert_eq!(s.stat("armor_class"), Some(19));
    assert_eq!(s.stat("initiative"), Some(7));
    assert_eq!(s.stat("strength_save"), Some(4));
    assert_eq!(s.stat("skill_stealth"), Some(5));
    assert_eq!(s.stat("speed_walking"), Some(40));
    assert_eq!(s.initial.hp, 17);
    assert_eq!(s.initial.temporary_hp, 4);
    assert_eq!(s.initial.resources["spell_slots_1"], 1);
    assert_eq!(s.definition.splat_resources["feature_10"].max, 5);
    assert_eq!(s.initial.resources["feature_10"], 3);
    assert_eq!(s.source.raw["notes"]["otherNotes"], "preserved");
    assert!(s.character.skills[0].advantage);
}
#[test]
fn inventory_instances_and_creature_identity_remain_stable() {
    let a = sample();
    let mut raw = a.source.raw.clone();
    raw["name"] = json!("Renamed");
    let mut computed = a.source.computed.clone();
    computed["name"] = json!("Renamed");
    let b = EntitySnapshot::from_beyond(raw, computed, "456", "123", 12, 13).unwrap();
    assert_eq!(a.definition.splat_id, b.definition.splat_id);
    assert_eq!(a.inventory[0].id, b.inventory[0].id);
    assert_ne!(a.inventory[0].id, a.inventory[1].id);
    assert_eq!(a.inventory[0].definition_id, a.inventory[1].definition_id);
    assert_eq!(a.inventory[0].attuned_to, Some(a.definition.splat_id));
    // A source that sends its keys in another order makes the same record, hash and notes, and
    // a note's maps are written in one order whatever order the model holds them in.
    fn reversed(value: &Value) -> Value {
        match value {
            Value::Object(map) => Value::Object(
                map.iter()
                    .rev()
                    .map(|(k, v)| (k.clone(), reversed(v)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(reversed).collect()),
            other => other.clone(),
        }
    }
    let c = EntitySnapshot::from_beyond(
        reversed(&a.source.raw),
        reversed(&a.source.computed),
        "456",
        "123",
        10,
        11,
    )
    .unwrap();
    assert_eq!(c.source.content_hash, a.source.content_hash);
    let source = json!({"id": 1, "sources": [{"sourceId": 1, "pageNumber": 2}], "name": "Rage"});
    assert_eq!(
        pin(&reversed(&source), &["id", "name", "sources"]),
        pin(&source, &["id", "name", "sources"])
    );
    let text = |s: &EntitySnapshot| {
        s.content_notes()
            .unwrap()
            .into_iter()
            .map(|note| note.markdown)
            .collect::<Vec<_>>()
    };
    assert_eq!(text(&c), text(&a));
    let notes = a.content_notes().unwrap();
    let note = notes.last().unwrap();
    let entry = Entry::parse(&note.relative_path, &note.markdown).unwrap();
    let fields = serde_json::to_value(&entry.fields).unwrap();
    let body = rules::source_body(&entry);
    let body = body.trim_matches('\n');
    assert_eq!(
        rules::written(&note.relative_path, &reversed(&fields), body).unwrap(),
        rules::written(&note.relative_path, &fields, body).unwrap()
    );
}
#[test]
fn cache_roundtrip_and_roster_scope_preserve_latest_records() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::at(tmp.path().into());
    let local = Uuid::new_v4();
    // The calculated service still reports 17 HP and 4 temp HP after combat.
    let mut source = sample().source;
    source.raw["removedHitPoints"] = json!(20);
    source.raw["temporaryHitPoints"] = Value::Null;
    source.raw["deathSaves"] = json!({"successCount": 1, "failCount": 2});
    let original =
        EntitySnapshot::from_beyond(source.raw, source.computed, "456", "123", 10, 11).unwrap();
    let path = cache.save(local, &original).unwrap();
    let stored: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(stored.as_object().unwrap().len(), 2);
    assert_eq!(stored["version"], VERSION);
    assert_eq!(stored["source"]["raw"], original.source.raw);
    cache.save_roster(local, "456", &["123".into()]).unwrap();
    let records = cache.load_all(local, "456").unwrap();
    assert_eq!(records.len(), 1);

    assert_eq!(records[0].source.raw, original.source.raw);
    assert_eq!(records[0].source.computed, original.source.computed);
    let offline = &records[0];
    assert!(offline.same_sheet(&original));
    assert_eq!(
        (offline.source.raw_fetched_at, offline.source.fetched_at),
        (10, 11)
    );
    assert_eq!((offline.initial.hp, offline.initial.temporary_hp), (5, 0));
    assert_eq!(
        offline.initial.death_saves,
        DeathSaves {
            successes: 1,
            failures: 2
        }
    );
    assert_eq!(
        offline.entry_markdown().unwrap(),
        original.entry_markdown().unwrap()
    );
    assert!(cache.load_all(Uuid::new_v4(), "456").unwrap().is_empty());
    let bad = cache.path(local, "456", "124").unwrap();
    std::fs::write(&bad, b"broken").unwrap();
    cache
        .save_roster(local, "456", &["123".into(), "124".into()])
        .unwrap();
    let mut warnings = Vec::new();
    let sheets = cache
        .load_with(local, "456", |id, error| {
            warnings.push((id.to_owned(), error));
            Ok(())
        })
        .unwrap();
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].source.character_id, "123");
    let error = cache.load_all(local, "456").unwrap_err();
    assert!(error.contains("124.json"));
    assert_eq!(warnings, [("124".to_owned(), error)]);
    assert_eq!(std::fs::read(&bad).unwrap(), b"broken");
    cache.save_roster(local, "456", &[]).unwrap();
    assert!(cache.load_all(local, "456").unwrap().is_empty());
    assert!(cache.path(local, "../secret", "123").is_err());
}
#[test]
fn failed_validation_does_not_replace_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::at(tmp.path().into());
    let local = Uuid::new_v4();
    let mut s = sample();
    let path = cache.save(local, &s).unwrap();
    let old = std::fs::read(&path).unwrap();
    s.initial.hp = 999;
    assert!(cache.save(local, &s).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), old);
    let mut raw = s.source.raw.clone();
    let mut computed = s.source.computed.clone();
    raw["id"] = json!(124);
    computed["characterId"] = json!(124);
    let other = EntitySnapshot::from_beyond(raw, computed, "456", "124", 10, 11).unwrap();
    let misplaced = std::fs::read(cache.save(local, &other).unwrap()).unwrap();
    std::fs::write(&path, &misplaced).unwrap();
    assert!(cache.save(local, &sample()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), misplaced);
    std::fs::write(&path, b"future schema").unwrap();
    assert!(cache.save(local, &sample()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"future schema");
    // A current record that fails its checks is kept as well.
    let mut damaged: Value = serde_json::from_slice(&old).unwrap();
    damaged["source"]["computed"]["hitPointInfo"]["current"] = 18.into();
    let damaged = serde_json::to_vec(&damaged).unwrap();
    std::fs::write(&path, &damaged).unwrap();
    assert!(cache.save(local, &sample()).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), damaged);
    for version in [VERSION - 1, VERSION + 1] {
        let mut unsupported: Value = serde_json::from_slice(&old).unwrap();
        unsupported["version"] = version.into();
        let unsupported = serde_json::to_vec(&unsupported).unwrap();
        std::fs::write(&path, &unsupported).unwrap();
        assert!(cache.save(local, &sample()).is_err());
        assert!(cache.load_all(local, "456").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), unsupported);
    }
}
#[test]
fn missing_totals_or_wrong_membership_are_errors() {
    let s = sample();
    let mut c = s.source.computed.clone();
    c["armorClass"] = Value::Null;
    assert!(EntitySnapshot::from_beyond(s.source.raw.clone(), c, "456", "123", 10, 11).is_err());
    assert!(
        EntitySnapshot::from_beyond(
            s.source.raw.clone(),
            s.source.computed.clone(),
            "999",
            "123",
            10,
            11
        )
        .is_err()
    );
}

#[test]
fn publishing_a_moved_character_updates_its_identity_and_keeps_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut record = sample();
    let old = record.save_campaign_copy(dir.path()).unwrap();
    let moved = dir.path().join("Moved character.md");
    std::fs::rename(&old, &moved).unwrap();
    let text = std::fs::read_to_string(&moved).unwrap() + "\nMy campaign notes.\n";
    std::fs::write(&moved, text).unwrap();
    record.initial.temporary_hp = 9;
    assert_eq!(record.save_campaign_copy(dir.path()).unwrap(), moved);
    assert!(!old.exists());
    let text = std::fs::read_to_string(moved).unwrap();
    assert!(text.contains("temporary HP: 9"));
    assert!(text.ends_with("My campaign notes.\n"));
    let (entries, errors) = crate::content::read_directory(dir.path()).unwrap();
    assert!(errors.is_empty());
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.id == record.definition.splat_id)
            .count(),
        1
    );
}

#[test]
fn campaign_copy_is_complete_parseable_and_keeps_personal_notes() {
    let dir = tempfile::tempdir().unwrap();
    let mut record = sample();
    let path = record.save_campaign_copy(dir.path()).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let entry = Entry::parse(path.to_str().unwrap(), &text).unwrap();
    assert_eq!(entry.id, record.definition.splat_id);
    assert_eq!(entry.kind, "creature");
    assert!(!text.contains("\"raw\""));
    assert!(text.contains("Wand"));
    std::fs::write(&path, format!("{text}\nMy own campaign notes.\n")).unwrap();
    record.definition.splat_name = "Renamed".into();
    record.initial.temporary_hp = 8;
    assert_eq!(record.save_campaign_copy(dir.path()).unwrap(), path);
    let updated = std::fs::read_to_string(&path).unwrap();
    assert!(updated.contains("temporary HP: 8"));
    assert!(updated.ends_with("My own campaign notes.\n"));
    let edited = updated.replace("temporary HP: 8", "temporary HP: 9");
    std::fs::write(&path, &edited).unwrap();
    assert!(record.save_campaign_copy(dir.path()).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), edited);
}

#[test]
fn campaign_bundle_uses_content_inventory_and_normalized_sheet() {
    let record = sample();
    let dir = tempfile::tempdir().unwrap();
    record.save_campaign_copy(dir.path()).unwrap();
    let (entries, errors) = crate::content::read_directory(dir.path()).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let report = crate::content::validate(&entries);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let creature = entries.iter().find(|e| e.kind == "creature").unwrap();
    assert_eq!(creature.inventory.len(), 2);
    assert_ne!(creature.inventory[0].key, creature.inventory[1].key);
    assert!(creature.fields.contains_key("splat_character"));
    assert!(creature.fields.contains_key("splat_import"));
    assert!(creature.flags.is_empty(), "{:?}", creature.flags);
    let path = record.campaign_path(dir.path());
    let saved = std::fs::read_to_string(path).unwrap();
    let front = saved
        .strip_prefix("---\n")
        .unwrap()
        .split("\n---\n")
        .next()
        .unwrap();
    let front: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(front).unwrap();
    assert!(
        front
            .values()
            .all(|value| !value.is_mapping() && !value.is_sequence())
    );
    assert_eq!(
        saved
            .matches("<!-- splat:yaml path=splat_payload -->")
            .count(),
        1
    );
    assert_eq!(
        creature.fields["splat_initial"]["resources"]["spell_slots_1"].as_i64(),
        Some(1)
    );
    assert!(crate::execution::model::compile(creature).is_err());
}

#[test]
fn campaign_copy_does_not_overwrite_unmanaged_notes() {
    let dir = tempfile::tempdir().unwrap();
    let record = sample();
    let path = record.campaign_path(dir.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "My creature note").unwrap();
    assert!(record.save_campaign_copy(dir.path()).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "My creature note");
}

#[test]
fn imported_attack_totals_and_duplicate_profiles_survive_refresh() {
    let mut record = sample();
    let attack = json!({"name":"Unarmed Strike","toHit":4,"damage":{"type":"Bludgeoning","value":{"diceString":"1d4","fixedValue":-1}},"range":{"label":"Reach","value":5},"saveInfo":null});
    record.character.attacks = vec![attack.clone(), attack];
    let first = record.entry().unwrap();
    let actions = first.fields["splat_actions"].as_mapping().unwrap();
    assert_eq!(actions.len(), 2);
    let keys = actions.keys().cloned().collect::<Vec<_>>();
    assert_eq!(
        actions[&keys[0]]["rolls"]["damage"]["expression"].as_str(),
        Some("1d4-1")
    );
    record.character.attacks[0]["toHit"] = json!(6);
    let refreshed = record.entry().unwrap();
    assert_eq!(
        refreshed.fields["splat_actions"]
            .as_mapping()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        keys
    );
    assert_eq!(
        refreshed.fields["splat_actions"][&keys[0]]["rolls"]["attack"]["modifier"].as_i64(),
        Some(6)
    );
}

pub(super) fn assert_unconverted(entry: &Entry) {
    use crate::content::character::{Import, rule_fingerprint};
    let report: Import = serde_yaml_ng::from_value(entry.fields["splat_import"].clone()).unwrap();
    assert_eq!(report.version, 2);
    assert_eq!(
        report.rule_fingerprint,
        rule_fingerprint(&entry.fields).unwrap()
    );
    assert!(
        report
            .gaps
            .iter()
            .any(|gap| gap.path == format!("splat_{}", entry.kind))
    );
    assert!(report.engine_gaps.is_empty() && report.required_inputs.is_empty());
}

#[test]
fn spells_are_referenced_content_without_free_attack_actions() {
    let mut record = sample();
    record.character.spells = vec![
        json!({"id":17,"prepared":true,"usesSpellSlot":true,"spellCastingAbilityId":4,"definition":{"id":18,"name":"Test spell","level":1,"school":"Evocation","description":"<p>Spell text.</p>","components":[1,2],"range":{"rangeValue":60,"origin":"Ranged"},"duration":{"durationType":"Instantaneous"}}}),
    ];
    record.character.attacks = vec![
        json!({"name":"Test spell","toHit":7,"damage":{"type":"Fire","value":5},"range":{"value":60,"origin":"Ranged"}}),
    ];
    let notes = record.content_notes().unwrap();
    let entries = notes
        .iter()
        .map(|n| Entry::parse(&n.relative_path, &n.markdown).unwrap())
        .collect::<Vec<_>>();
    for kind in ["item", "spell"] {
        let dependency = entries.iter().find(|entry| entry.kind == kind).unwrap();
        assert_unconverted(dependency);
    }
    let creature = entries.last().unwrap();
    assert!(
        creature.fields["splat_actions"]
            .as_mapping()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        creature.fields["splat_character"]["attacks"]
            .as_mapping()
            .unwrap()
            .len(),
        1
    );
    let spell = creature.fields["splat_character"]["spells"]
        .as_mapping()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(spell["prepared"].as_bool(), Some(true));
    assert_eq!(spell["uses_spell_slot"].as_bool(), Some(true));
    assert_eq!(spell["ability"].as_str(), Some("intelligence"));
    assert!(
        entries
            .iter()
            .any(|e| e.kind == "spell" && e.name == "Test spell")
    );
    assert!(crate::content::validate(&entries).errors.is_empty());
    let missing = entries
        .iter()
        .filter(|e| e.kind != "spell")
        .cloned()
        .collect::<Vec<_>>();
    assert!(!crate::content::validate(&missing).errors.is_empty());
}

#[test]
fn containers_are_structured_and_dependency_edits_block_the_whole_refresh() {
    let mut record = sample();
    record.inventory[0].quantity = 1;
    record.inventory[1].holder_source_id = Some(record.inventory[0].source_id.clone());
    let dir = tempfile::tempdir().unwrap();
    let creature_path = record.save_campaign_copy(dir.path()).unwrap();
    let before = std::fs::read_to_string(&creature_path).unwrap();
    let entry = Entry::parse("character.md", &before).unwrap();
    assert_eq!(entry.inventory[1].container.as_deref(), Some("item_7"));
    assert_eq!(entry.inventory[1].equipment, "stored");
    let path = walk_notes(&dir.path().join(super::campaign_package::FOLDER))
        .into_iter()
        .find(|path| !path.ends_with("Package.md"))
        .unwrap();
    std::fs::write(&path, "A local edit").unwrap();
    record.definition.splat_name = "Changed".into();
    assert!(record.save_campaign_copy(dir.path()).is_err());
    assert_eq!(std::fs::read_to_string(creature_path).unwrap(), before);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "A local edit");
}

fn walk_notes(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for item in std::fs::read_dir(root).unwrap().flatten() {
        if item.path().is_dir() {
            found.extend(walk_notes(&item.path()));
        } else {
            found.push(item.path());
        }
    }
    found.sort();
    found
}

#[test]
fn malformed_character_extensions_are_rejected() {
    let entry = sample().entry().unwrap();
    let mut fields = entry.fields.clone();
    fields["splat_character"]["features"] =
        serde_yaml_ng::from_str("{bad: {name: Broken}}").unwrap();
    let text = format!("---\n{}---\n", serde_yaml_ng::to_string(&fields).unwrap());
    assert!(Entry::parse("bad.md", &text).is_err());
    let markdown = sample().entry_markdown().unwrap();
    for version in [1, 99] {
        let invalid = markdown.replacen("version: 2", &format!("version: {version}"), 1);
        assert_ne!(invalid, markdown);
        assert!(
            Entry::parse("bad.md", &invalid)
                .unwrap_err()
                .contains("Invalid import coverage")
        );
    }
    let mut missing = entry.clone();
    missing.fields["splat_import"]
        .as_mapping_mut()
        .unwrap()
        .remove("rule_fingerprint")
        .unwrap();
    assert!(crate::content::character::validate(&missing).is_err());
    let mut changed = entry;
    changed.fields["splat_stats"]["max_hp"]["value"] = serde_yaml_ng::Value::from(123);
    assert!(
        crate::content::character::validate(&changed)
            .unwrap_err()
            .contains("mechanics changed")
    );
}
