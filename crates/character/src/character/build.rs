use super::rules::builtin;
use crate::content::{
    Entry,
    adapters::{CLASSES, SUBCLASSES},
};
use serde_yaml_ng::Value;
use std::{collections::BTreeMap, sync::OnceLock};
fn rule_parameters(entry: &Entry) -> Option<&Value> {
    entry
        .fields
        .get("splat_rule")
        .and_then(|rule| rule.get("parameters"))
}

fn required_parameters(entry: &Entry) -> Result<&Value, String> {
    rule_parameters(entry).ok_or_else(|| format!("{}: no rule parameters", entry.name))
}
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
    pub default: Option<String>,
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
    pub arcanum_spell_level: Option<u32>,
    pub maximum_uses: Option<u32>,
}

#[derive(Debug)]
pub struct ClassTraits {
    pub primary_abilities: Vec<String>,
    pub saves: Vec<String>,
    pub weapon_proficiencies: Value,
    pub armor_training: Value,
    pub tool_proficiencies: Option<Value>,
    pub starting_equipment_count: u32,
    pub starting_equipment_options: BTreeMap<String, Value>,
}
#[derive(Clone, Copy, Debug)]
pub struct Selection<'a> {
    pub class: &'a str,
    pub level: u32,
    pub previous_level: u32,
    pub subclass: Option<&'a str>,
    pub starting: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ClassBuild {
    pub class: String,
    pub key: String,
    pub level: u32,
    pub features_text: String,
    pub hit_die_sides: u32,
    pub features: Vec<GrantedFeature>,
    pub traits: Option<&'static ClassTraits>,
    pub choices: Vec<ChoiceSlot>,
    pub selection_capacities: BTreeMap<String, Capacity>,
    pub resource_capacities: BTreeMap<String, Capacity>,
    pub values: BTreeMap<String, ColumnValue>,
    pub spell_slots: [u32; 9],
    pub pact_slots: Option<PactSlots>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub count: u32,
    pub eligibility: Option<String>,
    pub recovery: Option<String>,
    pub refills_on_level_change: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnValue {
    pub text: String,
    pub unit: Option<String>,
    pub applies_to: Option<String>,
    pub requires: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PactSlots {
    pub count: u32,
    pub spell_level: u32,
    pub recovery: Option<String>,
    pub refills_on_level_change: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct Build {
    pub level: u32,
    pub proficiency_bonus: u32,
    pub classes: Vec<ClassBuild>,
    pub spell_slots: Option<[u32; 9]>,
}

pub(super) fn add_levels(total: u32, levels: u32) -> Result<u32, &'static str> {
    total
        .checked_add(levels)
        .ok_or("Character level exceeds 20")
}

fn rule(key: &str) -> Result<&'static Value, String> {
    required_parameters(
        builtin()?
            .get(key)
            .ok_or_else(|| format!("Missing catalogue rule {key}"))?,
    )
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
    traits: ClassTraits,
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
    let gear = &d["starting_equipment"];
    let equipment = match &gear["options"] {
        Value::Sequence(rows) => rows.iter().map(|v| (text(&v["id"]), v.clone())).collect(),
        v => serde_yaml_ng::from_value(v.clone()).map_err(|e| e.to_string())?,
    };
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
            default: None,
            allowed: if options == "any_skill" {
                Allowed::Any
            } else {
                Allowed::Only(strings(options))
            },
        },
        key,
        traits: ClassTraits {
            primary_abilities: strings(&d["primary_abilities"]),
            saves: strings(field(
                t,
                &["save_proficiencies", "saving_throw_proficiencies"],
            )),
            weapon_proficiencies: t["weapon_proficiencies"].clone(),
            armor_training: t["armor_training"].clone(),
            tool_proficiencies: t
                .get("tool_proficiencies")
                .or_else(|| t.get("tool_proficiency_choice"))
                .cloned(),
            starting_equipment_count: number(field(gear, &["choose", "count"])),
            starting_equipment_options: equipment,
        },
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
    let spell_slots = (other_levels == 0)
        .then(|| combined_slots(&classes))
        .transpose()?;
    Ok(Build {
        level,
        classes,
        proficiency_bonus,
        spell_slots,
    })
}

fn class_build(s: &Selection) -> Result<ClassBuild, String> {
    let Selection {
        class,
        level,
        previous_level,
        subclass,
        starting,
    } = *s;
    let c = class_rules(class)?;
    if !(1..=20).contains(&level) || previous_level > level {
        return Err(format!(
            "{class}: invalid level change {previous_level} to {level}"
        ));
    }
    let mut b = ClassBuild {
        class: class.into(),
        key: c.key.clone(),
        level,
        traits: starting.then_some(&c.traits),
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
    if starting && previous_level == 0 {
        b.choices.push(c.skills.clone())
    }
    let rows = list(&c.table["rows"]);
    let mastery = format!("dnd2024:class_features/{class}_level_1_weapon_mastery");
    let mut masteries = vec![];
    for row in &rows[previous_level as usize..level as usize] {
        let at = number(&row["level"]);
        for grant in list(&row["grants"]) {
            let operation = &grant["operation"];
            if operation != "grant_selected_subclass_features" {
                let key = text(&grant["feature"]["key"]);
                let optional = |k: &str| grant.get(k).map(number);
                b.features.push(GrantedFeature {
                    key: key.clone(),
                    at_level: at,
                    arcanum_spell_level: optional("arcanum_spell_level"),
                    maximum_uses: optional("maximum_uses"),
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
                        default: None,
                        kind: ChoiceKind::Subclass,
                    });
                } else if key.ends_with("_ability_score_improvement") || key.ends_with("_epic_boon")
                {
                    let slot = &rule(&key)?["feat_choice"];
                    b.choices.push(ChoiceSlot {
                        source: key,
                        at_level: at,
                        count: number(field(slot, &["count", "count_each", "count_per_milestone"])),
                        default: slot.get("default").map(|d| text(&d["key"])),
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
        if let Ok(p) = rule(&mastery) {
            let fixed = field(p, &["mastery_choices", "mastery_choice"])
                .get("count")
                .filter(|v| v.is_u64());
            let count = |at: u32| {
                if at == 0 {
                    0
                } else {
                    number(fixed.unwrap_or(&rows[at as usize - 1]["weapon_mastery"]))
                }
            };
            let added = count(at).saturating_sub(count(at - 1));
            if added > 0 {
                masteries.push(ChoiceSlot {
                    source: mastery.clone(),
                    kind: ChoiceKind::WeaponMastery,
                    count: added,
                    at_level: at,
                    allowed: Allowed::Any,
                    default: None,
                })
            }
        }
    }
    b.choices.extend(masteries);
    let row = &rows[level as usize - 1];
    b.features_text = text(&row["features_text"]);
    let columns = c.table["column_semantics"]
        .as_mapping()
        .ok_or("Missing columns")?;
    for (key, col) in columns {
        let name = key.as_str().ok_or("Invalid column name")?;
        let v = &row[name];
        let count = number(v);
        let word = |k: &str| col[k].as_str().map(str::to_owned);
        let recovery = word("recovery");
        let refills_on_level_change = col["level_change_refills"].as_bool();
        match name {
            "proficiency_bonus" | "pact_slot_level" => (),
            "pact_slots" => {
                b.pact_slots = Some(PactSlots {
                    count,
                    spell_level: number(&row["pact_slot_level"]),
                    recovery,
                    refills_on_level_change,
                })
            }
            _ if col["resource"] == "spell_slot" => {
                b.spell_slots[number(&col["spell_level"]) as usize - 1] = count
            }
            _ if col["kind"] == "selection_capacity" || col["kind"] == "resource_capacity" => {
                let (target, k) = if col["kind"] == "selection_capacity" {
                    (&mut b.selection_capacities, "selection")
                } else {
                    (&mut b.resource_capacities, "resource")
                };
                target.insert(
                    word(k).unwrap_or_else(|| name.into()),
                    Capacity {
                        count,
                        eligibility: word("eligibility"),
                        recovery,
                        refills_on_level_change,
                    },
                );
            }
            _ => {
                b.values.insert(
                    name.into(),
                    ColumnValue {
                        text: scalar(v),
                        unit: word("unit"),
                        applies_to: word("applies_to"),
                        requires: word("requires"),
                    },
                );
            }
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
    if !subclass_keys(&text(&p["class"])).iter().any(|k| k == key) {
        return Err(format!("Unknown subclass {key}"));
    }
    Ok(list(&p["feature_grants"])
        .iter()
        .filter_map(|v| {
            let at_level = number(field(v, &["class_level", "minimum_class_level"]));
            (at_level <= level).then(|| GrantedFeature {
                key: text(&field(v, &["feature", "definition"])["key"]),
                at_level,
                arcanum_spell_level: None,
                maximum_uses: None,
            })
        })
        .collect())
}
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => format!("{other:?}"),
    }
}

fn combined_slots(classes: &[ClassBuild]) -> Result<[u32; 9], String> {
    let casters: Vec<_> = classes.iter().filter(|c| c.spell_slots != [0; 9]).collect();
    if casters.len() < 2 {
        return Ok(casters.first().map_or([0; 9], |c| c.spell_slots));
    }
    let p = rule("dnd2024:rules/multiclassing_spellcasting")?;
    let weights = &p["effective_caster_level"];
    let level: u32 = casters
        .into_iter()
        .map(|c| {
            if list(&weights["half_level_classes"])
                .iter()
                .any(|v| v == &c.class)
            {
                c.level.div_ceil(2)
            } else {
                c.level
            }
        })
        .sum();
    let slots = &p["slots_by_effective_level"][level as usize - 1]["slots"];
    Ok(std::array::from_fn(|i| number(&slots[(i + 1).to_string()])))
}
pub fn resource_column(class: &str, feature: &str) -> Result<Option<String>, String> {
    let (Ok(c), Ok(p)) = (class_rules(class), rule(feature)) else {
        return Ok(None);
    };
    let mut names = vec![];
    columns_named(p, &mut names);
    Ok(names
        .into_iter()
        .find(|k| c.table["column_semantics"][*k]["kind"] == "resource_capacity")
        .map(str::to_owned))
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

pub fn feat_allowed(feat: &str, context: &FeatContext) -> Result<(), String> {
    let entry = builtin()?
        .get(feat)
        .ok_or_else(|| format!("Unknown feat {feat}"))?;
    let parameters = required_parameters(entry)?;
    let prerequisites = parameters.get("prerequisites");
    let minimum_level = prerequisites
        .and_then(|p| p.get("minimum_character_level"))
        .or_else(|| parameters.get("minimum_character_level"))
        .and_then(Value::as_u64);
    if let Some(minimum) = minimum_level
        && u64::from(context.level) < minimum
    {
        return Err(format!("{} needs character level {minimum}.", entry.name));
    }
    let feature = prerequisites
        .and_then(|p| p.get("feature"))
        .or_else(|| parameters.get("prerequisite_feature"))
        .and_then(Value::as_str);
    if let Some(feature) = feature
        && !context.features.contains(&feature)
    {
        return Err(format!("{} needs {feature}.", entry.name));
    }
    if let Some(any) = prerequisites.and_then(|p| p.get("any_ability_score_minimum")) {
        let minimum = any.get("minimum").and_then(Value::as_i64).unwrap_or(0);
        let meets = any
            .get("abilities")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|ability| context.scores.get(ability).is_some_and(|s| *s >= minimum));
        if !meets {
            return Err(format!(
                "{} needs an ability score of {minimum}.",
                entry.name
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::adapters::implemented;
    use serde::Deserialize;

    fn selection(class: &str, level: u32, starting: bool) -> Selection<'_> {
        Selection {
            class,
            level,
            previous_level: 0,
            subclass: None,
            starting,
        }
    }

    fn single(class: &str, level: u32) -> Build {
        build(&[selection(class, level, true)], 0).unwrap()
    }

    /// The published table: `| Level | Proficiency Bonus | Class Features | ...`.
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
    fn known_values_at_a_level() {
        let barbarian = single("barbarian", 1).classes.remove(0);
        assert_eq!(barbarian.resource_capacities["rages"].count, 2);
        assert_eq!(barbarian.selection_capacities["weapon_mastery"].count, 2);
        assert_eq!(barbarian.spell_slots, [0; 9]);
        assert_eq!(barbarian.hit_die_sides, 12);
        assert_eq!(barbarian.traits.unwrap().starting_equipment_count, 1);
        assert_eq!(
            barbarian.traits.unwrap().starting_equipment_options.len(),
            2
        );
        let wizard = single("wizard", 5);
        assert_eq!(wizard.proficiency_bonus, 3);
        assert_eq!(wizard.spell_slots.unwrap(), [4, 3, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            wizard.classes[0].selection_capacities["prepared_spells"].count,
            9
        );
        assert_eq!(wizard.classes[0].selection_capacities["cantrips"].count, 4);
        let warlock = single("warlock", 11).classes.remove(0);
        assert_eq!(
            warlock.pact_slots,
            Some(PactSlots {
                count: 3,
                spell_level: 5,
                recovery: Some("owning_feature_contract".into()),
                refills_on_level_change: Some(false),
            })
        );
        assert_eq!(warlock.spell_slots, [0; 9]);
    }

    #[test]
    fn multiclass_uses_total_level_and_the_shared_slot_table() {
        // The SRD's worked example: a level 4 Ranger / level 3 Sorcerer counts as level 5.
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
        assert_eq!(built.spell_slots.unwrap(), [4, 3, 2, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            built.classes[0].selection_capacities["prepared_spells"].count,
            5
        );
        assert_eq!(
            built.classes[1].selection_capacities["prepared_spells"].count,
            6
        );
        assert!(built.classes[0].traits.is_some());
        assert!(built.classes[1].traits.is_none());
        // Only the starting class offers its first-level skill choice.
        let skill = |class: &ClassBuild| class.choices.iter().any(|c| c.kind == ChoiceKind::Skill);
        assert!(skill(&built.classes[0]));
        assert!(!skill(&built.classes[1]));
    }

    #[test]
    fn pact_magic_stays_separate_and_outside_levels_hide_combined_slots() {
        let built = build(
            &[selection("warlock", 3, true), selection("wizard", 3, false)],
            0,
        )
        .unwrap();
        assert_eq!(built.spell_slots.unwrap(), [4, 2, 0, 0, 0, 0, 0, 0, 0]);
        assert!(built.classes[0].pact_slots.is_some());
        let unknown = build(&[selection("wizard", 3, true)], 2).unwrap();
        assert_eq!(unknown.level, 5);
        assert_eq!(unknown.proficiency_bonus, 3);
        assert_eq!(unknown.spell_slots, None);
        assert_eq!(
            build(&[selection("wizard", 3, true)], u32::MAX).unwrap_err(),
            "Character level exceeds 20"
        );
    }

    #[test]
    fn a_level_change_grants_only_the_levels_crossed() {
        let gained = build(
            &[Selection {
                previous_level: 3,
                ..selection("barbarian", 5, true)
            }],
            0,
        )
        .unwrap()
        .classes
        .remove(0);
        let levels: Vec<u32> = gained.features.iter().map(|f| f.at_level).collect();
        assert!(
            levels.iter().all(|level| (4..=5).contains(level)),
            "{levels:?}"
        );
        assert!(
            gained
                .features
                .iter()
                .any(|f| f.key.ends_with("extra_attack"))
        );
        assert!(!gained.choices.iter().any(|c| c.kind == ChoiceKind::Skill));
        assert!(
            gained
                .choices
                .iter()
                .any(|c| c.kind == ChoiceKind::Feat && c.at_level == 4)
        );
    }

    #[test]
    fn subclass_rules_apply() {
        let berserker = "dnd2024:subclasses/barbarian_path_of_the_berserker";
        let selected = |level| Selection {
            subclass: Some(berserker),
            ..selection("barbarian", level, true)
        };
        let early = build(&[selected(2)], 0).unwrap();
        assert_eq!(early.classes[0].problems.len(), 1);
        let features = |level| {
            build(&[selected(level)], 0)
                .unwrap()
                .classes
                .remove(0)
                .features
        };
        assert!(
            features(3)
                .iter()
                .any(|f| f.key.ends_with("level_3_frenzy"))
        );
        assert!(
            !features(5)
                .iter()
                .any(|f| f.key.ends_with("level_6_mindless_rage"))
        );
        assert!(
            features(6)
                .iter()
                .any(|f| f.key.ends_with("level_6_mindless_rage"))
        );
        let wrong = Selection {
            subclass: Some(berserker),
            ..selection("wizard", 3, true)
        };
        assert!(build(&[wrong], 0).is_err());
    }

    #[test]
    fn feat_prerequisites_are_enforced() {
        let at = |level| FeatContext {
            level,
            scores: BTreeMap::from([("strength".to_owned(), 12), ("dexterity".to_owned(), 13)]),
            features: vec!["spellcasting"],
        };
        let improvement = "dnd2024:feats/general_feats_ability_score_improvement";
        assert!(feat_allowed(improvement, &at(3)).is_err());
        assert!(feat_allowed(improvement, &at(4)).is_ok());
        let grappler = "dnd2024:feats/general_feats_grappler";
        assert!(feat_allowed(grappler, &at(4)).is_ok());
        let mut weak = at(4);
        weak.scores.remove("dexterity");
        assert!(feat_allowed(grappler, &weak).is_err());
        let archery = "dnd2024:feats/fighting_style_feats_archery";
        assert!(feat_allowed(archery, &at(4)).is_err());
        let recall = "dnd2024:feats/epic_boon_feats_boon_of_spell_recall";
        assert!(feat_allowed(recall, &at(18)).is_err());
        assert!(feat_allowed(recall, &at(19)).is_ok());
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
                .unwrap()
                .as_deref(),
            Some("rages")
        );
    }

    #[test]
    fn column_rules_reach_the_result() {
        let barbarian = single("barbarian", 1).classes.remove(0);
        assert_eq!(
            barbarian.values["rage_damage"].requires.as_deref(),
            Some("rage_feature_eligibility")
        );
        assert!(!barbarian.values.contains_key("proficiency_bonus"));
        let monk = single("monk", 2).classes.remove(0);
        assert_eq!(
            monk.values["unarmored_movement"].unit.as_deref(),
            Some("ft")
        );
        let warlock = single("warlock", 1).classes.remove(0);
        assert_eq!(
            warlock.selection_capacities["cantrips"]
                .eligibility
                .as_deref(),
            Some("owning_feature_contract")
        );
    }

    #[test]
    fn a_later_level_can_add_a_weapon_mastery_choice() {
        let change = |previous_level, level| {
            let selection = Selection {
                class: "barbarian",
                level,
                previous_level,
                subclass: None,
                starting: true,
            };
            build(&[selection], 0).unwrap().classes.remove(0).choices
        };
        let mastery = |choices: &[ChoiceSlot]| {
            choices
                .iter()
                .find(|c| c.kind == ChoiceKind::WeaponMastery)
                .map(|c| (c.count, c.at_level))
        };
        assert_eq!(mastery(&change(0, 3)), Some((2, 1)));
        assert_eq!(mastery(&change(3, 4)), Some((1, 4)));
        assert_eq!(mastery(&change(4, 9)), None);
        // Each level that adds a weapon keeps its own level.
        let levels: Vec<(u32, u32)> = change(3, 10)
            .iter()
            .filter(|c| c.kind == ChoiceKind::WeaponMastery)
            .map(|c| (c.count, c.at_level))
            .collect();
        assert_eq!(levels, vec![(1, 4), (1, 10)]);
    }

    #[test]
    fn a_subclass_chosen_late_grants_what_its_level_allows() {
        let berserker = "dnd2024:subclasses/barbarian_path_of_the_berserker";
        let features = subclass_features(berserker, 6).unwrap();
        assert_eq!(features.len(), 2, "{features:?}");
        assert!(features.iter().any(|f| f.key.ends_with("level_3_frenzy")));
        assert!(
            features
                .iter()
                .any(|f| f.key.ends_with("level_6_mindless_rage"))
        );
        assert!(subclass_features("dnd2024:subclasses/unknown", 6).is_err());
    }

    /// Both paths to a subclass's features agree: choosing late, and reaching the level.
    #[test]
    fn every_subclass_grants_the_same_features_by_both_paths() {
        for class in CLASSES {
            let keys = subclass_keys(class);
            let key = &keys[0];
            for level in [3, 6, 20] {
                let late: Vec<String> = subclass_features(key, level)
                    .unwrap()
                    .into_iter()
                    .map(|feature| feature.key)
                    .collect();
                assert!(!late.is_empty(), "{key}");
                let selection = Selection {
                    class,
                    level,
                    previous_level: 0,
                    subclass: Some(key),
                    starting: true,
                };
                let built = build(&[selection], 0).unwrap().classes.remove(0);
                let granted: Vec<&str> = built.features.iter().map(|f| f.key.as_str()).collect();
                for feature in &late {
                    assert!(granted.contains(&feature.as_str()), "{key}: {feature}");
                }
                let plain = Selection {
                    subclass: None,
                    ..selection
                };
                let without = build(&[plain], 0).unwrap().classes.remove(0).features;
                assert_eq!(granted.len(), without.len() + late.len(), "{key} {level}");
            }
        }
    }

    /// A listed contract may ask only for inputs and outputs this module handles. If a contract
    /// needs more, such as inventory changes, it cannot be on the implemented list.
    #[test]
    fn implemented_contracts_ask_only_for_what_this_module_handles() {
        #[derive(Deserialize)]
        struct Registry {
            contracts: Vec<Contract>,
        }
        #[derive(Deserialize)]
        struct Contract {
            id: String,
            inputs: BTreeMap<String, serde_json::Value>,
            outputs: Vec<String>,
            events: Vec<String>,
        }
        let registry: Registry = serde_json::from_str(include_str!(
            "../../../../builtin/dnd2024-definitions/contracts.json"
        ))
        .unwrap();
        let mut seen = 0;
        for contract in registry.contracts {
            if !implemented().contains(&contract.id) {
                continue;
            }
            seen += 1;
            let (inputs, outputs, events): (&[&str], &[&str], &[&str]) =
                if contract.id.starts_with("dnd2024:class_progression_") {
                    (
                        // `choices` is optional. Eligibility belongs to each owning feature.
                        &[
                            "actor",
                            "class_level",
                            "previous_class_level",
                            "selected_subclass",
                            "choices",
                        ],
                        &[
                            "feature_grants",
                            "selection_capacities",
                            "resource_capacities",
                            "class_values",
                        ],
                        &["character.class_level_changed"],
                    )
                } else if contract.id.starts_with("dnd2024:subclasses_") {
                    (
                        &["actor", "selection"],
                        &["feature_grants", "feature_state"],
                        &[
                            "subclass.selected",
                            "character.level_gained",
                            "character.subclass_selected",
                            "character.class_level_gained",
                        ],
                    )
                } else {
                    assert!(contract.id.ends_with("_subclass"), "{}", contract.id);
                    (
                        &["actor", "selection", "selections"],
                        &["feature_state", "choices", "subclass", "feature_grants"],
                        &[
                            "subclass.selected",
                            "character.level_gained",
                            "character.feature_gained",
                        ],
                    )
                };
            for input in contract.inputs.keys() {
                assert!(inputs.contains(&input.as_str()), "{}: {input}", contract.id);
            }
            for output in &contract.outputs {
                assert!(
                    outputs.contains(&output.as_str()),
                    "{}: {output}",
                    contract.id
                );
            }
            for event in &contract.events {
                assert!(events.contains(&event.as_str()), "{}: {event}", contract.id);
            }
        }
        assert_eq!(seen, implemented().len());
    }
}
