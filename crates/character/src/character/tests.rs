#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::*;
pub(super) fn campaign_file(folder: &std::path::Path, id: Uuid) -> std::path::PathBuf {
    let words = format!(
        "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: campaign\nsplat_name: Test\nsplat_namespace: test\n---\n"
    );
    let path = folder.join("Campaign.md");
    std::fs::write(&path, words).unwrap();
    path
}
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
fn cache_roundtrip_and_roster_scope_preserve_latest_records() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::at(tmp.path().into());
    let local = Uuid::new_v4();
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
    assert_eq!((offline.initial.hp, offline.initial.temporary_hp), (5, 0));
    assert_eq!(
        offline.initial.death_saves,
        DeathSaves {
            successes: 1,
            failures: 2
        }
    );
    let markdown = |sheet: &EntitySnapshot| sheet.content_notes().unwrap().pop().unwrap().markdown;
    assert_eq!(markdown(offline), markdown(&original));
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
fn a_fresh_sheet_replaces_a_cache_file_that_splat_cannot_read() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::at(tmp.path().into());
    let local = Uuid::new_v4();
    let s = sample();
    let path = cache.save(local, &s).unwrap();
    let old = std::fs::read(&path).unwrap();
    let mut raw = s.source.raw.clone();
    let mut computed = s.source.computed.clone();
    let mut above = computed.clone();
    above["hitPointInfo"]["current"] = json!(999);
    assert!(EntitySnapshot::from_beyond(raw.clone(), above, "456", "123", 10, 11).is_err());
    raw["id"] = json!(124);
    computed["characterId"] = json!(124);
    let other = EntitySnapshot::from_beyond(raw, computed, "456", "124", 10, 11).unwrap();
    let misplaced = std::fs::read(cache.save(local, &other).unwrap()).unwrap();
    let mut damaged: Value = serde_json::from_slice(&old).unwrap();
    damaged["source"]["computed"]["hitPointInfo"]["current"] = 18.into();
    let damaged = serde_json::to_vec(&damaged).unwrap();
    let unsupported = |version: u32| {
        let mut v: Value = serde_json::from_slice(&old).unwrap();
        v["version"] = json!(version);
        serde_json::to_vec(&v).unwrap()
    };
    for bytes in [
        misplaced,
        b"future schema".to_vec(),
        damaged,
        unsupported(VERSION - 1),
        unsupported(VERSION + 1),
    ] {
        // Splat reads no such record, and a fresh sheet from the service takes its place.
        std::fs::write(&path, &bytes).unwrap();
        assert!(cache.load_all(local, "456").is_err());
        assert_eq!(cache.save(local, &sample()).unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), old);
    }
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
    // A sync copy of the sheet: nothing says which one is current.
    let moved = dir.path().join("Moved character.md");
    let copy = dir.path().join("Moved character (conflict).md");
    std::fs::copy(&moved, &copy).unwrap();
    let before = std::fs::read(&moved).unwrap();
    record.initial.temporary_hp = 4;
    let refused = record.save_campaign_copy(dir.path()).unwrap_err();
    assert!(refused.to_string().contains("(conflict).md"), "{refused}");
    assert_eq!(std::fs::read(&moved).unwrap(), before);
    assert_eq!(std::fs::read(&copy).unwrap(), before);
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
