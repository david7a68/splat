//! Saved encounter runs and the rules that change their combat state.
pub mod effect;

use effect::Condition;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
pub use splat_campaign::party_hp::{Carry, Given, Health, Mark};
use splat_content::content::{
    Entry,
    inspiration::Inspiration,
    overrides::{Base, Overrides, condition_names, same_condition},
    sides::Sides,
};
use splat_content::dice::Random;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

pub const MAX_PARTICIPANTS: usize = 2000;

pub const NOBODY_PRESENT: &str =
    "Nobody is present. Choose Mark present in a row menu, or end the fight.";
pub const NOBODY_ACTS: &str =
    "Everyone present is at 0 HP. Choose Keep its turns in a row menu, or end the fight.";
pub const NOBODY_ELSE: &str = "The fight needs another participant that can take a turn.";

const TURN: &str = "’s turn.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Grouping {
    #[default]
    Identical,
    Individual,
    BySide,
    Explicit,
}
impl Grouping {
    pub const ALL: [Self; 4] = [
        Self::Identical,
        Self::Individual,
        Self::BySide,
        Self::Explicit,
    ];
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Initiative {
    pub grouping: Grouping,
    pub roster_ties: bool,
    /// Monsters at 0 HP keep their turns. By default they leave the turn order.
    #[serde(default, skip_serializing_if = "is_default")]
    pub dead_keep_turns: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InitiativeBy {
    #[default]
    Roll,
    Score,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HpBy {
    #[default]
    Average,
    Rolled,
}
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
pub const TAG_LIMIT: usize = 16;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Participant {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    pub npc: bool,
    pub initiative_group: Option<String>,
    pub initiative_mode: i8,
    pub name: String,
    pub side: String,
    pub definition: Arc<Entry>,
    pub initial: Mapping,
    pub max_hp: Option<i64>,
    /// Only `set_hp` changes it.
    hp: Option<i64>,
    pub temporary_hp: i64,
    pub armor_class: Option<i64>,
    pub initiative_bonus: Option<i64>,
    pub initiative: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_roll: Option<String>,
    pub present: bool,
    /// At 0 HP it takes no turns. The campaign's rule sets this when the fight starts or the
    /// creature joins, and the DM can change it for one row.
    #[serde(default, skip_serializing_if = "is_default")]
    pub out_at_zero: bool,
    pub conditions: Vec<Condition>,
    concentration: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    conc_saves: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conc_spell: Option<String>,
    pub successes: u8,
    pub failures: u8,
    pub notes: String,
    /// The last values D&D Beyond confirmed for this participant, never unsent ones: the next
    /// first read compares the run with these.
    pub combat_values: BTreeMap<String, serde_json::Value>,
    /// What this participant began the run with. Until a first read there is no match, so a
    /// difference from these is the DM's.
    pub started: SheetShadow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_from: Option<AddedFrom>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub initiative_by: InitiativeBy,
    #[serde(default, skip_serializing_if = "is_default")]
    pub hp_by: HpBy,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    pub base: Base,
    pub overrides: Overrides,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AddedFrom {
    pub group: String,
    pub instance: String,
    pub round: u64,
    pub group_id: Uuid,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetShadow {
    pub hp: Option<i64>,
    pub temp: i64,
    pub successes: u8,
    pub failures: u8,
    pub conditions: Vec<Condition>,
}
impl SheetShadow {
    pub fn of(p: &Participant) -> Self {
        Self {
            hp: p.hp,
            temp: p.temporary_hp,
            successes: p.successes,
            failures: p.failures,
            conditions: p.conditions.clone(),
        }
    }
}

impl Participant {
    /// Whether these differ in what the DM can change, and not only in what a sheet confirmed.
    pub fn edited(&self, now: &Self) -> bool {
        let mut was = self.clone();
        was.combat_values.clone_from(&now.combat_values);
        was.started = now.started.clone();
        was != *now
    }

    /// The one answer to who gets a turn.
    pub fn takes_turns(&self) -> bool {
        self.present && !(self.out_at_zero && self.hp == Some(0))
    }

    /// Heroes and those who fight on their side. At 0 HP they roll death saves.
    pub fn of_party(&self) -> bool {
        self.side == "party" || is_player(self)
    }

    fn leaves_at_zero(&self, rule: &Initiative) -> bool {
        match self.of_party() {
            true => self.failures == 3,
            false => !rule.dead_keep_turns,
        }
    }

    /// Whether it has a turn in round 1, before the fight follows the rule.
    pub fn starts(&self, rule: &Initiative) -> bool {
        self.present && !(self.hp == Some(0) && self.leaves_at_zero(rule))
    }

    pub fn follow_rule(&mut self, rule: &Initiative) {
        self.out_at_zero = self.leaves_at_zero(rule);
    }

    pub fn concentrates(&self) -> bool {
        self.concentration
    }

    pub fn conc_spell(&self) -> Option<&str> {
        self.conc_spell.as_deref()
    }

    pub fn conc_saves(&self) -> &[u32] {
        &self.conc_saves
    }

    /// The end of concentration clears its spell and the saves it owes.
    pub fn mark_concentration(&mut self, on: bool) {
        self.concentration = on;
        if !on {
            self.conc_saves.clear();
            self.conc_spell = None;
        }
    }

    /// Concentrate on this spell, and return the other spell that this ends.
    pub fn cast(&mut self, spell: &str) -> Option<String> {
        self.concentration = true;
        let old = self.conc_spell.replace(spell.to_owned());
        let ended = old.filter(|old| old != spell);
        if ended.is_some() {
            self.conc_saves.clear();
        }
        ended
    }

    pub fn shown_name(&self) -> String {
        if self.tag.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.tag)
        }
    }

    /// The DM's notes on it as one line.
    pub fn note_line(&self) -> Option<String> {
        let lines = self.notes.lines().map(str::trim);
        let lines = Vec::from_iter(lines.filter(|line| !line.is_empty()));
        (!lines.is_empty()).then(|| lines.join(" · "))
    }

    pub fn named_stat_block(&self) -> bool {
        self.npc_identity()
            || self.changes.as_ref().is_some_and(|changes| {
                changes
                    .overrides
                    .name
                    .as_ref()
                    .is_some_and(|name| name != &self.definition.name)
            })
    }
    pub fn npc_identity(&self) -> bool {
        self.definition.fields.contains_key("splat_run_npc_name")
    }
    pub fn stat_changes(&self) -> bool {
        self.changes.as_ref().is_some_and(|changes| {
            let mut overrides = changes.overrides.clone();
            if self.npc_identity() {
                overrides.name = None;
            }
            overrides.changes_creature()
        })
    }
    pub fn shows_death_saves(&self) -> bool {
        self.hp == Some(0) && (self.of_party() || self.successes > 0 || self.failures > 0)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(
        key: String,
        side: String,
        entry: Entry,
        starting: &Mapping,
        present: bool,
    ) -> Result<Self, String> {
        Self::with_overrides(key, side, entry, starting, &Overrides::default(), present)
    }
    pub fn with_overrides(
        key: String,
        side: String,
        entry: Entry,
        starting: &Mapping,
        overrides: &Overrides,
        present: bool,
    ) -> Result<Self, String> {
        let mut base = Base::of(&entry, &side);
        let resolved = overrides
            .resolve_for(&entry, &side)
            .map_err(|error| format!("{}: {error}", entry.name))?;
        let mut initial = entry
            .fields
            .get("splat_initial")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default();
        initial.extend(starting.clone());
        let number = |field: &str| -> Result<Option<i64>, String> {
            initial
                .get(field)
                .map(|v| {
                    v.as_i64().filter(|n| *n >= 0).ok_or_else(|| {
                        let words = if field == "hp" { "HP" } else { "Temporary HP" };
                        format!(
                            "{}: its starting {words} must be a whole number, 0 or more.",
                            entry.name
                        )
                    })
                })
                .transpose()
        };
        let max_hp = resolved.max_hp;
        let hp = if overrides.max_hp.is_some() && !starting.contains_key("hp") {
            max_hp
        } else {
            number("hp")?.or(max_hp)
        };
        if overrides.max_hp.is_some()
            && let (Some(hp), Some(max)) = (hp, max_hp)
            && hp > max
        {
            return Err(format!(
                "{key}: starting HP {hp} is above the changed maximum of {max}."
            ));
        }
        let temporary_hp = number("temporary_hp")?.unwrap_or(0);
        let mut conditions: Vec<String> = initial
            .get("conditions")
            .map(condition_names)
            .unwrap_or_default();
        base.conditions = conditions.clone();
        for condition in &overrides.conditions {
            if !conditions.iter().any(|c| same_condition(c, condition)) {
                conditions.push(condition.clone());
            }
        }
        let mut conditions: Vec<Condition> = conditions.into_iter().map(Condition::Label).collect();
        if !party_member(&entry) {
            conditions.extend(effect::from_stat_block(&entry.body));
        }
        let counter = |name: &str| {
            initial
                .get("death_saves")
                .and_then(|v| v.get(name))
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(3) as u8
        };
        Ok(Self {
            npc: !party_member(&entry),
            initiative_group: None,
            initiative_mode: 0,
            key,
            name: resolved.name,
            side: resolved.side,
            max_hp,
            hp,
            temporary_hp,
            armor_class: resolved.armor_class,
            initiative_bonus: resolved.initiative_bonus,
            initiative: None,
            shared_roll: None,
            present,
            out_at_zero: false,
            conditions: conditions.clone(),
            concentration: false,
            conc_saves: Vec::new(),
            conc_spell: None,
            successes: counter("successes"),
            failures: counter("failures"),
            notes: String::new(),
            combat_values: BTreeMap::new(),
            started: SheetShadow {
                hp,
                temp: temporary_hp,
                successes: counter("successes"),
                failures: counter("failures"),
                conditions,
            },
            changes: (!overrides.is_empty()).then(|| Changes {
                base,
                overrides: overrides.clone(),
            }),
            added_from: None,
            slot: None,
            tag: String::new(),
            initiative_by: InitiativeBy::Roll,
            hp_by: HpBy::Average,
            definition: Arc::new(entry),
            initial,
        })
    }
    /// `take`: the values that Party gives.
    pub fn mark(&self, take: CarryHp) -> Mark {
        let temp = matches!(take, CarryHp::Both);
        Mark::new(self.health(), self.max_hp, [true, temp])
    }

    pub fn health(&self) -> Health {
        [self.hp, Some(self.temporary_hp)]
    }

    /// What Party gives now. None: no player, or one that Party does not know.
    pub fn follow(&self, carry: &Carry, mark: &mut Mark) -> Option<Given> {
        let player = is_player(self).then_some(self.definition.id)?;
        carry.follow(player, self.max_hp, self.health(), mark)
    }

    pub fn take_hp(&mut self, given: &Given) {
        if self.health() == given.shown {
            return;
        }
        let [hp, temp] = given.shown;
        self.set_hp(hp);
        self.temporary_hp = temp.unwrap_or(0);
        if !given.rested {
            let [hp, temp] = given.party;
            self.started.hp = hp;
            self.started.temp = temp.unwrap_or(0);
        }
    }
    pub fn hp(&self) -> Option<i64> {
        self.hp
    }

    pub fn health_known(&self) -> bool {
        matches!((self.hp, self.max_hp), (Some(hp), Some(max)) if max > 0 && hp >= 0 && hp <= max)
    }

    pub fn set_health(&mut self, hp: Option<i64>, max: Option<i64>) -> Result<(), &'static str> {
        if hp.is_some_and(|n| n < 0)
            || max.is_some_and(|n| n <= 0)
            || matches!((hp, max), (Some(h), Some(m)) if h > m)
        {
            return Err("HP must be between zero and a positive maximum.");
        }
        self.set_hp(hp);
        self.max_hp = max;
        Ok(())
    }

    /// A dead hero has no turn, until a failure goes or HP comes back.
    pub fn set_death_saves(&mut self, successes: u8, failures: u8) {
        if self.of_party() && (self.failures == 3) != (failures == 3) {
            self.out_at_zero = failures == 3;
        }
        (self.successes, self.failures) = (successes, failures);
    }

    /// HP from 0 clears the death saves. HP 0 ends concentration.
    pub fn set_hp(&mut self, hp: Option<i64>) {
        if self.hp == Some(0) && hp.is_some_and(|hp| hp > 0) {
            self.set_death_saves(0, 0);
        }
        // The DM can mark it again for a creature that is at 0 HP.
        if hp == Some(0) && self.hp != Some(0) {
            self.mark_concentration(false);
        }
        self.hp = hp;
    }

    pub fn set_temporary_hp(&mut self, amount: i64) -> Result<(), &'static str> {
        if amount < 0 {
            return Err("Temporary HP cannot be negative.");
        }
        self.temporary_hp = amount;
        Ok(())
    }

    pub fn damage(&mut self, amount: i64) -> Result<(i64, i64), &'static str> {
        if amount < 0 {
            return Err("Damage cannot be negative.");
        }
        let hp = self.hp.ok_or("Set current HP first.")?;
        let absorbed = amount.min(self.temporary_hp);
        let remaining = hp.saturating_sub(amount - absorbed).max(0);
        self.temporary_hp -= absorbed;
        self.set_hp(Some(remaining));
        Ok((absorbed, remaining))
    }

    pub fn heal(&mut self, amount: i64) -> Result<i64, &'static str> {
        if amount < 0 {
            return Err("Healing cannot be negative.");
        }
        let hp = self.hp.ok_or("Set current HP first.")?;
        let max = self.max_hp.ok_or("Set maximum HP first.")?;
        let remaining = hp.saturating_add(amount).min(max);
        self.set_hp(Some(remaining));
        Ok(remaining)
    }

    pub fn fit_for_combat(&self) -> bool {
        !self.present || self.health_known()
    }

    pub fn ready(&self) -> bool {
        self.fit_for_combat() && (!self.present || self.initiative.is_some())
    }
}

pub fn some_names(names: &[&str]) -> String {
    const SHOWN: usize = 3;
    if names.len() > SHOWN {
        format!(
            "{} and {} more",
            names[..SHOWN].join(", "),
            names.len() - SHOWN
        )
    } else {
        splat_campaign::and_list(names)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub value: i64,
    pub dice: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Setup,
    Running,
    Ended {
        outcome: String,
    },
}

fn log_adds_period(outcome: &str) -> bool {
    !outcome.is_empty() && !outcome.ends_with(['.', '?', '!'])
}

impl Phase {
    pub fn outcome_words(&self) -> String {
        match self {
            Self::Ended { outcome } if outcome.is_empty() => "No outcome recorded".to_owned(),
            Self::Ended { outcome } => format!("Outcome: {outcome}"),
            Self::Setup => "Setup".to_owned(),
            Self::Running => "Paused".to_owned(),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct State {
    pub participants: Vec<Participant>,
    #[serde(default, skip_serializing_if = "Sides::is_empty")]
    pub sides: Sides,
    /// The rows that are in the fight, in turn order. A removed creature has no place here. It
    /// stays in `participants`, absent, so the other rows keep their numbers.
    pub order: Vec<usize>,
    pub cursor: usize,
    pub round: u64,
    /// The initiative count that the round reached: the total at which the last turn started, or
    /// `i64::MIN` for no total. It only falls in a round, whatever the DM does to the totals. None
    /// in Setup. A file from before this field gets it when it is read (`SavedRun::reopen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    /// The reminders at a count that the start of this turn said. The next turn replaces them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
    pub phase: Phase,
    /// Exact outcomes the Timeline can still hold, even after Undo removed the log entry.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub past_outcomes: Arc<BTreeSet<String>>,
    pub log: Vec<String>,
    pub last_change: Option<String>,
    pub random: Random,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub loot: BTreeMap<String, Vec<Found>>,
}

/// The turn that a line of the Log starts: the words before it, its round, its creature, and the
/// words after it.
pub fn turn_in(line: &str) -> Option<(&str, &str, &str, &str)> {
    let (head, after) = line.split_once(TURN)?;
    let (before, turn) = head.rsplit_once("Round ")?;
    let (round, who) = turn.split_once(": ")?;
    round.parse::<u64>().ok()?;
    Some((before.trim_end(), round, who, after.trim_start()))
}

impl State {
    pub fn keep_sides(&mut self) {
        for p in &self.participants {
            self.sides.admit(&p.side, &Sides::default());
        }
    }

    pub fn take_damage(&mut self, dealt: impl IntoIterator<Item = (usize, i64)>) {
        for (row, damage) in dealt.into_iter().filter(|(_, damage)| *damage > 0) {
            let p = self.participants.get_mut(row);
            if let Some(p) = p.filter(|p| p.concentration) {
                p.conc_saves.push((damage / 2).clamp(10, 30) as u32);
            }
        }
    }

    pub fn conc_check(&self, row: usize) -> Option<u32> {
        self.participants
            .get(row)
            .and_then(|p| p.conc_saves().first().copied())
    }

    pub fn conc_saves_after(&self, row: usize) -> usize {
        self.participants
            .get(row)
            .map_or(0, |p| p.conc_saves().len().saturating_sub(1))
    }

    pub fn record_conc_save(&mut self, row: usize, made: bool) -> Result<String, String> {
        let dc = self
            .conc_check(row)
            .ok_or("No concentration save is due for this participant.")?;
        let p = &mut self.participants[row];
        let who = p.shown_name();
        if made {
            p.conc_saves.remove(0);
            return Ok(format!("{who}: concentration save made (DC {dc})."));
        }
        p.mark_concentration(false);
        Ok(format!(
            "{who}: concentration save failed (DC {dc}). Concentration ends."
        ))
    }

    fn need(&self, what: &str, lacks: impl Fn(&Participant) -> bool) -> Option<String> {
        let rows = self.participants.iter().filter(|p| lacks(p));
        let names: Vec<&str> = rows.map(|p| p.name.as_str()).collect();
        let verb = if names.len() == 1 { "needs" } else { "need" };
        (!names.is_empty()).then(|| format!("{} {verb} {what}.", some_names(&names)))
    }

    pub fn unfit_for_combat(&self) -> Option<String> {
        self.need("valid HP", |p| !p.fit_for_combat())
    }

    /// Whether the row is in the fight. `participants` also holds the removed ones.
    pub fn has(&self, row: usize) -> bool {
        self.order.contains(&row)
    }

    /// The row whose turn it is.
    pub fn current(&self) -> Option<usize> {
        (self.phase == Phase::Running)
            .then(|| self.order[self.cursor])
            .filter(|&row| self.participants[row].present)
    }

    pub fn summary(&self, id: Uuid) -> FightSummary {
        let listed = self.listed();
        let current = self.current();
        FightSummary {
            id,
            ended: matches!(self.phase, Phase::Ended { .. }),
            end_reason: self.phase.outcome_words(),
            turn: listed.iter().position(|row| Some(*row) == current),
            rows: listed
                .into_iter()
                .map(|row| FightRow::from(&self.participants[row]))
                .collect(),
            log: self.log.iter().rev().cloned().collect(),
        }
    }

    /// The creatures in the fight, as the file lists them.
    pub fn here(&self) -> impl Iterator<Item = (usize, &Participant)> {
        let placed: BTreeSet<usize> = self.order.iter().copied().collect();
        let rows = self.participants.iter().enumerate();
        rows.filter(move |(row, _)| placed.contains(row))
    }

    /// A creature that dies on its own turn keeps that turn until the DM goes on.
    pub fn sits_out(&self, row: usize) -> bool {
        let p = &self.participants[row];
        let turn = self.phase == Phase::Running && self.order.get(self.cursor) == Some(&row);
        self.phase != Phase::Setup && !p.takes_turns() && !(turn && p.present)
    }

    /// The rows as every list shows them: in Setup as the file has them, then in the order of the
    /// turns, with those that sit out last.
    pub fn listed(&self) -> Vec<usize> {
        let mut rows = self.order.clone();
        if self.phase == Phase::Setup {
            rows.sort_unstable();
        }
        rows.sort_by_key(|row| self.sits_out(*row));
        rows
    }

    /// Why no turn can start.
    pub fn no_turns(&self) -> Option<&'static str> {
        let some = |takes: fn(&Participant) -> bool| self.participants.iter().any(takes);
        if some(Participant::takes_turns) {
            None
        } else if some(|p| p.present) {
            Some(NOBODY_ACTS)
        } else {
            Some(NOBODY_PRESENT)
        }
    }

    pub fn not_ready(&self, rule: &Initiative) -> Option<String> {
        if self.no_turns() == Some(NOBODY_PRESENT) {
            return Some("Mark at least one participant present.".into());
        }
        let unplaced = |p: &Participant| p.present && p.initiative.is_none();
        let all_dead = || "Everyone present is at 0 HP. Heal one before you start.".into();
        self.unfit_for_combat()
            .or_else(|| self.need("initiative", unplaced))
            .or_else(|| self.first_turn(rule).is_none().then(all_dead))
    }

    /// The place in the order that has the first turn of round 1.
    pub fn first_turn(&self, rule: &Initiative) -> Option<usize> {
        let mut rows = self.order.iter().map(|row| &self.participants[*row]);
        rows.position(|p| p.starts(rule))
    }

    pub fn begin(&mut self, rule: &Initiative) -> Result<String, String> {
        if self.phase != Phase::Setup {
            return Err("Combat has already started.".into());
        }
        if let Some(reason) = self.not_ready(rule) {
            return Err(reason);
        }
        for p in &mut self.participants {
            p.follow_rule(rule);
        }
        self.sort_initiative(rule.roster_ties);
        self.cursor = self.first_turn(rule).ok_or(NOBODY_ACTS)?;
        self.round = 1;
        self.phase = Phase::Running;
        let first = self.total(self.order[self.cursor]);
        self.count = Some(first);
        self.said = effect::passed(self, &[(i64::MAX, first)]);
        Ok(self.turn_line(Vec::new()))
    }

    fn total(&self, row: usize) -> i64 {
        self.participants[row].initiative.unwrap_or(i64::MIN)
    }

    fn turn_line(&self, started: Vec<String>) -> String {
        let name = self.participants[self.order[self.cursor]].shown_name();
        let turn = format!("Round {}: {name}{TURN}", self.round);
        let said = self.said.iter().map(|words| format!("{words}."));
        Vec::from_iter([turn].into_iter().chain(said).chain(started)).join(" ")
    }

    pub fn next_turn(&mut self, roster_ties: bool) -> Result<String, String> {
        if self.phase != Phase::Running {
            return Err("Begin combat first.".into());
        }
        let next = self.turn_after(roster_ties);
        self.start(next.ok_or_else(|| self.no_turns().unwrap_or(NOBODY_PRESENT))?)
    }

    fn start(&mut self, next: NextTurn) -> Result<String, String> {
        let ending = self.order[self.cursor];
        let from = self.count.unwrap_or(self.total(ending));
        let starting = next.row;
        let to = self.total(starting);
        if next.new_round {
            self.round = self.round.checked_add(1).ok_or("Round limit reached.")?;
            self.count = Some(to);
        } else {
            self.count = Some(from.min(to));
        }
        self.order = next.order;
        self.point_at(starting);
        use effect::Edge::{End, Start};
        let mut ended = effect::turn(self, End, ending)?;
        // What counts on a dead creature's turn still counts when its place passes.
        for row in next.passed {
            ended.extend(effect::turn(self, Start, row)?);
            ended.extend(effect::turn(self, End, row)?);
        }
        self.log.extend(ended.into_iter().map(|(line, _)| line));
        self.said = match next.new_round {
            true => effect::passed(self, &[(from, i64::MIN), (i64::MAX, to)]),
            false => effect::passed(self, &[(from, to)]),
        };
        // What the new turn starts stands in its line, not in the turn before.
        let started = effect::turn(self, Start, starting)?;
        // The header says the rolls with the reminders of this turn.
        let own = format!("{}: ", self.participants[starting].shown_name());
        let rolls = started.iter().filter(|(_, rolled)| *rolled);
        let rolls = Vec::from_iter(rolls.map(|(line, _)| {
            let roll = line.strip_prefix(&own).unwrap_or(line);
            roll.trim_end_matches('.').to_owned()
        }));
        let line = self.turn_line(started.into_iter().map(|(line, _)| line).collect());
        self.said.extend(rolls);
        Ok(line)
    }

    /// A creature that is not here never has the turn while another one can act.
    pub fn pass_turn_on(&mut self, roster_ties: bool) -> Result<Option<String>, String> {
        let gone = self.phase == Phase::Running
            && !self.participants[self.order[self.cursor]].present
            && self.no_turns().is_none();
        gone.then(|| self.next_turn(roster_ties)).transpose()
    }

    /// Take a creature out of the fight. Returns the turn that starts, if it had the turn. The
    /// last one that can take a turn stays, whoever has the turn.
    pub fn remove(&mut self, row: usize, roster_ties: bool) -> Result<Option<String>, String> {
        let current = self.order[self.cursor];
        let running = self.phase == Phase::Running;
        let needs_turn = running && (current == row || self.no_turns().is_none());
        self.participants[row].present = false;
        if self.order == [row] || (needs_turn && self.no_turns().is_some()) {
            return Err(NOBODY_ELSE.into());
        }
        if current == row
            && running
            && let Some(mut next) = self.turn_after(roster_ties)
        {
            // It is out of the fight before the next turn starts.
            next.order.retain(|other| *other != row);
            return self.start(next).map(Some);
        }
        self.order.retain(|other| *other != row);
        self.point_at(current);
        Ok(None)
    }

    /// Puts the cursor on the row. One that is not in the order leaves it on the first.
    fn point_at(&mut self, row: usize) {
        let place = self.order.iter().position(|other| *other == row);
        self.cursor = place.unwrap_or(0);
    }

    pub fn end(&mut self, outcome: String) -> Result<String, String> {
        if self.phase != Phase::Running {
            return Err("Begin combat before ending it.".into());
        }
        self.phase = Phase::Ended {
            outcome: outcome.clone(),
        };
        let mut entry = format!("Ended in round {}.", self.round);
        if !outcome.is_empty() {
            Arc::make_mut(&mut self.past_outcomes).insert(outcome.clone());
            entry.push_str(&format!(" Outcome: {outcome}"));
            if log_adds_period(&outcome) {
                entry.push('.');
            }
        }
        Ok(entry)
    }

    pub fn continue_fight(&mut self) -> Result<String, String> {
        if !matches!(self.phase, Phase::Ended { .. }) {
            return Err("This fight has not ended.".into());
        }
        self.phase = Phase::Running;
        Ok(format!(
            "Fight continued. Round {}: {}{TURN}",
            self.round,
            self.participants[self.order[self.cursor]].shown_name()
        ))
    }

    pub fn sort_initiative(&mut self, roster_ties: bool) {
        if roster_ties {
            self.order.sort_unstable();
        }
        let rows = &self.participants;
        let total = |i: &usize| std::cmp::Reverse(rows[*i].initiative);
        self.order.sort_by_key(total);
    }
    fn goes_before(&self, a: usize, b: usize, roster_ties: bool) -> bool {
        let total = |row: usize| self.participants[row].initiative;
        total(a) > total(b) || (roster_ties && total(a) == total(b) && a < b)
    }
    pub fn in_place(&self, at: usize, roster_ties: bool, skip: Option<usize>) -> bool {
        let index = self.order[at];
        let others = |i: &&usize| Some(**i) != skip;
        let previous = self.order[..at].iter().rfind(others);
        let next = self.order[at + 1..].iter().find(others);
        !previous.is_some_and(|previous| self.goes_before(index, *previous, roster_ties))
            && !next.is_some_and(|next| self.goes_before(*next, index, roster_ties))
    }
    pub fn moves_after_turn(&self) -> Option<usize> {
        (self.phase == Phase::Running && !self.in_place(self.cursor, false, None))
            .then(|| self.order[self.cursor])
    }

    /// The order when this turn ends, and the place where the round goes on. The current creature
    /// moves to its new total then, and can act again.
    fn rest_of_round(&self, roster_ties: bool) -> (Vec<usize>, usize) {
        let Some(moved) = self.moves_after_turn() else {
            return (self.order.clone(), self.cursor + 1);
        };
        let (order, place) = self.placed(moved, roster_ties, None);
        (order, self.cursor + usize::from(place <= self.cursor))
    }

    /// The rows that still act in this round, after the turn of the current one.
    pub fn acts_later(&self, roster_ties: bool) -> BTreeSet<usize> {
        let (order, from) = self.rest_of_round(roster_ties);
        order.into_iter().skip(from).collect()
    }

    /// The one answer to who has the next turn. It can be the current creature.
    pub fn turn_after(&self, roster_ties: bool) -> Option<NextTurn> {
        let (order, from) = self.rest_of_round(roster_ties);
        let mut passed = Vec::new();
        for at in (from..order.len()).chain(0..from) {
            let row = order[at];
            if self.participants[row].takes_turns() {
                return Some(NextTurn {
                    row,
                    new_round: at < from,
                    order,
                    passed,
                });
            }
            passed.push(row);
        }
        None
    }

    /// The order with the row at its total, and its place there.
    fn placed(&self, row: usize, ties: bool, waiting: Option<usize>) -> (Vec<usize>, usize) {
        let mut order = self.order.clone();
        order.retain(|i| *i != row);
        let mut rows = order.iter();
        let place = rows
            .position(|i| Some(*i) != waiting && self.goes_before(row, *i, ties))
            .unwrap_or(order.len());
        order.insert(place, row);
        (order, place)
    }
    /// A row that is not in the fight comes into it.
    pub fn enter(&mut self, row: usize, roster_ties: bool, waiting: Option<usize>) {
        self.order.push(row);
        if self.phase == Phase::Running {
            self.take_place_in_order(row, roster_ties, waiting);
        }
    }
    pub fn take_place_in_order(&mut self, index: usize, roster_ties: bool, waiting: Option<usize>) {
        let current = self.order[self.cursor];
        self.order = self.placed(index, roster_ties, waiting).0;
        self.point_at(current);
    }
}

/// A turn that did not start yet.
pub struct NextTurn {
    pub row: usize,
    new_round: bool,
    /// The order when it starts.
    order: Vec<usize>,
    /// The rows that cannot take their turn.
    passed: Vec<usize>,
}

pub fn roll_initiative(random: &mut Random, bonus: i64, mode: i8) -> Result<(i64, i64), String> {
    let first = i64::from(random.die(20)?);
    let die = if mode == 0 {
        first
    } else {
        let second = i64::from(random.die(20)?);
        if mode > 0 {
            first.max(second)
        } else {
            first.min(second)
        }
    };
    Ok((die, die.checked_add(bonus).ok_or("Initiative overflow.")?))
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Recovery {
    pub closed_order: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<Uuid>,
    pub copy_number: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedRun {
    /// Only in a setup of an older Splat, until it reads Party: the order of the last rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_order: Option<u64>,
    /// How far this setup has read Party, by row.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub party: BTreeMap<usize, Mark>,
    pub version: u32,
    pub recovery: Recovery,
    pub campaign: Uuid,
    pub id: Uuid,
    pub name: String,
    pub source: Uuid,
    pub initiative: Initiative,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspiration: Option<Inspiration>,
    pub state: State,
    pub setup_details: String,
    pub keep_party_synced: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spent_inspiration: BTreeSet<String>,
}

impl SavedRun {
    pub fn reopen(bytes: &[u8], campaign: Option<Uuid>) -> Result<Self, String> {
        let mut saved: Self =
            serde_json::from_slice(bytes).map_err(|error| format!("Invalid saved run: {error}"))?;
        let other = campaign.is_some_and(|campaign| saved.campaign != campaign);
        if saved.version != 1 || other || saved.id.is_nil() {
            return Err("Unsupported run version or wrong campaign.".into());
        }
        if !valid_state(&saved.state) {
            return Err("Saved run state is invalid; its file has not been changed.".into());
        }
        let state = &mut saved.state;
        // Before runs kept outcomes, only the log held the earlier endings.
        if state.past_outcomes.is_empty() {
            let outcomes = Arc::make_mut(&mut state.past_outcomes);
            let mut current = if let Phase::Ended { outcome } = &state.phase
                && !outcome.is_empty()
            {
                outcomes.insert(outcome.clone());
                Some(outcome.as_str())
            } else {
                None
            };
            for line in state.log.iter().rev() {
                let Some((round, words)) = line
                    .strip_prefix("Ended in round ")
                    .and_then(|rest| rest.split_once(". Outcome: "))
                else {
                    continue;
                };
                if round.parse::<u64>().is_err() || words.is_empty() {
                    continue;
                }
                let bare = words.strip_suffix('.').filter(|s| log_adds_period(s));
                // The phase gives the exact spelling of the last ending.
                if let Some(exact) = current.take()
                    && (words == exact || bare == Some(exact))
                {
                    continue;
                }
                outcomes.insert(words.to_owned());
                if let Some(bare) = bare {
                    outcomes.insert(bare.to_owned());
                }
            }
        }
        if state.phase != Phase::Setup && state.count.is_none() {
            state.count = Some(state.total(state.order[state.cursor]));
        }
        Ok(saved)
    }
}
fn valid_state(state: &State) -> bool {
    let count = state.participants.len();
    let order: BTreeSet<_> = state.order.iter().copied().collect();
    let removed = |(row, p): (usize, &Participant)| order.contains(&row) || !p.present;
    count > 0
        && count <= MAX_PARTICIPANTS
        && state.order.len() == order.len()
        && order.last().is_some_and(|last| *last < count)
        && state.participants.iter().enumerate().all(removed)
        && state.cursor < state.order.len()
        && state.participants.iter().all(|p| {
            p.temporary_hp >= 0
                && p.successes <= 3
                && p.failures <= 3
                && (-1..=1).contains(&p.initiative_mode)
        })
        && match state.phase {
            Phase::Setup => state.round == 0,
            _ => state.round > 0 && state.unfit_for_combat().is_none(),
        }
}

/// Which starting values the DM left open for the previous fight or rest.
#[derive(Clone, Copy)]
pub enum CarryHp {
    Both,
    HpOnly,
}

pub struct FightSummary {
    pub id: Uuid,
    pub ended: bool,
    pub end_reason: String,
    pub rows: Vec<FightRow>,
    /// The place in `rows` of the creature whose turn it is.
    pub turn: Option<usize>,
    pub log: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FightRow {
    pub id: Uuid,
    pub name: String,
    pub player: bool,
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub temporary_hp: i64,
    /// Successes, then failures.
    pub death_saves: (u64, u64),
    pub conditions: Vec<Condition>,
    pub present: bool,
    pub concentration: bool,
}

pub fn is_player(p: &Participant) -> bool {
    party_member(&p.definition)
}

pub fn party_member(entry: &Entry) -> bool {
    entry.fields.contains_key("splat_external")
        || (entry.fields.contains_key("splat_party")
            && entry.fields.contains_key("splat_character"))
}

impl From<&Participant> for FightRow {
    fn from(p: &Participant) -> Self {
        Self {
            id: p.definition.id,
            name: p.name.clone(),
            player: is_player(p),
            hp: p.hp,
            max_hp: p.max_hp,
            temporary_hp: p.temporary_hp,
            death_saves: (p.successes.into(), p.failures.into()),
            conditions: p.conditions.clone(),
            present: p.present,
            concentration: p.concentrates(),
        }
    }
}

pub fn check_saved_text(text: &str) -> Result<(), String> {
    SavedRun::reopen(text.as_bytes(), None).map(drop)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static BODY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn body_reads() -> usize {
    BODY_READS.get()
}

pub fn read_saved_bytes(path: &Path) -> Result<Vec<u8>, String> {
    #[cfg(any(test, feature = "test-support"))]
    BODY_READS.set(BODY_READS.get() + 1);
    let fault = splat_content::file_fault::on_read(path);
    match fs::metadata(path) {
        Ok(file) if file.len() > 64 * 1024 * 1024 => {
            Err("Saved run exceeds the size limit.".into())
        }
        Ok(_) => fs::read(path).map_err(fault),
        Err(error) => Err(fault(error)),
    }
}

pub fn read_saved(path: &Path, campaign: Uuid) -> Result<SavedRun, String> {
    reopen_file(path, &read_saved_bytes(path)?, campaign)
}

pub fn reopen_file(path: &Path, bytes: &[u8], campaign: Uuid) -> Result<SavedRun, String> {
    SavedRun::reopen(bytes, Some(campaign)).map_err(|reason| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        format!("{}: {reason}", name.to_string_lossy())
    })
}

pub fn party_at_end(path: &Path, campaign: Uuid) -> Result<BTreeMap<Uuid, (i64, i64)>, String> {
    Ok(party_hp(&read_saved(path, campaign)?.state))
}

pub fn party_hp(state: &State) -> BTreeMap<Uuid, (i64, i64)> {
    state
        .participants
        .iter()
        .filter(|p| is_player(p))
        .filter_map(|p| Some((p.definition.id, (p.hp?, p.temporary_hp))))
        .collect()
}

pub fn fight_summary(path: &Path, campaign: Uuid) -> Result<FightSummary, String> {
    let run = read_saved(path, campaign)?;
    Ok(saved_summary(&run))
}

pub fn saved_summary(run: &SavedRun) -> FightSummary {
    run.state.summary(run.id)
}

impl Participant {
    pub fn row_key(&self) -> &str {
        self.slot.as_deref().unwrap_or(&self.key)
    }
    pub fn loot_lines(&self) -> Vec<String> {
        self.changes
            .as_ref()
            .and_then(|changes| changes.overrides.loot.as_deref())
            .map(splat_content::content::loot::parts)
            .unwrap_or_default()
    }

    pub fn loot_ready(&self) -> bool {
        self.hp == Some(0)
            && self
                .changes
                .as_ref()
                .is_some_and(|changes| changes.overrides.loot.is_some())
    }
}
