//! Conflict-aware combat sheet synchronization with D&D Beyond.
//! Writes use source identities and absolute values, followed by a raw read-back.
use crate::auth::Session;
use crate::state_context::StateContext;
use reqwest::{Method, blocking::Client, redirect::Policy};
use serde_json::{Value, json};
use splat::character::EntitySnapshot;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const BASE: &str = "https://character-service.dndbeyond.com/character/v5";
const INTERVAL: Duration = Duration::from_secs(15);
/// The setting applies immediately in Party. An encounter draft sets it for the next fight.
pub const COMBAT_SYNC: &str = "Combat sync";
pub const START_COMBAT_SYNC: &str = "Start combat sync";
/// One name for the same work in the roster, editor, review, rail and close dialog.
pub const UNSENT_SHEET_CHANGES: &str = "Unsent sheet changes";
pub use splat_campaign::encounter_run::effect::CONDITIONS;
/// The character's own purse, as the official sheet names it in a currency write.
const CHARACTER_ENTITY_TYPE: u64 = 1_581_111_423;
/// Each coin: its field on the sheet, its route, and its name.
pub const COINS: [(&str, &str, &str); 5] = [
    ("pp", "platinum", "Platinum"),
    ("gp", "gold", "Gold"),
    ("ep", "electrum", "Electrum"),
    ("sp", "silver", "Silver"),
    ("cp", "copper", "Copper"),
];
/// The largest maximum HP modifier Splat sends, either way.
const MAX_HP_BONUS: i64 = 999;
/// The largest count Splat sends for a coin, an item or a use.
const MAX_COUNT: i64 = 1_000_000;
type Groups = BTreeMap<String, Value>;
/// The values Splat would send, with a revision that every change bumps. Code outside the
/// panel's steppers writes through `write`; the panel compares what its steppers drew and calls
/// `touch` when one changed a value. The stepper wells (`Wells`) are kept per revision.
#[derive(Default)]
struct Sheet {
    groups: Groups,
    revision: u64,
}
impl std::ops::Deref for Sheet {
    type Target = Groups;
    fn deref(&self) -> &Groups {
        &self.groups
    }
}
impl Sheet {
    fn write(&mut self) -> &mut Groups {
        self.touch();
        &mut self.groups
    }
    /// The next revision from one counter for every sheet, so two syncs never share one: a
    /// reader that keeps words by revision cannot mistake a replaced sync for the old one.
    fn touch(&mut self) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.revision = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}
/// One class's hit dice, for a short rest.
#[derive(Clone, Debug, PartialEq)]
pub struct HitDice {
    /// The class's mapping ID on the sheet, which the short rest names.
    pub class: u64,
    pub name: String,
    pub die: i64,
    pub level: i64,
    pub used: i64,
}
/// A change that D&D Beyond applies itself, so sending it twice would apply it twice.
/// Splat sends one only when the DM asks, never again by itself, and then reads the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetAction {
    /// Hit dice to spend now, by class mapping ID.
    ShortRest {
        hit_dice: BTreeMap<u64, i64>,
        reset_max_hp_bonus: bool,
    },
    LongRest {
        reset_max_hp_bonus: bool,
        reduce_exhaustion: bool,
    },
    /// Back from death, with full HP or with 1 HP.
    RestoreLife { full: bool },
}
impl SheetAction {
    pub fn name(&self) -> &'static str {
        match self {
            Self::ShortRest { .. } => "short rest",
            Self::LongRest { .. } => "long rest",
            Self::RestoreLife { .. } => "restore to life",
        }
    }
    fn mutation(&self, remote: &Remote) -> Result<Mutation, String> {
        let (method, route, mut body) = match self {
            Self::ShortRest {
                hit_dice,
                reset_max_hp_bonus,
            } => {
                remote.check_rest_dice(hit_dice)?;
                let mut used = serde_json::Map::new();
                for dice in &remote.hit_dice {
                    let spend = hit_dice.get(&dice.class).copied().unwrap_or(0);
                    used.insert(dice.class.to_string(), (dice.used + spend).into());
                }
                (
                    Method::POST,
                    "/character/rest/short",
                    json!({"classHitDiceUsed":used,"resetMaxHpModifier":reset_max_hp_bonus}),
                )
            }
            Self::LongRest {
                reset_max_hp_bonus,
                reduce_exhaustion,
            } => (
                Method::POST,
                "/character/rest/long",
                json!({"resetMaxHpModifier":reset_max_hp_bonus,"adjustConditionLevel":reduce_exhaustion}),
            ),
            // The types are D&D Beyond's rule data: 1 is full HP, 2 is 1 HP.
            Self::RestoreLife { full } => {
                // The button showed at 0 HP, but the sheet may have changed since.
                let removed = remote
                    .groups
                    .get("hp")
                    .and_then(|hp| hp["removedHitPoints"].as_i64());
                if removed.is_none_or(|removed| removed < remote.max_hp) {
                    return Err("The character is no longer at 0 HP.".into());
                }
                (
                    Method::PUT,
                    "/life/restore",
                    json!({"totalHp":remote.max_hp,"restoreType":if *full { 1 } else { 2 }}),
                )
            }
        };
        body["characterId"] = remote.id.into();
        Ok(Mutation {
            method,
            route: route.into(),
            body,
            expected: Value::Null,
        })
    }
}
#[derive(Clone)]
struct Remote {
    id: u64,
    max_hp: i64,
    can_edit: bool,
    groups: Groups,
    labels: BTreeMap<String, String>,
    /// Resource capacities, item charges and companion HP where the sheet gives them.
    limits: BTreeMap<String, i64>,
    hit_dice: Vec<HitDice>,
    record: Option<EntitySnapshot>,
}
fn integer(v: &Value, field: &str) -> Result<i64, String> {
    v.as_i64()
        .filter(|n| *n >= 0)
        .ok_or_else(|| format!("D&D Beyond returned invalid {field}."))
}
impl Remote {
    fn attach(&mut self, mut record: EntitySnapshot) {
        if let Some(hp) = self.groups.get("hp") {
            record.initial.hp = current_hp(hp, self.max_hp);
            record.initial.temporary_hp = hp["temporaryHitPoints"].as_i64().unwrap_or(0);
        }
        if let Some(death) = self.groups.get("death") {
            record.initial.death_saves.successes = death["successCount"].as_u64().unwrap_or(0);
            record.initial.death_saves.failures = death["failCount"].as_u64().unwrap_or(0);
        }
        self.record = Some(record);
    }

    /// The sheet may change while a draft is closed, or after Take rest.
    /// Check the same amounts in the form and just before sending.
    fn check_rest_dice(&self, hit_dice: &BTreeMap<u64, i64>) -> Result<(), String> {
        for dice in &self.hit_dice {
            let spend = hit_dice.get(&dice.class).copied().unwrap_or(0);
            if !(0..=dice.level - dice.used).contains(&spend) {
                return Err(format!("{} has too few hit dice left.", dice.name));
            }
        }
        if hit_dice
            .keys()
            .any(|class| !self.hit_dice.iter().any(|d| d.class == *class))
        {
            return Err("A class is no longer on the sheet.".into());
        }
        Ok(())
    }

    /// Each named group whose key starts with `prefix`: its key, its name, and its limit.
    fn named(&self, prefix: &str) -> impl Iterator<Item = (&String, &String, Option<i64>)> {
        self.labels
            .iter()
            .filter(move |(key, _)| key.starts_with(prefix))
            .map(|(key, name)| (key, name, self.limits.get(key).copied()))
    }
    fn from_raw(id: u64, max_hp: i64, raw: &Value) -> Result<Self, String> {
        if raw["id"].as_u64() != Some(id) || max_hp <= 0 {
            return Err("Character identity or maximum HP is invalid.".into());
        }
        let mut groups = Groups::new();
        let counter = |v: &Value, field: &str| {
            if v.is_null() {
                Ok(0)
            } else {
                integer(v, field)
            }
        };
        if let (Some(removed), Some(temp)) =
            (raw.get("removedHitPoints"), raw.get("temporaryHitPoints"))
        {
            groups.insert("hp".into(), json!({"removedHitPoints":counter(removed,"HP")?,"temporaryHitPoints":counter(temp,"temporary HP")?}));
        }
        if let Some(death) = raw.get("deathSaves") {
            let (success, fail) = if death.is_null() {
                (0, 0)
            } else {
                (
                    counter(
                        death
                            .get("successCount")
                            .ok_or("Missing death save successes.")?,
                        "death saves",
                    )?,
                    counter(
                        death
                            .get("failCount")
                            .ok_or("Missing death save failures.")?,
                        "death saves",
                    )?,
                )
            };
            if success > 3 || fail > 3 {
                return Err("Invalid death save counts.".into());
            }
            groups.insert(
                "death".into(),
                json!({"successCount":success,"failCount":fail}),
            );
        }
        if let Some(conditions) = raw["conditions"].as_array() {
            let mut values = serde_json::Map::new();
            for c in conditions {
                let key = c["id"]
                    .as_u64()
                    .ok_or("A condition has no source ID.")?
                    .to_string();
                if values
                    .insert(key, c.get("level").cloned().unwrap_or(Value::Null))
                    .is_some()
                {
                    return Err("Duplicate condition ID.".into());
                }
            }
            groups.insert("conditions".into(), values.into());
        }
        for (field, group, levels) in [("spellSlots", "slots", 9), ("pactMagic", "pact", 5)] {
            if let Some(slots) = raw[field].as_array() {
                let mut values = serde_json::Map::new();
                for level in 1..=levels {
                    values.insert(format!("level{level}"), 0.into());
                }
                let mut seen = BTreeSet::new();
                for slot in slots {
                    let level = slot["level"].as_u64().ok_or("Invalid spell slot level.")?;
                    if !(1..=levels).contains(&level) || !seen.insert(level) {
                        return Err("Invalid or duplicate slot level.".into());
                    }
                    values.insert(
                        format!("level{level}"),
                        integer(&slot["used"], "slots used")?.into(),
                    );
                }
                groups.insert(group.into(), values.into());
            }
        }
        let mut labels = BTreeMap::new();
        let mut limits = BTreeMap::new();
        fn resources(
            value: &Value,
            groups: &mut Groups,
            labels: &mut BTreeMap<String, String>,
            limits: &mut BTreeMap<String, i64>,
        ) -> Result<(), String> {
            match value {
                Value::Array(items) => {
                    for item in items {
                        resources(item, groups, labels, limits)?;
                    }
                }
                Value::Object(map) => {
                    if let (Some(id), Some(kind), Some(used)) = (
                        map.get("id").and_then(Value::as_u64),
                        map.get("entityTypeId").and_then(Value::as_u64),
                        map.get("limitedUse").and_then(|v| v.get("numberUsed")),
                    ) {
                        let key = format!("limited/{kind}/{id}");
                        let used = integer(used, "limited uses")?;
                        let group = json!({"id":id,"entityTypeId":kind,"uses":used});
                        if groups.get(&key).is_some_and(|old| old != &group) {
                            return Err("Conflicting resource identities.".into());
                        }
                        groups.insert(key.clone(), group);
                        // Raw maxUses is only a base when a modifier or proficiency applies.
                        let limited = &value["limitedUse"];
                        if limited["statModifierUsesId"].is_null()
                            && limited["useProficiencyBonus"] != true
                            && let Some(capacity) = limited["maxUses"].as_i64().filter(|n| *n > 0)
                        {
                            limits.insert(key.clone(), capacity);
                        }
                        labels.insert(
                            key,
                            value["name"]
                                .as_str()
                                .or_else(|| value["definition"]["name"].as_str())
                                .unwrap_or("Limited-use resource")
                                .into(),
                        );
                    }
                    for (key, child) in map {
                        if key != "definition" && key != "limitedUse" {
                            resources(child, groups, labels, limits)?;
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        }
        for source in ["actions", "spells", "classSpells"] {
            resources(&raw[source], &mut groups, &mut labels, &mut limits)?;
        }
        if let Some(inspiration) = raw.get("inspiration") {
            let inspiration = match inspiration {
                Value::Null => false,
                Value::Bool(b) => *b,
                _ => return Err("D&D Beyond returned invalid inspiration.".into()),
            };
            groups.insert("inspiration".into(), json!({"inspiration":inspiration}));
        }
        if let Some(bonus) = raw.get("bonusHitPoints") {
            let bonus = if bonus.is_null() {
                0
            } else {
                bonus
                    .as_i64()
                    .ok_or("D&D Beyond returned an invalid maximum HP modifier.")?
            };
            groups.insert("hp_bonus".into(), json!({"bonusHitPoints":bonus}));
        }
        if let Some(purse) = raw.get("currencies").filter(|v| !v.is_null()) {
            let mut coins = serde_json::Map::new();
            for (field, _, name) in COINS {
                coins.insert(field.into(), counter(&purse[field], name)?.into());
            }
            groups.insert("currency".into(), coins.into());
        }
        for item in raw["inventory"].as_array().into_iter().flatten() {
            let id = item["id"].as_u64().ok_or("An item has no source ID.")?;
            let key = format!("item/{id}");
            let mut group =
                json!({"id":id,"quantity":integer(&item["quantity"], "item quantity")?});
            if let Some(used) = item["limitedUse"].get("numberUsed") {
                group["charges"] = counter(used, "item charges")?.into();
                if let Some(max) = item["limitedUse"]["maxUses"].as_i64() {
                    limits.insert(key.clone(), max);
                }
            }
            if groups.insert(key.clone(), group).is_some() {
                return Err("Duplicate item ID.".into());
            }
            labels.insert(
                key,
                item["definition"]["name"].as_str().unwrap_or("Item").into(),
            );
        }
        for creature in raw["creatures"].as_array().into_iter().flatten() {
            let id = creature["id"]
                .as_u64()
                .ok_or("A companion has no source ID.")?;
            let key = format!("creature/{id}");
            let group = json!({
                "id": id,
                "removedHitPoints": counter(&creature["removedHitPoints"], "companion HP")?,
                "temporaryHitPoints": counter(&creature["temporaryHitPoints"], "companion temporary HP")?,
            });
            if groups.insert(key.clone(), group).is_some() {
                return Err("Duplicate companion ID.".into());
            }
            if let Some(max) = creature["definition"]["averageHitPoints"].as_i64() {
                limits.insert(key.clone(), max);
            }
            labels.insert(
                key,
                creature["name"]
                    .as_str()
                    .filter(|n| !n.trim().is_empty())
                    .or_else(|| creature["definition"]["name"].as_str())
                    .unwrap_or("Companion")
                    .into(),
            );
        }
        let mut hit_dice = Vec::new();
        for class in raw["classes"].as_array().into_iter().flatten() {
            let (Some(class_id), Some(level)) = (class["id"].as_u64(), class["level"].as_i64())
            else {
                continue;
            };
            hit_dice.push(HitDice {
                class: class_id,
                name: class["definition"]["name"]
                    .as_str()
                    .unwrap_or("Class")
                    .into(),
                die: class["definition"]["hitDice"].as_i64().unwrap_or(0),
                level,
                used: counter(&class["hitDiceUsed"], "hit dice used")?,
            });
        }
        Ok(Self {
            id,
            max_hp,
            can_edit: raw["canEdit"] == true,
            groups,
            labels,
            limits,
            hit_dice,
            record: None,
        })
    }
}
#[derive(Clone, Debug)]
struct Mutation {
    method: Method,
    route: String,
    body: Value,
    expected: Value,
}
fn mutations(remote: &Remote, key: &str, target: &Value) -> Result<Vec<Mutation>, String> {
    // Both in field order. serde_json's map keeps insertion order when a crate in the build turns
    // on `preserve_order` (GPUI does). The shape check compares the two field lists, and the
    // writes and their read-backs go in one order.
    let mut current = remote
        .groups
        .get(key)
        .ok_or("This combat stat is unavailable on the sheet.")?
        .clone();
    current.sort_all_objects();
    let current = &current;
    let mut target = target.clone();
    target.sort_all_objects();
    let target = &target;
    let mut body = target
        .as_object()
        .cloned()
        .ok_or("Invalid combat values.")?;
    let route = match key {
        "hp" => "/life/hp/damage-taken",
        "death" => "/life/death-saves",
        "slots" => "/spell/slots",
        "pact" => "/spell/pact-magic",
        key if key.starts_with("limited/") => "/action/limited-use",
        "conditions" => "/condition",
        "inspiration" => "/character/inspiration",
        "hp_bonus" => "/life/hp/bonus",
        "currency" => "/inventory/currency",
        key if key.starts_with("item/") => "/inventory/item",
        key if key.starts_with("creature/") => "/creature/hp",
        _ => return Err("Unsupported combat field.".into()),
    };
    // Inspiration and the maximum HP modifier each hold one value.
    let single = match key {
        "inspiration" => Some(("inspiration", "Inspiration must be on or off.")),
        "hp_bonus" => Some((
            "bonusHitPoints",
            "The maximum HP modifier must be a whole number from −999 to 999.",
        )),
        _ => None,
    };
    if let Some((field, error)) = single {
        let value = body
            .get(field)
            .filter(|v| match key {
                "inspiration" => v.is_boolean(),
                _ => v.as_i64().is_some_and(|n| n.abs() <= MAX_HP_BONUS),
            })
            .ok_or(error)?;
        if body.len() != 1 {
            return Err("Combat stat fields do not match the sheet.".into());
        }
        return Ok(vec![Mutation {
            method: Method::PUT,
            route: route.into(),
            body: json!({"characterId": remote.id, field: value}),
            expected: target.clone(),
        }]);
    }
    if key == "conditions" {
        let old = current.as_object().ok_or("Invalid conditions.")?;
        let mut expected = old.clone();
        let mut changes = Vec::new();
        for id in old.keys().filter(|id| !body.contains_key(*id)) {
            let parsed = id.parse::<u64>().map_err(|_| "Invalid condition ID.")?;
            if !CONDITIONS.iter().any(|(i, _)| *i == parsed) {
                return Err("Only recognized conditions can be edited.".into());
            }
            expected.remove(id);
            changes.push(Mutation {
                method: Method::DELETE,
                route: route.into(),
                body: json!({"characterId":remote.id,"id":parsed}),
                expected: expected.clone().into(),
            });
        }
        for (id, level) in &body {
            if old.get(id) == Some(level) {
                continue;
            }
            let parsed = id.parse::<u64>().map_err(|_| "Invalid condition ID.")?;
            if !CONDITIONS.iter().any(|(i, _)| *i == parsed)
                || (parsed == 4 && !level.as_u64().is_some_and(|n| (1..=6).contains(&n)))
                || (parsed != 4 && !level.is_null())
            {
                return Err("Invalid condition or Exhaustion level.".into());
            }
            expected.insert(id.clone(), level.clone());
            changes.push(Mutation {method:Method::PUT,route:route.into(),body:json!({"characterId":remote.id,"id":parsed,"level":level,"totalHp":remote.max_hp}),expected:expected.clone().into()});
        }
        return Ok(changes);
    }
    // Only accept the exact group shape supplied by the provider.
    let old = current.as_object().ok_or("Invalid baseline.")?;
    if body.keys().collect::<Vec<_>>() != old.keys().collect::<Vec<_>>() {
        return Err("Combat stat fields do not match the sheet.".into());
    }
    for (field, value) in &body {
        let n = integer(value, field)?;
        if key == "death" && n > 3 {
            return Err("Death save counts must be zero to three.".into());
        }
        if key == "hp"
            && field == "removedHitPoints"
            && n > remote.max_hp
            && old.get(field) != Some(value)
        {
            return Err("Current HP must be between zero and maximum HP.".into());
        }
        if ["id", "entityTypeId"].contains(&field.as_str()) && old.get(field) != Some(value) {
            return Err("Resource identity cannot change.".into());
        }
        // D&D Beyond may not delete an item at quantity 0, or may. Splat does not find out.
        if key.starts_with("item/") && field == "quantity" && n < 1 && old.get(field) != Some(value)
        {
            return Err("Quantity must be at least 1. Remove an item on D&D Beyond.".into());
        }
    }
    // Currency and items have one route for each field. Each write is read back on its own.
    if key == "currency" || key.starts_with("item/") {
        let mut expected = old.clone();
        let mut changes = Vec::new();
        for (field, value) in &body {
            if old.get(field) == Some(value) {
                continue;
            }
            expected.insert(field.clone(), value.clone());
            let (route, body) = if key == "currency" {
                let coin = COINS
                    .iter()
                    .find(|(f, ..)| f == field)
                    .ok_or("Unknown coin.")?
                    .1;
                (
                    format!("/inventory/currency/{coin}"),
                    json!({"characterId":remote.id,"amount":value,"destinationEntityId":remote.id,"destinationEntityTypeId":CHARACTER_ENTITY_TYPE}),
                )
            } else {
                let id = &old["id"];
                match field.as_str() {
                    "quantity" => (
                        "/inventory/item/quantity".into(),
                        json!({"characterId":remote.id,"id":id,"quantity":value}),
                    ),
                    "charges" => (
                        "/inventory/item/charge".into(),
                        json!({"characterId":remote.id,"id":id,"charges":value}),
                    ),
                    _ => return Err("Unsupported item field.".into()),
                }
            };
            changes.push(Mutation {
                method: Method::PUT,
                route,
                body,
                expected: expected.clone().into(),
            });
        }
        return Ok(changes);
    }
    body.insert("characterId".into(), remote.id.into());
    Ok(vec![Mutation {
        method: Method::PUT,
        route: route.into(),
        body: body.into(),
        expected: target.clone(),
    }])
}
trait Transport {
    fn read(&mut self) -> Result<Remote, String>;
    fn write(&mut self, mutation: &Mutation) -> Result<(), String>;
}
struct Live {
    session: Session,
    client: Client,
    id: String,
    campaign: String,
    active: Arc<AtomicBool>,
}
impl Transport for Live {
    fn read(&mut self) -> Result<Remote, String> {
        if !self.active.load(Ordering::SeqCst) {
            return Err("Sync stopped.".into());
        }
        let record =
            crate::party_sync::fetch(&self.client, &self.session, &self.id, &self.campaign)
                .map_err(|e| e.message)?;
        let mut remote = Remote::from_raw(
            self.id.parse().map_err(|_| "Invalid character ID.")?,
            record.stat("max_hp").ok_or("Missing maximum HP.")?,
            &record.source.raw,
        )?;
        remote.attach(record);
        Ok(remote)
    }
    fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
        if !self.active.load(Ordering::SeqCst) {
            return Err("Sync stopped before writing.".into());
        }
        let response = self
            .session
            .authorize(
                self.client
                    .request(mutation.method.clone(), format!("{BASE}{}", mutation.route)),
            )?
            .json(&mutation.body)
            .send()
            .map_err(|_| {
                "Write response was not received. Reading the sheet again before any retry."
                    .to_owned()
            })?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(match status {
                401 | 403 => {
                    "D&D Beyond denied this write. Reconnect and check character edit permission."
                }
                400 => "D&D Beyond rejected the change; the sheet may have changed elsewhere.",
                429 => "D&D Beyond is limiting writes. Refresh later before retrying.",
                _ => "D&D Beyond could not confirm the write.",
            }
            .into());
        }
        let mut bytes = Vec::new();
        response
            .take(1024 * 1024)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read the write response.")?;
        let response: Value =
            serde_json::from_slice(&bytes).map_err(|_| "Unexpected write response.")?;
        if response["success"] != true {
            return Err("D&D Beyond did not accept the change.".into());
        }
        Ok(())
    }
}
struct Outcome {
    remote: Remote,
    blocked: BTreeMap<String, String>,
}
/// A read can issue writes only for these groups. Reuse the same test in the
/// stop review. The read itself may still find a conflict and prevent a write.
fn outbound<'a>(
    baseline: Option<&'a Remote>,
    desired: &'a Groups,
    blocked: &'a BTreeSet<String>,
    read_only: bool,
) -> impl Iterator<Item = (&'a Remote, &'a String, &'a Value)> {
    let baseline = baseline.filter(|last| !read_only && last.can_edit);
    desired.iter().filter_map(move |(key, target)| {
        let last = baseline?;
        (last.groups.get(key) != Some(target) && !blocked.contains(key))
            .then_some((last, key, target))
    })
}

fn exchange(
    transport: &mut impl Transport,
    baseline: Option<&Remote>,
    desired: &Groups,
    blocked: &BTreeSet<String>,
    read_only: bool,
) -> Result<Outcome, String> {
    let mut remote = transport.read()?;
    let mut problems = BTreeMap::new();
    // The DM may have kept a value in Splat only. Regaining permission
    // calls for a comparison in accept(), never a write on this read.
    for (baseline, key, target) in outbound(baseline, desired, blocked, read_only) {
        if remote.groups.get(key) == Some(target) {
            continue;
        }
        if remote.groups.get(key) != baseline.groups.get(key)
            || (key == "hp" && baseline.max_hp != remote.max_hp)
        {
            problems.insert(
                key.clone(),
                "Changed on D&D Beyond since your edit. Choose which values to keep.".into(),
            );
            continue;
        }
        // A sheet this session cannot edit: the run keeps its value, and nothing goes.
        if !remote.can_edit {
            continue;
        }
        let changes = match mutations(&remote, key, target) {
            Ok(v) => v,
            Err(e) => {
                problems.insert(key.clone(), e);
                continue;
            }
        };
        for change in changes {
            let sent = transport.write(&change);
            remote = transport.read()?;
            if remote.groups.get(key) != Some(&change.expected) {
                problems.insert(key.clone(),sent.err().unwrap_or_else(||"The read-back did not confirm this change. Review the current sheet before retrying.".into()));
                break;
            }
        }
    }
    Ok(Outcome {
        remote,
        blocked: problems,
    })
}
/// Whether D&D Beyond took a sheet action. `None` when the reply was an ordinary exchange.
type ActionResult = Option<Result<(), String>>;
/// Send one sheet action between two reads. It is never sent again by itself: if its result
/// is uncertain, the DM checks the sheet first.
fn act(
    transport: &mut impl Transport,
    action: &SheetAction,
) -> Result<(Outcome, ActionResult), String> {
    let name = action.name();
    let remote = transport
        .read()
        .map_err(|e| format!("Splat did not send the {name}. {e}"))?;
    let outcome = |remote| Outcome {
        remote,
        blocked: BTreeMap::new(),
    };
    let mutation = if remote.can_edit {
        action.mutation(&remote)
    } else {
        Err("This sign-in cannot edit this character on D&D Beyond.".into())
    };
    let mutation = match mutation {
        Ok(m) => m,
        Err(e) => {
            return Ok((
                outcome(remote),
                Some(Err(format!("Splat did not send the {name}. {e}"))),
            ));
        }
    };
    let sent = transport.write(&mutation);
    let remote = transport.read().map_err(|_| {
        format!("D&D Beyond may have taken the {name}, but Splat could not read the sheet again. Check the sheet before you try again.")
    })?;
    Ok((
        outcome(remote),
        Some(sent.map_err(|e| {
            format!("Splat could not confirm the {name}. {e} Check the sheet on D&D Beyond before you try again.")
        })),
    ))
}
/// The one lock of each character's sheet: a sync's exchange and a sheet action sent outside a
/// sync ([`send_once`]) never talk to one sheet at the same time.
fn character_lock(id: &str) -> Result<Arc<Mutex<()>>, String> {
    static LOCKS: OnceLock<Mutex<BTreeMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    Ok(LOCKS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Sync lock unavailable.")?
        .entry(id.to_owned())
        .or_default()
        .clone())
}

/// What a sheet action sent outside a sync did ([`send_once`]): whether D&D Beyond took it, in
/// the words of [`act`], and the sheet as read after it, when it could be read.
#[derive(Debug)]
pub struct SentOnce {
    pub taken: Result<(), String>,
    pub record: Option<EntitySnapshot>,
}

/// One sheet action on its way to one character outside a sync. Its answer comes once.
pub struct Sending {
    epoch: u64,
    campaign: String,
    receiver: mpsc::Receiver<SentOnce>,
    /// Test builds never reach D&D Beyond: a test gives the answer itself
    /// ([`Sending::simulate_answer`]).
    #[cfg(any(test, feature = "test-support"))]
    simulated: mpsc::Sender<SentOnce>,
}

impl Sending {
    /// The answer, once it came. A thread that ended without one is an answer too: D&D Beyond
    /// may have taken the action, so the words say to check the sheet.
    pub fn answer(&self, connection: Option<(u64, &str)>) -> Option<SentOnce> {
        let reply = if connection == Some((self.epoch, &self.campaign)) {
            self.receiver.try_recv()
        } else {
            // The rest may already have gone. Retire its reply as unconfirmed.
            Err(mpsc::TryRecvError::Disconnected)
        };
        match reply {
            Ok(sent) => Some(sent),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(SentOnce {
                taken: Err(
                    "Splat could not confirm it. Check the sheet on D&D Beyond before you try again."
                        .into(),
                ),
                record: None,
            }),
        }
    }

    /// D&D Beyond's answer in a test build, which never reaches it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_answer(&self, sent: SentOnce) {
        let _ = self.simulated.send(sent);
    }
}

/// Send `action` once to character `id` of `campaign`, outside a running sync (a rest for the
/// party, or for one player from the DM screen): read the sheet, send the action, read the sheet
/// again ([`act`]), under the character's lock ([`character_lock`]). It is never sent again by
/// itself. `waker` asks for a frame when the answer comes. Test builds send nothing.
pub fn send_once(
    session: Session,
    campaign: String,
    id: String,
    action: SheetAction,
    waker: crate::state_context::Waker,
) -> Sending {
    let (tx, receiver) = mpsc::channel();
    let sending = Sending {
        epoch: session.epoch(),
        campaign: campaign.clone(),
        receiver,
        #[cfg(any(test, feature = "test-support"))]
        simulated: tx,
    };
    #[cfg(any(test, feature = "test-support"))]
    let _ = (id, action, waker);
    #[cfg(not(any(test, feature = "test-support")))]
    {
        std::thread::spawn(move || {
            let sent = (|| {
                let lock = character_lock(&id)?;
                let _guard = lock
                    .lock()
                    .map_err(|_| "Character sync lock unavailable.")?;
                let client = Client::builder()
                    .timeout(Duration::from_secs(20))
                    .redirect(Policy::none())
                    .build()
                    .map_err(|_| "Could not create the sync client.")?;
                let mut live = Live {
                    session,
                    client,
                    id,
                    campaign,
                    active: Arc::new(AtomicBool::new(true)),
                };
                Ok::<_, String>(send_with(&mut live, &action))
            })()
            .unwrap_or_else(|error| SentOnce {
                taken: Err(format!("Splat did not send the {}. {error}", action.name())),
                record: None,
            });
            let _ = tx.send(sent);
            waker.request_repaint();
        });
    }
    sending
}

/// [`send_once`]'s work on its thread, over any transport.
#[cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, reason = "test builds send nothing; the unit tests call it")
)]
fn send_with(transport: &mut impl Transport, action: &SheetAction) -> SentOnce {
    match act(transport, action) {
        Ok((outcome, taken)) => SentOnce {
            taken: taken.unwrap_or(Ok(())),
            record: outcome.remote.record,
        },
        Err(error) => SentOnce {
            taken: Err(error),
            record: None,
        },
    }
}

/// The typed action travels back with its confirmation, so the owner can distinguish
/// a successful long rest from a normal read or a change to another resource.
type Reply = Result<(Outcome, Option<Result<SheetAction, String>>), String>;

struct Exchange {
    baseline: Option<Remote>,
    desired: Groups,
    blocked: BTreeSet<String>,
    read_only: bool,
    action: Option<SheetAction>,
}

impl Exchange {
    fn send(self, wire: &mut impl Transport) -> Reply {
        match self.action {
            Some(action) => act(wire, &action)
                .map(|(outcome, result)| (outcome, result.map(|taken| taken.map(|()| action)))),
            None => exchange(
                wire,
                self.baseline.as_ref(),
                &self.desired,
                &self.blocked,
                self.read_only,
            )
            .map(|outcome| (outcome, None)),
        }
    }
}

struct Pending {
    receiver: mpsc::Receiver<Reply>,
    /// All values as they stood at the start of the read, for comparison on reply.
    sent: Groups,
    /// Only those the request can send.
    writes: BTreeSet<String>,
}

/// A sheet action's way to D&D Beyond (#1099): asked for, then sent with one exchange. Each
/// end has its words in the panel (`CombatSync::move_action`, the one function for its moves).
#[derive(Debug, Default)]
enum ActionState {
    #[default]
    Idle,
    /// The DM asked for it; the next exchange takes it.
    Queued(SheetAction),
    /// It went with the exchange in flight (its name, for the message).
    Sent(&'static str),
}

/// A snapshot for the stop dialog. Pause new exchanges until the answer.
/// A request which has left Splat can still finish while the DM decides.
#[derive(Default)]
pub struct StopSync {
    pub changes: Vec<String>,
    pub queued: Vec<String>,
    pub sent: Vec<String>,
}

impl StopSync {
    pub fn review<'a>(sheets: impl Iterator<Item = (String, &'a CombatSync)>) -> Option<Self> {
        let mut changes = Vec::new();
        let mut queued = Vec::new();
        let mut sent = Vec::new();
        for (name, sync) in sheets {
            if sync.pending_changes() {
                changes.push(name.clone());
            }
            match &sync.action {
                ActionState::Queued(action) => queued.push(format!("{name} · {}", action.name())),
                ActionState::Sent(action) => sent.push(format!("{name} · {action}")),
                ActionState::Idle if sync.writing() => sent.push(format!("{name} · sheet update")),
                ActionState::Idle => {}
            }
        }
        (!(changes.is_empty() && queued.is_empty() && sent.is_empty())).then_some(Self {
            changes,
            queued,
            sent,
        })
    }
}

/// A move of the sheet action (`CombatSync::move_action`).
enum ActionMove {
    /// The DM asked for it (`request`, which checks first that nothing waits).
    Queue(SheetAction),
    /// The next exchange takes it: it is sent once, whatever the result.
    Send,
    /// The exchange came back: what D&D Beyond said of the action, if it went.
    Replied(Option<Result<(), String>>),
    /// The exchange failed: the action's result is that failure.
    Lost(String),
    /// Sync stopped: an action that waits is dropped, and one in flight is not heard back.
    Stop,
}
/// The sync states the brief names. Each has a word and an icon on the participant row.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SyncState {
    Off,
    FirstRead,
    Matching,
    Pending,
    Conflict,
    ReadOnly,
    Error,
    /// The session ended under a running sync. It needs a connection and `Start combat sync`.
    Stopped,
    /// Sync is off, and this row has a change it has not sent.
    NotSent,
}

const SESSION_LOST: &str = "The D&D Beyond sign-in ended, so this sync stopped. Changes since then are kept in Splat and have not been sent. Connect in Settings. Combat sync then starts again if it was on. Splat reads the sheet first, and asks before it replaces a value you changed.";
/// Groups the run holds as its own values, so a saved run keeps them.
const KEPT_BY_THE_RUN: [&str; 3] = ["hp", "death", "conditions"];
const DIFFER_AFTER_READ: &str =
    "Splat and D&D Beyond differ, and you changed this while sync was off. Choose which to keep.";

/// A sheet with this damage and nothing else recorded. Test builds cannot read a live one.
#[cfg(any(test, feature = "test-support"))]
fn simulated_sheet(character: u64, max_hp: i64, damage: i64, can_edit: bool) -> Remote {
    Remote::from_raw(
        character,
        max_hp,
        &json!({"id":character,"canEdit":can_edit,"removedHitPoints":damage,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[]}),
    )
    .expect("simulated sheet")
}

/// The choices for a rest, in the panel, before it goes.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum RestForm {
    /// Confirmation only. There is no entered value to recover.
    #[serde(skip)]
    Restore { full: bool },
    Short {
        hit_dice: BTreeMap<u64, i64>,
        /// Unfinished words belong to this sheet and class. They are never sent.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        rejected: BTreeMap<u64, String>,
        reset_max_hp_bonus: bool,
    },
    Long {
        reset_max_hp_bonus: bool,
        reduce_exhaustion: bool,
    },
}
impl RestForm {
    fn into_action(self) -> Option<SheetAction> {
        Some(match self {
            Self::Restore { full } => SheetAction::RestoreLife { full },
            Self::Short {
                hit_dice,
                rejected,
                reset_max_hp_bonus,
            } if rejected.is_empty() => SheetAction::ShortRest {
                hit_dice,
                reset_max_hp_bonus,
            },
            Self::Short { .. } => return None,
            Self::Long {
                reset_max_hp_bonus,
                reduce_exhaustion,
            } => SheetAction::LongRest {
                reset_max_hp_bonus,
                reduce_exhaustion,
            },
        })
    }
}
/// What happened to the last sheet action, as the panel says it.
#[derive(Clone, Debug, PartialEq)]
enum ActionNotice {
    /// D&D Beyond took it (the action's name, `long rest`). This message goes at the next read.
    Taken(&'static str),
    /// It did not go, or Splat could not confirm it. This message stays until the DM closes it.
    Failed(String),
}

/// The sync panel of the character on show: the one owner of a sheet action's result. A new
/// action replaces the result; another character, a stop or the close icon ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPanel;

crate::design::results::result_scope!(SyncPanel, ());

impl crate::design::results::Kept for ActionNotice {
    type Owner = SyncPanel;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        // Another character, the next read after a success, `request`: `end_action_notice`.
        owner_changed: crate::design::results::OwnerChanged::Ends,
        disk_changed: crate::design::results::DiskChanged::Stays,
        // Its close icon uses it up.
        press: crate::design::results::Press::Use,
    };
    fn owner(&self) -> SyncPanel {
        SyncPanel
    }
}

/// What the DM pressed in the sheet pane's footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncPress {
    /// The close icon of the sheet action's result.
    Dismiss,
}

/// A failed sheet action: the words D&D Beyond or the sync gave (outside words).
struct ActionFailed<'a>(&'a str);

impl crate::design::outcome::Fault for ActionFailed<'_> {
    fn severity(&self) -> crate::design::outcome::Severity {
        crate::design::outcome::Severity::NotSaved
    }
    #[allow(
        clippy::disallowed_methods,
        reason = "a failed sheet action says D&D Beyond’s or the sync’s own words"
    )]
    fn cause(&self) -> crate::design::outcome::Sentence {
        crate::design::outcome::Sentence::outside(self.0)
            .unwrap_or(crate::sentence!("The sheet action did not go."))
    }
}

/// One sync conflict, as `CombatSync::conflict_rows` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictRow {
    /// The value group's key, for `use_remote` and `keep_local`.
    pub key: String,
    /// `HP conflict`.
    pub title: String,
    /// The sheet's words about it.
    pub message: String,
    /// The value in Splat and on D&D Beyond, in words.
    pub splat: String,
    pub beyond: String,
    /// The two choices' words.
    pub use_label: String,
    pub keep_label: String,
    /// Why neither choice works now (a sheet read is running).
    pub busy: Option<&'static str>,
    /// Why Keep does not work now.
    pub keep_blocked: Option<&'static str>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct SheetEdits {
    values: Groups,
    names: BTreeMap<String, String>,
    max_hp: i64,
}

impl SheetEdits {
    pub(crate) fn descriptions(&self) -> Vec<String> {
        self.values
            .iter()
            .map(|(key, value)| {
                if key == "hp" {
                    return format!(
                        "HP {} · Temp HP {}",
                        fraction(current_hp(value, self.max_hp), self.max_hp),
                        value["temporaryHitPoints"]
                    );
                }
                let label = self
                    .names
                    .get(key)
                    .map_or_else(|| group_label(key), String::as_str);
                format!("{label}: {}", describe(key, Some(value), self.max_hp))
            })
            .collect()
    }
}

#[derive(Default)]
pub struct CombatSync {
    draft_editor: splat_content::recovery::Editor,
    pub enabled: bool,
    scope: Option<(u64, String, String)>,
    remote: Option<Remote>,
    desired: Sheet,
    blocked: BTreeMap<String, String>,
    pending: Option<Pending>,
    gate: Option<Arc<AtomicBool>>,
    next: Option<Instant>,
    changed: Option<Instant>,
    refresh_only: bool,
    pub error: Option<String>,
    pub updated: bool,
    /// A conflict choice made by the DM, consumed by the run as a named undo step.
    pub chose_remote: bool,
    session_lost: bool,
    /// The last sheet values read before this sync was started again. What the run changed
    /// since then is the DM's own, and the next first read must not replace it unasked.
    matched: Option<Groups>,
    /// Unsent values the run does not hold itself, such as spell slots. They last until the
    /// next first read, where a difference asks. They are not in a saved run.
    unsent: SheetEdits,
    /// A first read arrived, and the run has not compared it with its values yet.
    first_read: bool,
    /// The sheet action the DM asked for, on its way (`ActionState`, moved by `move_action`).
    action: ActionState,
    /// What happened to the last sheet action: one kept result, with the order its action took.
    action_notice: crate::design::Results<SyncPanel, ActionNotice>,
    /// A rest the DM is setting up in the panel, before they send it.
    rest_form: Option<RestForm>,
    /// Unsent HP, death saves and conditions also last until the next first read. A run holds
    /// those itself. The Party page does not, so without this they would be lost there.
    keeps_all_unsent: bool,
    /// Never talks to D&D Beyond. It only shows the state it was given.
    #[cfg(any(test, feature = "test-support"))]
    simulated: bool,
}
impl Drop for CombatSync {
    fn drop(&mut self) {
        if let Some(gate) = &self.gate {
            gate.store(false, Ordering::SeqCst);
        }
    }
}
impl CombatSync {
    /// A sync in a state test builds cannot read from a live sheet. It only shows that.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulated_state(state: SyncState, character: u64, max_hp: i64, damage: i64) -> Self {
        let mut sync = Self::default();
        sync.simulated = true;
        sync.enabled = state != SyncState::Off;
        if matches!(state, SyncState::FirstRead | SyncState::Off) {
            return sync;
        }
        let read = simulated_sheet(character, max_hp, damage, state != SyncState::ReadOnly);
        *sync.desired.write() = read.groups.clone();
        sync.remote = Some(read);
        match state {
            SyncState::Pending => {
                sync.desired.write().get_mut("hp").expect("HP group")["removedHitPoints"] =
                    (damage + 1).into();
            }
            SyncState::Conflict => {
                sync.desired.write().get_mut("hp").expect("HP group")["removedHitPoints"] =
                    (damage + 4).into();
                let mut changed = sync.remote.clone().expect("matching sheet");
                changed.groups.get_mut("hp").expect("HP group")["removedHitPoints"] =
                    (damage + 9).into();
                sync.accept_read(changed);
            }
            SyncState::Error => {
                sync.error = Some("Could not read this character from D&D Beyond.".into());
            }
            _ => {}
        }
        sync
    }

    /// The state after a refresh finds that D&D Beyond and Splat changed the same HP.
    /// Test builds cannot read a live sheet, so a visual test shows the panel this way.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulated_conflict(character: u64, max_hp: i64, damage: i64) -> Self {
        Self::simulated_state(SyncState::Conflict, character, max_hp, damage)
    }

    pub fn stop(&mut self) {
        if let Some(gate) = &self.gate {
            gate.store(false, Ordering::SeqCst);
        }
        if self.writing() {
            // The DM may already have stepped back to the old number while its
            // replacement was on the wire. Remember that last choice too.
            self.keep_unsent();
        }
        self.move_action(ActionMove::Stop);
        self.pending = None;
        self.gate = None;
        self.enabled = false;
        if self.session_lost {
            self.session_lost = false;
            self.error = None;
        }
        // Keep an unfinished rest form with this character. Only a submitted
        // action is cancelled above, and starting sync never submits the form.
    }
    /// Why a sheet action cannot go now, or `None` when it can.
    pub fn action_blocker(&self) -> Option<&'static str> {
        if !self.ready() {
            Some("Wait for the first sheet read.")
        } else if self.read_only() {
            Some("This sign-in cannot edit this character on D&D Beyond.")
        } else if self.busy() || !matches!(self.action, ActionState::Idle) {
            Some("Wait for the current sheet read.")
        } else if !self.blocked.is_empty() {
            Some("Settle the conflicts first.")
        } else if self.dirty() {
            Some("Wait until your changes reach D&D Beyond.")
        } else {
            None
        }
    }
    /// Send a sheet action with the next exchange, once. The DM asked for it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn request(&mut self, action: SheetAction) -> Result<(), &'static str> {
        self.queue_action(action)
    }

    fn queue_action(&mut self, action: SheetAction) -> Result<(), &'static str> {
        if let Some(reason) = self.action_blocker() {
            return Err(reason);
        }
        self.move_action(ActionMove::Queue(action));
        self.end_action_notice();
        Ok(())
    }
    /// The one move of the sheet action, and the words of each end: D&D Beyond took it, it
    /// failed, sync stopped before it went (dropped), or sync stopped before Splat heard back.
    /// It gives the action to send for `Send`.
    fn move_action(&mut self, to: ActionMove) -> Option<SheetAction> {
        use ActionState::{Idle, Queued, Sent};
        let (next, end, send) = match (std::mem::take(&mut self.action), to) {
            (Idle, ActionMove::Queue(action)) => (Queued(action), None, None),
            (Queued(action), ActionMove::Send) => (Sent(action.name()), None, Some(action)),
            (Sent(name), ActionMove::Replied(Some(Ok(())))) => {
                (Idle, Some(ActionNotice::Taken(name)), None)
            }
            (Sent(_), ActionMove::Replied(Some(Err(error))) | ActionMove::Lost(error)) => {
                (Idle, Some(ActionNotice::Failed(error)), None)
            }
            (Sent(_), ActionMove::Replied(None)) => (Idle, None, None),
            // A rest that has not gone does not go later, when sync starts again.
            (Queued(action), ActionMove::Stop) => (
                Idle,
                Some(ActionNotice::Failed(format!(
                    "Sync stopped. The {} did not go to D&D Beyond.",
                    action.name()
                ))),
                None,
            ),
            // A rest on its way may have reached D&D Beyond. Splat will not hear back.
            (Sent(name), ActionMove::Stop) => (
                Idle,
                Some(ActionNotice::Failed(format!(
                    "Sync stopped before Splat heard back about the {name}. Check the sheet on D&D Beyond before you try again."
                ))),
                None,
            ),
            // Any other move leaves it as it is: an exchange with no action came back, or a
            // second action was asked for while one waits (`request` refuses that first).
            (state, _) => (state, None, None),
        };
        self.action = next;
        if let Some(end) = end {
            self.action_notice.record(end);
        }
        send
    }
    /// Each class's hit dice, from the last read.
    pub fn hit_dice(&self) -> &[HitDice] {
        self.remote.as_ref().map_or(&[], |r| &r.hit_dice)
    }
    /// The session ended. This sync stops, and says so until the DM starts it again.
    pub fn session_ended(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        if self.simulated {
            return;
        }
        if self.enabled {
            self.stop();
            self.error = Some(SESSION_LOST.into());
            self.session_lost = true;
        }
    }
    pub fn session_lost(&self) -> bool {
        self.session_lost
    }
    /// Changes D&D Beyond has not confirmed: on their way, or stranded with sync off. A read
    /// with nothing to send does not count, or sync that is always on would hold a close.
    pub fn unconfirmed(&self) -> bool {
        !self.read_only()
            && ((self.enabled && (self.writing() || self.dirty() || !self.blocked.is_empty()))
                || self.stranded())
    }
    /// Work that still needs attention, including values a close would lose
    /// while reconnecting or after the sheet stops accepting writes.
    pub fn pending_changes(&self) -> bool {
        self.unconfirmed() || self.unsent_only_here()
    }
    /// A one-time action has no edited value, but its owner must still wait
    /// for the reply or explicitly stop the request.
    pub fn pending_work(&self) -> bool {
        self.awaiting_action() || self.pending_changes()
    }
    pub fn blocks_close(&self) -> bool {
        self.awaiting_action() || (self.unconfirmed() && !self.stranded())
    }
    /// This session cannot edit the sheet, so a value that differs is the run's own to keep.
    pub fn read_only(&self) -> bool {
        self.remote.as_ref().is_some_and(|remote| !remote.can_edit)
    }
    pub fn keep_all_unsent(&mut self) {
        self.keeps_all_unsent = true;
    }
    fn writing(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| !pending.writes.is_empty())
    }
    /// Sync is off, by the session or by the DM, and these changes have not gone.
    pub fn stranded(&self) -> bool {
        !self.enabled && self.dirty() && !self.read_only()
    }
    /// Off, with a read to compare the run's values with.
    pub fn stopped_after_read(&self) -> bool {
        !self.enabled && self.remote.is_some()
    }
    /// Closing loses these edits even while sync is on. Between a restart and the first
    /// read they live in `unsent`, until the sheet confirms them or shows a conflict.
    pub fn unsent_only_here(&self) -> bool {
        self.unsent_keys().next().is_some()
    }
    pub fn unsent_group_names(&self) -> Vec<String> {
        self.unsent_keys().map(|key| self.group_name(key)).collect()
    }
    fn unsent_keys(&self) -> impl Iterator<Item = &String> {
        // Losing permission to write does not save outstanding edits.
        self.unsent.values.keys().chain(
            self.only_here()
                .map(|(key, _)| key)
                .filter(|key| !self.unsent.values.contains_key(*key)),
        )
    }
    pub fn hp_conflicts_only(&self) -> bool {
        self.blocked.keys().all(|key| key == "hp")
    }
    pub fn hp_conflict(&self) -> bool {
        self.enabled && self.blocked.contains_key("hp")
    }
    fn only_here(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.desired.iter().filter(|(key, value)| {
            let differs = self.remote.as_ref().and_then(|r| r.groups.get(*key)) != Some(*value);
            // Even for a field the run saves, reverting to the last match
            // while another value is on its way is a separate edit.
            let reverted = !differs
                && (self.blocked.contains_key(*key)
                    || self.pending.as_ref().is_some_and(|p| {
                        p.writes.contains(*key) && p.sent.get(*key) != Some(*value)
                    }));
            reverted
                || (differs && (self.keeps_all_unsent || !KEPT_BY_THE_RUN.contains(&key.as_str())))
                || (self.keeps_all_unsent && self.blocked.contains_key(*key))
        })
    }
    fn keep_unsent(&mut self) {
        self.unsent = self.sheet_edits().unwrap_or_default();
    }
    /// The DM's edits only. Neither a live sheet, a request nor its credentials
    /// belong in a local draft.
    pub(crate) fn sheet_edits(&self) -> Option<SheetEdits> {
        let mut edits = self.unsent.clone();
        for (key, value) in self.only_here() {
            edits.values.insert(key.clone(), value.clone());
            edits.names.insert(key.clone(), self.group_name(key));
        }
        if let Some(max) = self.max_hp() {
            edits.max_hp = max;
        }
        (!edits.values.is_empty()).then_some(edits)
    }
    pub(crate) fn restore_edits(&mut self, edits: SheetEdits) {
        self.unsent = edits;
        // Only accept() may move these into the editor, as conflicts after
        // a fresh read. An old or already running read cannot authorize a write.
        if self.enabled {
            self.start();
        }
    }
    pub(crate) fn discard_edits(&mut self) {
        self.unsent = SheetEdits::default();
        self.blocked.clear();
        *self.desired.write() = self
            .remote
            .as_ref()
            .map(|r| r.groups.clone())
            .unwrap_or_default();
    }
    pub fn awaiting_action(&self) -> bool {
        !matches!(self.action, ActionState::Idle)
    }
    /// When the fight ends the sheet editor closes, but an uncertain action
    /// still needs to be shown with the character who requested it.
    pub fn failed_action(&self) -> bool {
        matches!(self.notice(), Some(ActionNotice::Failed(_)))
    }
    /// A lost reply fails both the action and its exchange. Show that reason once,
    /// but keep a later read error beside the action until the DM dismisses it.
    pub fn separate_error(&self) -> Option<&str> {
        self.error.as_deref().filter(
            |error| !matches!(self.notice(), Some(ActionNotice::Failed(words)) if words == *error),
        )
    }
    /// A failed background read has no unconfirmed write or one-shot action to review.
    pub fn read_failed(&self) -> bool {
        self.enabled && self.error.is_some() && !self.dirty() && !self.failed_action()
    }
    pub(crate) fn has_work(&self) -> bool {
        self.busy() || self.pending_work()
    }
    pub(crate) fn retain_for_party(&self) -> bool {
        self.has_work()
            || self.preparing_rest()
            || self.notice().is_some()
            || (self.enabled && self.error.is_some())
    }
    /// What D&D Beyond last confirmed.
    pub fn confirmed(&self) -> Option<&Groups> {
        self.remote.as_ref().map(|remote| &remote.groups)
    }
    /// Let this sync react to the session, as a real one does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stop_simulating(&mut self) {
        self.simulated = false;
    }
    pub fn ready(&self) -> bool {
        self.enabled && self.remote.is_some()
    }
    pub fn state(&self) -> SyncState {
        if self.enabled && !self.blocked.is_empty() {
            SyncState::Conflict
        } else if self.stranded() || (!self.enabled && self.unsent_only_here()) {
            SyncState::NotSent
        } else if self.session_lost {
            SyncState::Stopped
        } else if self.error.is_some() {
            SyncState::Error
        } else if !self.enabled {
            SyncState::Off
        } else {
            match &self.remote {
                None => SyncState::FirstRead,
                Some(remote) if !remote.can_edit => SyncState::ReadOnly,
                Some(_) if self.writing() || self.dirty() || self.awaiting_action() => {
                    SyncState::Pending
                }
                Some(_) => SyncState::Matching,
            }
        }
    }
    /// Test builds have no session, and `tick` stops sync without one. Keep it on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn keep_without_connection(&mut self) {
        self.simulated = true;
    }
    #[cfg(not(any(test, feature = "test-support")))]
    pub fn keep_without_connection(&mut self) {}
    /// Turn sync on. It reads the sheet before it writes anything.
    pub fn start(&mut self) {
        // Recovery can restart a sheet during a read. Retire its worker,
        // receiver and any submitted action before a new read can start.
        self.stop();
        self.enabled = true;
        self.keep_unsent();
        if let Some(remote) = self.remote.take() {
            self.matched = Some(remote.groups);
        }
        self.desired.write().clear();
        self.blocked.clear();
        self.next = None;
        self.error = None;
        self.session_lost = false;
    }
    /// A read may be in progress while a new local edit waits for the next exchange.
    pub fn progress(&self) -> Option<&'static str> {
        if self.writing() || matches!(self.action, ActionState::Sent(_)) {
            Some("Waiting for confirmation")
        } else if self.busy() {
            Some("Reading…")
        } else if self.state() == SyncState::Pending {
            Some("Sending changes…")
        } else {
            None
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|r| r.groups != *self.desired)
    }
    pub fn record(&self) -> Option<&EntitySnapshot> {
        if self.enabled {
            self.remote.as_ref()?.record.as_ref()
        } else {
            None
        }
    }
    pub fn max_hp(&self) -> Option<i64> {
        self.remote.as_ref().map(|r| r.max_hp)
    }
    pub fn values(&self) -> &Groups {
        &self.desired
    }
    /// A number that changes whenever `values` or `confirmed` may have changed: every write of
    /// the values and every new read of the sheet bumps it. A reader that prepares words from
    /// both keeps them until it changes (R-1, round 29).
    pub fn values_revision(&self) -> u64 {
        self.desired.revision
    }
    pub fn set_group(&mut self, key: &str, value: Value) {
        if self.ready() && self.desired.contains_key(key) && self.desired.get(key) != Some(&value) {
            self.desired.write().insert(key.into(), value);
            self.changed = Some(Instant::now());
        }
    }
    /// Returns true only on the tick that confirms this sheet's long rest.
    pub fn tick(
        &mut self,
        ctx: &StateContext,
        session: Option<Session>,
        campaign: &str,
        id: &str,
    ) -> bool {
        // Run fixtures set their own reads. Party tests use the real scope
        // and pending reply path, with the transport replaced below.
        #[cfg(any(test, feature = "test-support"))]
        if self.simulated || !self.keeps_all_unsent {
            return false;
        }
        // Its words and unsent changes stay until the DM starts it again.
        if self.session_lost {
            return false;
        }
        let scope = (
            session.as_ref().map_or(0, Session::epoch),
            campaign.to_owned(),
            id.to_owned(),
        );
        if self.scope.as_ref() != Some(&scope) {
            self.enter_scope(scope);
        }
        let Some(session) = session else {
            self.stop();
            return false;
        };
        if !self.enabled {
            if self.pending.is_some() {
                self.stop();
            }
            return false;
        }
        let long_rest = self.poll_exchange();
        let pending_edits = self.dirty()
            && !self.read_only()
            && self.desired.iter().any(|(k, v)| {
                !self.blocked.contains_key(k)
                    && self.remote.as_ref().and_then(|r| r.groups.get(k)) != Some(v)
            });
        let due = self.next.is_none_or(|t| t <= Instant::now())
            || matches!(self.action, ActionState::Queued(_))
            || (pending_edits
                && self
                    .changed
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(500)));
        if self.pending.is_none() && due {
            if cfg!(any(test, feature = "test-support")) {
                #[cfg(test)]
                if let Some(mut wire) = ctx.take(tests::NETWORK.with((campaign, id))) {
                    self.dispatch(|request| {
                        let (sender, receiver) = mpsc::channel();
                        let result = request.send(&mut wire);
                        ctx.set(tests::REPLY.with(id), (wire, sender, result));
                        receiver
                    });
                }
                return long_rest;
            }
            let id = id.to_owned();
            let campaign = campaign.to_owned();
            let gate = Arc::new(AtomicBool::new(true));
            self.gate = Some(gate.clone());
            self.dispatch(|request| {
                ctx.background(move || {
                    let lock = character_lock(&id)?;
                    let _guard = lock
                        .lock()
                        .map_err(|_| "Character sync lock unavailable.")?;
                    let client = Client::builder()
                        .timeout(Duration::from_secs(20))
                        .redirect(Policy::none())
                        .build()
                        .map_err(|_| "Could not create the sync client.")?;
                    let mut live = Live {
                        session,
                        client,
                        id,
                        campaign,
                        active: gate,
                    };
                    request.send(&mut live)
                })
            });
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        long_rest
    }

    /// Settle this request against both the sent value and the latest local edit.
    /// A failed read-back does not tell us which value reached the sheet.
    fn poll_exchange(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        let result = match pending.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Combat sync stopped unexpectedly.".into())
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some(pending);
                return false;
            }
        };
        let sent = pending.sent;
        let mut long_rest = false;
        let had_action = matches!(self.action, ActionState::Sent(_));
        match result {
            Ok((outcome, taken)) => {
                self.accept(outcome, &sent);
                // A success says so until the next read. An error stays until closed.
                if !had_action && matches!(self.notice(), Some(ActionNotice::Taken(_))) {
                    self.end_action_notice();
                }
                long_rest = matches!(taken, Some(Ok(SheetAction::LongRest { .. })));
                self.move_action(ActionMove::Replied(taken.map(|result| result.map(drop))));
            }
            Err(error) => {
                self.move_action(ActionMove::Lost(error.clone()));
                self.error = Some(error);
                if let Some(remote) = &self.remote {
                    for (key, value) in self.desired.iter() {
                        if remote.groups.get(key) != Some(value) || sent.get(key) != Some(value) {
                            self.blocked.insert(
                                key.clone(),
                                "Write status is uncertain. Refresh and review before retrying."
                                    .into(),
                            );
                        }
                    }
                }
            }
        }
        self.next = Some(
            Instant::now()
                + if self.error.is_some() {
                    Duration::from_secs(60)
                } else {
                    INTERVAL
                },
        );
        long_rest
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_read_error(&mut self, error: &str) {
        assert!(!self.busy() && !self.awaiting_action());
        self.check_now();
        self.simulate_failure(error);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_lost_action(&mut self) {
        assert!(matches!(self.action, ActionState::Queued(_)));
        self.simulate_failure(
            "No reply about the rest. Check the sheet on D&D Beyond before trying again.",
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_failure(&mut self, error: &str) -> Option<SheetAction> {
        let mut sent = None;
        self.dispatch(|request| {
            sent = request.action;
            let (sender, receiver) = mpsc::channel();
            let _ = sender.send(Err(error.into()));
            receiver
        });
        self.poll_exchange();
        sent
    }

    /// Freeze the values once per exchange. The same owner keeps the receiver
    /// and the values to compare when the answer arrives.
    fn dispatch(&mut self, send: impl FnOnce(Exchange) -> mpsc::Receiver<Reply>) {
        let request = Exchange {
            baseline: self.remote.clone(),
            desired: self.desired.clone(),
            blocked: self.blocked.keys().cloned().collect(),
            read_only: std::mem::take(&mut self.refresh_only),
            action: self.move_action(ActionMove::Send),
        };
        let sent = request.desired.clone();
        let writes = outbound(
            request.baseline.as_ref(),
            &sent,
            &request.blocked,
            request.read_only || request.action.is_some(),
        )
        .map(|(_, key, _)| key.clone())
        .collect();
        self.pending = Some(Pending {
            receiver: send(request),
            sent,
            writes,
        });
    }

    /// A new session or character starts clean, apart from what was last matched: that is
    /// how the next read can tell the DM's changes from the sheet's.
    fn enter_scope(&mut self, scope: (u64, String, String)) {
        let enabled = self.enabled;
        let keeps_all_unsent = self.keeps_all_unsent;
        // What this character's sheet held says nothing about another character's.
        let same_character = self
            .scope
            .as_ref()
            .is_none_or(|old| old.1 == scope.1 && old.2 == scope.2);
        self.keep_unsent();
        let unsent = std::mem::take(&mut self.unsent);
        let matched = self
            .remote
            .take()
            .map(|remote| remote.groups)
            .or_else(|| self.matched.take());
        self.stop();
        let rest = self.rest_form.take();
        let notice = std::mem::take(&mut self.action_notice);
        *self = Self::default();
        self.enabled = enabled;
        self.keeps_all_unsent = keeps_all_unsent;
        self.scope = Some(scope);
        if same_character {
            self.matched = matched;
            self.unsent = unsent;
            self.action_notice = notice;
            self.rest_form = rest;
        }
    }
    /// True once for each first read, for the run to compare with its own values.
    pub fn take_first_read(&mut self) -> bool {
        std::mem::take(&mut self.first_read)
    }
    pub fn take_matched(&mut self) -> Option<Groups> {
        self.matched.take()
    }
    /// The run's value and the sheet's differ, and the DM changed the run's: their choice.
    pub fn hold_conflict(&mut self, key: &str, local: Value) {
        self.desired.write().insert(key.into(), local);
        self.blocked.insert(key.into(), DIFFER_AFTER_READ.into());
    }
    /// A change the DM recorded while sync was off. It cannot be sent yet, and it counts.
    pub fn note_while_stopped(&mut self, key: &str, local: Value) {
        if let Some(held) = self.unsent.values.get_mut(key) {
            *held = local.clone();
        }
        self.desired.write().insert(key.into(), local);
    }
    pub fn use_remote(&mut self, key: &str) {
        self.chose_remote = true;
        self.updated = true;
        if let Some(value) = self.remote.as_ref().and_then(|r| r.groups.get(key)) {
            self.desired.write().insert(key.to_owned(), value.clone());
        } else {
            self.desired.write().remove(key);
        }
        self.blocked.remove(key);
    }
    pub fn keep_local(&mut self, key: &str) {
        self.blocked.remove(key);
        self.changed = None;
        self.next = None;
    }
    /// A read from D&D Beyond, with the sheet's HP. Test builds have no route to a live one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_read(&mut self, character: u64, max_hp: i64, damage: i64) {
        self.accept_read(simulated_sheet(character, max_hp, damage, true));
    }
    /// A read of a sheet given in full, in D&D Beyond's own fields.
    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_sheet(&mut self, character: u64, max_hp: i64, sheet: &Value) {
        self.accept_read(Remote::from_raw(character, max_hp, sheet).expect("simulated sheet"));
    }
    /// Hold a real pending read across frames, then return the same sheet.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_read(&mut self) -> impl FnOnce(&mut Self) + use<> {
        assert!(self.ready() && !self.busy() && !self.awaiting_action());
        let remote = self.remote.clone().unwrap();
        let (sender, receiver) = mpsc::channel();
        self.dispatch(|_| receiver);
        move |sync| {
            let pending = sync.pending.take().expect("the pending read");
            drop(sender);
            sync.accept(
                Outcome {
                    remote,
                    blocked: BTreeMap::new(),
                },
                &pending.sent,
            );
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    fn accept_read(&mut self, remote: Remote) {
        let sent = self.desired.clone();
        self.accept(
            Outcome {
                remote,
                blocked: BTreeMap::new(),
            },
            &sent,
        );
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn conflict_keys(&self) -> Vec<String> {
        self.blocked.keys().cloned().collect()
    }
    fn accept(&mut self, outcome: Outcome, sent: &Groups) {
        let initial = self.remote.is_none();
        self.first_read |= initial;
        let previous = self
            .remote
            .as_ref()
            .map(|r| r.groups.clone())
            .unwrap_or_default();
        for (key, value) in &outcome.remote.groups {
            let local = self.desired.get(key).cloned();
            let unchanged = local.as_ref() == sent.get(key);
            if initial
                || (unchanged
                    && !outcome.blocked.contains_key(key)
                    && !self.blocked.contains_key(key)
                    && (previous.get(key) == sent.get(key) || sent.get(key) == Some(value)))
            {
                self.desired.write().insert(key.clone(), value.clone());
            } else if local.as_ref() == Some(value) {
                self.blocked.remove(key);
            } else if self.read_only() && outcome.remote.can_edit {
                self.blocked.insert(
                    key.clone(),
                    "This sheet is editable again. Choose which values to keep.".into(),
                );
            } else if previous.get(key) != Some(value)
                && previous.get(key) != local.as_ref()
                && sent.get(key) != Some(value)
                && !outcome.blocked.contains_key(key)
            {
                self.blocked.insert(
                    key.clone(),
                    "Splat and D&D Beyond both changed this. Choose which to keep.".into(),
                );
            }
        }
        // Removed resources are a conflict if an edit is pending, never a write to an old ID.
        for key in previous
            .keys()
            .filter(|k| !outcome.remote.groups.contains_key(*k))
        {
            if self.desired.get(key) != previous.get(key) {
                self.blocked.insert(
                    key.clone(),
                    "This resource is no longer on the sheet.".into(),
                );
            } else {
                self.desired.write().remove(key);
            }
        }
        self.blocked.extend(outcome.blocked);
        // Back from a stop: an unsent value the sheet does not have is the DM's to settle.
        for (key, value) in std::mem::take(&mut self.unsent).values {
            if outcome.remote.groups.get(&key) != Some(&value) {
                self.hold_conflict(&key, value);
            }
        }
        self.remote = Some(outcome.remote);
        // A new read can add or drop the items and resources the wells measure.
        self.desired.touch();
        self.error = None;
        self.updated = true;
    }
    /// Each conflict as a view in any toolkit shows it: its title, the sheet's words, both
    /// values, and the two choices with their words and reasons.
    pub fn conflict_rows(&self) -> Vec<ConflictRow> {
        let max = self.max_hp().unwrap_or(0);
        let busy = self
            .busy()
            .then_some("Wait for the current sheet read.")
            .or_else(|| {
                self.error
                    .as_ref()
                    .map(|_| "Wait for a fresh sheet read before choosing.")
            });
        let read_only = self.read_only();
        self.blocked
            .iter()
            .map(|(key, message)| {
                let sheet = self.remote.as_ref().and_then(|r| r.groups.get(key));
                let writable = read_only
                    || self
                        .remote
                        .as_ref()
                        .is_some_and(|r| r.can_edit && r.groups.contains_key(key));
                ConflictRow {
                    key: key.clone(),
                    title: format!("{} conflict", self.group_name(key)),
                    message: message.clone(),
                    splat: describe(key, self.desired.get(key), max),
                    beyond: describe(key, sheet, max),
                    use_label: if sheet.is_none() {
                        format!(
                            "Discard {} in Splat",
                            describe(key, self.desired.get(key), max)
                        )
                    } else {
                        format!(
                            "Use {} in Splat",
                            short_value(key, sheet, self.desired.get(key), max)
                        )
                    },
                    keep_label: {
                        let value = short_value(key, self.desired.get(key), sheet, max);
                        if read_only {
                            format!("Keep {value} in Splat only")
                        } else {
                            format!("Send {value} to D&D Beyond")
                        }
                    },
                    busy,
                    keep_blocked: busy.or((!writable)
                        .then_some("This sign-in cannot edit this character on D&D Beyond.")),
                }
            })
            .collect()
    }
    /// Round 26: a sync action's result (a rest taken, or why it failed), in the footer of the
    /// sheet pane. It lives until its close icon, the next action or another character. A taken
    /// action is a kept result (its store gives its order); a failed one is a reason, and stays
    /// until its close icon. Give the pane's press to `footer_press`.
    pub fn footer_messages<'f>(
        &self,
        frame: &'f crate::design::outcome::PaneFrame,
        messages: &mut crate::design::outcome::Messages<'f, SyncPress>,
    ) {
        use crate::design::outcome::{Choice, FaultMessage, Lost, MessageChoice, Said};
        let dismiss = || Choice::new(MessageChoice::Dismiss(Lost::Nothing), SyncPress::Dismiss);
        let Some(shown) = self.action_notice.get(&SyncPanel) else {
            return;
        };
        match shown.value() {
            ActionNotice::Failed(words) => {
                messages.outcome(FaultMessage::new(&ActionFailed(words)).choice(dismiss()));
            }
            ActionNotice::Taken(_) => {
                messages.kept(shown.outcome(frame, |notice| {
                    let name = match notice {
                        ActionNotice::Taken(name) => name,
                        ActionNotice::Failed(_) => "action",
                    };
                    Said::new(crate::sentence!(
                        "D&D Beyond took the {}. The values below are the sheet’s new values.",
                        name
                    ))
                    .choice(dismiss())
                    .into()
                }));
            }
        }
    }

    /// The sheet pane's footer press: the close icon ends the result it was drawn with.
    pub fn footer_press(&mut self, pressed: Option<crate::design::outcome::Press<SyncPress>>) {
        let Some(crate::design::outcome::Press {
            id: SyncPress::Dismiss,
            ticket,
        }) = pressed
        else {
            return;
        };
        match ticket {
            // A taken action's line: its own entry, or nothing when a newer one replaced it.
            Some(ticket) => {
                let _ = self.action_notice.use_press_by(ticket);
            }
            // A failed action's line is a reason with no ticket: it was this frame's notice.
            None => self.end_action_notice(),
        }
    }

    /// The last sheet action's result, if any.
    fn notice(&self) -> Option<&ActionNotice> {
        self.action_notice
            .get(&SyncPanel)
            .map(|shown| shown.value())
    }

    /// The action's result ends: its close icon was pressed.
    pub fn end_action_notice(&mut self) {
        self.action_notice.owner_changed(&SyncPanel);
    }
    /// The conflict heading for a group: its name on the sheet, where it has one.
    fn group_name(&self, key: &str) -> String {
        match self.remote.as_ref().and_then(|r| r.labels.get(key)) {
            Some(name) if key.starts_with("creature/") => format!("{name} HP"),
            Some(name) => name.clone(),
            None => group_label(key).into(),
        }
    }
}
/// Current HP from the HP group, never below 0.
fn current_hp(hp: &Value, max_hp: i64) -> i64 {
    (max_hp - hp["removedHitPoints"].as_i64().unwrap_or(0)).max(0)
}
pub use crate::design::fraction;

fn describe(key: &str, value: Option<&Value>, max_hp: i64) -> String {
    let Some(value) = value else {
        return "Unavailable".into();
    };
    match key {
        "hp" => format!(
            "{} HP, {} temporary HP",
            fraction(current_hp(value, max_hp), max_hp),
            value["temporaryHitPoints"]
        ),
        "death" => format!(
            "{} successes, {} failures",
            value["successCount"], value["failCount"]
        ),
        "conditions" => {
            let names: Vec<_> = CONDITIONS
                .iter()
                .filter_map(|(id, name)| {
                    value.get(id.to_string()).map(|level| {
                        if *id == 4 {
                            format!("{name} {level}")
                        } else {
                            (*name).into()
                        }
                    })
                })
                .collect();
            if names.is_empty() {
                "None".into()
            } else {
                names.join(", ")
            }
        }
        "slots" | "pact" => value
            .as_object()
            .map(|slots| {
                slots
                    .iter()
                    .map(|(level, count)| {
                        format!("Level {}: {count} spent", level.trim_start_matches("level"))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        "inspiration" => {
            if value["inspiration"] == true {
                "Inspiration".into()
            } else {
                "No inspiration".into()
            }
        }
        "hp_bonus" => format!(
            "{} maximum HP",
            signed(value["bonusHitPoints"].as_i64().unwrap_or(0))
        ),
        "currency" => COINS
            .iter()
            .map(|(field, ..)| format!("{} {field}", value[field]))
            .collect::<Vec<_>>()
            .join(", "),
        key if key.starts_with("item/") => match value.get("charges") {
            Some(charges) => format!("Quantity {}, {charges} charges spent", value["quantity"]),
            None => format!("Quantity {}", value["quantity"]),
        },
        key if key.starts_with("creature/") => format!(
            "{} damage taken, {} temporary HP",
            value["removedHitPoints"], value["temporaryHitPoints"]
        ),
        _ => format!("{} uses spent", value["uses"]),
    }
}
/// A whole number with its sign, with a true minus.
fn signed(n: i64) -> String {
    if n < 0 {
        format!("−{}", n.unsigned_abs())
    } else {
        format!("+{n}")
    }
}
/// Keep a single changed value prominent even when its wire group contains many fields.
fn short_value(key: &str, value: Option<&Value>, other: Option<&Value>, max_hp: i64) -> String {
    let (Some(value), Some(other)) = (value, other) else {
        return describe(key, value, max_hp);
    };
    match key {
        "hp" if value["temporaryHitPoints"] == other["temporaryHitPoints"] => {
            format!("{} HP", fraction(current_hp(value, max_hp), max_hp))
        }
        "hp" if value["removedHitPoints"] == other["removedHitPoints"] => {
            format!("{} temp HP", value["temporaryHitPoints"])
        }
        "hp" => format!(
            "{} HP + {} temp HP",
            current_hp(value, max_hp),
            value["temporaryHitPoints"]
        ),
        "slots" | "pact" | "currency" => {
            let changes = value
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(field, count)| other.get(field.as_str()) != Some(*count))
                .map(|(field, count)| match field.strip_prefix("level") {
                    Some(level) => format!("L{level} {count} spent"),
                    None => format!("{count} {field}"),
                })
                .collect::<Vec<_>>();
            if changes.is_empty() {
                describe(key, Some(value), max_hp)
            } else {
                changes.join(", ")
            }
        }
        _ => describe(key, Some(value), max_hp),
    }
}

fn group_label(key: &str) -> &str {
    match key {
        "hp" => "HP",
        "death" => "Death saves",
        "conditions" => "Conditions",
        "slots" => "Spell slots",
        "pact" => "Pact slots",
        "inspiration" => "Inspiration",
        "hp_bonus" => "Maximum HP modifier",
        "currency" => "Coins",
        key if key.starts_with("item/") => "Item",
        key if key.starts_with("creature/") => "Companion HP",
        _ => "Limited-use resource",
    }
}

#[path = "combat_sync/view.rs"]
pub mod view;

#[cfg(test)]
mod tests {
    use super::*;
    fn remote() -> Remote {
        Remote::from_raw(123,30,&json!({"id":123,"canEdit":true,"removedHitPoints":5,"temporaryHitPoints":3,"deathSaves":{"successCount":0,"failCount":0},"conditions":[{"id":11,"level":null}],"spellSlots":[{"level":1,"used":1},{"level":2,"used":2}],"pactMagic":[{"level":2,"used":1}],"actions":{"class":[{"id":8,"entityTypeId":9,"name":"Second Wind","limitedUse":{"numberUsed":1}}]},"classSpells":[{"spells":[{"id":20,"entityTypeId":21,"definition":{"id":999,"entityTypeId":998,"name":"Gift spell"},"limitedUse":{"numberUsed":0}}]}]})).unwrap()
    }
    use crate::state_context::Slot;
    pub(super) const NETWORK: Slot<Fake> = Slot::new("test-sheet");
    pub(super) const REPLY: Slot<(Fake, mpsc::Sender<Reply>, Reply)> = Slot::new("test-reply");
    pub(super) struct Fake {
        remote: Remote,
        writes: Vec<Mutation>,
        failure_after_apply: bool,
        read_count: usize,
    }
    impl Fake {
        fn new(remote: Remote) -> Self {
            Self {
                remote,
                writes: Vec::new(),
                failure_after_apply: false,
                read_count: 0,
            }
        }
    }
    /// For exchanges that must stop before sending any mutation, even a rejected one.
    struct ReadsOnly(Fake);

    impl ReadsOnly {
        fn new(remote: Remote) -> Self {
            Self(Fake::new(remote))
        }
    }

    impl Transport for ReadsOnly {
        fn read(&mut self) -> Result<Remote, String> {
            self.0.read()
        }

        fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
            panic!("unexpected write to {}", mutation.route)
        }
    }

    impl Transport for Fake {
        fn read(&mut self) -> Result<Remote, String> {
            self.read_count += 1;
            if let Some(record) = self.remote.record.take() {
                self.remote.attach(record);
            }
            Ok(self.remote.clone())
        }
        fn write(&mut self, m: &Mutation) -> Result<(), String> {
            self.writes.push(m.clone());
            let key = match m.route.as_str() {
                "/life/hp/damage-taken" => "hp".into(),
                "/life/death-saves" => "death".into(),
                "/spell/slots" => "slots".into(),
                "/spell/pact-magic" => "pact".into(),
                "/condition" => "conditions".into(),
                "/action/limited-use" => {
                    format!("limited/{}/{}", m.body["entityTypeId"], m.body["id"])
                }
                "/character/inspiration" => "inspiration".into(),
                "/life/hp/bonus" => "hp_bonus".into(),
                "/inventory/item/quantity" | "/inventory/item/charge" => {
                    format!("item/{}", m.body["id"])
                }
                "/creature/hp" => format!("creature/{}", m.body["id"]),
                route if route.starts_with("/inventory/currency/") => "currency".into(),
                // A sheet action changes what D&D Beyond's rules say. The fake keeps the sheet.
                "/character/rest/short" | "/character/rest/long" | "/life/restore" => {
                    return if self.failure_after_apply {
                        Err("Timeout after send".into())
                    } else {
                        Ok(())
                    };
                }
                _ => panic!("Unexpected route"),
            };
            self.remote.groups.insert(key, m.expected.clone());
            if self.failure_after_apply {
                Err("Timeout after send".into())
            } else {
                Ok(())
            }
        }
    }
    #[test]
    fn party_delivers_delayed_replies_to_their_own_sheets() {
        use crate::party::Party;
        use crate::party_sync::{Member, StoredSheet};
        use crate::test_support::sheets::{HEROES, REMOTE_CAMPAIGN};
        use splat_campaign::campaign::Campaign;

        let folder = tempfile::tempdir().unwrap();
        let mut campaign = Campaign::local(uuid::Uuid::new_v4(), "Test", folder.path().to_owned());
        campaign.dndbeyond_campaign_id = Some(REMOTE_CAMPAIGN.into());
        let (a, b) = (HEROES[0].id, HEROES[1].id);
        for (first, last) in [(a, b), (b, a)] {
            let ctx = StateContext::new();
            let mut party = Party::default();
            let login =
                crate::auth::Login::new(1, crate::auth::Credentials::for_test(INTERVAL, INTERVAL));
            let tick = |party: &mut Party| party.sync(&ctx, Some(&campaign), Some(&login), true);
            tick(&mut party);
            party.reader.wait_for_load();
            tick(&mut party);
            let release = |id: &str| {
                let (wire, tx, outcome) = ctx.take(REPLY.with(id)).expect("a delayed reply");
                assert!(tx.send(outcome).is_ok(), "the original owner still listens");
                wire
            };
            for (hero, damage) in [(&HEROES[0], 5), (&HEROES[1], 14)] {
                let id = hero.id;
                let record = hero.snapshot().unwrap();
                let mut read = simulated_sheet(id.parse().unwrap(), 62, 2, true);
                read.record = Some(record.clone());
                party.reader.members.push(Member {
                    id: id.into(),
                    name: record.definition.splat_name.clone(),
                    level: None,
                });
                party
                    .reader
                    .sheets
                    .insert(id.into(), StoredSheet::live(record));
                party.choose(id.to_owned());
                ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), Fake::new(read));
                tick(&mut party);
                let wire = release(id);
                assert!(wire.writes.is_empty(), "the first exchange only reads");
                tick(&mut party);
                let owner = party.selected_owner().unwrap();
                let sync = party.editor_mut(owner).unwrap();
                assert_eq!(sync.scope.as_ref().unwrap().2, id);
                sync.set_group(
                    "hp",
                    json!({"removedHitPoints":damage,"temporaryHitPoints":0}),
                );
                ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), wire);
                tick(&mut party);
            }
            party.choose(a.to_owned());
            // A roster refresh can give two pending sheets the same new name.
            let mut roster = party.reader.members.clone();
            for member in &mut roster {
                member.name = "Ash".into();
            }
            party.reader.simulate_roster(roster);
            // Switch both times before the normal write delay. Neither edit
            // has gone yet. The next pass must start both writes.
            std::thread::sleep(Duration::from_millis(500));
            tick(&mut party);
            assert!(party.combat_for(a).unwrap().busy() && party.combat_for(b).unwrap().busy());
            assert_eq!(party.pending_sheets().count(), 2);
            for sheet in party.pending_sheets() {
                assert!(
                    sheet.name.starts_with("Ash"),
                    "review uses the refreshed name"
                );
                assert!(
                    sheet.name.contains(&sheet.owner.character.to_string()),
                    "distinguish namesakes"
                );
            }
            assert_eq!(
                party.combat().unwrap().values()["hp"]["removedHitPoints"],
                5
            );
            let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
            party.recover(&mut drafts);
            party.request_combat_sync(false);
            let review = party.stopping.as_ref().unwrap();
            assert_eq!(review.changes.len(), 2);
            assert_eq!(review.sent.len(), 2);
            assert!(review.queued.is_empty());
            for id in [a, b] {
                assert!(review.sent.iter().any(|line| line.contains(id)));
            }
            party.answer_stop(false);
            let mut corrected = party.sheet(a).unwrap().clone();
            corrected.definition.splat_name = "Ember".into();
            party.take_read(corrected);
            party.request_combat_sync(false);
            let review = party.stopping.as_ref().unwrap();
            assert!(
                review.changes.iter().any(|name| name == "Ember")
                    && review.changes.iter().any(|name| name == "Ash"),
                "stopping sync uses the new sheet name without waiting for the roster"
            );
            party.answer_stop(false);
            for id in [first, last] {
                let wire = release(id);
                let character = id.parse::<u64>().unwrap();
                let damage = if id == a { 5 } else { 14 };
                assert!(matches!(wire.writes.as_slice(), [write]
                    if write.body["characterId"] == character
                        && write.body["removedHitPoints"] == damage));
                tick(&mut party);
                assert_eq!(party.reader.selected.as_deref(), Some(a));
                assert_eq!(party.pending_sheets().count(), usize::from(id == first));
                assert_eq!(party.sheet(id).unwrap().source.character_id, id);
                assert_eq!(
                    party.sheet(id).unwrap().initial.hp,
                    if id == a { 57 } else { 48 }
                );
                assert_eq!(
                    party.combat().unwrap().values()["hp"]["removedHitPoints"],
                    5
                );
                assert_eq!(party.sync_holds(id), None);
            }
            assert!(!party.unconfirmed());
            // A confirmed long rest, even after changing selection, replaces only
            // its own character's carried HP. An uncertain reply changes neither.
            let fight = uuid::Uuid::new_v4();
            let (mira, ash) = (
                party.sheet(a).unwrap().definition.splat_id,
                party.sheet(b).unwrap().definition.splat_id,
            );
            let mut tonight = crate::party::Tonight::new(0, false);
            tonight.after_fight(
                fight,
                "Bridge",
                BTreeMap::from([(mira, (4, 0)), (ash, (8, 1))]),
            );
            party.set_tonight(Some(tonight.clone()));
            let owner = party.selected_owner().unwrap();
            let confirmed = first == a;
            let sync = party.editor_mut(owner).unwrap();
            let mut wire = Fake::new(sync.remote.clone().unwrap());
            wire.failure_after_apply = !confirmed;
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, a)), wire);
            sync.open_rest(true);
            sync.take_rest().unwrap();
            assert!(!tick(&mut party));
            party.choose(b.to_owned());
            let sent = release(a);
            assert!(
                matches!(sent.writes.as_slice(), [write] if write.route == "/character/rest/long")
            );
            assert_eq!(tick(&mut party), confirmed);
            let carry = party.set_tonight(Some(tonight)).unwrap();
            assert_eq!(carry.values.contains_key(&mira), !confirmed);
            assert_eq!(carry.values.get(&ash), Some(&(8, 1)));
            assert!(!tick(&mut party), "a reply changes starting HP only once");
            party.choose(a.to_owned());
            // Reopen the snapshot from before either reply. Both sheets still
            // have their old values. Even a writable sheet needs a decision.
            drafts.restart();
            if first == b {
                // Older copies could stop just one sheet. Either stop becomes
                // a stop for both, including the one chosen at startup.
                let editor = splat_content::recovery::Editor::default();
                let (claim, old) = drafts
                    .claim::<Vec<Value>>(&editor, splat_content::recovery::Kind::PARTY_SHEET_EDITS);
                let mut old = old.unwrap();
                assert_eq!(old.len(), 2);
                old[1]["stopped"] = true.into();
                claim.update(&mut drafts, old);
                drafts.restart();
            }
            party.recover(&mut drafts);
            for id in [a, b] {
                let remote = simulated_sheet(id.parse().unwrap(), 62, 2, id == a);
                ctx.set(NETWORK.with((REMOTE_CAMPAIGN, id)), Fake::new(remote));
            }
            if first == b {
                tick(&mut party);
                assert!(!party.combat_sync());
                for id in [a, b] {
                    let sync = party.combat_for(id).unwrap();
                    assert!(!sync.enabled && !sync.busy() && sync.pending_changes());
                }
                party.request_combat_sync(true);
            }
            tick(&mut party);
            for id in [last, first] {
                assert!(release(id).writes.is_empty());
                tick(&mut party);
                let sync = party.combat_for(id).unwrap();
                assert_eq!(sync.read_only(), id == b);
                assert_eq!(sync.conflict_keys(), ["hp"]);
                assert_eq!(
                    sync.values()["hp"]["removedHitPoints"],
                    if id == a { 5 } else { 14 }
                );
            }
            assert_eq!(party.pending_sheets().count(), 2);

            // Keep in Splat only. Whether the next read runs automatically
            // or by Read now, permission alone cannot send the edit.
            party.choose(b.to_owned());
            let owner = party.selected_owner().unwrap();
            let sync = party.editor_mut(owner).unwrap();
            sync.keep_local("hp");
            assert_eq!(sync.state(), SyncState::ReadOnly);
            if first == b {
                sync.check_now();
            }
            assert!(party.can_discard(owner));
            party.choose(a.to_owned());
            let writable = simulated_sheet(b.parse().unwrap(), 62, 2, true);
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, b)), Fake::new(writable));
            tick(&mut party);
            let wire = release(b);
            assert!(wire.writes.is_empty(), "the DM chose to keep this locally");
            assert!(!party.can_discard(owner));
            tick(&mut party);
            assert_eq!(party.combat_for(b).unwrap().conflict_keys(), ["hp"]);
            party.choose(b.to_owned());
            party.editor_mut(owner).unwrap().keep_local("hp");
            ctx.set(NETWORK.with((REMOTE_CAMPAIGN, b)), wire);
            tick(&mut party);
            let wire = release(b);
            assert!(
                matches!(wire.writes.as_slice(), [write] if write.body["removedHitPoints"] == 14)
            );
            tick(&mut party);
            assert!(!party.combat_for(b).unwrap().pending_changes());
            assert_eq!(party.combat_for(a).unwrap().conflict_keys(), ["hp"]);
        }
    }

    #[test]
    fn displayed_fractions_use_one_compact_form() {
        let hp = serde_json::json!({"removedHitPoints": 8, "temporaryHitPoints": 3});
        assert_eq!(describe("hp", Some(&hp), 62), "54/62 HP, 3 temporary HP");
        let before = serde_json::json!({"removedHitPoints": 0, "temporaryHitPoints": 3});
        assert_eq!(short_value("hp", Some(&hp), Some(&before), 62), "54/62 HP");
        let changed = serde_json::json!({"removedHitPoints": 0, "temporaryHitPoints": 0});
        assert_eq!(
            short_value("hp", Some(&hp), Some(&changed), 62),
            "54 HP + 3 temp HP"
        );
    }

    #[test]
    fn a_sheet_this_session_cannot_edit_keeps_the_runs_value_and_holds_nothing_up() {
        let mut read_only = remote();
        read_only.can_edit = false;
        let mut sync = CombatSync::default();
        sync.enabled = true;
        sync.remote = Some(read_only.clone());
        *sync.desired.write() = read_only.groups.clone();
        sync.desired.write().get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        assert!(sync.dirty());
        assert!(
            !sync.unconfirmed(),
            "nothing is on its way, so a close can go"
        );
        assert_eq!(sync.state(), SyncState::ReadOnly);
        // A read leaves it alone.
        let sent = sync.desired.clone();
        sync.accept(
            Outcome {
                remote: read_only.clone(),
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
        assert!(sync.blocked.is_empty());
        // The sheet changes too: the DM chooses, and can keep their value here.
        let mut changed = read_only;
        changed.groups.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
        sync.accept(
            Outcome {
                remote: changed.clone(),
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(sync.state(), SyncState::Conflict);
        sync.keep_local("hp");
        sync.accept(
            Outcome {
                remote: changed,
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(sync.state(), SyncState::ReadOnly);
        assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
    }
    #[test]
    fn unsent_values_stay_with_their_character() {
        let mut sync = CombatSync::default();
        sync.keep_all_unsent();
        sync.enabled = true;
        sync.enter_scope((1, "1".into(), "123".into()));
        sync.remote = Some(remote());
        *sync.desired.write() = remote().groups;
        sync.desired.write().get_mut("slots").unwrap()["level1"] = 9.into();
        sync.enter_scope((1, "1".into(), "456".into()));
        assert!(
            sync.unsent.values.is_empty(),
            "these are the other character's"
        );
        assert_eq!(sync.take_matched(), None);
    }
    #[test]
    fn the_party_page_keeps_an_unsent_hp_change_across_a_restart() {
        for can_edit in [true, false] {
            let mut sync = CombatSync::default();
            sync.keep_all_unsent();
            sync.enabled = true;
            sync.remote = Some(remote());
            *sync.desired.write() = remote().groups;
            sync.desired.write().get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
            sync.stop();
            sync.start();
            let waiting = sync.pending_changes();
            let mut sheet = remote();
            sheet.can_edit = can_edit;
            sync.accept_read(sheet);
            assert_eq!(sync.conflict_keys(), ["hp"]);
            assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
            assert_eq!(
                (waiting, sync.pending_changes()),
                (true, true),
                "the edit needs review before the first read and after losing permission"
            );
            sync.use_remote("hp");
            assert!(!sync.pending_changes());
        }
    }
    #[test]
    fn reconnecting_keeps_an_edit_to_a_removed_resource_until_review() {
        let mut sync = CombatSync::default();
        sync.start();
        sync.accept_read(remote());
        let mut slots = sync.values()["slots"].clone();
        slots["level1"] = 2.into();
        sync.set_group("slots", slots.clone());
        sync.stop();
        sync.start();
        let mut sheet = remote();
        sheet.groups.remove("slots");
        sync.accept_read(sheet);
        assert_eq!(sync.conflict_keys(), ["slots"]);
        assert_eq!(sync.values()["slots"], slots);
        assert!(sync.conflict_rows()[0].keep_blocked.is_some());
        assert!(sync.unsent_only_here());
        sync.use_remote("slots");
        assert!(sync.conflict_keys().is_empty());
        assert!(!sync.unsent_only_here());
    }
    #[test]
    fn exact_hp_payload_preserves_untouched_damage_when_only_temp_hp_changes() {
        let r = remote();
        let mut desired = r.groups.clone();
        desired.get_mut("hp").unwrap()["temporaryHitPoints"] = 7.into();
        let mut fake = Fake::new(r.clone());
        let outcome = exchange(&mut fake, Some(&r), &desired, &BTreeSet::new(), false).unwrap();
        assert_eq!(
            fake.writes
                .iter()
                .map(|write| &write.body)
                .collect::<Vec<_>>(),
            [&json!({"characterId":123,"removedHitPoints":5,"temporaryHitPoints":7})]
        );
        assert_eq!(fake.read_count, 2);
        assert!(outcome.blocked.is_empty());
        assert_eq!(outcome.remote.groups["hp"], desired["hp"]);
    }
    #[test]
    fn hp_exchange_reads_before_sending_and_confirms_with_a_fresh_sheet() {
        enum Call<'a> {
            Read(&'a Remote),
            Write(Result<(), &'static str>),
        }
        use Call::{Read, Write};

        struct TransportScript<'a> {
            case: &'a str,
            calls: std::slice::Iter<'a, Call<'a>>,
        }

        impl Transport for TransportScript<'_> {
            fn read(&mut self) -> Result<Remote, String> {
                let Some(Read(sheet)) = self.calls.next() else {
                    panic!("{}: unexpected read", self.case);
                };
                Ok((**sheet).clone())
            }

            fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
                let Some(Write(answer)) = self.calls.next() else {
                    panic!("{}: unexpected write", self.case);
                };
                assert_eq!(
                    (&mutation.method, mutation.route.as_str(), &mutation.body),
                    (
                        &Method::PUT,
                        "/life/hp/damage-taken",
                        &json!({"characterId": 123, "removedHitPoints": 8, "temporaryHitPoints": 3})
                    ),
                    "{}",
                    self.case
                );
                (*answer).map_err(str::to_owned)
            }
        }

        let last = remote();
        let with_damage = |damage: i64| {
            let mut sheet = last.clone();
            sheet.groups.get_mut("hp").unwrap()["removedHitPoints"] = damage.into();
            sheet
        };
        let applied = with_damage(8);
        let external = with_damage(12);
        let saved_run = with_damage(30);
        let denied = Remote {
            can_edit: false,
            ..last.clone()
        };
        let new_maximum = Remote {
            max_hp: 40,
            ..last.clone()
        };
        let baseline = Some(&last);
        let desired = &applied.groups;
        let empty = BTreeSet::new();
        let clear: &[&str] = &[];
        let conflict: &[&str] = &["hp"];

        let check = |name: &str,
                     baseline,
                     target,
                     forced_read,
                     blocked: &BTreeSet<String>,
                     calls: &[Call<'_>],
                     (expected, new_conflicts): (&Remote, &[&str])| {
            let mut transport = TransportScript {
                case: name,
                calls: calls.iter(),
            };
            let result = exchange(&mut transport, baseline, target, blocked, forced_read)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let fresh = &result.remote;
            assert_eq!(
                (&fresh.groups, fresh.max_hp, fresh.can_edit),
                (&expected.groups, expected.max_hp, expected.can_edit),
                "{name}"
            );
            let conflicts: Vec<_> = result.blocked.keys().map(String::as_str).collect();
            assert_eq!(conflicts.as_slice(), new_conflicts, "{name}");
            assert_eq!(transport.calls.len(), 0, "{name}: missing call");
            result.blocked.into_keys().collect::<BTreeSet<_>>()
        };

        for (name, last_read, target, forced_read) in [
            ("first sync", None, &saved_run.groups, false),
            ("Read now", baseline, desired, true),
            ("regained permission", Some(&denied), desired, false),
        ] {
            check(
                name,
                last_read,
                target,
                forced_read,
                &empty,
                &[Read(&last)],
                (&last, clear),
            );
        }
        check(
            "inbound HP only",
            baseline,
            &last.groups,
            false,
            &empty,
            &[Read(&external)],
            (&external, clear),
        );
        for (name, fresh, conflicts) in [
            ("permission denied", &denied, clear),
            ("competing HP edit", &external, conflict),
            ("changed maximum HP", &new_maximum, conflict),
            ("HP already applied", &applied, clear),
        ] {
            check(
                name,
                baseline,
                desired,
                false,
                &empty,
                &[Read(fresh)],
                (fresh, conflicts),
            );
        }

        let timeout = Err("Timeout after send");
        for (name, reply, fresh, conflicts, recheck) in [
            ("confirmed write", Ok(()), &applied, clear, false),
            ("timeout after application", timeout, &applied, clear, true),
            (
                "timeout without application",
                timeout,
                &last,
                conflict,
                true,
            ),
            (
                "acknowledged but not applied",
                Ok(()),
                &last,
                conflict,
                true,
            ),
        ] {
            let blocked = check(
                name,
                baseline,
                desired,
                false,
                &empty,
                &[Read(&last), Write(reply), Read(fresh)],
                (fresh, conflicts),
            );
            if recheck {
                // Read again without sending the edit a second time.
                check(
                    name,
                    baseline,
                    desired,
                    false,
                    &blocked,
                    &[Read(fresh)],
                    (fresh, clear),
                );
            }
        }
    }
    #[test]
    fn conditions_use_real_ids_level_and_total_hp_with_separate_delete() {
        let r = remote();
        let target = json!({"4":2,"12":null});
        let changes = mutations(&r, "conditions", &target).unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].method, Method::DELETE);
        assert_eq!(changes[0].body, json!({"characterId":123,"id":11}));
        let exhaustion = changes.iter().find(|m| m.body["id"] == 4).unwrap();
        assert_eq!(
            exhaustion.body,
            json!({"characterId":123,"id":4,"level":2,"totalHp":30})
        );
        assert_eq!(changes.last().unwrap().expected, target);
        // The writes go in one order whatever order the target's fields are in.
        let bodies =
            |changes: Vec<Mutation>| changes.into_iter().map(|m| m.body).collect::<Vec<_>>();
        assert_eq!(
            bodies(mutations(&r, "conditions", &json!({"12":null,"4":2})).unwrap()),
            bodies(changes)
        );
        // A run saved by an older build holds its fields in sorted order, not the sheet's.
        assert!(mutations(&r, "death", &json!({"failCount": 1, "successCount": 0})).is_ok());
        assert!(mutations(&r, "conditions", &json!({"4":7})).is_err());
    }
    #[test]
    fn slot_pools_and_resource_mapping_ids_stay_separate() {
        let r = remote();
        assert_eq!(r.groups["slots"]["level2"], 2);
        assert_eq!(r.groups["pact"]["level2"], 1);
        assert!(r.groups.contains_key("limited/21/20"));
        assert!(!r.groups.contains_key("limited/998/999"));
        let mut desired = r.groups.clone();
        desired.get_mut("slots").unwrap()["level1"] = 2.into();
        desired.get_mut("pact").unwrap()["level2"] = 2.into();
        desired.get_mut("limited/21/20").unwrap()["uses"] = 1.into();
        let mut fake = Fake::new(r.clone());
        assert!(
            exchange(&mut fake, Some(&r), &desired, &BTreeSet::new(), false)
                .unwrap()
                .blocked
                .is_empty()
        );
        assert_eq!(fake.writes.len(), 3);
        assert!(
            fake.writes.iter().any(|m| m.route == "/spell/slots"
                && m.body["level2"] == 2
                && m.body["level9"] == 0)
        );
        assert!(fake.writes.iter().any(|m| m.route == "/action/limited-use"
            && m.body["id"] == 20
            && m.body["entityTypeId"] == 21));
    }
    #[test]
    fn null_counters_are_zero_but_missing_or_invalid_values_are_not_invented() {
        let r = Remote::from_raw(
            1,
            20,
            &json!({"id":1,"removedHitPoints":null,"temporaryHitPoints":null,"deathSaves":null}),
        )
        .unwrap();
        assert_eq!(
            r.groups["hp"],
            json!({"removedHitPoints":0,"temporaryHitPoints":0})
        );
        assert_eq!(r.groups["death"], json!({"successCount":0,"failCount":0}));
        let missing = Remote::from_raw(1, 20, &json!({"id":1})).unwrap();
        assert!(!missing.groups.contains_key("hp"));
        assert!(
            Remote::from_raw(
                1,
                20,
                &json!({"id":1,"removedHitPoints":-1,"temporaryHitPoints":0})
            )
            .is_err()
        );
    }
    #[test]
    fn a_restarted_sheet_owns_only_its_new_reply() {
        for late in [false, true] {
            let ctx = StateContext::new();
            let mut sync = CombatSync::default();
            sync.keep_all_unsent();
            sync.start();
            let session = Session::for_test(INTERVAL, INTERVAL);
            let tick = |sync: &mut CombatSync| sync.tick(&ctx, Some(session.clone()), "7", "123");
            let send = |sync: &mut CombatSync, wire| {
                ctx.set(NETWORK.with(("7", "123")), wire);
                sync.next = None;
                tick(sync);
                ctx.take(REPLY.with("123")).expect("a new request")
            };
            let (wire, tx, first) = send(&mut sync, Fake::new(remote()));
            tx.send(first).unwrap();
            tick(&mut sync);
            let hp = |damage| json!({"removedHitPoints":damage,"temporaryHitPoints":3});
            sync.set_group("hp", hp(8));
            let (wire, old, reply) = send(&mut sync, wire);
            sync.set_group("hp", hp(5));
            sync.start();
            let (wire, new, fresh) = send(&mut sync, wire);
            let delayed = || {
                let _ = old.send(reply);
            };
            if late {
                new.send(fresh).unwrap();
                tick(&mut sync);
                delayed();
            } else {
                delayed();
                tick(&mut sync);
                new.send(fresh).unwrap();
            }
            tick(&mut sync);
            assert_eq!(
                (
                    &sync.values()["hp"],
                    sync.conflict_keys(),
                    wire.writes.len()
                ),
                (&hp(5), vec!["hp".to_owned()], 1),
                "only the first edit went, the correction awaits review (late={late})"
            );
        }
    }
    #[test]
    fn response_keeps_newer_edits_and_does_not_conflict_with_own_write() {
        let old = remote();
        let mut sync = CombatSync::default();
        sync.remote = Some(old.clone());
        let mut sent = old.groups.clone();
        sent.insert(
            "hp".into(),
            json!({"removedHitPoints":5,"temporaryHitPoints":0}),
        );
        *sync.desired.write() = sent.clone();
        sync.desired.write().get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        let mut confirmed = old;
        confirmed.groups = sent.clone();
        sync.accept(
            Outcome {
                remote: confirmed,
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(sync.desired["hp"]["removedHitPoints"], 8);
        assert!(sync.blocked.is_empty());
        assert!(sync.dirty());
    }
    #[test]
    fn a_read_with_nothing_to_send_does_not_hold_a_close_and_a_write_does() {
        let old = remote();
        for (lost_reply, restart) in [(false, true), (true, true), (true, false)] {
            let mut sync = CombatSync::default();
            sync.enabled = true;
            *sync.desired.write() = old.groups.clone();
            sync.remote = Some(old.clone());
            sync.dispatch(|_| mpsc::channel().1);
            assert!(sync.busy() && !sync.unconfirmed());
            let mut sent = old.groups.clone();
            sent.get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
            sent.get_mut("slots").unwrap()["level1"] = 2.into();
            *sync.desired.write() = sent.clone();
            sync.check_now();
            sync.dispatch(|_| mpsc::channel().1);
            let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
            assert!(review.sent.is_empty(), "Read now cannot send edits");
            assert_eq!(review.changes, ["Mira"]);
            sync.blocked = ["hp", "slots"]
                .map(|key| (key.to_owned(), "Conflict".into()))
                .into();
            sync.dispatch(|_| mpsc::channel().1);
            assert!(!sync.writing(), "blocked groups cannot go");
            sync.blocked.clear();
            sync.dispatch(|_| mpsc::channel().1);
            assert!(sync.writing(), "this request can send edits");
            assert_eq!(sync.progress(), Some("Waiting for confirmation"));
            *sync.desired.write() = old.groups.clone();
            assert!(sync.unconfirmed(), "the DM's change is on its way");
            // Both values were stepped back while the write was on its way. The
            // earlier values reached the sheet before the fresh read.
            if lost_reply {
                // The fake transport dropped its sender after dispatch.
                sync.poll_exchange();
                assert_eq!(
                    sync.conflict_keys(),
                    ["hp", "slots"],
                    "a failed read-back keeps both corrections"
                );
                assert!(sync.blocks_close(), "both values still need a fresh read");
                assert!(
                    sync.conflict_rows()
                        .iter()
                        .all(|r| r.busy.is_some() && r.keep_blocked.is_some())
                );
            }
            if restart {
                sync.stop();
                sync.start();
            }
            let mut fresh = old.clone();
            fresh.groups = sent;
            sync.accept_read(fresh);
            assert_eq!(sync.conflict_keys(), ["hp", "slots"]);
            assert_eq!(sync.values()["hp"], old.groups["hp"]);
            assert_eq!(sync.values()["slots"], old.groups["slots"]);
        }
    }
    #[test]
    fn a_new_session_keeps_what_was_last_matched() {
        let mut sync = CombatSync::default();
        sync.enabled = true;
        sync.remote = Some(remote());
        let matched = remote().groups;
        sync.enter_scope((2, "1".into(), "123".into()));
        assert_eq!(sync.state(), SyncState::FirstRead);
        assert_eq!(sync.take_matched(), Some(matched.clone()));
        // Started again, then a new session: what was matched still stands.
        sync.remote = Some(remote());
        sync.start();
        sync.enter_scope((3, "1".into(), "123".into()));
        assert_eq!(sync.take_matched(), Some(matched));
    }
    #[test]
    fn refresh_preserves_unsent_edits_and_blocks_external_conflicts() {
        let old = remote();
        let mut sync = CombatSync::default();
        sync.remote = Some(old.clone());
        *sync.desired.write() = old.groups.clone();
        sync.desired.write().get_mut("hp").unwrap()["removedHitPoints"] = 8.into();
        let sent = sync.desired.clone();
        sync.accept(
            Outcome {
                remote: old.clone(),
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(*sync.desired, sent);
        let mut changed = old;
        changed.groups.get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
        sync.accept(
            Outcome {
                remote: changed,
                blocked: BTreeMap::new(),
            },
            &sent,
        );
        assert_eq!(*sync.desired, sent);
        assert!(sync.blocked.contains_key("hp"));
        sync.desired.write().get_mut("hp").unwrap()["removedHitPoints"] = 12.into();
        sync.desired.write().get_mut("hp").unwrap()["temporaryHitPoints"] = 5.into();
        let row = &sync.conflict_rows()[0];
        assert_eq!(row.use_label, "Use 3 temp HP in Splat");
        assert_eq!(row.keep_label, "Send 5 temp HP to D&D Beyond");
        assert_eq!(
            short_value(
                "slots",
                Some(&json!({"level1": 1, "level2": 3})),
                Some(&json!({"level1": 1, "level2": 0})),
                0
            ),
            "L2 3 spent"
        );
    }
    fn full_remote(can_edit: bool) -> Remote {
        Remote::from_raw(
            123,
            30,
            &json!({
                "id": 123, "canEdit": can_edit, "removedHitPoints": 30, "temporaryHitPoints": 0,
                "inspiration": null, "bonusHitPoints": null,
                "currencies": {"cp": 1, "sp": 2, "ep": 0, "gp": 40, "pp": null},
                "inventory": [
                    {"id": 7, "quantity": 20, "definition": {"name": "Arrows"}},
                    {"id": 8, "quantity": 1, "limitedUse": {"maxUses": 7, "numberUsed": 2}, "definition": {"name": "Wand of Magic Missiles"}}
                ],
                "creatures": [{"id": 9, "name": "", "removedHitPoints": 3, "temporaryHitPoints": null, "definition": {"name": "Wolf", "averageHitPoints": 11}}],
                "classes": [
                    {"id": 50, "level": 3, "hitDiceUsed": 1, "definition": {"name": "Fighter", "hitDice": 10}},
                    {"id": 51, "level": 2, "hitDiceUsed": null, "definition": {"name": "Wizard", "hitDice": 6}}
                ]
            }),
        )
        .unwrap()
    }
    #[test]
    fn inspiration_bonus_purse_items_companions_and_hit_dice_are_read_with_their_identities() {
        let r = full_remote(true);
        assert_eq!(r.groups["inspiration"], json!({"inspiration": false}));
        assert_eq!(r.groups["hp_bonus"], json!({"bonusHitPoints": 0}));
        assert_eq!(
            r.groups["currency"],
            json!({"pp": 0, "gp": 40, "ep": 0, "sp": 2, "cp": 1})
        );
        assert_eq!(r.groups["item/7"], json!({"id": 7, "quantity": 20}));
        assert_eq!(
            r.groups["item/8"],
            json!({"id": 8, "quantity": 1, "charges": 2})
        );
        assert_eq!(r.limits["item/8"], 7);
        assert_eq!(r.labels["item/8"], "Wand of Magic Missiles");
        assert_eq!(
            r.groups["creature/9"],
            json!({"id": 9, "removedHitPoints": 3, "temporaryHitPoints": 0})
        );
        // A companion with no name of its own has its creature's name.
        assert_eq!(r.labels["creature/9"], "Wolf");
        assert_eq!(r.limits["creature/9"], 11);
        assert_eq!(r.hit_dice.len(), 2);
        assert_eq!(
            (r.hit_dice[0].class, r.hit_dice[0].used, r.hit_dice[0].die),
            (50, 1, 10)
        );
        assert_eq!(r.hit_dice[1].used, 0);
        // A sheet without these fields has no such groups, and so offers no controls.
        let bare = remote();
        for key in ["inspiration", "hp_bonus", "currency"] {
            assert!(!bare.groups.contains_key(key));
        }
    }
    #[test]
    fn new_groups_write_exact_payloads_and_read_back_each_change() {
        let old = full_remote(true);
        let mut desired = old.groups.clone();
        desired.insert("inspiration".into(), json!({"inspiration": true}));
        desired.insert("hp_bonus".into(), json!({"bonusHitPoints": -5}));
        desired.get_mut("currency").unwrap()["gp"] = 35.into();
        desired.get_mut("currency").unwrap()["pp"] = 1.into();
        desired.insert(
            "item/8".into(),
            json!({"id": 8, "quantity": 2, "charges": 3}),
        );
        desired.insert(
            "creature/9".into(),
            json!({"id": 9, "removedHitPoints": 11, "temporaryHitPoints": 4}),
        );
        let mut fake = Fake::new(old.clone());
        let out = exchange(&mut fake, Some(&old), &desired, &BTreeSet::new(), false).unwrap();
        assert!(out.blocked.is_empty(), "{:?}", out.blocked);
        assert_eq!(out.remote.groups, desired);
        let sent: Vec<_> = fake
            .writes
            .iter()
            .map(|w| (w.route.as_str(), w.body.clone()))
            .collect();
        assert_eq!(
            sent,
            vec![
                (
                    "/creature/hp",
                    json!({"characterId": 123, "id": 9, "removedHitPoints": 11, "temporaryHitPoints": 4})
                ),
                (
                    "/inventory/currency/gold",
                    json!({"characterId": 123, "amount": 35, "destinationEntityId": 123, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE})
                ),
                (
                    "/inventory/currency/platinum",
                    json!({"characterId": 123, "amount": 1, "destinationEntityId": 123, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE})
                ),
                (
                    "/life/hp/bonus",
                    json!({"characterId": 123, "bonusHitPoints": -5})
                ),
                (
                    "/character/inspiration",
                    json!({"characterId": 123, "inspiration": true})
                ),
                (
                    "/inventory/item/charge",
                    json!({"characterId": 123, "id": 8, "charges": 3})
                ),
                (
                    "/inventory/item/quantity",
                    json!({"characterId": 123, "id": 8, "quantity": 2})
                ),
            ]
        );
        // Each write is read back before the next.
        assert_eq!(fake.read_count, 1 + sent.len());
    }
    #[test]
    fn new_groups_refuse_values_the_sheet_cannot_hold() {
        let r = full_remote(true);
        let wand = |quantity: i64, charges: i64| json!({"id": 8, "quantity": quantity, "charges": charges});
        assert!(mutations(&r, "item/8", &wand(0, 2)).is_err());
        assert!(
            mutations(
                &r,
                "item/8",
                &json!({"id": 99, "quantity": 1, "charges": 2})
            )
            .is_err()
        );
        // The sheet works maximums out itself, so the stat block's numbers are not limits.
        assert!(mutations(&r, "item/8", &wand(1, 8)).is_ok());
        // A run saved by an older build holds its fields in sorted order, not the sheet's.
        assert!(mutations(&r, "item/8", &json!({"charges": 8, "id": 8, "quantity": 1})).is_ok());
        let summon = json!({"id": 9, "removedHitPoints": 12, "temporaryHitPoints": 0});
        assert!(mutations(&r, "creature/9", &summon).is_ok());
        assert!(mutations(&r, "hp_bonus", &json!({"bonusHitPoints": 1000})).is_err());
        assert!(mutations(&r, "inspiration", &json!({"inspiration": 1})).is_err());
        assert!(
            mutations(
                &r,
                "currency",
                &json!({"pp": 0, "gp": -1, "ep": 0, "sp": 2, "cp": 1})
            )
            .is_err()
        );
        assert!(mutations(&r, "item/8", &wand(2, 7)).is_ok());
    }
    #[test]
    fn rests_and_restore_send_once_with_the_sheets_own_values() {
        let r = full_remote(true);
        let short = SheetAction::ShortRest {
            hit_dice: BTreeMap::from([(50, 2), (51, 1)]),
            reset_max_hp_bonus: false,
        };
        // A confirmed action from an earlier account or link is no
        // confirmation for a different party, even for the same character.
        let session = Session::for_test(INTERVAL, INTERVAL);
        for connection in [(2, "7"), (session.epoch(), "8")] {
            let sending = send_once(
                session.clone(),
                "7".into(),
                "123".into(),
                short.clone(),
                StateContext::new().waker(),
            );
            sending.simulate_answer(SentOnce {
                taken: Ok(()),
                record: None,
            });
            assert!(
                sending.answer(Some(connection)).unwrap().taken.is_err(),
                "a rest cannot follow the sign-in or campaign link"
            );
        }
        let mut fake = Fake::new(r.clone());
        let (_, taken) = act(&mut fake, &short).unwrap();
        assert_eq!(taken, Some(Ok(())));
        assert_eq!((fake.read_count, fake.writes.len()), (2, 1));
        let w = &fake.writes[0];
        assert_eq!(
            (w.method.clone(), w.route.as_str()),
            (Method::POST, "/character/rest/short")
        );
        // Hit dice used are absolute: what the sheet had plus what the DM spends.
        assert_eq!(
            w.body,
            json!({"characterId": 123, "classHitDiceUsed": {"50": 3, "51": 1}, "resetMaxHpModifier": false})
        );
        let too_many = SheetAction::ShortRest {
            hit_dice: BTreeMap::from([(50, 3)]),
            reset_max_hp_bonus: false,
        };
        let mut fake = ReadsOnly::new(r.clone());
        let (_, taken) = act(&mut fake, &too_many).unwrap();
        assert!(matches!(taken, Some(Err(_))));

        // Restore to life goes only while the new read still shows 0 HP.
        let mut alive = r.clone();
        alive.groups.insert(
            "hp".into(),
            json!({"removedHitPoints": 10, "temporaryHitPoints": 0}),
        );
        let mut fake = ReadsOnly::new(alive);
        let (_, taken) = act(&mut fake, &SheetAction::RestoreLife { full: false }).unwrap();
        assert!(matches!(taken, Some(Err(e)) if e.contains("no longer at 0 HP")));
        let mut fake = Fake::new(r.clone());
        act(&mut fake, &SheetAction::RestoreLife { full: false }).unwrap();
        assert_eq!(
            (
                fake.writes[0].method.clone(),
                fake.writes[0].route.as_str(),
                fake.writes[0].body.clone()
            ),
            (
                Method::PUT,
                "/life/restore",
                json!({"characterId": 123, "totalHp": 30, "restoreType": 2})
            )
        );

        // A party rest sent outside a sync gets one write and a fresh read.
        let long = SheetAction::LongRest {
            reset_max_hp_bonus: true,
            reduce_exhaustion: true,
        };
        let mut fake = Fake::new(r.clone());
        let sent = send_with(&mut fake, &long);
        assert_eq!(sent.taken, Ok(()));
        assert_eq!((fake.read_count, fake.writes.len()), (2, 1));
        assert_eq!(fake.writes[0].route, "/character/rest/long");
        assert_eq!(
            fake.writes[0].body,
            json!({"characterId": 123, "resetMaxHpModifier": true, "adjustConditionLevel": true})
        );
        let mut fake = Fake::new(full_remote(false));
        let sent = send_with(&mut fake, &long);
        assert!(matches!(sent.taken, Err(e) if e.contains("cannot edit")));
        assert!(
            fake.writes.is_empty(),
            "a sheet this sign-in cannot edit gets nothing"
        );
        let mut fake = Fake::new(r);
        fake.failure_after_apply = true;
        let sent = send_with(&mut fake, &long);
        assert!(matches!(sent.taken, Err(e) if e.contains("Check the sheet")));
        assert_eq!(
            (fake.read_count, fake.writes.len()),
            (2, 1),
            "an uncertain write is read back without sending it again"
        );
    }
    #[test]
    fn a_rest_waits_for_unsent_changes_and_conflicts_and_goes_only_once() {
        let r = full_remote(true);
        let mut sync = CombatSync::default();
        sync.enabled = true;
        *sync.desired.write() = r.groups.clone();
        sync.remote = Some(r.clone());
        let long = SheetAction::LongRest {
            reset_max_hp_bonus: false,
            reduce_exhaustion: true,
        };
        sync.desired
            .write()
            .insert("inspiration".into(), json!({"inspiration": true}));
        assert!(sync.request(long.clone()).is_err());
        *sync.desired.write() = r.groups.clone();
        sync.blocked.insert("hp".into(), "conflict".into());
        assert!(sync.request(long.clone()).is_err());
        sync.blocked.clear();
        assert!(sync.request(long.clone()).is_ok());
        // One is queued, so another waits.
        assert!(sync.request(long).is_err());
        let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
        assert_eq!(review.queued, ["Mira · long rest"]);
        assert!(review.sent.is_empty());
        // #1099: stopping sync drops a rest that has not gone, and the panel says so.
        sync.stop();
        assert!(matches!(sync.action, ActionState::Idle));
        assert_eq!(
            sync.notice(),
            Some(&ActionNotice::Failed(
                "Sync stopped. The long rest did not go to D&D Beyond.".into()
            )),
            "a dropped rest has its words"
        );
        // A rest on its way when sync stops has an unknown result, and the panel says so.
        sync.dispatch(|_| mpsc::channel().1);
        sync.action = ActionState::Sent("long rest");
        let review = StopSync::review(std::iter::once(("Mira".into(), &sync))).unwrap();
        assert_eq!(review.sent, ["Mira · long rest"]);
        assert!(review.queued.is_empty());
        sync.stop();
        assert!(
            matches!(sync.notice(), Some(ActionNotice::Failed(words)) if words.contains("Check the sheet"))
        );
        sync.start();
        assert!(!sync.awaiting_action(), "restarting never repeats the rest");
    }
}
