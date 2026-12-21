//! Typed executable subset of the note model. Unknown fields are errors, never no-ops.
use super::dice::Dice;
use crate::content::Entry;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
pub use splat_content::combat::{Creature, Health, Pool, Stat};
use std::collections::BTreeMap;

pub type Map<T> = BTreeMap<String, T>;
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trait {
    pub rule: String,
    pub parameters: Value,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    #[serde(rename = "type")]
    pub kind: String,
    pub minimum: Option<i64>,
    pub maximum: Option<i64>,
    #[serde(default)]
    pub required: bool,
    pub default: Option<Value>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spell {
    pub level: i64,
    pub school: String,
    pub components: Vec<String>,
    pub concentration: bool,
    pub duration: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub category: String,
    pub mass: Quantity,
    pub stackable: bool,
    pub equipment: Equipment,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quantity {
    pub value: f64,
    pub unit: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equipment {
    pub allowed: Vec<String>,
    pub attunement: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub activation: Activation,
    #[serde(default)]
    pub requirements: Vec<Requirement>,
    pub targets: Map<Target>,
    #[serde(default)]
    pub costs: Vec<Cost>,
    #[serde(default)]
    pub rolls: Map<RollDef>,
    pub steps: Vec<Step>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    pub economy: String,
    pub category: String,
    pub timing: String,
    pub cost_at: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub predicate: String,
    subject: Option<String>,
    pub minimum: Option<i64>,
    spell: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub kind: String,
    pub count: Count,
    #[serde(default)]
    pub allow_self: bool,
    pub range: Range,
    pub visibility: Option<String>,
    pub assumption: Option<String>,
    pub area: Option<Area>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub shape: String,
    pub radius_feet: i64,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Count {
    pub min: usize,
    pub max: usize,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Range {
    pub feet: Option<i64>,
    #[serde(default)]
    pub touch: bool,
    pub long: Option<i64>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cost {
    pub from: String,
    pub resource: Option<Value>,
    amount: Option<i64>,
    quantity: Option<i64>,
    at: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollDef {
    pub expression: Option<String>,
    pub dice: Option<DynamicDice>,
    pub modifier: Option<Value>,
    pub scope: Scope,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicDice {
    pub count: Value,
    pub sides: u32,
    pub add: Value,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Use,
    Target,
    Attack,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "operation", deny_unknown_fields)]
pub enum Step {
    #[serde(rename = "splat:repeat")]
    Repeat {
        key: String,
        count: Value,
        steps: Vec<Step>,
    },
    #[serde(rename = "dnd2024:attack")]
    Attack {
        key: String,
        target: String,
        kind: String,
        roll: String,
        on_hit: Hit,
    },
    #[serde(rename = "dnd2024:save_damage")]
    SaveDamage {
        key: String,
        target: String,
        ability: String,
        dc: Value,
        success: Success,
        damage: Vec<Damage>,
    },
    #[serde(rename = "dnd2024:heal")]
    Heal {
        key: String,
        target: String,
        amount: Value,
    },
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hit {
    pub damage: Vec<Damage>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Damage {
    #[serde(rename = "type")]
    pub kind: String,
    pub amount: Value,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Success {
    pub damage_scale: Scale,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scale {
    pub numerator: i64,
    pub denominator: i64,
}

#[derive(Clone, Debug)]
pub struct Definition {
    pub entry: Entry,
    pub stats: Map<Stat>,
    pub creature: Option<Creature>,
    pub health: Option<Health>,
    pub traits: Map<Trait>,
    pub affinities: Affinities,
    pub pools: Map<Pool>,
    pub spell: Option<Spell>,
    pub item: Option<Item>,
    pub parameters: Map<Parameter>,
    pub actions: Map<Action>,
}

fn read<T: serde::de::DeserializeOwned>(entry: &Entry, name: &str) -> Result<Option<T>, String> {
    entry
        .fields
        .get(name)
        .map(|v| {
            let data;
            let source = match (name, v) {
                ("splat_creature", Value::Mapping(fields)) => {
                    data = Value::Mapping(crate::content::stat_blocks::creature_mechanics(fields));
                    &data
                }
                ("splat_actions", Value::Mapping(actions)) => {
                    let mut actions = actions.clone();
                    for action in actions.values_mut() {
                        omit_null_operands(action);
                    }
                    data = Value::Mapping(actions);
                    &data
                }
                _ => v,
            };
            T::deserialize(source).map_err(|e| format!("{} {name}: {e}", entry.name))
        })
        .transpose()
}

// A known operand written as null has always meant absent.
fn omit_null_operands(action: &mut Value) {
    if let Some(Value::Sequence(steps)) = action.get_mut("steps") {
        for step in steps {
            if let Some(fields) = step.as_mapping_mut() {
                fields.retain(|k, v| {
                    !v.is_null()
                        || !matches!(
                            k.as_str(),
                            Some(
                                "target"
                                    | "kind"
                                    | "roll"
                                    | "on_hit"
                                    | "ability"
                                    | "dc"
                                    | "damage"
                                    | "success"
                                    | "amount"
                                    | "count"
                                    | "steps"
                            )
                        )
                });
            }
            omit_null_operands(step);
        }
    }
}

pub fn compile(entry: &Entry) -> Result<Definition, String> {
    if let Some(meta) = crate::content::definitions::conversion(entry)? {
        return Err(format!(
            "Definition is not executable: conversion gaps {:?}; engine gaps {:?}",
            meta.conversion_gaps, meta.engine_gaps
        ));
    }
    if let Some(rule) = read::<serde_yaml_ng::Mapping>(entry, "splat_rule")?
        && let Some(implementation) = rule.get("implementation")
    {
        return Err(format!(
            "Definition is not executable: unavailable rule adapter {implementation:?}"
        ));
    }
    let allowed = [
        "splat_schema",
        "splat_id",
        "splat_key",
        "splat_kind",
        "splat_name",
        "splat_sources",
        "splat_origin",
        "splat_requires_mechanics",
        "splat_creature",
        "splat_stats",
        "splat_health",
        "splat_traits",
        "splat_resources",
        "splat_spell",
        "splat_item",
        "splat_parameters",
        "splat_actions",
    ];
    for key in entry.fields.keys().filter_map(Value::as_str) {
        if key.starts_with("splat_") && !allowed.contains(&key) {
            return Err(format!(
                "{}: unsupported executable field {key}",
                entry.name
            ));
        }
    }
    if !["creature", "spell", "item"].contains(&entry.kind.as_str()) {
        return Err(format!("{} is not an executable definition", entry.name));
    }
    let mut d = Definition {
        entry: entry.clone(),
        stats: read(entry, "splat_stats")?.unwrap_or_default(),
        creature: read(entry, "splat_creature")?,
        health: read(entry, "splat_health")?,
        traits: read(entry, "splat_traits")?.unwrap_or_default(),
        affinities: Affinities::default(),
        pools: read(entry, "splat_resources")?.unwrap_or_default(),
        spell: read(entry, "splat_spell")?,
        item: read(entry, "splat_item")?,
        parameters: read(entry, "splat_parameters")?.unwrap_or_default(),
        actions: read(entry, "splat_actions")?.unwrap_or_default(),
    };
    if !entry.inventory.is_empty() {
        return Err("Authored inventories are not instantiated by this proof executor".into());
    }
    if entry.kind == "creature" {
        if d.creature.is_none()
            || d.health
                .as_ref()
                .is_none_or(|h| h.zero_hp != "dnd2024:monster")
        {
            return Err("Proof creatures require explicit monster zero-HP policy".into());
        }
        for name in ["armor_class", "max_hp", "initiative"]
            .into_iter()
            .chain(splat_content::combat::ABILITIES)
        {
            if !d.stats.contains_key(name) {
                return Err(format!("Missing stat {name}"));
            }
        }
        if d.stats["max_hp"].value <= 0 {
            return Err("max_hp must be positive".into());
        }
    } else if d.creature.is_some() {
        return Err("Only a creature can have a creature block".into());
    }
    if let Some(spell) = &d.spell
        && (!(0..=9).contains(&spell.level)
            || spell.concentration
            || spell.duration != "instantaneous"
            || spell
                .components
                .iter()
                .any(|c| !["verbal", "somatic"].contains(&c.as_str())))
    {
        return Err("Unsupported spell level, duration, Concentration or components".into());
    }
    if let Some(item) = &d.item
        && (item.category != "consumable" || item.equipment.attunement != "none")
    {
        return Err("Only unattuned consumables are executable in this proof".into());
    }
    for p in d.parameters.values() {
        if p.minimum.zip(p.maximum).is_some_and(|(min, max)| min > max) {
            return Err("Invalid parameter bounds".into());
        }
        if !["integer", "actor_resource"].contains(&p.kind.as_str()) {
            return Err("Unsupported parameter type".into());
        }
    }
    for pool in d.pools.values() {
        if pool.max < 0 || pool.initial.is_some_and(|v| v < 0 || v > pool.max) {
            return Err("Invalid pool bounds".into());
        }
    }
    for t in d.traits.values() {
        if t.rule == "dnd2024:condition_immunities" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Immunities {
                conditions: Vec<String>,
            }
            let data: Immunities =
                serde_yaml_ng::from_value(t.parameters.clone()).map_err(|e| e.to_string())?;
            if data.conditions.iter().any(|s| {
                ![
                    "blinded",
                    "charmed",
                    "deafened",
                    "exhaustion",
                    "frightened",
                    "grappled",
                    "incapacitated",
                    "invisible",
                    "paralyzed",
                    "petrified",
                    "poisoned",
                    "prone",
                    "restrained",
                    "stunned",
                    "unconscious",
                ]
                .contains(&s.as_str())
            }) {
                return Err("Unknown condition immunity".into());
            }
            continue;
        }
        if t.rule != "dnd2024:damage_affinities" {
            return Err(format!("Unsupported trait {}", t.rule));
        }
        let affinities: Affinities =
            serde_yaml_ng::from_value(t.parameters.clone()).map_err(|e| e.to_string())?;
        for damage in affinities
            .immunities
            .iter()
            .chain(&affinities.resistances)
            .chain(&affinities.vulnerabilities)
        {
            damage_type(damage)?;
        }
        d.affinities.immunities.extend(affinities.immunities);
        d.affinities.resistances.extend(affinities.resistances);
        d.affinities
            .vulnerabilities
            .extend(affinities.vulnerabilities);
    }
    if let Some(required) = read::<Vec<String>>(entry, "splat_requires_mechanics")? {
        for name in required {
            if ![
                "dnd2024:attack",
                "dnd2024:saving_throw",
                "dnd2024:damage",
                "dnd2024:heal",
                "dnd2024:spellcasting_instantaneous",
                "dnd2024:monster",
                "dnd2024:damage_affinities",
                "dnd2024:condition_immunities",
            ]
            .contains(&name.as_str())
            {
                return Err(format!("Unsupported required mechanic {name}"));
            }
        }
    }
    for (key, stat) in &d.stats {
        if stat.value.unsigned_abs() > 1_000_000_000 {
            return Err(format!("Stat {key} exceeds proof numeric limit"));
        }
    }
    if d.actions.is_empty() {
        return Err("No supported executable actions".into());
    }
    for (key, action) in &d.actions {
        check_action(key, action, &d.parameters)?;
    }
    Ok(d)
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Affinities {
    #[serde(default)]
    pub immunities: Vec<String>,
    #[serde(default)]
    pub resistances: Vec<String>,
    #[serde(default)]
    pub vulnerabilities: Vec<String>,
}
fn damage_type(s: &str) -> Result<(), String> {
    if [
        "acid",
        "bludgeoning",
        "cold",
        "fire",
        "force",
        "lightning",
        "necrotic",
        "piercing",
        "poison",
        "psychic",
        "radiant",
        "slashing",
        "thunder",
    ]
    .contains(&s)
    {
        Ok(())
    } else {
        Err(format!("Unknown damage type {s}"))
    }
}

// Expressions are deliberately data-only. This subset needs integer arithmetic
// and bound parameters; wider expression/condition families fail compilation.
pub fn expression(
    value: &Value,
    parameters: &Map<Parameter>,
    allow_roll: bool,
    rolls: &Map<RollDef>,
) -> Result<(), String> {
    if value.as_i64().is_some() {
        return Ok(());
    }
    let m = value.as_mapping().ok_or("Expected integer expression")?;
    if m.len() == 1 {
        if let Some(name) = m.get("binding").and_then(Value::as_str) {
            return if parameters.get(name).is_some_and(|p| p.kind == "integer") {
                Ok(())
            } else {
                Err(format!("Unknown binding {name}"))
            };
        }
        if let Some(name) = m.get("roll").and_then(Value::as_str) {
            return if allow_roll && rolls.contains_key(name) {
                Ok(())
            } else {
                Err(format!("Unknown or disallowed roll {name}"))
            };
        }
    }
    if m.len() == 2
        && let Some(op) = m.get("op").and_then(Value::as_str)
    {
        let args = m
            .get("args")
            .and_then(Value::as_sequence)
            .ok_or("Expression needs args")?;
        if !["add", "subtract", "multiply"].contains(&op) || args.len() != 2 {
            return Err("Unsupported expression operator or arity".into());
        }
        for arg in args {
            expression(arg, parameters, allow_roll, rolls)?;
        }
        return Ok(());
    }
    Err("Unsupported expression shape".into())
}
fn check_action(key: &str, a: &Action, parameters: &Map<Parameter>) -> Result<(), String> {
    if !["action", "bonus_action"].contains(&a.activation.economy.as_str())
        || a.activation.timing != "on_turn"
        || a.activation.cost_at != "commit"
        || !["attack", "magic"].contains(&a.activation.category.as_str())
    {
        return Err(format!("{key}: unsupported activation"));
    }
    for r in &a.requirements {
        match (
            r.predicate.as_str(),
            r.subject.as_deref(),
            r.minimum,
            r.spell.as_deref(),
        ) {
            ("dnd2024:spell_casting", None, None, Some("self"))
            | ("accessible", Some("source_item"), None, None) => (),
            ("free_hands", Some("actor"), Some(n), None) if n > 0 => (),
            _ => return Err(format!("Unsupported requirement {}", r.predicate)),
        }
    }
    for t in a.targets.values() {
        if t.assumption.is_some() != t.area.is_some()
            || t.area
                .as_ref()
                .is_some_and(|a| a.shape != "sphere" || a.radius_feet <= 0)
        {
            return Err("Unsupported area selector".into());
        }
        if t.kind != "creature"
            || t.count.min > t.count.max
            || t.count.max > 1000
            || t.range.feet.is_some() == t.range.touch
            || t.range.feet.is_some_and(|n| n < 0)
            || t.visibility.as_deref().is_some_and(|v| v != "seen")
            || t.range.long.is_some_and(|n| n < t.range.feet.unwrap_or(5))
        {
            return Err("Unsupported target selector".into());
        }
    }
    if a.costs.len() > 1 {
        return Err("Multiple costs require a wider cost contract than this proof supports".into());
    }
    if let Some(c) = a.costs.first() {
        match (
            c.from.as_str(),
            c.at.as_str(),
            c.amount,
            c.quantity,
            &c.resource,
        ) {
            ("actor", "dnd2024:spell_slot_expenditure", Some(1), None, Some(resource)) => {
                let name = resource["binding"]
                    .as_str()
                    .ok_or("Resource needs a binding")?;
                if resource.as_mapping().is_none_or(|m| m.len() != 1)
                    || parameters
                        .get(name)
                        .is_none_or(|p| p.kind != "actor_resource")
                {
                    return Err("Invalid resource binding type".into());
                }
            }
            ("source_item", "resolution", None, Some(1), None) => (),
            _ => return Err("Unsupported cost".into()),
        }
    }
    let check = |value| expression(value, parameters, false, &a.rolls);
    for roll in a.rolls.values() {
        match (&roll.expression, &roll.dice) {
            (Some(text), None) => {
                Dice::parse(text)?;
            }
            (None, Some(dice)) => {
                if !(1..=1_000_000).contains(&dice.sides) {
                    return Err("Invalid die size".into());
                }
                check(&dice.count)?;
                check(&dice.add)?;
            }
            _ => return Err("Invalid roll definition".into()),
        }
        if let Some(modifier) = &roll.modifier {
            check(modifier)?;
        }
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut pending: Vec<_> = a.steps.iter().rev().collect();
    while let Some(step) = pending.pop() {
        let key = match step {
            Step::Repeat { key, .. }
            | Step::Attack { key, .. }
            | Step::SaveDamage { key, .. }
            | Step::Heal { key, .. } => key,
        };
        if !keys.insert(key) {
            return Err(format!("Duplicate step {key}"));
        }
        if let Step::Repeat { count, steps, .. } = step {
            check(count)?;
            pending.extend(steps.iter().rev());
            continue;
        }
        if !a.targets.contains_key(step.target()) {
            return Err("Unknown target binding".into());
        }
        let damage = match step {
            Step::Attack {
                kind, roll, on_hit, ..
            } => {
                if !matches!(
                    kind.as_str(),
                    "melee_weapon" | "ranged_weapon" | "ranged_spell"
                ) {
                    return Err("Invalid attack step".into());
                }
                let r = a.rolls.get(roll).ok_or("Invalid attack step")?;
                if r.expression.as_deref() != Some("1d20") || r.scope != Scope::Attack {
                    return Err("Attack needs attack-scoped 1d20".into());
                }
                &on_hit.damage
            }
            Step::SaveDamage {
                ability,
                dc,
                success,
                damage,
                ..
            } => {
                if !splat_content::combat::ABILITIES.contains(&ability.as_str()) {
                    return Err("Invalid saving throw step".into());
                }
                check(dc)?;
                let scale = &success.damage_scale;
                if ![(0, 1), (1, 2)].contains(&(scale.numerator, scale.denominator)) {
                    return Err("Unsupported save damage scale".into());
                }
                damage
            }
            Step::Heal { amount, .. } => {
                expression(amount, parameters, true, &a.rolls)?;
                continue;
            }
            Step::Repeat { .. } => unreachable!(),
        };
        if damage.is_empty() {
            return Err("Empty damage components".into());
        }
        for d in damage {
            damage_type(&d.kind)?;
            expression(&d.amount, parameters, true, &a.rolls)?;
        }
    }
    Ok(())
}

impl Step {
    pub(super) fn target(&self) -> &str {
        match self {
            Self::Attack { target, .. }
            | Self::SaveDamage { target, .. }
            | Self::Heal { target, .. } => target,
            Self::Repeat { .. } => unreachable!(),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Capability {
    pub key: String,
    pub executable: bool,
    pub reason: Option<String>,
}
