pub mod build;
mod cache;
mod campaign;
pub mod campaign_package;
pub mod check;
mod content;
mod disk;
mod presentation;
pub mod profile;
mod rules;
use crate::content::Entry;
pub use cache::Cache;
pub use campaign::CampaignCopyError;
pub use content::{ContentNote, spell_casting, spell_description};
pub use presentation::description_text;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use splat_content::combat::{Creature, Health, Pool, Stat};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub const VERSION: u32 = 3;

fn source_actions(raw: &Value) -> impl Iterator<Item = (&str, &Value)> {
    raw["actions"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(group, actions)| {
            list(actions)
                .iter()
                .map(move |action| (group.as_str(), action))
        })
}

fn feature_definition(feature: &Value) -> &Value {
    feature.get("definition").unwrap_or(feature)
}
pub use splat_content::combat::ABILITIES;

#[derive(Clone, Debug, Serialize)]
pub struct CreatureDefinition {
    pub splat_id: Uuid,
    pub splat_kind: String,
    pub splat_name: String,
    pub splat_creature: Creature,
    pub splat_stats: BTreeMap<String, Stat>,
    pub splat_health: Health,
    pub splat_resources: BTreeMap<String, Pool>,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DeathSaves {
    pub successes: u64,
    pub failures: u64,
}
#[derive(Clone, Debug, Serialize)]
pub struct InitialState {
    pub hp: i64,
    pub temporary_hp: i64,
    pub death_saves: DeathSaves,
    pub conditions: Vec<Value>,
    pub resources: BTreeMap<String, i64>,
    pub inspiration: bool,
    pub hit_dice_spent: BTreeMap<String, u64>,
}
#[derive(Clone, Debug, Serialize)]
pub struct InventoryItem {
    pub id: Uuid,
    pub definition_id: Uuid,
    pub source_id: String,
    pub name: String,
    pub quantity: u64,
    pub equipped: bool,
    pub attuned_to: Option<Uuid>,
    pub holder_source_id: Option<String>,
    pub definition: Value,
    pub source: Value,
}
pub use crate::content::character::Check;
#[derive(Clone, Debug, Serialize)]
pub struct CharacterDetails {
    pub level: u64,
    pub species: String,
    pub classes: Vec<Value>,
    pub skills: Vec<Check>,
    pub attacks: Vec<Value>,
    pub casting: Value,
    pub senses: Vec<Value>,
    pub proficiencies: Vec<Value>,
    pub resistances: Vec<Value>,
    pub immunities: Vec<Value>,
    pub vulnerabilities: Vec<Value>,
    pub features: Vec<Value>,
    pub spells: Vec<Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub campaign_id: String,
    pub character_id: String,
    pub fetched_at: u64,
    pub raw_fetched_at: u64,
    pub content_hash: String,
    #[serde(deserialize_with = "sorted_value")]
    pub raw: Value,
    #[serde(deserialize_with = "sorted_value")]
    pub computed: Value,
}

pub(crate) fn sorted(mut value: Value) -> Value {
    value.sort_all_objects();
    value
}

fn pin(source: &Value, keys: &[&str]) -> Pin {
    let selected: serde_json::Map<_, _> = keys
        .iter()
        .map(|key| ((*key).to_owned(), source[*key].clone()))
        .collect();
    let bytes = serde_json::to_vec(&sorted(Value::Object(selected))).expect("JSON source");
    Pin(format!("{:x}", Sha256::digest(bytes)))
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String")]
struct Pin(String);
impl TryFrom<String> for Pin {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        (value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        .then_some(Self(value))
        .ok_or("Expected 64 lowercase hex digits")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct One;

impl<'de> Deserialize<'de> for One {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u64::deserialize(deserializer)? {
            1 => Ok(Self),
            other => Err(serde::de::Error::invalid_value(
                serde::de::Unexpected::Unsigned(other),
                &"version 1",
            )),
        }
    }
}

pub(crate) fn bundled<T: serde::de::DeserializeOwned>(
    text: &str,
    refusal: &str,
) -> Result<T, String> {
    serde_json::from_str(text).map_err(|_| refusal.to_owned())
}

fn sorted_value<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    Value::deserialize(deserializer).map(sorted)
}
#[derive(Clone, Debug, Serialize)]
pub struct EntitySnapshot {
    pub definition: CreatureDefinition,
    pub initial: InitialState,
    pub inventory: Vec<InventoryItem>,
    pub character: CharacterDetails,
    pub source: Source,
    pub coverage: Vec<String>,
}

impl EntitySnapshot {
    pub fn portrait_url(&self) -> Option<&str> {
        self.source.raw["decorations"]["avatarUrl"]
            .as_str()
            .filter(|url| !url.is_empty())
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn stable_id(value: &str) -> Uuid {
    let hash = Sha256::digest(value.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash[..16]);
    bytes[6] = (bytes[6] & 15) | 0x80;
    bytes[8] = (bytes[8] & 63) | 0x80;
    Uuid::from_bytes(bytes)
}
pub fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub fn string(value: &Value) -> &str {
    value.as_str().unwrap_or("")
}
fn unique<T>(taken: &BTreeMap<String, T>, base: String) -> String {
    let mut key = base.clone();
    let mut occurrence = 1;
    while taken.contains_key(&key) {
        occurrence += 1;
        key = format!("{base}_{occurrence}");
    }
    key
}
pub fn key(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}
fn number(value: &Value, label: &str) -> Result<i64, String> {
    value
        .as_i64()
        .ok_or_else(|| format!("D&D Beyond omitted {label}; keeping the previous local copy."))
}
fn id(value: &Value) -> Option<String> {
    value.as_u64().filter(|n| *n > 0).map(|n| n.to_string())
}

pub fn combat_counter(value: &Value, field: &str) -> Result<i64, String> {
    if value.is_null() {
        return Ok(0);
    }
    value
        .as_i64()
        .filter(|n| *n >= 0)
        .ok_or_else(|| format!("D&D Beyond returned invalid {field}."))
}

pub fn combat_health(raw: &Value) -> Result<BTreeMap<String, Value>, String> {
    let mut groups = BTreeMap::new();
    if let (Some(removed), Some(temp)) =
        (raw.get("removedHitPoints"), raw.get("temporaryHitPoints"))
    {
        groups.insert(
            "hp".into(),
            json!({
                "removedHitPoints": combat_counter(removed, "HP")?,
                "temporaryHitPoints": combat_counter(temp, "temporary HP")?,
            }),
        );
    }
    if let Some(death) = raw.get("deathSaves") {
        let count = |key: &str, label: &str| {
            if death.is_null() {
                Ok(0)
            } else {
                combat_counter(
                    death
                        .get(key)
                        .ok_or_else(|| format!("Missing death save {label}."))?,
                    "death saves",
                )
            }
        };
        let success = count("successCount", "successes")?;
        let fail = count("failCount", "failures")?;
        if success > 3 || fail > 3 {
            return Err("Invalid death save counts.".into());
        }
        groups.insert(
            "death".into(),
            json!({"successCount":success,"failCount":fail}),
        );
    }
    Ok(groups)
}

fn source_hash(raw: &Value, computed: &Value) -> Result<String, String> {
    let bytes =
        serde_json::to_vec(&(raw, computed)).map_err(|_| "Could not fingerprint source data.")?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

impl Source {
    fn validate(&self) -> Result<(), String> {
        if id(&self.raw["id"]).as_deref() != Some(&self.character_id)
            || id(&self.computed["characterId"]).as_deref() != Some(&self.character_id)
            || id(&self.raw["campaign"]["id"]).as_deref() != Some(&self.campaign_id)
            || id(&self.computed["campaign"]["id"]).as_deref() != Some(&self.campaign_id)
        {
            return Err(
                "Character identity or campaign membership changed. Refresh the party.".into(),
            );
        }
        if source_hash(&self.raw, &self.computed)? != self.content_hash {
            return Err("Cached source fingerprint is invalid.".into());
        }
        Ok(())
    }
}

impl EntitySnapshot {
    pub fn from_beyond(
        raw: Value,
        computed: Value,
        campaign_id: &str,
        character_id: &str,
        raw_fetched_at: u64,
        fetched_at: u64,
    ) -> Result<Self, String> {
        let (raw, computed) = (sorted(raw), sorted(computed));
        Self::from_source(Source {
            campaign_id: campaign_id.into(),
            character_id: character_id.into(),
            fetched_at,
            raw_fetched_at,
            content_hash: source_hash(&raw, &computed)?,
            raw,
            computed,
        })
    }

    fn from_source(source: Source) -> Result<Self, String> {
        source.validate()?;
        let (raw, computed) = (&source.raw, &source.computed);
        let character_id = &source.character_id;
        let name = string(&computed["name"]);
        if name.is_empty() {
            return Err("D&D Beyond omitted the character name.".into());
        }
        let mut coverage = vec!["Computed totals, checks, attacks, defenses and casting values are supplied by D&D Beyond; their internal modifier contributions are not exposed.".into(),
            "Descriptions, choices, inventory and custom fields are retained from character v5. Campaign copies use the shared content schema. Simulation rule conversion is reported separately.".into()];
        if string(&raw["name"]) != name {
            coverage.push("The two D&D Beyond services returned different names. A later refresh may reconcile them.".into());
        }
        let mut stats = BTreeMap::new();
        let mut put = |key: String, value: i64, unit: Option<&str>| {
            stats.insert(
                key,
                Stat {
                    value,
                    unit: unit.map(str::to_owned),
                    includes: vec!["dndbeyond:supplied_total".into()],
                },
            );
        };
        for (key, field) in [
            ("armor_class", "armorClass"),
            ("proficiency_bonus", "proficiencyBonus"),
            ("initiative", "initiativeBonus"),
            ("passive_perception", "passivePerception"),
            ("passive_insight", "passiveInsight"),
            ("passive_investigation", "passiveInvestigation"),
        ] {
            put(key.into(), number(&computed[field], field)?, None);
        }
        put(
            "max_hp".into(),
            number(&computed["hitPointInfo"]["maximum"], "maximum HP")?,
            None,
        );
        for (index, ability) in ABILITIES.iter().enumerate() {
            let abbreviated = ["str", "dex", "con", "int", "wis", "cha"][index];
            let values = list(&computed["abilities"])
                .iter()
                .filter(|a| a["name"] == abbreviated)
                .collect::<Vec<_>>();
            if values.len() != 1 {
                return Err(format!("D&D Beyond omitted or duplicated {ability}."));
            }
            let a = values[0];
            for (suffix, field) in [("", "score"), ("_modifier", "modifier"), ("_save", "save")] {
                put(
                    format!("{ability}{suffix}"),
                    number(&a[field], ability)?,
                    None,
                );
            }
        }
        let mut skills = Vec::new();
        let mut skill_names = BTreeSet::new();
        for skill in list(&computed["skills"]) {
            let name = string(&skill["name"]);
            let stat = format!("skill_{}", key(name));
            if name.is_empty() || !skill_names.insert(stat.clone()) {
                return Err("Invalid computed skill list.".into());
            }
            put(stat.clone(), number(&skill["modifier"], name)?, None);
            skills.push(Check {
                name: name.into(),
                stat,
                proficient: skill["isProficient"] == true,
                expertise: skill["isExpert"] == true,
                half_proficient: skill["isHalfProficient"] == true,
                advantage: skill["isAdvantage"] == true,
                disadvantage: skill["isDisadvantage"] == true,
            });
        }
        if skills.len() < 18 {
            return Err("D&D Beyond returned an incomplete skill list.".into());
        }
        for speed in list(&computed["speeds"]) {
            put(
                format!("speed_{}", key(string(&speed["name"]))),
                number(&speed["distance"], "movement speed")?,
                Some("ft"),
            );
        }
        let sizes = [
            "unknown",
            "unknown",
            "tiny",
            "small",
            "medium",
            "large",
            "huge",
            "gargantuan",
        ];
        let size = list(&raw["modifiers"]["race"])
            .iter()
            .find(|m| m["type"] == "size")
            .and_then(|m| m["subType"].as_str())
            .or_else(|| sizes.get(raw["race"]["sizeId"].as_u64()? as usize).copied())
            .unwrap_or("unknown");
        let creature_type = match raw["race"]["creatureTypeId"].as_u64() {
            Some(11) => "humanoid",
            Some(8) => "fey",
            Some(4) => "construct",
            Some(16) => "undead",
            _ => "unknown",
        };
        if size == "unknown" || creature_type == "unknown" {
            coverage.push(
                "Creature size or type is not mapped; the original choice remains in source data."
                    .into(),
            );
        }
        let entity_id = stable_id(&format!("dndbeyond:character:{character_id}"));
        let mut inventory = Vec::new();
        for item in list(&raw["inventory"]) {
            let source_id = id(&item["id"]).ok_or("An inventory item has no stable ID.")?;
            inventory.push(InventoryItem {
                id: stable_id(&format!(
                    "dndbeyond:character:{character_id}:item:{source_id}"
                )),
                definition_id: stable_id(&format!(
                    "dndbeyond:item:{}:{}",
                    item["definition"]["entityTypeId"], item["definition"]["id"]
                )),
                source_id,
                name: string(&item["definition"]["name"]).into(),
                quantity: item["quantity"]
                    .as_u64()
                    .ok_or("An item has no quantity.")?,
                equipped: item["equipped"] == true,
                attuned_to: (item["isAttuned"] == true).then_some(entity_id),
                holder_source_id: id(&item["containerEntityId"]),
                definition: item["definition"].clone(),
                source: item.clone(),
            });
        }
        let mut pools = BTreeMap::new();
        let mut resource_state = BTreeMap::new();
        let classes = list(&raw["classes"]);
        let mut pool = |k: String, name: String, max: i64, used: i64, level: Option<i64>| {
            if pools.contains_key(&k) {
                return false;
            }
            let kind = if level.is_some() {
                "spell_slot"
            } else {
                "feature"
            };
            resource_state.insert(k.clone(), (max - used).max(0));
            pools.insert(
                k,
                Pool {
                    name,
                    max,
                    initial: None,
                    kind: Some(kind.into()),
                    level,
                },
            );
            true
        };
        if let [class] = classes {
            let level = class["level"].as_u64().unwrap_or(0) as usize;
            let d = &class["definition"];
            let (source, prefix) = if d["name"] == "Warlock" {
                ("pactMagic", "pact_slots")
            } else {
                ("spellSlots", "spell_slots")
            };
            for (i, value) in (1_i64..).zip(list(&d["spellRules"]["levelSpellSlots"][level])) {
                if let Some(max) = value.as_i64().filter(|n| *n > 0) {
                    let used = list(&raw[source])
                        .iter()
                        .find(|v| v["level"] == i)
                        .and_then(|v| v["used"].as_i64())
                        .ok_or("D&D Beyond omitted slot usage.")?;
                    pool(
                        format!("{prefix}_{i}"),
                        format!("Level {i} {}", prefix.replace('_', " ")),
                        max,
                        used,
                        Some(i),
                    );
                }
            }
        } else {
            coverage.push(
                "Multiclass resource normalization is pending; source slot records are preserved."
                    .into(),
            );
        }
        for (_, action) in source_actions(raw) {
            let limited = &action["limitedUse"];
            if !limited.is_object() {
                continue;
            }
            let mut max = limited["maxUses"].as_i64().unwrap_or(0).max(0);
            let mut adjust = |op: &str, n| if limited[op] == 2 { max *= n } else { max += n };
            if let Some(a) = rules::ability(&limited["statModifierUsesId"]) {
                adjust("operator", stats[&format!("{a}_modifier")].value)
            }
            if limited["useProficiencyBonus"] == true {
                adjust("proficiencyBonusOperator", stats["proficiency_bonus"].value)
            }
            let name = string(&action["name"]);
            if max <= 0 {
                coverage.push(format!(
                    "Resource '{name}' has no resolved maximum; source usage is preserved."
                ));
                continue;
            }
            let used = limited["numberUsed"]
                .as_i64()
                .ok_or("Missing resource usage.")?;
            if !pool(pool_key(action), name.into(), max, used, None) {
                coverage.push(format!(
                    "Repeated resource '{name}' needs shared-pool mapping."
                ))
            }
        }
        let mut features = list(&raw["race"]["racialTraits"]).to_vec();
        for class in classes {
            for feature in list(&class["classFeatures"]) {
                if feature["definition"]["requiredLevel"].as_u64().unwrap_or(0)
                    <= class["level"].as_u64().unwrap_or(0)
                {
                    features.push(feature.clone());
                }
            }
        }
        features.extend(list(&raw["feats"]).iter().cloned());
        let mut spells = raw["spells"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
            .flat_map(list)
            .cloned()
            .collect::<Vec<_>>();
        for class in list(&raw["classSpells"]) {
            spells.extend(list(&class["spells"]).iter().cloned());
        }
        let groups = combat_health(raw)?;
        let (hp, temporary_hp) = match groups.get("hp") {
            Some(hp) => (
                (stats["max_hp"].value - hp["removedHitPoints"].as_i64().unwrap()).max(0),
                hp["temporaryHitPoints"].as_i64().unwrap(),
            ),
            None => (
                number(&computed["hitPointInfo"]["current"], "current HP")?,
                number(&computed["hitPointInfo"]["temp"], "temporary HP")?,
            ),
        };
        let saves = groups.get("death").unwrap_or(&computed["deathSaveInfo"]);
        let death = DeathSaves {
            successes: saves["successCount"]
                .as_u64()
                .ok_or("Missing death saves.")?,
            failures: saves["failCount"].as_u64().ok_or("Missing death saves.")?,
        };
        if death.successes > 3 || death.failures > 3 {
            return Err("Invalid death saves.".into());
        }
        let record = Self {
            definition: CreatureDefinition {
                splat_id: entity_id,
                splat_kind: "creature".into(),
                splat_name: name.into(),
                splat_creature: Creature {
                    size: size.into(),
                    creature_type: creature_type.into(),
                    tags: vec!["player_character".into()],
                },
                splat_stats: stats,
                splat_health: Health {
                    zero_hp: "dnd2024:character".into(),
                },
                splat_resources: pools,
            },
            initial: InitialState {
                hp,
                temporary_hp,
                death_saves: death,
                conditions: list(&computed["conditions"]).to_vec(),
                resources: resource_state,
                inspiration: computed["inspiration"] == true,
                hit_dice_spent: classes
                    .iter()
                    .filter_map(|c| Some((id(&c["id"])?, c["hitDiceUsed"].as_u64().unwrap_or(0))))
                    .collect(),
            },
            inventory,
            character: CharacterDetails {
                level: computed["level"]
                    .as_u64()
                    .ok_or("Missing character level.")?,
                species: string(&computed["race"]["name"]).into(),
                classes: list(&computed["classes"]).to_vec(),
                skills,
                attacks: list(&computed["attacks"]).to_vec(),
                casting: computed["castingInfo"].clone(),
                senses: list(&computed["senses"]).to_vec(),
                proficiencies: list(&computed["proficiencyGroups"]).to_vec(),
                resistances: list(&computed["resistances"]).to_vec(),
                immunities: list(&computed["immunities"]).to_vec(),
                vulnerabilities: list(&computed["vulnerabilities"]).to_vec(),
                features,
                spells,
            },
            source,
            coverage,
        };
        record.validate_sheet()?;
        Ok(record)
    }

    pub fn same_sheet(&self, other: &Self) -> bool {
        self.source.content_hash == other.source.content_hash
    }

    pub fn stat(&self, key: &str) -> Option<i64> {
        self.definition.splat_stats.get(key).map(|s| s.value)
    }
    pub fn validate(&self) -> Result<(), String> {
        self.source.validate()?;
        self.validate_sheet()
    }

    fn validate_sheet(&self) -> Result<(), String> {
        if self.definition.splat_kind != "creature" {
            return Err("Invalid imported creature.".into());
        }
        if self.initial.hp < 0
            || self.initial.temporary_hp < 0
            || self
                .stat("max_hp")
                .is_none_or(|hp| hp < 0 || self.initial.hp > hp)
        {
            return Err("Invalid character health state.".into());
        }
        if self.definition.splat_id
            != stable_id(&format!("dndbeyond:character:{}", self.source.character_id))
        {
            return Err("Cached character identity is inconsistent.".into());
        }
        self.entry().map(|_| ())
    }
    pub fn entry(&self) -> Result<Entry, String> {
        Entry::parse("imported-character.md", &self.entry_markdown()?)
    }
    pub fn entry_markdown(&self) -> Result<String, String> {
        self.content_notes()?
            .pop()
            .map(|n| n.markdown)
            .ok_or_else(|| "No creature content generated".into())
    }
}
fn pool_key(a: &Value) -> String {
    format!(
        "feature_{}",
        id(&a["id"]).unwrap_or_else(|| key(string(&a["name"])))
    )
}
