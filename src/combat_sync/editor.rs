//! The values of a sheet that the DM steps and ticks, and the rests they send.
use super::{
    ActionState, COINS, CONDITIONS, CombatSync, HitDice, MAX_HP_BONUS, READ_ONLY, SheetAction,
    WAIT_FOR_READ,
};
use serde_json::Value;
use splat_content::recovery;
use std::{ops::RangeInclusive, time::Instant};

/// The largest count Splat sends for a coin, an item or a use.
const MAX_COUNT: i64 = 1_000_000;
const SLOTS: [&str; 9] = [
    "level1", "level2", "level3", "level4", "level5", "level6", "level7", "level8", "level9",
];

/// One number of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub key: String,
    pub field: &'static str,
    pub label: String,
    /// Its name apart from other things': `Wand of Web charges spent`.
    pub name: String,
    pub value: i64,
    pub range: RangeInclusive<i64>,
    pub note: Option<String>,
}

/// A foldable part of the editor: the numbers of each thing, by its name (empty for one list).
pub struct Section {
    pub id: &'static str,
    pub title: String,
    pub things: Vec<(String, Vec<Step>)>,
}

/// Every value of the last read that Splat can send.
pub struct Editor {
    pub writable: bool,
    /// Hit points and death saves.
    pub life: Vec<Step>,
    pub inspiration: Option<bool>,
    pub conditions: Option<Vec<(u64, &'static str, bool)>>,
    pub exhaustion: Option<Step>,
    pub sections: Vec<Section>,
}

impl CombatSync {
    fn number(&self, key: &str, field: &str) -> Option<i64> {
        let value = self.desired.get(key)?.get(field)?.as_i64().unwrap_or(0);
        Some(match (key, field) {
            // The sheet keeps the damage. The DM reads HP.
            ("hp", "removedHitPoints") => (self.max_hp()? - value).max(0),
            _ => value,
        })
    }

    fn plain(
        &self,
        key: &str,
        field: &'static str,
        label: &str,
        range: RangeInclusive<i64>,
    ) -> Option<Step> {
        Some(Step {
            value: self.number(key, field)?,
            key: key.to_owned(),
            field,
            label: label.to_owned(),
            name: label.to_owned(),
            range,
            note: None,
        })
    }

    /// `None` before the first read.
    pub fn editor(&self) -> Option<Editor> {
        let sheet = self.remote.as_ref()?;
        let max_hp = sheet.max_hp;
        let pool = |name: &str| {
            let record = sheet.record.as_ref()?;
            record.definition.splat_resources.get(name)
        };
        let left = |value: i64, max: Option<i64>| {
            Some(max.map_or_else(
                || "Limit unknown".to_owned(),
                |max| format!("{} of {max} left", (max - value).max(0)),
            ))
        };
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
        for (key, resource, label) in [
            ("slots", "spell_slots", "Spell slots"),
            ("pact", "pact_slots", "Pact slots"),
        ] {
            for (level, field) in (1..).zip(SLOTS) {
                let max = pool(&format!("{resource}_{level}")).map(|pool| pool.max);
                let words = format!("{label}, level {level}");
                let Some(mut step) = self.plain(key, field, &words, 0..=max.unwrap_or(99)) else {
                    continue;
                };
                // The sheet pads every group. A level counts when it has a pool or a spent slot.
                if max.is_some()
                    || step.value > 0
                    || self.sheet_value(key).is_some_and(|group| group[field] != 0)
                {
                    step.note = left(step.value, max);
                    slots.push(step);
                }
            }
        }
        let named = |prefix: &'static str| {
            let labels = sheet.labels.iter();
            labels
                .filter(move |(key, _)| key.starts_with(prefix) && self.desired.contains_key(*key))
        };
        let limited = named("limited/")
            .filter_map(|(key, label)| {
                let mut step = self.plain(key, "uses", label, 0..=MAX_COUNT)?;
                let id = key.rsplit('/').next()?;
                let max = pool(&format!("feature_{id}")).filter(|pool| pool.name == *label);
                let max = max.map(|pool| pool.max).or(sheet.limits.get(key).copied());
                step.note = left(step.value, max);
                Some(step)
            })
            .collect();
        let coins = COINS
            .iter()
            .filter_map(|(field, _, name)| self.plain("currency", field, name, 0..=MAX_COUNT))
            .collect();
        let things = |prefix, fields: [(&'static str, &str, RangeInclusive<i64>, &str); 2]| {
            named(prefix)
                .map(|(key, name)| {
                    let steps = fields.iter().filter_map(|(field, label, range, note)| {
                        let mut step = self.plain(key, field, label, range.clone())?;
                        step.name = format!("{name} {}", label.to_lowercase());
                        let max = sheet.limits.get(key).filter(|_| !note.is_empty());
                        step.note = max.map(|max| note.replace('#', &max.to_string()));
                        Some(step)
                    });
                    (name.clone(), steps.collect())
                })
                .collect::<Vec<_>>()
        };
        let items = things(
            "item/",
            [
                ("quantity", "Quantity", 1..=MAX_COUNT, ""),
                ("charges", "Charges spent", 0..=MAX_COUNT, "of #"),
            ],
        );
        let companions = things(
            "creature/",
            [
                (
                    "removedHitPoints",
                    "Damage taken",
                    0..=MAX_COUNT,
                    "Stat block average # HP",
                ),
                ("temporaryHitPoints", "Temporary HP", 0..=MAX_HP_BONUS, ""),
            ],
        );
        let one_list = |steps: Vec<Step>| vec![(String::new(), steps)];
        let inventory = format!("Inventory · {} items", items.len());
        let sections = [
            ("section-slots", "Spell slots spent", one_list(slots)),
            ("section-limited", "Limited uses spent", one_list(limited)),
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
        let present = self.desired.get("conditions").and_then(Value::as_object);
        Some(Editor {
            writable: sheet.can_edit,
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

    fn edit(&mut self, key: &str, field: &str, value: Option<Value>) {
        let writable = self.remote.as_ref().is_some_and(|sheet| sheet.can_edit);
        if writable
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

    /// A value already outside its range may step back towards it.
    pub fn step(&mut self, step: &Step, value: i64) {
        let Some(shown) = self.number(&step.key, step.field) else {
            return;
        };
        let (low, high) = step.range.clone().into_inner();
        let value = value.clamp(low.min(shown), high.max(shown));
        if value != shown {
            let hp = step.key == "hp" && step.field == "removedHitPoints";
            let value = if hp {
                self.max_hp().unwrap_or(0) - value
            } else {
                value
            };
            self.edit(&step.key, step.field, Some(value.into()));
        }
    }

    pub fn set_inspiration(&mut self, on: bool) {
        self.edit("inspiration", "inspiration", Some(on.into()));
    }

    /// Exhaustion starts at level 1.
    pub fn set_condition(&mut self, id: u64, present: bool) {
        let level = if id == 4 { 1.into() } else { Value::Null };
        self.edit("conditions", &id.to_string(), present.then_some(level));
    }

    /// Each class's hit dice, from the last read.
    pub fn hit_dice(&self) -> &[HitDice] {
        self.remote.as_ref().map_or(&[], |sheet| &sheet.hit_dice)
    }

    pub fn at_zero_hp(&self) -> bool {
        self.number("hp", "removedHitPoints") == Some(0)
    }

    /// Why a sheet action cannot go now.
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

    /// Why the open form cannot go as it stands.
    pub fn form_blocker(&self) -> Option<&'static str> {
        self.action_blocker().or_else(|| match self.form.as_ref()? {
            SheetAction::RestoreLife { .. } => {
                (!self.at_zero_hp()).then_some("The character is no longer at 0 HP.")
            }
            SheetAction::ShortRest { rejected, .. } if !rejected.is_empty() => {
                Some("Correct the Hit Dice amounts or cancel this rest.")
            }
            SheetAction::ShortRest { hit_dice, .. } => {
                let changed = self.remote.as_ref()?.check_rest_dice(hit_dice).is_err();
                changed.then_some("The hit dice changed. Check the amounts or cancel this rest.")
            }
            SheetAction::LongRest { .. } => None,
        })
    }

    /// Set a rest up before it goes. True while that form is open.
    pub fn open_rest(&mut self, long: bool) -> bool {
        if self.form.is_none() && self.action_blocker().is_none() {
            self.form = Some(SheetAction::rest(long));
        }
        match self.form {
            Some(SheetAction::ShortRest { .. }) => !long,
            Some(SheetAction::LongRest { .. }) => long,
            _ => false,
        }
    }

    pub fn open_restore(&mut self) {
        if self.form.is_none() && self.at_zero_hp() && self.action_blocker().is_none() {
            self.form = Some(SheetAction::RestoreLife { full: false });
        }
    }

    pub fn preparing_rest(&self) -> bool {
        self.form.as_ref().is_some_and(SheetAction::is_rest)
    }

    pub fn recovery_open(&self) -> bool {
        self.form.is_some()
    }

    /// The hit dice of one class for the short rest, or the words typed that are no number.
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

    /// Send the form's action with the next exchange, once.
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

    pub fn cancel_rest(&mut self) {
        self.form = None;
    }

    /// The run's form for the sheet of `owner`. It waits for the sheet's own identity.
    pub fn recover_rest(&mut self, drafts: &mut recovery::Drafts, owner: &str) {
        let sheet = self.remote.as_ref();
        if let Some(sheet) = sheet.filter(|_| self.enabled || self.preparing_rest()) {
            self.keep_rest(drafts, recovery::Kind::rest(owner, sheet.id));
        }
    }

    /// A stopped Party sheet still owns its draft for this campaign.
    pub(crate) fn recover_party_rest(
        &mut self,
        drafts: &mut recovery::Drafts,
        campaign: u64,
        id: u64,
    ) {
        let live = self.enabled && self.remote.as_ref().is_some_and(|sheet| sheet.id == id);
        if live || self.preparing_rest() {
            let kind = recovery::Kind::rest(&format!("party/{campaign}"), id);
            self.keep_rest(drafts, kind);
        }
    }

    fn keep_rest(&mut self, drafts: &mut recovery::Drafts, kind: recovery::Kind) {
        let (draft, saved) = drafts.claim(&self.draft_editor, kind);
        if self.form.is_none() {
            self.form = saved;
        }
        draft.changes(drafts, self.preparing_rest(), || &self.form);
    }
}

impl SheetAction {
    fn is_rest(&self) -> bool {
        matches!(self, Self::ShortRest { .. } | Self::LongRest { .. })
    }
}
