//! The values of a sheet that the DM steps and ticks, and the rests they send.
use super::{
    ActionState, COINS, CONDITIONS, CombatSync, Count, EntitySnapshot, HitDice, MAX_HP_BONUS,
    READ_ONLY, Remote, SheetAction, WAIT_FOR_READ, counted,
};
use serde_json::{Value, json};
use splat_content::recovery;
use std::{ops::RangeInclusive, sync::Arc, time::Instant};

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

/// The values of the last read, for a place that can only show them.
pub fn as_read(record: Arc<EntitySnapshot>) -> Option<Editor> {
    let raw = &record.source.raw;
    let id = raw["id"].as_u64()?;
    let max_hp = record.stat("max_hp")?;
    let mut sheet = Remote::from_raw(id, max_hp, raw).ok()?;
    let (now, saves) = (&record.initial, &record.initial.death_saves);
    let conditions = CONDITIONS.iter().filter_map(|(id, name)| {
        let on = now.conditions.iter().find(|on| on["name"] == *name)?;
        Some((id.to_string(), on["level"].clone()))
    });
    // A sheet can leave out the counts that sync writes. The other places show these values.
    for (key, value) in [
        (
            "hp",
            json!({"removedHitPoints": max_hp - now.hp, "temporaryHitPoints": now.temporary_hp}),
        ),
        (
            "death",
            json!({"successCount": saves.successes, "failCount": saves.failures}),
        ),
        ("conditions", Value::Object(conditions.collect())),
        ("inspiration", json!({"inspiration": now.inspiration})),
    ] {
        sheet.groups.entry(key.into()).or_insert(value);
    }
    // A pool of the import can lack the identity that a write needs.
    for (name, pool) in &record.definition.splat_resources {
        let Some(left) = now.resources.get(name) else {
            continue;
        };
        let level = |prefix| Some(format!("level{}", name.strip_prefix(prefix)?));
        let (key, field) = if let Some(level) = level("spell_slots_") {
            ("slots".to_owned(), level)
        } else if let Some(level) = level("pact_slots_") {
            ("pact".to_owned(), level)
        } else {
            let id = name.trim_start_matches("feature_");
            let own = |(key, label): &(&String, &String)| {
                key.starts_with("limited/")
                    && key.rsplit('/').next() == Some(id)
                    && **label == pool.name
            };
            let known = sheet.labels.iter().find(own).map(|(key, _)| key.clone());
            let key = known.unwrap_or_else(|| format!("limited/import/{id}"));
            sheet.labels.insert(key.clone(), pool.name.clone());
            (key, "uses".to_owned())
        };
        let group = sheet.groups.entry(key).or_insert_with(|| json!({}));
        let spent = (pool.max - left).max(0);
        if let Some(group) = group.as_object_mut() {
            group.entry(field).or_insert(spent.into());
        }
    }
    sheet.record = Some(record);
    let read = CombatSync {
        desired: sheet.groups.clone(),
        remote: Some(sheet),
        fresh: true,
        ..CombatSync::default()
    };
    read.editor()
}

impl CombatSync {
    fn count(&self, key: &str, field: &str) -> Option<Count> {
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
        let named = |prefix: &'static str| {
            let labels = sheet.labels.iter();
            labels
                .filter(move |(key, _)| key.starts_with(prefix) && self.desired.contains_key(*key))
        };
        let limited = named("limited/")
            .filter_map(|(key, label)| self.left(key, "uses", label, MAX_COUNT))
            .collect();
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
            ("section-slots", "Spell slots", one_list(slots)),
            ("section-limited", "Limited uses", one_list(limited)),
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

    pub fn set_inspiration(&mut self, on: bool) {
        self.edit("inspiration", "inspiration", Some(on.into()));
    }

    pub fn set_condition(&mut self, id: u64, present: bool) {
        let level = if id == 4 { 1.into() } else { Value::Null };
        self.edit("conditions", &id.to_string(), present.then_some(level));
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
        // The saved rest comes up to a second after the read. A form can already be open then.
        let new = |form: &SheetAction| form.is_new_rest();
        if saved.is_some() && self.form.as_ref().is_none_or(new) {
            self.form = saved;
        }
        draft.changes(drafts, self.preparing_rest(), || &self.form);
    }
}
