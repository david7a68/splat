//! What combat sync says to D&D Beyond: absolute values under source identities, each write
//! confirmed by a fresh read of the sheet.
use super::SheetAction;
use crate::auth::Session;
use reqwest::{Method, blocking::Client};
use serde_json::{Map, Value, json};
use splat::character::{EntitySnapshot, combat_health, list};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, Weak, mpsc},
};

const BASE: &str = "https://character-service.dndbeyond.com/character/v5";
/// The character's own purse, as the official sheet names it in a currency write.
pub(super) const CHARACTER_ENTITY_TYPE: u64 = 1_581_111_423;
pub(super) const COINS: [(&str, &str, &str); 5] = [
    ("pp", "platinum", "Platinum"),
    ("gp", "gold", "Gold"),
    ("ep", "electrum", "Electrum"),
    ("sp", "silver", "Silver"),
    ("cp", "copper", "Copper"),
];
pub(super) type Groups = BTreeMap<String, Value>;
/// The counts that Splat set, by group and field.
pub(super) type Counts = BTreeMap<String, BTreeMap<String, Count>>;

/// A count as it was set: what is left of `most`, or what is spent when no limit was known.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Count {
    pub number: i64,
    pub most: Option<i64>,
}

impl Count {
    pub fn of(spent: i64, most: Option<i64>) -> Self {
        // A sheet can say that more is gone than there is.
        let number = most.map_or(spent, |most| (most - spent).max(0));
        Self { number, most }
    }

    /// The same count after Splat itself wrote another maximum. What is gone stays gone. When that is
    /// more than the new maximum, the number is below 0. A creature that is `down` stays at 0.
    pub fn under(self, most: i64, down: bool) -> Self {
        let number = if down { 0 } else { most - self.spent(None) };
        let most = Some(most);
        Self { number, most }
    }

    /// What D&D Beyond gets for this count when the sheet has this limit.
    pub fn spent(self, most: Option<i64>) -> i64 {
        match (self.most, most.or(self.most)) {
            (Some(_), Some(most)) => (most - self.number).max(0),
            _ => self.number,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitDice {
    pub class: u64,
    pub name: String,
    pub die: i64,
    pub level: i64,
    pub used: i64,
}

#[derive(Clone, Default)]
pub(super) struct Remote {
    pub id: u64,
    pub max_hp: i64,
    pub can_edit: bool,
    pub groups: Groups,
    pub unread: BTreeSet<String>,
    pub labels: BTreeMap<String, String>,
    pub limits: BTreeMap<String, i64>,
    pub hit_dice: Vec<HitDice>,
    pub record: Option<Arc<EntitySnapshot>>,
}

impl Remote {
    pub fn from_raw(id: u64, max_hp: i64, raw: &Value) -> Result<Self, String> {
        if raw["id"].as_u64() != Some(id) || max_hp <= 0 {
            return Err("Character identity or maximum HP is invalid.".into());
        }
        let mut sheet = Self {
            id,
            max_hp,
            can_edit: raw["canEdit"] == true,
            groups: combat_health(raw)?,
            ..Self::default()
        };
        sheet.group("conditions".into(), raw.get("conditions"), |conditions| {
            let mut values = Map::new();
            for condition in conditions.as_array()? {
                let (id, level) = (condition["id"].as_u64()?, &condition["level"]);
                let known = super::CONDITIONS.iter().any(|(known, _)| *known == id);
                let fits = id != 4 || level.as_i64().is_some_and(|n| (1..=6).contains(&n));
                let old = values.insert(id.to_string(), level.clone());
                (known && fits && old.is_none()).then_some(())?;
            }
            Some(values.into())
        });
        sheet.read_pools(raw);
        let inspiration = raw.get("inspiration");
        sheet.group("inspiration".into(), inspiration, |on| {
            let on = if on.is_null() { false } else { on.as_bool()? };
            Some(json!({"inspiration": on}))
        });
        sheet.group("hp_bonus".into(), raw.get("bonusHitPoints"), |bonus| {
            let bonus = if bonus.is_null() { 0 } else { bonus.as_i64()? };
            Some(json!({"bonusHitPoints": bonus}))
        });
        sheet.group("currency".into(), raw.get("currencies"), |purse| {
            let coins = COINS.iter().map(|(coin, ..)| {
                let amount = or_zero(purse.get(coin))?;
                Some(((*coin).to_owned(), amount.into()))
            });
            Some(Value::Object(coins.collect::<Option<_>>()?))
        });
        for item in list(&raw["inventory"]) {
            let max = item["limitedUse"]["maxUses"].as_i64();
            sheet.thing(format!("item/{}", item["id"]), item, max, |item| {
                let mut group =
                    json!({"id": item["id"].as_u64()?, "quantity": count(&item["quantity"])?});
                if let Some(used) = item["limitedUse"].get("numberUsed") {
                    group["charges"] = or_zero(Some(used))?.into();
                }
                Some(group)
            });
        }
        for creature in list(&raw["creatures"]) {
            let max = creature["definition"]["averageHitPoints"].as_i64();
            sheet.thing(
                format!("creature/{}", creature["id"]),
                creature,
                max,
                |creature| {
                    Some(json!({
                        "id": creature["id"].as_u64()?,
                        "removedHitPoints": or_zero(creature.get("removedHitPoints"))?,
                        "temporaryHitPoints": or_zero(creature.get("temporaryHitPoints"))?,
                    }))
                },
            );
        }
        for class in list(&raw["classes"]) {
            if let (Some(id), Some(level)) = (class["id"].as_u64(), class["level"].as_i64()) {
                let definition = &class["definition"];
                sheet.hit_dice.push(HitDice {
                    class: id,
                    name: definition["name"].as_str().unwrap_or("Class").into(),
                    die: definition["hitDice"].as_i64().unwrap_or(0),
                    level,
                    used: or_zero(class.get("hitDiceUsed"))
                        .ok_or("D&D Beyond returned invalid Hit Dice.")?,
                });
            }
        }
        Ok(sheet)
    }

    /// Only the slots and the limited uses of a sheet.
    pub fn pools(raw: &Value) -> Self {
        let mut sheet = Self::default();
        sheet.read_pools(raw);
        sheet
    }

    fn read_pools(&mut self, raw: &Value) {
        for (field, key, levels) in [("spellSlots", "slots", 9), ("pactMagic", "pact", 5)] {
            self.group(key.into(), raw.get(field), |slots| {
                let mut used = BTreeMap::new();
                for slot in slots.as_array()? {
                    let old = used.insert(slot["level"].as_u64()?, count(&slot["used"])?);
                    old.is_none().then_some(())?;
                }
                let pool: Map<_, _> = (1..=levels)
                    .map(|level| {
                        (
                            format!("level{level}"),
                            used.remove(&level).unwrap_or(0).into(),
                        )
                    })
                    .collect();
                used.is_empty().then_some(pool.into())
            });
        }
        for source in ["actions", "spells", "classSpells"] {
            self.limited_uses(&raw[source]);
        }
    }

    /// The most of a thing that the sheet counts by what is gone.
    pub fn most(&self, key: &str, field: &str) -> Option<i64> {
        let pool = |name: String| {
            let record = self.record.as_ref()?;
            record.definition.splat_resources.get(&name)
        };
        let level = field.trim_start_matches("level");
        let pool = match (key, field) {
            _ if !counted(key, field) => return None,
            ("hp", _) => return Some(self.max_hp).filter(|max| *max > 0),
            ("slots", _) => pool(format!("spell_slots_{level}")),
            ("pact", _) => pool(format!("pact_slots_{level}")),
            (_, "uses") => {
                let feature = pool(format!("feature_{}", key.rsplit('/').next()?));
                feature.filter(|pool| self.labels.get(key) == Some(&pool.name))
            }
            _ => None,
        };
        pool.map(|pool| pool.max)
            .or_else(|| self.limits.get(key).copied())
    }

    /// The counts that were set against another limit than the sheet has now. A known limit and an
    /// unknown one differ too.
    fn moved<'a>(&self, key: &str, counts: &'a Counts) -> impl Iterator<Item = &'a String> {
        let counts = counts.get(key).into_iter().flatten();
        let moved = counts.filter(move |(field, count)| count.most != self.most(key, field));
        moved.map(|(field, _)| field)
    }

    pub fn moved_limit(&self, key: &str, counts: &Counts) -> bool {
        self.moved(key, counts).next().is_some()
    }

    /// The counts of a new value of a group, set on this read. One that stays as it was is not set.
    pub fn counts(
        &self,
        key: &str,
        value: &Value,
        before: Option<&Value>,
    ) -> BTreeMap<String, Count> {
        let fields = value.as_object().into_iter().flatten();
        let new = fields.filter(|(field, spent)| {
            counted(key, field) && before.and_then(|before| before.get(*field)) != Some(*spent)
        });
        new.filter_map(|(field, spent)| {
            let count = Count::of(spent.as_i64()?, self.most(key, field));
            Some((field.clone(), count))
        })
        .collect()
    }

    /// The counts stay as the DM set them, against the limits of this read.
    pub fn recount(&self, key: &str, counts: &mut BTreeMap<String, Count>) {
        for (field, count) in counts {
            let most = self.most(key, field);
            *count = Count::of(count.spent(most), most);
        }
    }

    /// The count that Splat set, else the one of this value.
    pub fn count(&self, key: &str, field: &str, value: &Value, counts: &Counts) -> Count {
        let own = counts.get(key).and_then(|counts| counts.get(field));
        let spent = || value.as_i64().unwrap_or(0);
        own.copied()
            .unwrap_or_else(|| Count::of(spent(), self.most(key, field)))
    }

    /// `3 of 4 left`, and without a limit `1 spent`. A count against another limit is `3 left`.
    fn left(&self, key: &str, field: &str, value: &Value, counts: &Counts) -> String {
        let count = self.count(key, field, value, counts);
        match count.most {
            None => format!("{} spent", count.number),
            Some(most) if count.most == self.most(key, field) => {
                format!("{} of {most} left", count.number)
            }
            Some(_) => format!("{} left", count.number),
        }
    }

    fn limited_uses(&mut self, value: &Value) {
        for item in value.as_array().into_iter().flatten() {
            self.limited_uses(item);
        }
        let limited = &value["limitedUse"];
        if let (Some(id), Some(kind), Some(used)) = (
            value["id"].as_u64(),
            value["entityTypeId"].as_u64(),
            limited.get("numberUsed"),
        ) {
            // Raw maxUses is only a base when a modifier or proficiency applies.
            let plain =
                limited["statModifierUsesId"].is_null() && limited["useProficiencyBonus"] != true;
            let max = limited["maxUses"].as_i64().filter(|max| plain && *max > 0);
            self.thing(format!("limited/{kind}/{id}"), value, max, |_| {
                Some(json!({"id": id, "entityTypeId": kind, "uses": count(used)?}))
            });
        }
        for (key, child) in value.as_object().into_iter().flatten() {
            if key != "definition" && key != "limitedUse" {
                self.limited_uses(child);
            }
        }
    }

    fn thing(
        &mut self,
        key: String,
        source: &Value,
        limit: Option<i64>,
        read: impl FnOnce(&Value) -> Option<Value>,
    ) {
        let label = [&source["name"], &source["definition"]["name"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|name| !name.trim().is_empty())
            .unwrap_or_else(|| group_label(&key));
        self.labels.insert(key.clone(), label.into());
        self.limits.extend(limit.map(|limit| (key.clone(), limit)));
        self.group(key, Some(source), read);
    }

    /// Splat sends a group back whole, so it never fills in a value. A group with a missing,
    /// strange or second value is `unread`: it has no controls, and the sheet names it.
    fn group(
        &mut self,
        key: String,
        source: Option<&Value>,
        read: impl FnOnce(&Value) -> Option<Value>,
    ) {
        let Some(source) = source else { return };
        match read(source) {
            Some(value) if self.groups.get(&key).is_none_or(|old| *old == value) => {
                self.groups.insert(key, value);
            }
            None if source.is_null() => {}
            _ => {
                self.groups.remove(&key);
                self.unread.insert(key);
            }
        }
    }

    pub fn check_rest_dice(&self, hit_dice: &BTreeMap<u64, i64>) -> Result<(), String> {
        for (class, spend) in hit_dice {
            let dice = self.hit_dice.iter().find(|dice| dice.class == *class);
            let Some(dice) = dice else {
                return Err("A class is no longer on the sheet.".into());
            };
            if !(0..=dice.level - dice.used).contains(spend) {
                return Err(format!("{} has too few hit dice left.", dice.name));
            }
        }
        Ok(())
    }

    /// This group's values, or why Splat cannot change them. The editor and the write both ask it.
    pub fn editable(&self, key: &str) -> Result<&Map<String, Value>, &'static str> {
        if !self.can_edit {
            return Err(super::READ_ONLY);
        }
        let group = self.groups.get(key).and_then(Value::as_object);
        group.ok_or(super::UNREAD)
    }

    fn put(&self, route: impl Into<String>, mut body: Value, expected: Value) -> Mutation {
        body["characterId"] = self.id.into();
        Mutation {
            method: Method::PUT,
            route: route.into(),
            body,
            expected,
        }
    }

    fn action(&self, action: &SheetAction) -> Result<Mutation, String> {
        let (route, body) = match action {
            SheetAction::ShortRest {
                hit_dice,
                reset_max_hp_bonus,
                ..
            } => {
                self.check_rest_dice(hit_dice)?;
                let used: Map<_, _> = self
                    .hit_dice
                    .iter()
                    .map(|dice| {
                        let spend = hit_dice.get(&dice.class).unwrap_or(&0);
                        (dice.class.to_string(), (dice.used + spend).into())
                    })
                    .collect();
                (
                    "/character/rest/short",
                    json!({"classHitDiceUsed": used, "resetMaxHpModifier": reset_max_hp_bonus}),
                )
            }
            SheetAction::LongRest {
                reset_max_hp_bonus,
                reduce_exhaustion,
            } => (
                "/character/rest/long",
                json!({"resetMaxHpModifier": reset_max_hp_bonus, "adjustConditionLevel": reduce_exhaustion}),
            ),
            SheetAction::RestoreLife { full } => {
                let removed = self
                    .groups
                    .get("hp")
                    .and_then(|hp| hp["removedHitPoints"].as_i64());
                if removed.is_none_or(|removed| removed < self.max_hp) {
                    return Err("The character is no longer at 0 HP.".into());
                }
                // The types are D&D Beyond's rule data: 1 is full HP, 2 is 1 HP.
                let kind = if *full { 1 } else { 2 };
                let body = json!({"totalHp": self.max_hp, "restoreType": kind});
                return Ok(self.put("/life/restore", body, Value::Null));
            }
        };
        Ok(Mutation {
            method: Method::POST,
            ..self.put(route, body, Value::Null)
        })
    }
}

/// The sheet counts this by what is gone. The DM reads and sets what is left.
pub(super) fn counted(key: &str, field: &str) -> bool {
    matches!(
        (key, field),
        ("hp", "removedHitPoints") | ("slots" | "pact", _) | (_, "uses" | "charges")
    )
}

fn count(value: &Value) -> Option<i64> {
    value.as_i64().filter(|n| *n >= 0)
}

/// D&D Beyond writes null for a counter that nobody used. A counter that is not there is unknown.
fn or_zero(value: Option<&Value>) -> Option<i64> {
    value.and_then(|value| {
        if value.is_null() {
            Some(0)
        } else {
            count(value)
        }
    })
}

#[derive(Clone, Debug)]
pub(super) struct Mutation {
    pub method: Method,
    pub route: String,
    pub body: Value,
    pub expected: Value,
}

pub(super) fn mutations(
    remote: &Remote,
    key: &str,
    target: &Value,
) -> Result<Vec<Mutation>, String> {
    let old = remote.editable(key)?;
    let mut target = target.clone();
    target.sort_all_objects();
    let fields = target.as_object().ok_or("Invalid combat values.")?;
    if key != "conditions"
        && !(fields.len() == old.len() && fields.keys().all(|f| old.contains_key(f)))
    {
        return Err("Combat stat fields do not match the sheet.".into());
    }
    let changed = || {
        fields
            .iter()
            .filter(|(field, value)| old.get(*field) != Some(*value))
    };
    for (field, value) in changed() {
        let within = |low, high| value.as_i64().is_some_and(|n| (low..=high).contains(&n));
        let fits = match (key, field.as_str()) {
            ("inspiration", _) => value.is_boolean(),
            ("conditions", "4") => within(1, 6),
            ("conditions", _) => value.is_null(),
            ("hp_bonus", _) => within(-super::MAX_HP_BONUS, super::MAX_HP_BONUS),
            ("death", _) => within(0, 3),
            ("hp", "removedHitPoints") => within(0, remote.max_hp),
            // D&D Beyond may not delete an item at quantity 0, or may. Splat does not find out.
            (_, "quantity") => within(1, i64::MAX),
            (_, "id" | "entityTypeId") => false,
            _ => within(0, i64::MAX),
        };
        if !fits {
            return Err("The sheet cannot hold this value. Correct it or use the sheet’s.".into());
        }
    }
    let route = match key {
        "hp" => "/life/hp/damage-taken",
        "death" => "/life/death-saves",
        "slots" => "/spell/slots",
        "pact" => "/spell/pact-magic",
        "inspiration" => "/character/inspiration",
        "hp_bonus" => "/life/hp/bonus",
        key if key.starts_with("limited/") => "/action/limited-use",
        key if key.starts_with("creature/") => "/creature/hp",
        _ => {
            let mut expected = old.clone();
            let mut changes = Vec::new();
            for id in old
                .keys()
                .filter(|id| key == "conditions" && !fields.contains_key(*id))
            {
                expected.remove(id);
                let id = id.parse::<u64>().map_err(|_| "Invalid condition ID.")?;
                changes.push(Mutation {
                    method: Method::DELETE,
                    ..remote.put("/condition", json!({"id": id}), expected.clone().into())
                });
            }
            for (field, value) in changed() {
                expected.insert(field.clone(), value.clone());
                let (route, body) = match (key, field.as_str()) {
                    ("conditions", id) => {
                        let id = id.parse::<u64>().map_err(|_| "Invalid condition ID.")?;
                        let body = json!({"id": id, "level": value, "totalHp": remote.max_hp});
                        ("/condition".into(), body)
                    }
                    ("currency", coin) => {
                        let coin = COINS.iter().find(|(field, ..)| *field == coin);
                        (
                            format!("/inventory/currency/{}", coin.ok_or("Unknown coin.")?.1),
                            json!({"amount": value, "destinationEntityId": remote.id, "destinationEntityTypeId": CHARACTER_ENTITY_TYPE}),
                        )
                    }
                    (_, "quantity") => (
                        "/inventory/item/quantity".into(),
                        json!({"id": old["id"], "quantity": value}),
                    ),
                    _ => (
                        "/inventory/item/charge".into(),
                        json!({"id": old["id"], "charges": value}),
                    ),
                };
                changes.push(remote.put(route, body, expected.clone().into()));
            }
            return Ok(changes);
        }
    };
    Ok(vec![remote.put(route, target.clone(), target)])
}

pub(super) trait Transport {
    fn read(&mut self) -> Result<Remote, String>;
    fn write(&mut self, mutation: &Mutation) -> Result<(), String>;
}

struct Live {
    session: Session,
    client: Client,
    id: String,
    campaign: String,
    alive: Weak<()>,
}

impl Transport for Live {
    fn read(&mut self) -> Result<Remote, String> {
        if self.alive.strong_count() == 0 {
            return Err("Sync stopped.".into());
        }
        let record =
            crate::party_sync::fetch(&self.client, &self.session, &self.id, &self.campaign)
                .map_err(|error| error.message)?;
        let mut remote = Remote::from_raw(
            self.id.parse().map_err(|_| "Invalid character ID.")?,
            record.stat("max_hp").ok_or("Missing maximum HP.")?,
            &record.source.raw,
        )?;
        remote.record = Some(Arc::new(record));
        Ok(remote)
    }

    fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
        if self.alive.strong_count() == 0 {
            return Err("Sync stopped before writing.".into());
        }
        let url = format!("{BASE}{}", mutation.route);
        let request = self.client.request(mutation.method.clone(), url);
        let request = self.session.authorize(request)?.json(&mutation.body);
        let answer = crate::party_sync::send(request).map_err(|error| error.message)?;
        let answer: Value =
            serde_json::from_slice(&answer).map_err(|_| "Unexpected write response.")?;
        if answer["success"] != true {
            return Err("D&D Beyond did not accept the change.".into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Outcome {
    pub remote: Remote,
    pub blocked: BTreeMap<String, String>,
    /// The sheet showed these values of Splat after the write.
    pub taken: BTreeSet<String>,
}

/// The groups a read may write: changed here, not blocked, and on a sheet this sign-in edits.
pub(super) fn outbound<'a>(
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

pub(super) fn exchange(
    transport: &mut impl Transport,
    baseline: Option<&Remote>,
    (desired, counts): (&Groups, &Counts),
    blocked: &BTreeSet<String>,
    read_only: bool,
) -> Result<Outcome, String> {
    let mut remote = transport.read()?;
    let mut problems = BTreeMap::new();
    let mut taken = BTreeSet::new();
    for (baseline, key, target) in outbound(baseline, desired, blocked, read_only) {
        let now = remote.groups.get(key);
        let moved = remote.moved_limit(key, counts);
        if now == Some(target) && !moved {
            continue;
        }
        if now != baseline.groups.get(key) || moved {
            let why = "Changed on D&D Beyond since your edit. Choose which values to keep.";
            problems.insert(key.clone(), why.to_owned());
            continue;
        }
        if !remote.can_edit {
            continue;
        }
        match mutations(&remote, key, target) {
            Err(why) => {
                problems.insert(key.clone(), why);
            }
            Ok(changes) => {
                taken.insert(key.clone());
                for change in changes {
                    let sent = transport.write(&change);
                    remote = transport.read()?;
                    if remote.groups.get(key) != Some(&change.expected) {
                        let why = sent.err().unwrap_or_else(|| {
                            "The sheet does not show this change. Check it before you try again."
                                .into()
                        });
                        taken.remove(key);
                        problems.insert(key.clone(), why);
                        break;
                    }
                }
            }
        }
    }
    Ok(Outcome {
        remote,
        blocked: problems,
        taken,
    })
}

/// Send one sheet action between two reads, once: if its result is uncertain, the DM checks the
/// sheet first.
pub(super) fn act(
    transport: &mut impl Transport,
    action: &SheetAction,
) -> Result<(Outcome, Result<(), String>), String> {
    let name = action.name();
    let unsent = |why: String| format!("Splat did not send the {name}. {why}");
    let mut remote = transport.read().map_err(unsent)?;
    let mutation = if remote.can_edit {
        remote.action(action)
    } else {
        Err(super::READ_ONLY.into())
    };
    let taken = match mutation {
        Err(why) => Err(unsent(why)),
        Ok(mutation) => {
            let sent = transport.write(&mutation);
            remote = transport.read().map_err(|_| {
                format!("D&D Beyond may have taken the {name}, but Splat could not read the sheet again. Check the sheet before you try again.")
            })?;
            sent.map_err(|why| {
                format!("Splat could not confirm the {name}. {why} Check the sheet on D&D Beyond before you try again.")
            })
        }
    };
    let outcome = Outcome {
        remote,
        ..Outcome::default()
    };
    Ok((outcome, taken))
}

pub(super) type Reply = Result<(Outcome, Option<Result<SheetAction, String>>), String>;

pub(super) struct Exchange {
    pub baseline: Option<Remote>,
    pub desired: Groups,
    pub counts: Counts,
    pub blocked: BTreeSet<String>,
    pub read_only: bool,
    pub action: Option<SheetAction>,
}

impl Exchange {
    pub fn send(self, wire: &mut impl Transport) -> Reply {
        if let Some(action) = self.action {
            let (outcome, taken) = act(wire, &action)?;
            return Ok((outcome, Some(taken.map(|()| action))));
        }
        let baseline = self.baseline.as_ref();
        let values = (&self.desired, &self.counts);
        let outcome = exchange(wire, baseline, values, &self.blocked, self.read_only)?;
        Ok((outcome, None))
    }

    pub fn send_live(
        self,
        session: Session,
        campaign: String,
        id: String,
        alive: Weak<()>,
    ) -> Reply {
        with_sheet(session, campaign, id, alive, |live| self.send(live))
    }
}

fn with_sheet<T>(
    session: Session,
    campaign: String,
    id: String,
    alive: Weak<()>,
    send: impl FnOnce(&mut Live) -> Result<T, String>,
) -> Result<T, String> {
    static LOCKS: Mutex<BTreeMap<String, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let unavailable = "Sync lock unavailable.";
    let lock = LOCKS
        .lock()
        .map_err(|_| unavailable)?
        .entry(id.clone())
        .or_default()
        .clone();
    let _guard = lock.lock().map_err(|_| unavailable)?;
    send(&mut Live {
        session,
        client: crate::party_sync::client().map_err(|error| error.message)?,
        id,
        campaign,
        alive,
    })
}

#[derive(Debug)]
pub struct SentOnce {
    pub taken: Result<(), String>,
    pub record: Option<EntitySnapshot>,
}

pub struct Sending {
    epoch: u64,
    campaign: String,
    receiver: mpsc::Receiver<SentOnce>,
    #[cfg(any(test, feature = "test-support"))]
    simulated: mpsc::Sender<SentOnce>,
}

impl Sending {
    pub fn answer(&self, connection: Option<(u64, &str)>) -> Option<SentOnce> {
        let reply = if connection == Some((self.epoch, &self.campaign)) {
            self.receiver.try_recv()
        } else {
            Err(mpsc::TryRecvError::Disconnected)
        };
        match reply {
            Ok(sent) => Some(sent),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(SentOnce {
                taken: Err("Splat could not confirm it. Check the sheet on D&D Beyond before you try again.".into()),
                record: None,
            }),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulate_answer(&self, sent: SentOnce) {
        let _ = self.simulated.send(sent);
    }
}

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
        simulated: tx.clone(),
    };
    if cfg!(not(any(test, feature = "test-support"))) {
        std::thread::spawn(move || {
            let alive = Arc::new(());
            let sent = Arc::downgrade(&alive);
            let answer = with_sheet(session, campaign, id, sent, |live| act(live, &action));
            let _ = tx.send(sent_once(answer));
            waker.request_repaint();
        });
    }
    sending
}

pub(super) fn sent_once(answer: Result<(Outcome, Result<(), String>), String>) -> SentOnce {
    match answer {
        Ok((outcome, taken)) => SentOnce {
            taken,
            record: outcome.remote.record.map(Arc::unwrap_or_clone),
        },
        Err(why) => SentOnce {
            taken: Err(why),
            record: None,
        },
    }
}

fn describe(sheet: &Remote, key: &str, value: Option<&Value>, counts: &Counts) -> String {
    let Some(value) = value else {
        return "Unavailable".into();
    };
    let fields = || value.as_object().into_iter().flatten();
    let joined = |words: Vec<String>| match words.as_slice() {
        [] => "None".to_owned(),
        words => words.join(", "),
    };
    match key {
        "hp" => {
            let field = "removedHitPoints";
            let count = sheet.count(key, field, &value[field], counts);
            let hp = match count.most.filter(|most| *most == sheet.max_hp) {
                Some(most) => super::fraction(count.number, most),
                None => count.number.to_string(),
            };
            format!("{hp} HP, {} temporary HP", value["temporaryHitPoints"])
        }
        "death" => format!(
            "{} successes, {} failures",
            value["successCount"], value["failCount"]
        ),
        "conditions" => joined(
            super::CONDITIONS
                .iter()
                .filter_map(|(id, name)| match value.get(id.to_string())? {
                    Value::Null => Some((*name).to_owned()),
                    level => Some(format!("{name} {level}")),
                })
                .collect(),
        ),
        "slots" | "pact" => joined(
            fields()
                .map(|(field, spent)| {
                    let level = field.trim_start_matches("level");
                    format!("Level {level}: {}", sheet.left(key, field, spent, counts))
                })
                .collect(),
        ),
        "inspiration" if value["inspiration"] == true => "Inspiration".into(),
        "inspiration" => "No inspiration".into(),
        "hp_bonus" => format!(
            "{} maximum HP",
            crate::design::signed(value["bonusHitPoints"].as_i64().unwrap_or(0))
        ),
        "currency" => joined(
            COINS
                .iter()
                .filter_map(|(coin, ..)| Some(format!("{} {coin}", value.get(coin)?)))
                .collect(),
        ),
        key if key.starts_with("item/") => match value.get("charges") {
            Some(spent) => {
                let left = sheet.left(key, "charges", spent, counts);
                format!("Quantity {}, charges {left}", value["quantity"])
            }
            None => format!("Quantity {}", value["quantity"]),
        },
        key if key.starts_with("creature/") => format!(
            "{} damage taken, {} temporary HP",
            value["removedHitPoints"], value["temporaryHitPoints"]
        ),
        _ => sheet.left(key, "uses", &value["uses"], counts),
    }
}

/// Splat's side of a difference and the sheet's. Of slots and coins, both have the same fields:
/// each one with another value, and each count that was set against another limit. An Undo puts
/// Splat's side back alone. Then nothing says which fields differ, so all of them stay.
pub(super) fn describe_change(
    sheet: &Remote,
    key: &str,
    (splat, beyond): (Option<&Value>, Option<&Value>),
    counts: &Counts,
) -> [String; 2] {
    let parts = matches!(key, "slots" | "pact" | "currency");
    let asked: BTreeSet<&String> = match (splat, beyond) {
        (Some(Value::Object(splat)), Some(beyond)) if parts => {
            let other = splat
                .iter()
                .filter(|(at, value)| beyond.get(*at) != Some(*value));
            let other = other.map(|(field, _)| field);
            other.chain(sheet.moved(key, counts)).collect()
        }
        _ => BTreeSet::new(),
    };
    let side = |value: Option<&Value>, counts: &Counts| {
        let mut value = value.cloned();
        if !asked.is_empty()
            && let Some(Value::Object(fields)) = &mut value
        {
            fields.retain(|field, _| asked.contains(field));
        }
        describe(sheet, key, value.as_ref(), counts)
    };
    [side(splat, counts), side(beyond, &Counts::new())]
}

pub(super) fn group_label(key: &str) -> &str {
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
        key if key.starts_with("creature/") => "Companion",
        _ => "Limited-use resource",
    }
}
