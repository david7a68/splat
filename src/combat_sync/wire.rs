//! What combat sync says to D&D Beyond: absolute values under source identities, each write
//! confirmed by a fresh read of the sheet.
use super::{SheetAction, SheetEdits};
use crate::auth::Session;
use reqwest::{Method, blocking::Client};
use serde_json::{Map, Value, json};
use splat::character::{EntitySnapshot, combat_counter, combat_health, list};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

const BASE: &str = "https://character-service.dndbeyond.com/character/v5";
/// The character's own purse, as the official sheet names it in a currency write.
pub(super) const CHARACTER_ENTITY_TYPE: u64 = 1_581_111_423;
/// Each coin: its field on the sheet, its route, and its name.
pub(super) const COINS: [(&str, &str, &str); 5] = [
    ("pp", "platinum", "Platinum"),
    ("gp", "gold", "Gold"),
    ("ep", "electrum", "Electrum"),
    ("sp", "silver", "Silver"),
    ("cp", "copper", "Copper"),
];
pub(super) type Groups = BTreeMap<String, Value>;

/// One class's hit dice.
#[derive(Clone, Debug, PartialEq)]
pub struct HitDice {
    /// The class's mapping ID on the sheet, which the short rest names.
    pub class: u64,
    pub name: String,
    pub die: i64,
    pub level: i64,
    pub used: i64,
}

/// A sheet as D&D Beyond last gave it.
#[derive(Clone)]
pub(super) struct Remote {
    pub id: u64,
    pub max_hp: i64,
    pub can_edit: bool,
    pub groups: Groups,
    pub labels: BTreeMap<String, String>,
    /// Resource capacities, item charges and companion HP where the sheet gives them.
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
            labels: BTreeMap::new(),
            limits: BTreeMap::new(),
            hit_dice: Vec::new(),
            record: None,
        };
        if let Some(conditions) = raw["conditions"].as_array() {
            let mut values = Map::new();
            for condition in conditions {
                let id = source_id(condition, "A condition")?;
                values.insert(id.to_string(), condition["level"].clone());
            }
            sheet.groups.insert("conditions".into(), values.into());
        }
        for (field, group, levels) in [("spellSlots", "slots", 9), ("pactMagic", "pact", 5)] {
            if let Some(slots) = raw[field].as_array() {
                let mut values: Map<String, Value> = (1..=levels)
                    .map(|level| (format!("level{level}"), 0.into()))
                    .collect();
                for slot in slots {
                    let level = slot["level"]
                        .as_u64()
                        .filter(|level| (1..=levels).contains(level))
                        .ok_or("Invalid spell slot level.")?;
                    let used = combat_counter(&slot["used"], "slots used")?;
                    values.insert(format!("level{level}"), used.into());
                }
                sheet.groups.insert(group.into(), values.into());
            }
        }
        for source in ["actions", "spells", "classSpells"] {
            sheet.limited_uses(&raw[source])?;
        }
        if let Some(inspiration) = raw.get("inspiration") {
            sheet.groups.insert(
                "inspiration".into(),
                json!({"inspiration": inspiration == true}),
            );
        }
        if let Some(bonus) = raw.get("bonusHitPoints") {
            let bonus = match bonus {
                Value::Null => 0,
                bonus => bonus
                    .as_i64()
                    .ok_or("D&D Beyond returned an invalid maximum HP modifier.")?,
            };
            sheet
                .groups
                .insert("hp_bonus".into(), json!({"bonusHitPoints": bonus}));
        }
        if let Some(purse) = raw.get("currencies").filter(|purse| !purse.is_null()) {
            let mut coins = Map::new();
            for (field, _, name) in COINS {
                coins.insert(field.into(), combat_counter(&purse[field], name)?.into());
            }
            sheet.groups.insert("currency".into(), coins.into());
        }
        for item in list(&raw["inventory"]) {
            let id = source_id(item, "An item")?;
            let quantity = combat_counter(&item["quantity"], "item quantity")?;
            let mut group = json!({"id": id, "quantity": quantity});
            if let Some(used) = item["limitedUse"].get("numberUsed") {
                group["charges"] = combat_counter(used, "item charges")?.into();
            }
            let max = item["limitedUse"]["maxUses"].as_i64();
            sheet.name(format!("item/{id}"), item, "Item", group, max);
        }
        for creature in list(&raw["creatures"]) {
            let id = source_id(creature, "A companion")?;
            let group = json!({
                "id": id,
                "removedHitPoints": combat_counter(&creature["removedHitPoints"], "companion HP")?,
                "temporaryHitPoints": combat_counter(&creature["temporaryHitPoints"], "companion temporary HP")?,
            });
            let max = creature["definition"]["averageHitPoints"].as_i64();
            sheet.name(format!("creature/{id}"), creature, "Companion", group, max);
        }
        for class in list(&raw["classes"]) {
            if let (Some(id), Some(level)) = (class["id"].as_u64(), class["level"].as_i64()) {
                let definition = &class["definition"];
                sheet.hit_dice.push(HitDice {
                    class: id,
                    name: definition["name"].as_str().unwrap_or("Class").into(),
                    die: definition["hitDice"].as_i64().unwrap_or(0),
                    level,
                    used: combat_counter(&class["hitDiceUsed"], "hit dice used")?,
                });
            }
        }
        Ok(sheet)
    }

    /// Every counted use under `value`, however deep the sheet nests it.
    fn limited_uses(&mut self, value: &Value) -> Result<(), String> {
        for item in value.as_array().into_iter().flatten() {
            self.limited_uses(item)?;
        }
        if let (Some(id), Some(kind), Some(used)) = (
            value["id"].as_u64(),
            value["entityTypeId"].as_u64(),
            value["limitedUse"].get("numberUsed"),
        ) {
            let uses = combat_counter(used, "limited uses")?;
            // Raw maxUses is only a base when a modifier or proficiency applies.
            let limited = &value["limitedUse"];
            let plain =
                limited["statModifierUsesId"].is_null() && limited["useProficiencyBonus"] != true;
            let max = limited["maxUses"].as_i64().filter(|max| plain && *max > 0);
            self.name(
                format!("limited/{kind}/{id}"),
                value,
                "Limited-use resource",
                json!({"id": id, "entityTypeId": kind, "uses": uses}),
                max,
            );
        }
        for (key, child) in value.as_object().into_iter().flatten() {
            if key != "definition" && key != "limitedUse" {
                self.limited_uses(child)?;
            }
        }
        Ok(())
    }

    /// A group with its own name on the sheet, else its definition's.
    fn name(&mut self, key: String, source: &Value, or: &str, group: Value, limit: Option<i64>) {
        let label = [&source["name"], &source["definition"]["name"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|name| !name.trim().is_empty())
            .unwrap_or(or);
        self.labels.insert(key.clone(), label.into());
        if let Some(limit) = limit {
            self.limits.insert(key.clone(), limit);
        }
        self.groups.insert(key, group);
    }

    pub fn attach(&mut self, record: EntitySnapshot) {
        self.record = Some(Arc::new(record));
    }

    /// The sheet may change while a rest waits in its form.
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

fn source_id(value: &Value, what: &str) -> Result<u64, String> {
    value["id"]
        .as_u64()
        .ok_or_else(|| format!("{what} has no source ID."))
}

#[derive(Clone, Debug)]
pub(super) struct Mutation {
    pub method: Method,
    pub route: String,
    pub body: Value,
    /// The whole group as the sheet must hold it after this write.
    pub expected: Value,
}

/// The writes that make the sheet's group `key` hold `target`, in field order.
pub(super) fn mutations(
    remote: &Remote,
    key: &str,
    target: &Value,
) -> Result<Vec<Mutation>, String> {
    let old = remote.groups.get(key).and_then(Value::as_object);
    let old = old.ok_or("This combat stat is unavailable on the sheet.")?;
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
        // Conditions, coins and items have a write for each field, each read back on its own.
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
    active: Arc<AtomicBool>,
}

impl Transport for Live {
    fn read(&mut self) -> Result<Remote, String> {
        if !self.active.load(Ordering::SeqCst) {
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
        remote.attach(record);
        Ok(remote)
    }

    fn write(&mut self, mutation: &Mutation) -> Result<(), String> {
        if !self.active.load(Ordering::SeqCst) {
            return Err("Sync stopped before writing.".into());
        }
        let url = format!("{BASE}{}", mutation.route);
        let request = self.client.request(mutation.method.clone(), url);
        let response = self
            .session
            .authorize(request)?
            .json(&mutation.body)
            .send()
            .map_err(
                |_| "D&D Beyond did not answer the write. Read the sheet before you try again.",
            )?;
        match response.status().as_u16() {
            200..300 => {}
            401 | 403 => {
                return Err("D&D Beyond denied this write. Reconnect and check that this sign-in can edit the character.".into());
            }
            400 => {
                return Err(
                    "D&D Beyond rejected the change. The sheet may have changed elsewhere.".into(),
                );
            }
            429 => {
                return Err("D&D Beyond is limiting writes. Try again later.".into());
            }
            _ => return Err("D&D Beyond could not confirm the write.".into()),
        }
        let answer: Value = response.json().map_err(|_| "Unexpected write response.")?;
        if answer["success"] != true {
            return Err("D&D Beyond did not accept the change.".into());
        }
        Ok(())
    }
}

pub(super) struct Outcome {
    pub remote: Remote,
    pub blocked: BTreeMap<String, String>,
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

/// Read the sheet, write what differs and has not changed there too, and read each write back.
pub(super) fn exchange(
    transport: &mut impl Transport,
    baseline: Option<&Remote>,
    desired: &Groups,
    blocked: &BTreeSet<String>,
    read_only: bool,
) -> Result<Outcome, String> {
    let mut remote = transport.read()?;
    let mut problems = BTreeMap::new();
    for (baseline, key, target) in outbound(baseline, desired, blocked, read_only) {
        let now = remote.groups.get(key);
        if now == Some(target) {
            continue;
        }
        if now != baseline.groups.get(key) || (key == "hp" && baseline.max_hp != remote.max_hp) {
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
                for change in changes {
                    let sent = transport.write(&change);
                    remote = transport.read()?;
                    if remote.groups.get(key) != Some(&change.expected) {
                        let why = sent.err().unwrap_or_else(|| {
                            "The sheet does not show this change. Check it before you try again."
                                .into()
                        });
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
        blocked: BTreeMap::new(),
    };
    Ok((outcome, taken))
}

/// The typed action travels back with its confirmation.
pub(super) type Reply = Result<(Outcome, Option<Result<SheetAction, String>>), String>;

pub(super) struct Exchange {
    pub baseline: Option<Remote>,
    pub desired: Groups,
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
        let outcome = exchange(wire, baseline, &self.desired, &self.blocked, self.read_only)?;
        Ok((outcome, None))
    }

    pub fn send_live(
        self,
        session: Session,
        campaign: String,
        id: String,
        active: Arc<AtomicBool>,
    ) -> Reply {
        with_sheet(session, campaign, id, active, |live| self.send(live))
    }
}

/// One conversation at a time for each character, through its last read-back.
fn with_sheet<T>(
    session: Session,
    campaign: String,
    id: String,
    active: Arc<AtomicBool>,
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
        active,
    })
}

/// What D&D Beyond answered to an action sent outside a sync, and the sheet read after it.
#[derive(Debug)]
pub struct SentOnce {
    pub taken: Result<(), String>,
    pub record: Option<EntitySnapshot>,
}

/// One action on its way to one character outside a sync. Its answer comes once.
pub struct Sending {
    epoch: u64,
    campaign: String,
    receiver: mpsc::Receiver<SentOnce>,
    #[cfg(any(test, feature = "test-support"))]
    simulated: mpsc::Sender<SentOnce>,
}

impl Sending {
    /// The answer, once it came. A lost thread, sign-in or campaign link leaves it unconfirmed.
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

/// Send `action` once to character `id`, outside a running sync. Test builds send nothing.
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
            let active = Arc::new(AtomicBool::new(true));
            let answer = with_sheet(session, campaign, id, active, |live| act(live, &action));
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

impl SheetEdits {
    pub(crate) fn descriptions(&self) -> Vec<String> {
        self.values
            .iter()
            .map(|(key, value)| {
                let label = self
                    .names
                    .get(key)
                    .map_or_else(|| group_label(key), String::as_str);
                format!("{label}: {}", describe(key, Some(value), self.max_hp))
            })
            .collect()
    }
}

/// Current HP from the HP group, never below 0.
pub(super) fn current_hp(hp: &Value, max_hp: i64) -> i64 {
    (max_hp - hp["removedHitPoints"].as_i64().unwrap_or(0)).max(0)
}

pub(super) fn describe(key: &str, value: Option<&Value>, max_hp: i64) -> String {
    let Some(value) = value else {
        return "Unavailable".into();
    };
    let fields = || value.as_object().into_iter().flatten();
    let joined = |words: Vec<String>| match words.as_slice() {
        [] => "None".to_owned(),
        words => words.join(", "),
    };
    match key {
        "hp" => format!(
            "{} HP, {} temporary HP",
            super::fraction(current_hp(value, max_hp), max_hp),
            value["temporaryHitPoints"]
        ),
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
                .map(|(level, count)| {
                    format!("Level {}: {count} spent", level.trim_start_matches("level"))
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

/// `describe` for one side of a conflict: of slots and coins, only the ones that differ.
pub(super) fn describe_change(
    key: &str,
    value: Option<&Value>,
    other: Option<&Value>,
    max_hp: i64,
) -> String {
    if matches!(key, "slots" | "pact" | "currency")
        && let (Some(Value::Object(fields)), Some(other)) = (value, other)
    {
        let mut changed = fields.clone();
        changed.retain(|field, count| other.get(field) != Some(count));
        if !changed.is_empty() {
            return describe(key, Some(&changed.into()), max_hp);
        }
    }
    describe(key, value, max_hp)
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
        key if key.starts_with("creature/") => "Companion HP",
        _ => "Limited-use resource",
    }
}
