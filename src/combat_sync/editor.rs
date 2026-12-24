//! The values of a sheet that the DM steps and ticks, and the rests they send.
use super::{
    ActionState, COINS, CONDITIONS, CombatSync, Count, EntitySnapshot, HitDice, MAX_HP_BONUS,
    READ_ONLY, Remote, SheetAction, WAIT_FOR_READ, counted,
};
use serde_json::{Value, json};
use splat_content::recovery;
use std::{ops::RangeInclusive, time::Instant};

const MAX_COUNT: i64 = 1_000_000;
const SLOTS: [&str; 9] = [
    "level1", "level2", "level3", "level4", "level5", "level6", "level7", "level8", "level9",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: String,
    pub field: &'static str,
    pub label: String,
    pub name: String,
    pub value: i64,
    pub range: RangeInclusive<i64>,
    pub note: Option<String>,
}

pub struct Section {
    pub id: &'static str,
    pub title: String,
    pub things: Vec<(String, Vec<Step>)>,
}

pub struct Editor {
    pub unread: Option<String>,
    pub life: Vec<Step>,
    pub inspiration: Option<bool>,
    pub conditions: Option<Vec<(u64, &'static str, bool)>>,
    pub exhaustion: Option<Step>,
    pub sections: Vec<Section>,
}

/// A value of the sheet that the DM changes where the page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetValue {
    Life,
    Conditions,
    Inspiration,
    /// Slots or uses, by their key and name in the import.
    Pool(String, String),
    /// Slots or uses that the import has no pool for, by their place on the sheet.
    Uses(String, &'static str),
    Coins,
    Item(u64),
    Companion(u64),
}

/// One number or tick of a sheet. A condition is 0 when it is off, else 1 or its level.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Number(Step),
    Condition(u64, &'static str),
    Inspiration,
}

impl Step {
    /// Such as `1 of 3 left`.
    pub fn words(&self) -> String {
        match &self.note {
            Some(note) => format!("{} {note}", self.value),
            None => self.value.to_string(),
        }
    }
}

impl Field {
    /// The level of Exhaustion is the condition itself, so both controls change one value.
    pub fn of(step: &Step) -> Self {
        let exhaustion = CONDITIONS.iter().find(|(id, _)| *id == 4);
        match exhaustion.filter(|_| step.key == "conditions") {
            Some((id, name)) => Self::Condition(*id, name),
            None => Self::Number(step.clone()),
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Self::Number(step) => &step.key,
            Self::Condition(..) => "conditions",
            Self::Inspiration => "inspiration",
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Number(step) => &step.name,
            Self::Condition(_, name) => name,
            Self::Inspiration => "Inspiration",
        }
    }

    /// Its name in the group.
    pub fn part(&self) -> String {
        match self {
            Self::Number(step) => step.field.to_owned(),
            Self::Condition(id, _) => id.to_string(),
            Self::Inspiration => "inspiration".to_owned(),
        }
    }
}

/// The item or the companion of the sheet that has this group.
fn thing<'a>(raw: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    let (kind, id) = key.split_once('/')?;
    let list = match kind {
        "item" => "inventory",
        "creature" => "creatures",
        _ => return None,
    };
    let id = id.parse::<u64>().ok()?;
    let mut things = raw.get_mut(list)?.as_array_mut()?.iter_mut();
    things.find(|thing| thing["id"] == id)
}

impl CombatSync {
    pub(super) fn count(&self, key: &str, field: &str) -> Option<Count> {
        let value = self.desired.get(key)?.get(field)?;
        Some(self.sheet()?.count(key, field, value, &self.counts))
    }

    fn plain(
        &self,
        key: &str,
        field: &'static str,
        label: &str,
        range: RangeInclusive<i64>,
    ) -> Option<Step> {
        Some(Step {
            value: self.count(key, field)?.number,
            key: key.to_owned(),
            field,
            label: label.to_owned(),
            name: label.to_owned(),
            range,
            note: None,
        })
    }

    /// Uses, slots or charges: what is left, or what is spent when the sheet names no limit.
    fn left(&self, key: &str, field: &'static str, label: &str, limit: i64) -> Option<Step> {
        let most = self.count(key, field)?.most;
        let step = self.plain(key, field, label, 0..=most.unwrap_or(limit))?;
        let note = most.map_or("spent, limit unknown".to_owned(), |n| {
            format!("of {n} left")
        });
        Some(Step {
            note: Some(note),
            ..step
        })
    }

    pub fn editor(&self) -> Option<Editor> {
        let sheet = self.sheet()?;
        let hp = self.count("hp", "removedHitPoints");
        let max_hp = hp.and_then(|hp| hp.most).unwrap_or(sheet.max_hp);
        let life = [
            ("hp", "removedHitPoints", "Current HP", 0..=max_hp),
            ("hp", "temporaryHitPoints", "Temporary HP", 0..=MAX_HP_BONUS),
            (
                "hp_bonus",
                "bonusHitPoints",
                "Maximum HP modifier",
                -MAX_HP_BONUS..=MAX_HP_BONUS,
            ),
            ("death", "successCount", "Death save successes", 0..=3),
            ("death", "failCount", "Death save failures", 0..=3),
        ]
        .into_iter()
        .filter_map(|(key, field, label, range)| {
            let mut step = self.plain(key, field, label, range)?;
            step.note = (label == "Current HP").then(|| format!("of {max_hp}"));
            Some(step)
        })
        .collect();
        let named = |prefix| self.named(sheet, prefix);
        let coins = COINS
            .iter()
            .filter_map(|(field, _, name)| self.plain("currency", field, name, 0..=MAX_COUNT))
            .collect();
        let things = |prefix, steps: &dyn Fn(&str) -> [Option<Step>; 2]| {
            let named = named(prefix).map(|(key, name)| {
                let steps = steps(key).into_iter().flatten().map(|step| Step {
                    name: format!("{name} {}", step.label.to_lowercase()),
                    ..step
                });
                (name.clone(), steps.collect())
            });
            named.collect::<Vec<_>>()
        };
        let items = things("item/", &|key| {
            [
                self.plain(key, "quantity", "Quantity", 1..=MAX_COUNT),
                self.left(key, "charges", "Charges", MAX_COUNT),
            ]
        });
        let companions = things("creature/", &|key| {
            let hurt = self.plain(key, "removedHitPoints", "Damage taken", 0..=MAX_COUNT);
            let average = sheet.limits.get(key);
            let average = average.map(|hp| format!("of {hp} HP on average"));
            [
                hurt.map(|step| Step {
                    note: average,
                    ..step
                }),
                self.plain(key, "temporaryHitPoints", "Temporary HP", 0..=MAX_HP_BONUS),
            ]
        });
        let one_list = |steps: Vec<Step>| vec![(String::new(), steps)];
        let inventory = format!("Inventory · {} items", items.len());
        let sections = [
            ("section-slots", "Spell slots", one_list(self.slots(sheet))),
            (
                "section-limited",
                "Limited uses",
                one_list(self.limited(sheet)),
            ),
            ("section-currency", "Coins", one_list(coins)),
            ("section-inventory", &inventory, items),
            ("section-companions", "Companions and summons", companions),
        ]
        .into_iter()
        .filter(|(_, _, things)| things.iter().any(|(_, steps)| !steps.is_empty()))
        .map(|(id, title, things)| Section {
            id,
            title: title.to_owned(),
            things,
        })
        .collect();
        let unread: Vec<_> = sheet
            .unread
            .iter()
            .map(|key| self.group_name(key))
            .collect();
        let present = self.desired.get("conditions").and_then(Value::as_object);
        Some(Editor {
            unread: (!unread.is_empty()).then(|| {
                let names = unread.join(", ");
                format!("Splat cannot read these on the D&D Beyond sheet, so you cannot change them here: {names}.")
            }),
            life,
            inspiration: self
                .desired
                .get("inspiration")
                .map(|group| group["inspiration"] == true),
            conditions: present.map(|present| {
                CONDITIONS
                    .iter()
                    .map(|(id, name)| (*id, *name, present.contains_key(&id.to_string())))
                    .collect()
            }),
            exhaustion: self.plain("conditions", "4", "Exhaustion level", 1..=6),
            sections,
        })
    }

    fn slots(&self, sheet: &Remote) -> Vec<Step> {
        let mut slots = Vec::new();
        for (key, label) in [("slots", "Spell slots"), ("pact", "Pact slots")] {
            for (level, field) in (1..).zip(SLOTS) {
                let step = self.left(key, field, &format!("{label}, level {level}"), 99);
                // The sheet pads every group. A level counts when it has a pool or a spent slot.
                slots.extend(step.filter(|step| {
                    sheet.most(key, field).is_some()
                        || step.value > 0
                        || self.sheet_value(key).is_some_and(|group| group[field] != 0)
                }));
            }
        }
        slots
    }

    fn named<'a>(
        &'a self,
        sheet: &'a Remote,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a String)> {
        let labels = sheet.labels.iter();
        labels.filter(move |(key, _)| key.starts_with(prefix) && self.desired.contains_key(*key))
    }

    fn limited(&self, sheet: &Remote) -> Vec<Step> {
        let named = self.named(sheet, "limited/");
        named
            .filter_map(|(key, label)| self.left(key, "uses", label, MAX_COUNT))
            .collect()
    }

    /// The slots and uses that the import has no pool for, such as the slots of a character with
    /// two casting classes. Before the sync reads the sheet they come from its last import.
    pub fn other_pools(&self, record: &EntitySnapshot) -> Vec<Step> {
        if !self.ready() {
            let read = Remote::pools(&record.source.raw);
            let read = Self {
                desired: read.groups.clone(),
                remote: Some(read),
                fresh: true,
                enabled: true,
                ..Self::default()
            };
            let mut steps = read.other_pools(record);
            for step in &mut steps {
                if !self.is_sent(&step.key, step.field)
                    && let Some(unsent) = self.count(&step.key, step.field)
                {
                    step.value = unsent.number;
                }
            }
            return steps;
        }
        let Some(sheet) = self.sheet() else {
            return Vec::new();
        };
        let pools = record.definition.splat_resources.iter();
        let pools = pools.filter_map(|(key, pool)| {
            self.place(&SheetValue::Pool(key.clone(), pool.name.clone()))
        });
        let pools: Vec<_> = pools.collect();
        let mut steps = self.slots(sheet);
        steps.extend(self.limited(sheet));
        steps.retain(|step| {
            let of = |(key, part): &(String, Option<String>)| {
                *key == step.key && part.as_ref().is_none_or(|part| part == step.field)
            };
            !pools.iter().any(of)
        });
        steps
    }

    pub fn edit_blocker(&self, key: &str) -> Option<&'static str> {
        let sheet = self.sheet().ok_or(WAIT_FOR_READ);
        sheet.and_then(|sheet| sheet.editable(key)).err()
    }

    fn edit(&mut self, key: &str, field: &str, value: Option<Value>) {
        if self.edit_blocker(key).is_none()
            && let Some(Value::Object(group)) = self.desired.get_mut(key)
            && group.get(field) != value.as_ref()
        {
            match value {
                Some(value) => group.insert(field.to_owned(), value),
                None => group.remove(field),
            };
            self.changed = Some(Instant::now());
        }
    }

    pub fn step(&mut self, step: &Step, value: i64) {
        let (key, field) = (step.key.as_str(), step.field);
        let Some(shown) = self.count(key, field) else {
            return;
        };
        let (low, high) = step.range.clone().into_inner();
        let number = value.clamp(low.min(shown.number), high.max(shown.number));
        if number == shown.number || self.edit_blocker(key).is_some() {
            return;
        }
        let count = Count { number, ..shown };
        let most = self.sheet().and_then(|sheet| sheet.most(key, field));
        self.edit(key, field, Some(count.spent(most).into()));
        if counted(key, field) {
            let counts = self.counts.entry(key.to_owned()).or_default();
            counts.insert(field.to_owned(), count);
        }
    }

    pub fn value(&self, field: &Field) -> Option<i64> {
        match field {
            Field::Number(step) => Some(self.count(&step.key, step.field)?.number),
            Field::Condition(..) => {
                let level = self.desired.get(field.key())?.get(field.part());
                Some(level.map_or(0, |level| level.as_i64().unwrap_or(1)))
            }
            Field::Inspiration => {
                let on = self.desired.get(field.key())?["inspiration"] == true;
                Some(on.into())
            }
        }
    }

    /// The limit that a count is left of.
    pub fn limit(&self, field: &Field) -> Option<i64> {
        match field {
            Field::Number(step) => self.count(&step.key, step.field)?.most,
            _ => None,
        }
    }

    pub fn set(&mut self, field: &Field, to: i64) {
        let (key, part) = (field.key(), field.part());
        match field {
            Field::Number(step) => self.step(step, to),
            Field::Condition(id, _) => {
                let level = if *id == 4 { to.into() } else { Value::Null };
                self.edit(key, &part, (to != 0).then_some(level));
            }
            Field::Inspiration => self.edit(key, &part, Some((to != 0).into())),
        }
    }

    /// D&D Beyond has this value of Splat.
    pub fn is_sent(&self, key: &str, part: &str) -> bool {
        let at = |group: Option<&Value>| group.and_then(|group| group.get(part)).cloned();
        at(self.sheet_value(key)) == at(self.desired.get(key))
    }

    /// The group that holds a value, and the part of it that is this one pool.
    pub fn place(&self, value: &SheetValue) -> Option<(String, Option<String>)> {
        let key = match value {
            SheetValue::Life => "hp".to_owned(),
            SheetValue::Conditions => "conditions".to_owned(),
            SheetValue::Inspiration => "inspiration".to_owned(),
            SheetValue::Coins => "currency".to_owned(),
            SheetValue::Item(id) => format!("item/{id}"),
            SheetValue::Companion(id) => format!("creature/{id}"),
            SheetValue::Uses(key, part) => return Some((key.clone(), Some((*part).to_owned()))),
            SheetValue::Pool(pool, name) => {
                for (prefix, group) in [("spell_slots_", "slots"), ("pact_slots_", "pact")] {
                    if let Some(level) = pool.strip_prefix(prefix) {
                        return Some((group.to_owned(), Some(format!("level{level}"))));
                    }
                }
                let id = pool.strip_prefix("feature_")?;
                let own = |(key, label): &(&String, &String)| {
                    let uses = key.starts_with("limited/") && key.rsplit('/').next() == Some(id);
                    uses && *label == name
                };
                self.sheet()?.labels.iter().find(own)?.0.clone()
            }
        };
        Some((key, None))
    }

    pub fn steps(&self, value: &SheetValue) -> Vec<Step> {
        let (Some(editor), Some((key, part))) = (self.editor(), self.place(value)) else {
            return Vec::new();
        };
        let own =
            |step: &Step| step.key == key && part.as_ref().is_none_or(|part| part == step.field);
        let sections = editor.sections.into_iter().flat_map(|part| part.things);
        let steps = sections.flat_map(|(_, steps)| steps);
        match value {
            SheetValue::Life => editor.life,
            SheetValue::Conditions => editor.exhaustion.into_iter().collect(),
            _ => steps.filter(own).collect(),
        }
    }

    /// The sheet with each change that D&D Beyond has not confirmed.
    pub fn with_edits(&self, record: &EntitySnapshot) -> EntitySnapshot {
        let mut sheet = record.clone();
        let (now, raw) = (&mut sheet.initial, &mut sheet.source.raw);
        let edited = |key: &str, part: &str| {
            let to = self.desired.get(key)?.get(part)?;
            let was = self.sheet_value(key).and_then(|group| group.get(part));
            (was != Some(to)).then_some(to)
        };
        let conditions = self.desired.get("conditions").and_then(Value::as_object);
        if let Some(on) =
            conditions.filter(|_| self.sheet_value("conditions") != self.desired.get("conditions"))
        {
            let on = CONDITIONS.iter().filter_map(|(id, name)| {
                let level = on.get(&id.to_string())?;
                Some(json!({"name": name, "level": level}))
            });
            now.conditions = on.collect();
        }
        for (key, group) in &self.desired {
            for part in group.as_object().into_iter().flat_map(|group| group.keys()) {
                let Some(to) = edited(key, part) else {
                    continue;
                };
                let left = self.count(key, part).map_or(0, |count| count.number);
                let saves = left.try_into().unwrap_or_default();
                match (key.as_str(), part.as_str()) {
                    ("hp", "removedHitPoints") => now.hp = left,
                    ("hp", _) => now.temporary_hp = left,
                    ("death", "successCount") => now.death_saves.successes = saves,
                    ("death", _) => now.death_saves.failures = saves,
                    ("inspiration", _) => now.inspiration = to == true,
                    ("currency", _) => raw["currencies"][part] = to.clone(),
                    _ => {
                        let thing = thing(raw, key);
                        thing.into_iter().for_each(|thing| match part.as_str() {
                            "charges" => thing["limitedUse"]["numberUsed"] = to.clone(),
                            _ => thing[part] = to.clone(),
                        });
                    }
                }
            }
        }
        for (key, pool) in &record.definition.splat_resources {
            let value = SheetValue::Pool(key.clone(), pool.name.clone());
            let place = self.place(&value);
            let spent = place.and_then(|(group, part)| {
                edited(&group, part.as_deref().unwrap_or("uses"))?.as_i64()
            });
            if let Some(spent) = spent {
                now.resources.insert(key.clone(), (pool.max - spent).max(0));
            }
        }
        sheet
    }

    pub fn hit_dice(&self) -> &[HitDice] {
        self.sheet().map_or(&[], |sheet| &sheet.hit_dice)
    }

    pub fn at_zero_hp(&self) -> bool {
        self.count("hp", "removedHitPoints")
            .is_some_and(|hp| hp.number == 0)
    }

    pub fn action_blocker(&self) -> Option<&'static str> {
        if !self.ready() {
            Some("Wait for the first sheet read.")
        } else if self.read_only() {
            Some(READ_ONLY)
        } else if self.busy() || self.awaiting_action() {
            Some(WAIT_FOR_READ)
        } else if !self.blocked.is_empty() {
            Some("Settle the conflicts first.")
        } else if self.dirty() {
            Some("Wait until your changes reach D&D Beyond.")
        } else {
            None
        }
    }

    pub fn form_blocker(&self) -> Option<&'static str> {
        self.action_blocker().or_else(|| match self.form.as_ref()? {
            SheetAction::RestoreLife { .. } => {
                (!self.at_zero_hp()).then_some("The character is no longer at 0 HP.")
            }
            SheetAction::ShortRest { rejected, .. } if !rejected.is_empty() => {
                Some("Correct the Hit Dice amounts or cancel this rest.")
            }
            SheetAction::ShortRest { hit_dice, .. } => {
                let changed = self.sheet()?.check_rest_dice(hit_dice).is_err();
                changed.then_some("The hit dice changed. Check the amounts or cancel this rest.")
            }
            SheetAction::LongRest { .. } => None,
        })
    }

    pub fn open_rest(&mut self, long: bool) {
        if self.form.is_none() && self.action_blocker().is_none() {
            self.form = Some(SheetAction::rest(long));
        }
    }

    pub fn open_restore(&mut self) {
        if self.form.is_none() && self.at_zero_hp() && self.action_blocker().is_none() {
            self.form = Some(SheetAction::RestoreLife { full: false });
        }
    }

    pub fn preparing_rest(&self) -> bool {
        matches!(
            self.form,
            Some(SheetAction::ShortRest { .. } | SheetAction::LongRest { .. })
        )
    }

    pub fn set_rest_dice(&mut self, class: u64, amount: &Result<i64, String>) {
        let dice = self.hit_dice().iter().find(|dice| dice.class == class);
        let left = dice.map_or(0, |dice| (dice.level - dice.used).max(0));
        if let Some(SheetAction::ShortRest {
            hit_dice, rejected, ..
        }) = &mut self.form
        {
            hit_dice.remove(&class);
            rejected.remove(&class);
            match amount {
                Ok(spend) => drop(hit_dice.insert(class, (*spend).clamp(0, left))),
                Err(words) => drop(rejected.insert(class, words.clone())),
            }
        }
    }

    pub fn take_rest(&mut self) -> Result<(), &'static str> {
        if let Some(reason) = self.form_blocker() {
            return Err(reason);
        }
        let action = self.form.take().ok_or("No rest is set up.")?;
        self.queue_action(action)
    }

    pub(super) fn queue_action(&mut self, action: SheetAction) -> Result<(), &'static str> {
        if let Some(reason) = self.action_blocker() {
            return Err(reason);
        }
        self.action = ActionState::Queued(action);
        self.notice = None;
        Ok(())
    }

    pub fn recover_rest(&mut self, drafts: &mut recovery::Drafts, owner: &str) {
        let sheet = self.sheet();
        if let Some(sheet) = sheet.filter(|_| self.enabled || self.preparing_rest()) {
            self.keep_rest(drafts, recovery::Kind::rest(owner, sheet.id));
        }
    }

    pub(crate) fn recover_party_rest(
        &mut self,
        drafts: &mut recovery::Drafts,
        campaign: u64,
        id: u64,
    ) {
        let live = self.enabled && self.sheet().is_some_and(|sheet| sheet.id == id);
        if live || self.preparing_rest() {
            let kind = recovery::Kind::rest(&format!("party/{campaign}"), id);
            self.keep_rest(drafts, kind);
        }
    }

    fn keep_rest(&mut self, drafts: &mut recovery::Drafts, kind: String) {
        let (draft, saved) = drafts.claim(&self.draft_editor, kind);
        if self.form.is_none() {
            self.form = saved;
        }
        draft.changes(drafts, self.preparing_rest(), || &self.form);
    }
}
