use super::rules::builtin;
use crate::content::adapters::{CLASSES, SUBCLASSES};
use serde_yaml_ng::Value;
use std::{collections::BTreeMap, sync::OnceLock};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Allowed {
    Any,
    Only(Vec<String>),
}

impl Allowed {
    pub fn permits(&self, value: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Only(options) => options.iter().any(|option| option == value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceSlot {
    pub source: String,
    pub kind: ChoiceKind,
    pub count: u32,
    pub at_level: u32,
    pub allowed: Allowed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceKind {
    Skill,
    Subclass,
    Feat,
    WeaponMastery,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantedFeature {
    pub key: String,
    pub at_level: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
    pub class: &'a str,
    pub level: u32,
    pub subclass: Option<&'a str>,
    pub starting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ClassBuild {
    pub class: String,
    pub key: String,
    pub level: u32,
    pub hit_die_sides: u32,
    pub features: Vec<GrantedFeature>,
    pub saves: Option<&'static [String]>,
    pub choices: Vec<ChoiceSlot>,
    pub selection_capacities: BTreeMap<String, u32>,
    pub resource_capacities: BTreeMap<String, u32>,
    pub spell_slots: [u32; 9],
    pub pact_slots: Option<PactSlots>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PactSlots {
    pub count: u32,
    pub spell_level: u32,
}

#[derive(Clone, Debug)]
pub struct Build {
    pub level: u32,
    pub proficiency_bonus: u32,
    pub classes: Vec<ClassBuild>,
}

pub(super) fn add_levels(total: u32, levels: u32) -> Result<u32, &'static str> {
    total
        .checked_add(levels)
        .ok_or("Character level exceeds 20")
}

fn rule(key: &str) -> Result<&'static Value, String> {
    let entry = builtin()?.get(key);
    entry
        .and_then(|entry| entry.fields.get("splat_rule")?.get("parameters"))
        .ok_or_else(|| format!("Missing catalogue rule {key}"))
}
fn list(v: &Value) -> &[Value] {
    v.as_sequence().map_or(&[], Vec::as_slice)
}
fn strings(v: &Value) -> Vec<String> {
    list(v)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
fn number(v: &Value) -> u32 {
    v.as_u64().unwrap_or_default() as u32
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn field<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().find_map(|k| v.get(*k)).unwrap_or(&Value::Null)
}
struct Class {
    table: &'static Value,
    key: String,
    saves: Vec<String>,
    skills: ChoiceSlot,
}
fn class_rules(class: &str) -> Result<&'static Class, String> {
    static RULES: OnceLock<Result<BTreeMap<&str, Class>, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            CLASSES
                .into_iter()
                .map(|name| Ok((name, load(name)?)))
                .collect()
        })
        .as_ref()
        .map_err(Clone::clone)?
        .get(class)
        .ok_or_else(|| format!("Unknown class {class}"))
}
fn load(name: &str) -> Result<Class, String> {
    let table = rule(&format!("dnd2024:tables/{name}_progression"))?;
    let key = text(&table["class_definition"]["key"]);
    let d = rule(&key)?;
    let t = d.get("first_class_traits").unwrap_or(d);
    let skills = &t["skill_proficiencies"];
    let options = field(skills, &["options", "choices"]);
    if d["class"] != name || list(&table["rows"]).len() != 20 {
        return Err(format!("{name}: invalid progression"));
    }
    Ok(Class {
        table,
        skills: ChoiceSlot {
            source: key.clone(),
            kind: ChoiceKind::Skill,
            at_level: 1,
            count: number(&skills["count"]),
            allowed: if options == "any_skill" {
                Allowed::Any
            } else {
                Allowed::Only(strings(options))
            },
        },
        key,
        saves: strings(field(
            t,
            &["save_proficiencies", "saving_throw_proficiencies"],
        )),
    })
}

pub fn build(selections: &[Selection], other_levels: u32) -> Result<Build, String> {
    let level = selections
        .iter()
        .map(|s| s.level)
        .try_fold(other_levels, add_levels)?;
    if !(1..=20).contains(&level) {
        return Err(format!("Character level {level} is outside 1 to 20"));
    }
    let classes = selections
        .iter()
        .map(class_build)
        .collect::<Result<Vec<_>, _>>()?;
    let proficiency_bonus =
        number(&class_rules(CLASSES[0])?.table["rows"][level as usize - 1]["proficiency_bonus"]);
    Ok(Build {
        level,
        classes,
        proficiency_bonus,
    })
}

fn class_build(s: &Selection) -> Result<ClassBuild, String> {
    let Selection {
        class,
        level,
        subclass,
        starting,
    } = *s;
    let c = class_rules(class)?;
    if !(1..=20).contains(&level) {
        return Err(format!("{class}: invalid level {level}"));
    }
    let mut b = ClassBuild {
        class: class.into(),
        key: c.key.clone(),
        level,
        saves: starting.then_some(&c.saves),
        hit_die_sides: number(&rule(&c.key)?["hit_point_die"]["sides"]),
        ..Default::default()
    };
    let sub = if let Some(key) = subclass {
        if !subclass_keys(class).contains(&key.to_owned()) {
            return Err(format!("{key} is not a {class} subclass"));
        }
        if level < 3 {
            b.problems
                .push(format!("{class} has a subclass before class level 3."))
        }
        subclass_features(key, level)?
    } else {
        vec![]
    };
    if starting {
        b.choices.push(c.skills.clone())
    }
    let rows = list(&c.table["rows"]);
    let mastery = format!("dnd2024:class_features/{class}_level_1_weapon_mastery");
    for row in &rows[..level as usize] {
        let at = number(&row["level"]);
        for grant in list(&row["grants"]) {
            let operation = &grant["operation"];
            if operation != "grant_selected_subclass_features" {
                let key = text(&grant["feature"]["key"]);
                b.features.push(GrantedFeature {
                    key: key.clone(),
                    at_level: at,
                });
                if operation == "choose_subclass" {
                    let slot = &rule(&key)?["subclass_choice"];
                    let mut keys: Vec<_> = list(&slot["srd_options"])
                        .iter()
                        .map(|v| text(&v["key"]))
                        .collect();
                    if keys.is_empty() {
                        keys = subclass_keys(class)
                    }
                    b.choices.push(ChoiceSlot {
                        source: key,
                        at_level: at,
                        count: number(&slot["count"]),
                        allowed: Allowed::Only(keys),
                        kind: ChoiceKind::Subclass,
                    });
                } else if key.ends_with("_ability_score_improvement") || key.ends_with("_epic_boon")
                {
                    let slot = &rule(&key)?["feat_choice"];
                    b.choices.push(ChoiceSlot {
                        source: key,
                        at_level: at,
                        count: number(field(slot, &["count", "count_each", "count_per_milestone"])),
                        allowed: Allowed::Any,
                        kind: ChoiceKind::Feat,
                    });
                }
            }
            if operation != "grant_feature" {
                b.features
                    .extend(sub.iter().filter(|f| f.at_level == at).cloned());
            }
        }
    }
    let row = &rows[level as usize - 1];
    if let Ok(p) = rule(&mastery) {
        let fixed = field(p, &["mastery_choices", "mastery_choice"])
            .get("count")
            .filter(|v| v.is_u64());
        b.choices.push(ChoiceSlot {
            source: mastery,
            kind: ChoiceKind::WeaponMastery,
            count: number(fixed.unwrap_or(&row["weapon_mastery"])),
            at_level: 1,
            allowed: Allowed::Any,
        });
    }
    let columns = c.table["column_semantics"]
        .as_mapping()
        .ok_or("Missing columns")?;
    for (key, col) in columns {
        let name = key.as_str().ok_or("Invalid column name")?;
        let count = number(&row[name]);
        let word = |k: &str| col[k].as_str().unwrap_or(name).to_owned();
        match name {
            "pact_slots" => {
                b.pact_slots = Some(PactSlots {
                    count,
                    spell_level: number(&row["pact_slot_level"]),
                })
            }
            _ if col["resource"] == "spell_slot" => {
                b.spell_slots[number(&col["spell_level"]) as usize - 1] = count
            }
            _ if col["kind"] == "selection_capacity" => {
                b.selection_capacities.insert(word("selection"), count);
            }
            _ if col["kind"] == "resource_capacity" => {
                b.resource_capacities.insert(word("resource"), count);
            }
            _ => (),
        }
    }
    Ok(b)
}
fn subclass_keys(class: &str) -> Vec<String> {
    SUBCLASSES
        .iter()
        .filter(|s| s.starts_with(class))
        .map(|s| format!("dnd2024:subclasses/{s}"))
        .collect()
}
pub fn subclass_features(key: &str, level: u32) -> Result<Vec<GrantedFeature>, String> {
    let p = rule(key).map_err(|_| format!("Unknown subclass {key}"))?;
    Ok(list(&p["feature_grants"])
        .iter()
        .filter_map(|v| {
            let at_level = number(field(v, &["class_level", "minimum_class_level"]));
            (at_level <= level).then(|| GrantedFeature {
                key: text(&field(v, &["feature", "definition"])["key"]),
                at_level,
            })
        })
        .collect())
}
pub fn resource_column(class: &str, feature: &str) -> Option<String> {
    let (c, p) = (class_rules(class).ok()?, rule(feature).ok()?);
    let mut names = vec![];
    columns_named(p, &mut names);
    names
        .into_iter()
        .find(|k| c.table["column_semantics"][*k]["kind"] == "resource_capacity")
        .map(str::to_owned)
}
fn columns_named<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::Mapping(map) => {
            found.extend(map.get("column").and_then(Value::as_str));
            map.values().for_each(|value| columns_named(value, found));
        }
        Value::Sequence(items) => items.iter().for_each(|value| columns_named(value, found)),
        _ => {}
    }
}

pub fn mastery_allows(feature: &str, weapon: &str) -> Result<bool, String> {
    let category = rule(weapon)
        .ok()
        .and_then(|p| p["weapon_category"].as_str())
        .ok_or_else(|| format!("{weapon} is not a catalogue weapon"))?;
    let Ok(p) = rule(feature) else {
        return Ok(true);
    };
    let eligible = &p["mastery_choices"]["eligible"];
    let (kind, range) = category.split_once('_').unwrap_or((category, ""));
    Ok(eligible["weapon_category"]
        .as_sequence()
        .is_none_or(|kinds| kinds.iter().any(|k| k == kind))
        && eligible["weapon_range"].as_str().is_none_or(|r| r == range))
}
#[derive(Debug)]
pub struct FeatContext {
    pub level: u32,
    pub scores: BTreeMap<String, i64>,
    pub features: Vec<&'static str>,
}

pub fn feat_allowed(feat: &str, context: &FeatContext) -> bool {
    let Ok(parameters) = rule(feat) else {
        return false;
    };
    let prerequisites = parameters.get("prerequisites");
    let level = prerequisites
        .and_then(|p| p.get("minimum_character_level"))
        .or_else(|| parameters.get("minimum_character_level"))
        .and_then(Value::as_u64);
    let feature = prerequisites
        .and_then(|p| p.get("feature"))
        .or_else(|| parameters.get("prerequisite_feature"))
        .and_then(Value::as_str);
    let scores = prerequisites.and_then(|p| p.get("any_ability_score_minimum"));
    let meets = |any: &Value| {
        let minimum = any.get("minimum").and_then(Value::as_i64).unwrap_or(0);
        any.get("abilities")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|ability| context.scores.get(ability).is_some_and(|s| *s >= minimum))
    };
    level.is_none_or(|minimum| u64::from(context.level) >= minimum)
        && feature.is_none_or(|feature| context.features.contains(&feature))
        && scores.is_none_or(meets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Entry;
    fn selection(class: &str, level: u32, starting: bool) -> Selection<'_> {
        Selection {
            class,
            level,
            subclass: None,
            starting,
        }
    }
    fn single(class: &str, level: u32) -> Build {
        build(&[selection(class, level, true)], 0).unwrap()
    }
    fn source_rows(entry: &Entry) -> Vec<Vec<String>> {
        let table = entry
            .body
            .split("## Rule")
            .next()
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("| "))
            .skip(2);
        table
            .map(|line| {
                line.trim_matches('|')
                    .split('|')
                    .map(|cell| cell.trim().to_owned())
                    .collect()
            })
            .collect()
    }
    #[test]
    fn every_table_matches_its_published_rows() {
        for class in CLASSES {
            let entry = builtin().unwrap()[format!("dnd2024:tables/{class}_progression").as_str()];
            let rows = source_rows(entry);
            assert_eq!(rows.len(), 20, "{class}");
            for (index, cells) in rows.iter().enumerate() {
                let row = &rule(entry.key.as_ref().unwrap()).unwrap()["rows"][index];
                assert_eq!(cells[0], (index + 1).to_string(), "{class}");
                assert_eq!(
                    cells[1],
                    format!("+{}", number(&row["proficiency_bonus"])),
                    "{class}"
                );
                assert_eq!(
                    cells[2],
                    text(&row["features_text"]),
                    "{class} level {}",
                    index + 1
                );
                let listed = if cells[2] == "—" {
                    0
                } else {
                    cells[2].split(',').count()
                };
                assert_eq!(
                    list(&row["grants"]).len(),
                    listed,
                    "{class} level {}",
                    index + 1
                );
            }
        }
    }
    #[test]
    fn slot_columns_match_the_published_table() {
        for (class, columns) in [
            ("bard", 9),
            ("cleric", 9),
            ("druid", 9),
            ("paladin", 5),
            ("ranger", 5),
            ("sorcerer", 9),
            ("wizard", 9),
        ] {
            let entry = builtin().unwrap()[format!("dnd2024:tables/{class}_progression").as_str()];
            for (index, cells) in source_rows(entry).iter().enumerate() {
                let built = single(class, index as u32 + 1).classes.remove(0);
                let mut published = [0; 9];
                for (slot, cell) in published.iter_mut().zip(&cells[cells.len() - columns..]) {
                    *slot = cell.parse().unwrap_or(0);
                }
                assert_eq!(built.spell_slots, published, "{class} level {}", index + 1);
            }
        }
    }
    #[test]
    fn multiclass_uses_total_level() {
        let built = build(
            &[
                selection("ranger", 4, true),
                selection("sorcerer", 3, false),
            ],
            0,
        )
        .unwrap();
        assert_eq!(built.level, 7);
        assert_eq!(built.proficiency_bonus, 3);
        assert_eq!(built.classes[0].selection_capacities["prepared_spells"], 5);
        assert_eq!(built.classes[1].selection_capacities["prepared_spells"], 6);
        assert!(built.classes[0].saves.is_some());
        assert!(built.classes[1].saves.is_none());
        let skill = |class: &ClassBuild| class.choices.iter().any(|c| c.kind == ChoiceKind::Skill);
        assert!(skill(&built.classes[0]));
        assert!(!skill(&built.classes[1]));
    }
    #[test]
    fn pact_magic_stays_separate_and_outside_levels_count() {
        let built = build(
            &[selection("warlock", 3, true), selection("wizard", 3, false)],
            0,
        )
        .unwrap();
        assert!(built.classes[0].pact_slots.is_some());
        let unknown = build(&[selection("wizard", 3, true)], 2).unwrap();
        assert_eq!(unknown.level, 5);
        assert_eq!(unknown.proficiency_bonus, 3);
        assert_eq!(
            build(&[selection("wizard", 3, true)], u32::MAX).unwrap_err(),
            "Character level exceeds 20"
        );
    }
    #[test]
    fn feat_prerequisites_are_enforced() {
        let at = |level| FeatContext {
            level,
            scores: BTreeMap::from([("strength".to_owned(), 12), ("dexterity".to_owned(), 13)]),
            features: vec!["spellcasting"],
        };
        let improvement = "dnd2024:feats/general_feats_ability_score_improvement";
        assert!(!feat_allowed(improvement, &at(3)));
        assert!(feat_allowed(improvement, &at(4)));
        let grappler = "dnd2024:feats/general_feats_grappler";
        assert!(feat_allowed(grappler, &at(4)));
        let mut weak = at(4);
        weak.scores.remove("dexterity");
        assert!(!feat_allowed(grappler, &weak));
        let archery = "dnd2024:feats/fighting_style_feats_archery";
        assert!(!feat_allowed(archery, &at(4)));
        let recall = "dnd2024:feats/epic_boon_feats_boon_of_spell_recall";
        assert!(!feat_allowed(recall, &at(18)));
        assert!(feat_allowed(recall, &at(19)));
    }
    #[test]
    fn barbarian_mastery_accepts_melee_weapons_only() {
        let feature = "dnd2024:class_features/barbarian_level_1_weapon_mastery";
        assert!(mastery_allows(feature, "dnd2024:equipment/greataxe").unwrap());
        assert!(!mastery_allows(feature, "dnd2024:equipment/longbow").unwrap());
        let rogue = "dnd2024:class_features/rogue_level_1_weapon_mastery";
        assert!(mastery_allows(rogue, "dnd2024:equipment/longbow").unwrap());
    }
    #[test]
    fn rage_takes_its_uses_from_the_rages_column() {
        assert_eq!(
            resource_column("barbarian", "dnd2024:class_features/barbarian_level_1_rage")
                .as_deref(),
            Some("rages")
        );
    }
    #[test]
    fn subclasses_grant_only_the_features_earned_by_level() {
        for class in CLASSES {
            for key in subclass_keys(class) {
                for level in [3, 6, 20] {
                    let extra = subclass_features(&key, level).unwrap();
                    assert!(!extra.is_empty());
                    let sel = Selection {
                        subclass: Some(&key),
                        ..selection(class, level, true)
                    };
                    let got = build(&[sel], 0).unwrap().classes.remove(0);
                    let plain = single(class, level).classes.remove(0);
                    assert_eq!(got.features.len(), plain.features.len() + extra.len());
                    for f in extra {
                        assert!(got.features.contains(&f));
                    }
                }
            }
        }
    }
}
