use super::build::{self, Build, ChoiceKind, ChoiceSlot, ClassBuild, FeatContext, Selection};
use super::rules::{self, source_id};
use super::{EntitySnapshot, One, Pin, list, string};
use crate::content::Entry;
use crate::content::character::Sheet;
use FindingKind::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Differs,
    MissingChoice,
    InvalidChoice,
    NotChecked,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub kind: FindingKind,
    pub message: String,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Review {
    pub matched: Vec<String>,
    pub findings: Vec<Finding>,
}
impl Review {
    pub fn count(&self, kind: FindingKind) -> usize {
        self.findings.iter().filter(|f| f.kind == kind).count()
    }
    fn add(&mut self, kind: FindingKind, message: String) {
        self.findings.push(Finding { kind, message });
    }
    fn compare<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, beyond: T, splat: T) {
        if beyond == splat {
            self.matched.push(what.to_owned());
        } else {
            self.add(
                Differs,
                format!("{what}: D&D Beyond has {beyond:?}; the SRD rules give {splat:?}."),
            );
        }
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Links {
    #[serde(rename = "version")]
    _version: One,
    classes: BTreeMap<u64, ClassLink>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassLink {
    name: String,
    class: String,
    source_sha256: Pin,
    features: BTreeMap<String, FeatureLink>,
    skills: BTreeMap<String, OptionLink>,
    weapons: BTreeMap<String, OptionLink>,
    subclasses: BTreeMap<String, OptionLink>,
    feats: BTreeMap<String, OptionLink>,
}
#[derive(Debug, Deserialize)]
struct FeatureLink {
    source_sha256: Pin,
    required_level: Option<u64>,
    rule: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionLink {
    label: String,
    value: String,
    source_sha256: Pin,
}
fn links() -> Result<&'static Links, String> {
    static LINKS: OnceLock<Result<Links, String>> = OnceLock::new();
    LINKS
        .get_or_init(|| {
            load_links(include_str!(
                "../../../../builtin/dndbeyond/class-links.json"
            ))
        })
        .as_ref()
        .map_err(Clone::clone)
}
fn load_links(text: &str) -> Result<Links, String> {
    super::bundled(text, "Unsupported class link version")
}
fn class_fingerprint(definition: &Value) -> Pin {
    super::pin(definition, &["definitionKey", "id", "name", "sources"])
}
struct Linked<'a> {
    source: &'a Value,
    link: &'a ClassLink,
    level: u32,
    subclass: Option<&'a OptionLink>,
}
pub fn review(record: &EntitySnapshot, entry: &Entry) -> Result<Review, String> {
    review_with(record, entry, links()?)
}
fn review_with(record: &EntitySnapshot, entry: &Entry, links: &Links) -> Result<Review, String> {
    let sheet: Sheet = entry
        .fields
        .get("splat_character")
        .cloned()
        .map(serde_yaml_ng::from_value)
        .transpose()
        .map_err(|e| e.to_string())?
        .ok_or("Imported character has no sheet")?;
    let mut review = Review::default();
    let raw = &record.source.raw;
    let mut linked = Vec::new();
    let mut other_levels = 0;
    for class in list(&raw["classes"]) {
        let level = u32::try_from(class["level"].as_u64().unwrap_or(0))
            .map_err(|_| "Class level exceeds 20")?;
        let definition = &class["definition"];
        let found = source_id(&definition["id"])
            .parse()
            .ok()
            .and_then(|id: u64| links.classes.get(&id))
            .filter(|link| link.source_sha256 == class_fingerprint(definition));
        match found {
            Some(link) => {
                let sub = &class["subclassDefinition"];
                let subclass = link
                    .subclasses
                    .get(&source_id(&sub["id"]))
                    .filter(|l| l.source_sha256 == class_fingerprint(sub));
                linked.push(Linked {
                    source: class,
                    link,
                    level,
                    subclass,
                });
            }
            None => {
                other_levels = build::add_levels(other_levels, level)?;
                review.add(
                    NotChecked,
                    format!(
                        "{}: no reviewed link to an SRD class, so its class rules were not compared.",
                        string(&definition["name"])
                    ),
                );
            }
        }
    }
    let selections: Vec<Selection> = linked
        .iter()
        .map(|class| Selection {
            class: &class.link.class,
            level: class.level,
            previous_level: 0,
            subclass: class.subclass.map(|option| option.value.as_str()),
            starting: class.source["isStartingClass"] == true,
        })
        .collect();
    let built = build::build(&selections, other_levels)?;
    let computed = &record.source.computed;
    review.compare(
        "Character level",
        computed["level"].as_u64(),
        Some(u64::from(built.level)),
    );
    review.compare(
        "Proficiency bonus",
        computed["proficiencyBonus"].as_u64(),
        Some(u64::from(built.proficiency_bonus)),
    );
    compare_spell_slots(record, &built, &mut review);
    let feats = feat_context(record, &built);
    for (class, class_build) in linked.iter().zip(&built.classes) {
        compare_class(record, &sheet, class, class_build, &feats, &mut review)?;
    }
    Ok(review)
}
fn pools(record: &EntitySnapshot, prefix: &str) -> BTreeMap<i64, i64> {
    record
        .definition
        .splat_resources
        .iter()
        .filter(|(key, _)| key.starts_with(prefix))
        .filter_map(|(_, pool)| Some((pool.level?, pool.max)))
        .collect()
}
fn compare_spell_slots(record: &EntitySnapshot, built: &Build, review: &mut Review) {
    let pact = built
        .classes
        .iter()
        .find_map(|class| class.pact_slots.as_ref());
    let casts = built
        .spell_slots
        .is_some_and(|slots| slots.iter().any(|count| *count > 0));
    if list(&record.source.raw["classes"]).len() > 1 {
        if casts || pact.is_some() {
            review.add(
                NotChecked,
                "Spell slots: Splat does not import slots for a multiclass character, so they were not compared.".into(),
            );
        }
        return;
    }
    if let Some(slots) = built.spell_slots {
        let expected: BTreeMap<i64, i64> = (1..)
            .zip(slots)
            .filter(|(_, count)| *count > 0)
            .map(|(level, count)| (level, i64::from(count)))
            .collect();
        review.compare("Spell slots", pools(record, "spell_slots_"), expected);
    }
    if let Some(pact) = pact {
        let expected: BTreeMap<i64, i64> = (pact.count > 0)
            .then_some((i64::from(pact.spell_level), i64::from(pact.count)))
            .into_iter()
            .collect();
        review.compare("Pact slots", pools(record, "pact_slots_"), expected);
    }
}
fn compare_class(
    record: &EntitySnapshot,
    sheet: &Sheet,
    class: &Linked,
    built: &ClassBuild,
    feats: &FeatContext,
    r: &mut Review,
) -> Result<(), String> {
    let name = &class.link.name;
    let definition = &class.source["definition"];
    for problem in &built.problems {
        r.add(InvalidChoice, problem.clone());
    }
    r.compare(
        &format!("{name} hit die"),
        definition["hitDice"].as_u64(),
        Some(u64::from(built.hit_die_sides)),
    );
    let raw = &record.source.raw;
    let mut proven = Vec::new();
    let mut current = Vec::new();
    let subclass_features = list(&class.source["subclassDefinition"]["classFeatures"]);
    for (group, is_feat) in [
        (list(&class.source["classFeatures"]), false),
        (list(&raw["feats"]), true),
    ] {
        for item in group {
            let feature = &item["definition"];
            let id = source_id(&feature["id"]);
            let link = class.link.features.get(&id);
            let level = feature["requiredLevel"].as_u64();
            let required = link.and_then(|l| l.required_level).or(level).unwrap_or(0);
            if required > u64::from(class.level) {
                continue;
            }
            let rule = link.and_then(|l| l.rule.as_deref());
            let pinned = link.is_some_and(|l| {
                l.required_level == level && l.source_sha256 == rules::fingerprint(feature)
            });
            if pinned {
                proven.push((rule, required, id.clone()))
            }
            if !is_feat
                && (class.subclass.is_some()
                    || !subclass_features.iter().any(|f| source_id(&f["id"]) == id))
            {
                current.push((rule, pinned, string(&feature["name"])))
            }
        }
    }
    let sources = |key: &str, at: Option<u32>| {
        let mut ids = BTreeSet::new();
        for (rule, level, id) in &proven {
            if *rule == Some(key) && at.is_none_or(|n| u64::from(n) == *level) {
                ids.insert(id.as_str());
            }
        }
        ids
    };
    if let Some(traits) = built.traits {
        let core = sources(&built.key, None);
        let what = format!("{name} saving throws");
        if core.is_empty() {
            r.add(
                NotChecked,
                format!(
                    "{what}: the class traits have no reviewed source, so they were not compared."
                ),
            );
        } else {
            let mut saves = BTreeSet::new();
            for m in list(&raw["modifiers"]["class"]) {
                if m["type"] == "proficiency"
                    && core.contains(source_id(&m["componentId"]).as_str())
                    && let Some(save) = string(&m["subType"]).strip_suffix("-saving-throws")
                {
                    saves.insert(save);
                }
            }
            r.compare(
                &what,
                saves,
                traits.saves.iter().map(String::as_str).collect(),
            );
        }
    }
    let spell_rules = &definition["spellRules"];
    let level = built.level as usize;
    for (capacity, column) in [
        ("cantrips", "levelCantripsKnownMaxes"),
        ("prepared_spells", "levelPreparedSpellMaxes"),
    ] {
        if let Some(expected) = built.selection_capacities.get(capacity) {
            let expected = expected.count;
            r.compare(
                &format!("{name} {}", capacity.replace('_', " ")),
                spell_rules[column].get(level).and_then(Value::as_u64),
                Some(u64::from(expected)),
            );
        }
    }
    let start = r.findings.len();
    let catalogue = rules::builtin()?;
    for grant in &built.features {
        let key = grant.key.as_str();
        if !current.iter().any(|(rule, ..)| *rule == Some(key)) {
            let title = catalogue.get(key).map_or(key, |e| &e.name);
            let level = grant.at_level;
            r.add(Differs,format!("{name}: the SRD rules grant {title} at level {level}. D&D Beyond does not show it."));
        }
    }
    for (rule, pinned, title) in current {
        let level = built.level;
        match rule {
            None => r.add(NotChecked, format!(
                "{name}: {title} has no reviewed link to an SRD rule, so it was not compared."
            )),
            Some(_) if !pinned => r.add(NotChecked, format!(
                "{name}: {title} changed on D&D Beyond since it was reviewed, so it was not compared."
            )),
            Some(key) if key != built.key && !built.features.iter().any(|f| f.key == key) => {
                r.add(Differs, format!(
                    "{name}: D&D Beyond grants {title} ({key}) by level {level}. The SRD rules do not."
                ))
            }
            _ => (),
        }
    }
    if r.findings.len() == start {
        r.matched.push(format!("{name} features"))
    }
    for grant in &built.features {
        if let Some(column) = build::resource_column(&built.class, &grant.key)?
            && let Some(capacity) = built.resource_capacities.get(&column)
            && let Some(entry) = catalogue.get(&grant.key)
            && let Some(binding) = sheet
                .resource_bindings
                .values()
                .find(|b| b.rule.id == entry.id)
            && let Some(pool) = record.definition.splat_resources.get(&binding.pool)
        {
            let what = column.replace('_', " ");
            r.compare(
                &format!("{name} {what}"),
                pool.max,
                i64::from(capacity.count),
            );
        }
    }
    let link = class.link;
    let choices = &raw["choices"];
    for slot in &merged_slots(&built.choices) {
        let level = slot.at_level;
        let (options, what) = match slot.kind {
            ChoiceKind::Skill => (&link.skills, "skill"),
            ChoiceKind::Feat => (&link.feats, "feat"),
            ChoiceKind::WeaponMastery => (&link.weapons, "Weapon Mastery weapon"),
            ChoiceKind::Subclass => {
                let sub = &class.source["subclassDefinition"];
                let title = string(&sub["name"]);
                match class.subclass {
                    _ if sub["id"].is_null() => r.add(MissingChoice, format!("{name} needs a subclass at level {level}.")),
                    None => r.add(NotChecked, format!(
                        "{name}: subclass {title} has no reviewed link, so its features were not compared."
                    )),
                    Some(o) if slot.allowed.permits(&o.value) => r.matched.push(format!("{name} subclass")),
                    Some(o) => r.add(InvalidChoice, format!("{name}: {} is not an allowed subclass.", o.label)),
                }
                continue;
            }
        };
        let feat = slot.kind == ChoiceKind::Feat;
        let ids = sources(&slot.source, feat.then_some(level));
        let start = r.findings.len();
        let mut seen = BTreeSet::new();
        let mut chosen = 0;
        let mut has_rows = false;
        for (_, row) in rules::source_choices(choices) {
            if !ids.contains(source_id(&row["componentId"]).as_str()) {
                continue;
            }
            let offers = list(&row["optionIds"]);
            if !feat && !offers.iter().any(|o| options.contains_key(&source_id(o))) {
                continue;
            }
            has_rows = true;
            if row["optionValue"].is_null() {
                continue;
            }
            chosen += 1;
            let id = source_id(&row["optionValue"]);
            let offered = rules::defined_options(row, list(&choices["choiceDefinitions"]))
                .filter(|o| source_id(&o["id"]) == id)
                .last();
            let label = offered.map_or(id.as_str(), |o| string(&o["label"]));
            if !offers.is_empty() && !offers.iter().any(|o| source_id(o) == id) {
                r.add(
                    InvalidChoice,
                    format!("{name}: {label} is not an option this {what} choice offers."),
                );
                continue;
            }
            let Some(o) = options.get(&id).filter(|opt| {
                offered.is_some_and(|v| rules::option_fingerprint(v) == opt.source_sha256)
            }) else {
                r.add(
                    NotChecked,
                    format!("{name}: {what} {label} has no reviewed link, so it was not compared."),
                );
                continue;
            };
            let value = &o.value;
            let label = &o.label;
            if !slot.allowed.permits(value)
                || !match slot.kind {
                    ChoiceKind::WeaponMastery => build::mastery_allows(&slot.source, value)?,
                    ChoiceKind::Feat => build::feat_allowed(value, feats).is_ok(),
                    _ => true,
                }
            {
                r.add(
                    InvalidChoice,
                    format!("{name}: {label} is not an allowed {what}."),
                )
            }
            if !feat && !seen.insert(value) {
                r.add(
                    InvalidChoice,
                    format!("{name}: {label} is chosen twice as a {what}."),
                )
            }
        }
        let count = slot.count;
        if ids.is_empty() || (feat && !has_rows) {
            r.add(NotChecked,format!("{name}: the {what} choice for level {level} has no reviewed source on D&D Beyond, so it was not compared."));
        } else if chosen > count {
            r.add(
                Differs,
                format!(
                    "{name}: D&D Beyond has {chosen} {what} choices. The SRD rules allow {count}."
                ),
            );
        } else if chosen < count {
            r.add(
                MissingChoice,
                format!("{name} needs {count} {what} choices; {chosen} are set."),
            );
        } else if start == r.findings.len() {
            r.matched.push(format!("{name} {what} choices"))
        }
    }
    Ok(())
}
fn merged_slots(slots: &[ChoiceSlot]) -> Vec<ChoiceSlot> {
    let mut merged: Vec<ChoiceSlot> = Vec::new();
    for slot in slots {
        match merged
            .iter_mut()
            .find(|m| slot.kind == ChoiceKind::WeaponMastery && m.kind == slot.kind)
        {
            Some(first) => first.count += slot.count,
            None => merged.push(slot.clone()),
        }
    }
    merged
}
fn feat_context(record: &EntitySnapshot, all: &Build) -> FeatContext {
    FeatContext {
        level: all.level,
        scores: list(&record.source.computed["abilities"])
            .iter()
            .filter_map(|ability| {
                Some((
                    string(&ability["label"]).to_lowercase(),
                    ability["score"].as_i64()?,
                ))
            })
            .collect(),
        features: all
            .classes
            .iter()
            .flat_map(|class| &class.features)
            .filter_map(|feature| {
                ["spellcasting", "fighting_style"]
                    .into_iter()
                    .find(|kind| feature.key.ends_with(kind))
            })
            .collect(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const CLASS_ID: u64 = 99;
    const SKILLS: &[(u64, &str)] = &[(61, "Athletics"), (62, "Nature"), (63, "Perception")];
    const WEAPONS: &[(u64, &str, &str)] = &[
        (71, "Greataxe (Cleave)", "dnd2024:equipment/greataxe"),
        (72, "Handaxe (Vex)", "dnd2024:equipment/handaxe"),
        (73, "Longbow (Slow)", "dnd2024:equipment/longbow"),
    ];
    fn feature(id: u64, name: &str, level: u64) -> Value {
        json!({"definition": {"id": id, "name": name, "requiredLevel": level, "description": name}})
    }
    fn option(id: u64, label: &str) -> Value {
        json!({"id": id, "label": label, "description": null, "sourceId": null})
    }
    fn class_source(level: u64) -> Value {
        json!({
            "id": 8,
            "level": level,
            "hitDiceUsed": 0,
            "isStartingClass": true,
            "definition": {"id": CLASS_ID, "definitionKey": "class:99", "name": "Barbarian",
                "sources": [], "hitDice": 12, "spellRules": {"levelSpellSlots": []}},
            "classFeatures": [
                feature(1, "Core Barbarian Traits", 1),
                feature(2, "Rage", 1),
                feature(3, "Unarmored Defense", 1),
                feature(4, "Weapon Mastery", 1),
            ],
        })
    }
    fn choice(component: u64, id: &str, value: Option<u64>, offers: &[u64]) -> Value {
        json!({"id": id, "componentId": component, "componentTypeId": 5, "type": 2,
            "optionValue": value, "optionIds": offers, "label": "Choose", "isOptional": false})
    }
    fn record(level: u64, skills: &[u64], masteries: &[u64]) -> EntitySnapshot {
        let mut record = crate::character::tests::sample();
        record.source.raw["classes"] = json!([class_source(level)]);
        record.source.computed["level"] = json!(level);
        record.source.computed["proficiencyBonus"] = json!(2);
        record.source.raw["modifiers"] = json!({"class": [
            {"type": "proficiency", "subType": "strength-saving-throws", "componentId": 1},
            {"type": "proficiency", "subType": "constitution-saving-throws", "componentId": 1},
        ]});
        let mut options: Vec<Value> = SKILLS.iter().map(|(id, l)| option(*id, l)).collect();
        options.extend(WEAPONS.iter().map(|(id, l, _)| option(*id, l)));
        let skill_ids: Vec<u64> = SKILLS.iter().map(|(id, _)| *id).collect();
        let weapon_ids: Vec<u64> = WEAPONS.iter().map(|(id, ..)| *id).collect();
        let mut class_choices: Vec<Value> = skills
            .iter()
            .enumerate()
            .map(|(i, id)| choice(1, &format!("skill-{i}"), Some(*id), &skill_ids))
            .collect();
        class_choices.extend(
            masteries
                .iter()
                .enumerate()
                .map(|(i, id)| choice(4, &format!("mastery-{i}"), Some(*id), &weapon_ids)),
        );
        record.source.raw["choices"] = json!({
            "class": class_choices,
            "choiceDefinitions": [{"id": "5-2", "options": options}],
        });
        record.definition.splat_resources.clear();
        record
    }
    fn links(record: &EntitySnapshot) -> Links {
        let class = &record.source.raw["classes"][0];
        let features = list(&class["classFeatures"])
            .iter()
            .map(|item| {
                let feature = &item["definition"];
                let id = feature["id"].as_u64().unwrap();
                let rule = match id {
                    1 => "dnd2024:classes/barbarian",
                    2 => "dnd2024:class_features/barbarian_level_1_rage",
                    3 => "dnd2024:class_features/barbarian_level_1_unarmored_defense",
                    4 => "dnd2024:class_features/barbarian_level_1_weapon_mastery",
                    _ => unreachable!(),
                };
                (
                    id.to_string(),
                    FeatureLink {
                        source_sha256: rules::fingerprint(feature),
                        required_level: feature["requiredLevel"].as_u64(),
                        rule: Some(rule.to_owned()),
                    },
                )
            })
            .collect();
        let link = |id: u64, label: &str, value: &str| {
            (
                id.to_string(),
                OptionLink {
                    label: label.to_owned(),
                    value: value.to_owned(),
                    source_sha256: rules::option_fingerprint(&option(id, label)),
                },
            )
        };
        Links {
            _version: One,
            classes: BTreeMap::from([(
                CLASS_ID,
                ClassLink {
                    name: "Barbarian".into(),
                    class: "barbarian".into(),
                    source_sha256: class_fingerprint(&class["definition"]),
                    features,
                    skills: SKILLS
                        .iter()
                        .map(|(id, l)| link(*id, l, &l.to_lowercase()))
                        .collect(),
                    weapons: WEAPONS.iter().map(|(id, l, v)| link(*id, l, v)).collect(),
                    subclasses: BTreeMap::new(),
                    feats: BTreeMap::new(),
                },
            )]),
        }
    }
    fn run(record: &EntitySnapshot) -> Review {
        run_with(record, &links(record))
    }
    fn run_with(record: &EntitySnapshot, links: &Links) -> Review {
        let entry = record.entry().unwrap();
        review_with(record, &entry, links).unwrap()
    }
    fn messages(review: &Review, kind: FindingKind) -> Vec<&str> {
        review
            .findings
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| f.message.as_str())
            .collect()
    }
    #[test]
    fn a_correct_sheet_matches_and_has_no_findings() {
        let review = run(&record(1, &[61, 62], &[71, 72]));
        assert_eq!(review.findings, vec![]);
        assert!(review.matched.contains(&"Barbarian features".into()));
    }
    #[test]
    fn check_choices_and_totals() {
        for (skills, weapons, kind) in [
            (&[61][..], [71, 72], MissingChoice),
            (&[61, 62, 63], [71, 72], Differs),
            (&[61, 62], [71, 73], InvalidChoice),
            (&[61, 61], [71, 72], InvalidChoice),
        ] {
            assert_eq!(run(&record(1, skills, &weapons)).count(kind), 1)
        }
        let mut r = record(1, &[61, 62], &[71, 72]);
        r.source.computed["level"] = json!(5);
        r.source.computed["proficiencyBonus"] = json!(3);
        r.source.raw["classes"][0]["definition"]["hitDice"] = json!(10);
        assert_eq!(run(&r).count(Differs), 3)
    }
    #[test]
    fn a_changed_option_or_feature_is_not_compared() {
        let source = record(1, &[61, 62], &[71, 72]);
        let links = links(&source);
        let mut changed = source.clone();
        changed.source.raw["choices"]["choiceDefinitions"][0]["options"][0]["description"] =
            json!("Changed");
        changed.source.raw["classes"][0]["classFeatures"][1]["definition"]["description"] =
            json!("Changed");
        let review = run_with(&changed, &links);
        let unchecked = messages(&review, FindingKind::NotChecked);
        assert_eq!(unchecked.len(), 2, "{unchecked:?}");
        assert!(unchecked.iter().any(|m| m.contains("skill Athletics")));
        assert!(unchecked.iter().any(|m| m.contains("Rage changed")));
        assert_eq!(messages(&review, FindingKind::Differs), Vec::<&str>::new());
        assert!(!review.matched.iter().any(|m| m == "Barbarian features"));
    }
    fn class(class: &str, level: u32) -> Selection<'_> {
        Selection {
            class,
            level,
            previous_level: 0,
            subclass: None,
            starting: true,
        }
    }
    #[test]
    fn every_shipped_link_points_at_its_own_class_in_the_catalogue() {
        let links = super::links().unwrap();
        let shipped = include_str!("../../../../builtin/dndbeyond/class-links.json");
        assert_eq!(
            load_links(&shipped.replacen("\"version\": 1", "\"version\": 2", 1)).err(),
            Some("Unsupported class link version".into())
        );
        let entries = crate::content::definitions::entries().unwrap();
        let known = |key: &str| entries.iter().any(|e| e.key.as_deref() == Some(key));
        assert!(links.classes.len() >= 2);
        for link in links.classes.values() {
            let class = link.class.as_str();
            let built = build::build(&[super::tests::class(class, 1)], 0).unwrap();
            let slot = built.classes[0]
                .choices
                .iter()
                .find(|c| c.kind == ChoiceKind::Skill)
                .unwrap();
            for feature in link.features.values() {
                let Some(rule) = feature.rule.as_deref() else {
                    continue;
                };
                assert!(known(rule), "{rule}");
                assert!(
                    rule == format!("dnd2024:classes/{class}")
                        || rule.starts_with(&format!("dnd2024:class_features/{class}_")),
                    "{rule} is not a {class} rule"
                );
            }
            for option in link.skills.values() {
                assert!(slot.allowed.permits(&option.value), "{}", option.value);
            }
            for option in link.weapons.values() {
                assert!(known(&option.value), "{}", option.value);
                assert!(
                    option.value.starts_with("dnd2024:equipment/"),
                    "{}",
                    option.value
                );
            }
        }
    }
}
