//! Saved encounter runs and the rules that change their combat state.
pub mod effect;
pub mod undo;

use crate::content::{
    Entry,
    inspiration::Inspiration,
    overrides::{Base, Overrides, condition_names, same_condition},
    sides::Sides,
};
use effect::Condition;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};
use splat_content::dice::Random;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

pub const MAX_PARTICIPANTS: usize = 2000;

pub const NOBODY_PRESENT: &str =
    "No participants are present. Mark one present or end the encounter.";

/// The words after a name in the log line of a new turn.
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Initiative {
    pub grouping: Grouping,
    pub roster_ties: bool,
}
impl Default for Initiative {
    fn default() -> Self {
        Self {
            grouping: Grouping::Identical,
            roster_ties: false,
        }
    }
}

/// How a creature's row takes its initiative: by a roll (as Roll NPCs does), or by its stat
/// block's initiative score (10 + its bonus). A save without the field reads as `Roll`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InitiativeBy {
    #[default]
    Roll,
    Score,
}
/// How a creature's row takes its HP: the stat block's average, or rolled from its dice. A
/// save without the field reads as `Average`.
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
/// The longest tag, in characters: a word or two that matches a miniature.
pub const TAG_LIMIT: usize = 16;

#[derive(Clone, Serialize, Deserialize)]
pub struct Participant {
    pub key: String,
    /// The roster row a copy came from, when its key is not the row's own (a row's Count past
    /// one): the run finds the row's fault by it (`row_key`). Saves without it name their row
    /// by `key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    pub npc: bool,
    pub initiative_group: Option<String>,
    pub initiative_mode: i8,
    pub name: String,
    pub side: String,
    /// Only a row of a saved Undo step may leave this out: `undo::same_definition`.
    #[serde(
        default = "undo::same_definition",
        skip_serializing_if = "undo::is_same_definition"
    )]
    pub definition: Arc<Entry>,
    pub initial: Mapping,
    pub max_hp: Option<i64>,
    /// Current HP: read with `hp()`, changed only by `set_hp`, so a rise from 0 always clears
    /// the death saves.
    hp: Option<i64>,
    pub temporary_hp: i64,
    pub armor_class: Option<i64>,
    pub initiative_bonus: Option<i64>,
    pub initiative: Option<i64>,
    /// Participants that received one shared roll keep the same key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_roll: Option<String>,
    pub present: bool,
    pub conditions: Vec<Condition>,
    /// Concentration, with its spell and its owed saves: they exist only while it is `On`.
    /// It changes only by `Participant::concentrate` (and a hit adds a save,
    /// `State::take_damage`). Read it by `concentrates`, `conc_spell` and `conc_saves`. Saved
    /// as three fields of the row (`ConcentrationFile`).
    #[serde(flatten)]
    concentration: Concentration,
    pub successes: u8,
    pub failures: u8,
    pub notes: String,
    /// The last values D&D Beyond confirmed for this participant, never unsent ones: the next
    /// first read compares the run with these. Older saves may hold unsent values here.
    #[serde(default)]
    pub combat_values: BTreeMap<String, serde_json::Value>,
    /// What this participant began the run with. Until a first read there is no match, so a
    /// difference from these is the DM's. Older saves do not have it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<SheetShadow>,
    /// What the encounter or group changed, with the values they replaced. It is frozen here,
    /// so a later edit of the encounter file does not change this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    /// The encounter group this participant arrived in, during the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_from: Option<AddedFrom>,
    /// A short tag the DM gives this row during the run, such as a miniature's colour, shown
    /// on the row. Saves from before tags do not have it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
    /// How this row took its initiative and its HP in Setup. Saves from before these choices
    /// do not have them, and read as today's roll and average.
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
    /// One addition. The same group added twice is two of these, each with its own roll.
    pub instance: String,
    #[serde(default)]
    pub round: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Uuid>,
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

/// A participant's concentration. Its spell and the saves it owes belong to `On`, so neither
/// can stand while the participant does not concentrate: `Off` carries nothing. Its moves are
/// `Participant::concentrate`, and a hit adds a save (`State::take_damage`).
///
/// ```compile_fail
/// use splat_campaign::encounter_run::Concentration;
/// // A spell without concentration cannot be written.
/// let _ = Concentration::Off { spell: Some("Moonbeam".into()), saves: vec![] };
/// ```
///
/// Its twin compiles and differs only in the state: the spell under `On`.
///
/// ```
/// use splat_campaign::encounter_run::Concentration;
/// let _ = Concentration::On { spell: Some("Moonbeam".into()), saves: vec![] };
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "ConcentrationFile", into = "ConcentrationFile")]
pub enum Concentration {
    #[default]
    Off,
    On {
        /// The spell, when a spell tile named it (`Run::concentrate_on`): a second spell ends
        /// the first. None for concentration marked by hand.
        spell: Option<String>,
        /// The saves still owed, oldest first, each by its DC: one for each hit while it
        /// concentrates (`State::take_damage`). They are made in order. A failed save or the
        /// end of concentration clears them.
        saves: Vec<u32>,
    },
    /// Read from a file that says the row does not concentrate, yet names a spell or owed
    /// saves beside it. It reads as `Off`, and the values are not kept. No run or Undo step
    /// opens with it (`valid_state`, #1138), so Splat never writes it.
    Leftover,
}

/// How a run file holds `Concentration`: three fields of the row. A file without the saves has
/// none pending, and one without the spell names none.
#[derive(Clone, Serialize, Deserialize)]
struct ConcentrationFile {
    concentration: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    conc_saves: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conc_spell: Option<String>,
}
impl From<ConcentrationFile> for Concentration {
    fn from(file: ConcentrationFile) -> Self {
        if file.concentration {
            Self::On {
                spell: file.conc_spell,
                saves: file.conc_saves,
            }
        } else if file.conc_saves.is_empty() && file.conc_spell.is_none() {
            Self::Off
        } else {
            Self::Leftover
        }
    }
}
impl From<Concentration> for ConcentrationFile {
    fn from(concentration: Concentration) -> Self {
        match concentration {
            Concentration::Off | Concentration::Leftover => Self {
                concentration: false,
                conc_saves: Vec::new(),
                conc_spell: None,
            },
            Concentration::On { spell, saves } => Self {
                concentration: true,
                conc_saves: saves,
                conc_spell: spell,
            },
        }
    }
}

/// A move of a participant's concentration (`Participant::concentrate`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConcMove<'a> {
    /// Marked by hand (Conc, Shift+C): the spell it names, if any, stays.
    Mark,
    /// A spell tile cast this spell: a different spell it concentrated on ends, with the saves
    /// owed for it.
    Cast(&'a str),
    /// Concentration ends (by hand, or a failed save): its spell and every save owed go.
    End,
}

impl Participant {
    /// Whether this participant concentrates.
    pub fn concentrates(&self) -> bool {
        matches!(self.concentration, Concentration::On { .. })
    }

    /// The spell it concentrates on, when a spell tile named it.
    pub fn conc_spell(&self) -> Option<&str> {
        match &self.concentration {
            Concentration::On { spell, .. } => spell.as_deref(),
            Concentration::Off | Concentration::Leftover => None,
        }
    }

    /// The concentration saves it owes, oldest first, by DC.
    pub fn conc_saves(&self) -> &[u32] {
        match &self.concentration {
            Concentration::On { saves, .. } => saves,
            Concentration::Off | Concentration::Leftover => &[],
        }
    }

    /// The one move of concentration: the mark, its spell and the saves owed change together
    /// here and nowhere else. It gives the spell that ended, if a cast ended one.
    pub fn concentrate(&mut self, to: ConcMove<'_>) -> Option<String> {
        match (to, &mut self.concentration) {
            (ConcMove::Mark, Concentration::On { .. }) => None,
            (ConcMove::Mark, off) => {
                *off = Concentration::On {
                    spell: None,
                    saves: Vec::new(),
                };
                None
            }
            (ConcMove::Cast(cast), Concentration::On { spell, saves }) => {
                let ended = spell.replace(cast.to_owned()).filter(|old| old != cast);
                if ended.is_some() {
                    saves.clear();
                }
                ended
            }
            (ConcMove::Cast(cast), off) => {
                *off = Concentration::On {
                    spell: Some(cast.to_owned()),
                    saves: Vec::new(),
                };
                None
            }
            (ConcMove::End, concentration) => {
                *concentration = Concentration::Off;
                None
            }
        }
    }

    /// The concentration saves it owes, to change: none while it does not concentrate.
    fn conc_saves_mut(&mut self) -> Option<&mut Vec<u32>> {
        match &mut self.concentration {
            Concentration::On { saves, .. } => Some(saves),
            Concentration::Off | Concentration::Leftover => None,
        }
    }

    /// The participant's name as the run shows it wherever the DM reads or picks a row: the
    /// roster, the dock, the Log, the DM screen. With its tag after it, when it has one
    /// (`Guard 2 · red base`).
    pub fn shown_name(&self) -> String {
        if self.tag.is_empty() {
            self.name.clone()
        } else {
            format!("{} · {}", self.name, self.tag)
        }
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
    /// Keep existing counts visible even when the participant is not on the party side.
    pub fn shows_death_saves(&self) -> bool {
        // A linked player sheet makes death saves on any side name the DM chose.
        self.hp == Some(0)
            && (self.side == "party" || is_player(self) || self.successes > 0 || self.failures > 0)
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
    /// `starting` is the slot's own starting state. A changed maximum starts the creature at
    /// that maximum, unless `starting` gives its HP. That value must then fit.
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
        // Free words from an encounter stay labels: nothing typed in prep starts to count.
        let mut conditions: Vec<Condition> = conditions.into_iter().map(Condition::Label).collect();
        // A creature's counters come from its stat block: legendary actions, recharges and
        // uses a day (`effect::from_stat_block`).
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
            conditions: conditions.clone(),
            concentration: Concentration::Off,
            successes: counter("successes"),
            failures: counter("failures"),
            notes: String::new(),
            combat_values: BTreeMap::new(),
            started: Some(SheetShadow {
                hp,
                temp: temporary_hp,
                successes: counter("successes"),
                failures: counter("failures"),
                conditions,
            }),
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
    /// Begin from where the last fight left this player, not from their sheet. Returns what
    /// the sheet would have given, if that is different.
    pub fn carry_over(&mut self, carry: &Carry) -> Option<(Option<i64>, i64)> {
        if !is_player(self) {
            return None;
        }
        let from_a_fight = carry.values.get(&self.definition.id).copied();
        let (hp, temp) = match from_a_fight {
            Some(values) => values,
            None if carry.full => (self.max_hp?, 0),
            None => return None,
        };
        let hp = self.max_hp.map_or(hp, |max| hp.min(max));
        let sheet = (self.hp, self.temporary_hp);
        if sheet == (Some(hp), temp) {
            return None;
        }
        self.set_hp(Some(hp));
        self.temporary_hp = temp;
        // After a fight, what it began with, so that sync reads this as the start and not as the
        // DM's edit: a first read takes the sheet's value, as it does for any value left alone.
        // Full HP from a rest is the DM's ruling, so a sheet that differs is a conflict to settle.
        if from_a_fight.is_some()
            && let Some(started) = &mut self.started
        {
            started.hp = Some(hp);
            started.temp = temp;
        }
        Some(sheet)
    }
    /// Current HP (`set_hp` changes it).
    pub fn hp(&self) -> Option<i64> {
        self.hp
    }

    pub fn health_known(&self) -> bool {
        matches!((self.hp, self.max_hp), (Some(hp), Some(max)) if max > 0 && hp >= 0 && hp <= max)
    }

    /// Set current and maximum HP. Either may stay unknown here; whether the fight permits
    /// that is the state's rule (`State::unfit_for_combat`), checked once for every step.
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

    /// The one move that changes current HP. Someone at 0 HP who gains HP, by any path (the
    /// dock, a typed value, a sheet's sync), is stable again: their death saves start over.
    /// Undo puts a whole earlier state back and does not come here.
    pub fn set_hp(&mut self, hp: Option<i64>) {
        if self.hp == Some(0) && hp.is_some_and(|hp| hp > 0) {
            self.successes = 0;
            self.failures = 0;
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

    /// Apply damage and return the amount absorbed by temporary HP and the remaining HP.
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

    /// What a fight needs of one row: someone here has valid HP. Someone absent needs
    /// nothing until they arrive, and arrives only with valid HP.
    pub fn fit_for_combat(&self) -> bool {
        !self.present || self.health_known()
    }

    /// Ready to begin: fit for combat, and someone here has a roll.
    pub fn ready(&self) -> bool {
        self.fit_for_combat() && (!self.present || self.initiative.is_some())
    }
}

/// Up to three names as one phrase, then a count: `A`, `A and B`, `A, B and C`,
/// `A, B, C and 2 more`.
pub fn some_names(names: &[&str]) -> String {
    const SHOWN: usize = 3;
    if names.len() > SHOWN {
        format!(
            "{} and {} more",
            names[..SHOWN].join(", "),
            names.len() - SHOWN
        )
    } else {
        crate::and_list(names)
    }
}

/// `A needs …` or `A and B need …`, or nothing for no names.
fn names_need(names: &[&str], one: &str, many: &str) -> Option<String> {
    let verb = match names.len() {
        0 => return None,
        1 => one,
        _ => many,
    };
    Some(format!("{} {verb}.", some_names(names)))
}

/// What one roll found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub value: i64,
    pub dice: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    Setup,
    Running,
    Ended { outcome: String },
}

impl Phase {
    /// Results and History describe an optional outcome in the same words.
    pub fn outcome_words(&self) -> String {
        match self {
            Self::Ended { outcome } if outcome.is_empty() => "No outcome recorded".to_owned(),
            Self::Ended { outcome } => format!("Outcome: {outcome}"),
            Self::Setup => "Setup".to_owned(),
            Self::Running => "Paused".to_owned(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    pub participants: Vec<Participant>,
    #[serde(default, skip_serializing_if = "Sides::is_empty")]
    pub sides: Sides,
    pub order: Vec<usize>,
    pub cursor: usize,
    pub round: u64,
    pub phase: Phase,
    pub log: Vec<String>,
    #[serde(default)]
    pub last_change: Option<String>,
    pub random: Random,
    /// What each loot line rolled, by its place: `loot::place`. Saves from before loot have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub loot: BTreeMap<String, Vec<Found>>,
    /// What a save's damage step gave each target row, such as `Failed · 3 damage`. It
    /// belongs to the step, so Undo takes it back with the HP. Not saved.
    #[serde(skip)]
    pub roll_results: BTreeMap<usize, String>,
}

impl State {
    /// A side already in the fight keeps its role even if a group names it differently.
    pub fn keep_sides(&mut self) {
        for p in &self.participants {
            self.sides.admit(&p.side, &Sides::default());
        }
    }

    /// A step dealt this damage to these rows, before temporary HP or 0 HP took any of it. A
    /// concentrating row owes one more save for each hit, at 10 or half the damage if that is
    /// more, and at most 30, after the saves it owes already (`Participant::conc_saves`). The
    /// end of concentration clears them (`Participant::concentrate`).
    pub fn take_damage(&mut self, dealt: impl IntoIterator<Item = (usize, i64)>) {
        for (row, damage) in dealt {
            if let Some(saves) = self
                .participants
                .get_mut(row)
                .and_then(Participant::conc_saves_mut)
                && damage > 0
            {
                saves.push((damage / 2).clamp(10, 30) as u32);
            }
        }
    }

    /// The DC of this row's next concentration save, the oldest it owes, if one is due.
    pub fn conc_check(&self, row: usize) -> Option<u32> {
        self.participants
            .get(row)
            .and_then(|p| p.conc_saves().first().copied())
    }

    /// How many concentration saves this row owes after the next one.
    pub fn conc_saves_after(&self, row: usize) -> usize {
        self.participants
            .get(row)
            .map_or(0, |p| p.conc_saves().len().saturating_sub(1))
    }

    /// Record this row's concentration save: made, or failed so that concentration ends.
    pub fn record_conc_save(&mut self, row: usize, made: bool) -> Result<String, String> {
        let dc = self
            .conc_check(row)
            .ok_or("No concentration save is due for this participant.")?;
        let p = &mut self.participants[row];
        if let Some(saves) = p.conc_saves_mut() {
            saves.remove(0);
        }
        if made {
            Ok(format!(
                "{}: concentration save made (DC {dc}).",
                p.shown_name()
            ))
        } else {
            p.concentrate(ConcMove::End);
            Ok(format!(
                "{}: concentration save failed (DC {dc}). Concentration ends.",
                p.shown_name()
            ))
        }
    }

    /// The one rule for a state in a fight: each row is fit for combat
    /// (`Participant::fit_for_combat`). Begin, every step of a fight, the loader and each
    /// saved Undo state read it, so what a fight allows can always be saved and read again.
    /// Its reason names who is not fit: `Mara and Tobin need valid HP.`
    pub fn unfit_for_combat(&self) -> Option<String> {
        let names: Vec<&str> = self
            .participants
            .iter()
            .filter(|p| !p.fit_for_combat())
            .map(|p| p.name.as_str())
            .collect();
        names_need(&names, "needs valid HP", "need valid HP")
    }

    /// Setup and both Next turn controls use the same presence rule as turn advancement.
    pub fn nobody_present(&self) -> bool {
        !self.participants.iter().any(|p| p.present)
    }

    /// What Begin combat waits for, by name: valid HP first (`unfit_for_combat`), then
    /// initiative. Absent rows wait for nothing. `Mara, Tobin, Goblin 1 and 2 more need
    /// initiative.`
    pub fn not_ready(&self) -> Option<String> {
        if self.nobody_present() {
            return Some("Mark at least one participant present.".into());
        }
        self.unfit_for_combat().or_else(|| {
            let names: Vec<&str> = self
                .participants
                .iter()
                .filter(|p| p.present && p.initiative.is_none())
                .map(|p| p.name.as_str())
                .collect();
            names_need(&names, "needs initiative", "need initiative")
        })
    }

    pub fn begin(&mut self, roster_ties: bool) -> Result<String, String> {
        if self.phase != Phase::Setup {
            return Err("Combat has already started.".into());
        }
        if let Some(reason) = self.not_ready() {
            return Err(reason);
        }
        State::sort_initiative(self, roster_ties);
        self.cursor = self
            .order
            .iter()
            .position(|i| self.participants[*i].present)
            .ok_or("Mark at least one participant present.")?;
        self.round = 1;
        self.phase = Phase::Running;
        Ok(format!(
            "Round 1: {}{TURN}",
            self.participants[self.order[self.cursor]].shown_name()
        ))
    }

    pub fn next_turn(&mut self, roster_ties: bool) -> Result<String, String> {
        if self.phase != Phase::Running {
            return Err("Begin combat first.".into());
        }
        if self.nobody_present() {
            return Err(NOBODY_PRESENT.into());
        }
        let ending = self.order[self.cursor];
        let (from, round) = (self.participants[ending].initiative, self.round);
        Self::end_turn(self, roster_ties)?;
        let starting = self.order[self.cursor];
        // The turn's edges move the effects that follow them (`effect::turn`): the end of the
        // turn that ends, then the start of the next. Its reminders at a count and its rolls
        // are said with the turn, for the DM to see now.
        let ended = effect::turn(self, effect::Edge::End, ending)?;
        self.log
            .extend(ended.into_iter().map(|stepped| stepped.line));
        let mut said = effect::passed(self, from, self.round != round, starting);
        for stepped in effect::turn(self, effect::Edge::Start, starting)? {
            if stepped.roll.is_some() {
                said.push(stepped.line);
            } else {
                self.log.push(stepped.line);
            }
        }
        let mut words = format!(
            "Round {}: {}{TURN}",
            self.round,
            self.participants[starting].shown_name()
        );
        for line in said {
            words.push(' ');
            words.push_str(&line);
        }
        Ok(words)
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
            entry.push_str(&format!(" Outcome: {outcome}"));
            if !outcome.ends_with(['.', '?', '!']) {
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

    pub fn sort_initiative(state: &mut Self, roster_ties: bool) {
        // Every preview and Begin use the same tie rule. Stable sorting otherwise
        // preserves the DM’s chosen order.
        if roster_ties {
            state.order = (0..state.participants.len()).collect();
        }
        state
            .order
            .sort_by_key(|i| std::cmp::Reverse(state.participants[*i].initiative));
    }
    /// A place for someone whose initiative was set during combat. The current turn stays
    /// current, and no one else moves relative to each other.
    /// Whether `a` acts before `b`: by total, then by roster when the campaign breaks ties
    /// that way. Otherwise a tie keeps the order the DM gave it.
    pub fn goes_before(state: &Self, a: usize, b: usize, roster_ties: bool) -> bool {
        let (x, y) = (
            state.participants[a].initiative,
            state.participants[b].initiative,
        );
        x > y || (roster_ties && x == y && a < b)
    }
    /// Whether the row at `at` in the order is where its total puts it, beside the rows
    /// other than `skip`.
    pub fn in_place(state: &Self, at: usize, roster_ties: bool, skip: Option<usize>) -> bool {
        let index = state.order[at];
        let others = |i: &&usize| Some(**i) != skip;
        let after_previous = state.order[..at]
            .iter()
            .rfind(others)
            .is_none_or(|previous| !Self::goes_before(state, index, *previous, roster_ties));
        let before_next = state.order[at + 1..]
            .iter()
            .find(others)
            .is_none_or(|next| !Self::goes_before(state, *next, index, roster_ties));
        after_previous && before_next
    }
    /// The current row whose total changed during its turn. It keeps its place until its
    /// turn ends, so that no one else is skipped or acts twice in this round.
    ///
    /// Only a total out of order says so. A tie is never out of order here: the DM can move
    /// an arrival within a tie, and the campaign's tie rule can change while a run is open.
    /// A row that only sits in another tie order does not wait for its turn to end.
    pub fn moves_after_turn(state: &Self) -> Option<usize> {
        (state.phase == Phase::Running && !Self::in_place(state, state.cursor, false, None))
            .then(|| state.order[state.cursor])
    }
    /// Put a participant where its total goes, and keep the current turn on the same row.
    /// `waiting` is the current row that waits for its turn to end, found before this
    /// change: it is not where its total goes, so the place is found beside the others.
    pub fn take_place_in_order(
        state: &mut Self,
        index: usize,
        roster_ties: bool,
        waiting: Option<usize>,
    ) {
        let current = state.order[state.cursor];
        state.order.retain(|i| *i != index);
        let place = state
            .order
            .iter()
            .position(|i| Some(*i) != waiting && Self::goes_before(state, index, *i, roster_ties))
            .unwrap_or(state.order.len());
        state.order.insert(place, index);
        if let Some(cursor) = state.order.iter().position(|i| *i == current) {
            state.cursor = cursor;
        }
    }
    /// Give the turn to the next present participant. A current row whose total changed in
    /// its turn goes to its new place first: if that is still to come in this round, it acts
    /// again there; if it has passed, it acts there next round.
    pub fn end_turn(state: &mut Self, roster_ties: bool) -> Result<(), String> {
        if state.nobody_present() {
            return Err(NOBODY_PRESENT.into());
        }
        // The rows still to come in this round start after the current one.
        let mut from = state.cursor + 1;
        let original_order = (state.round == u64::MAX).then(|| state.order.clone());
        if let Some(moved) = Self::moves_after_turn(state) {
            state.order.remove(state.cursor);
            let place = state
                .order
                .iter()
                .position(|i| Self::goes_before(state, moved, *i, roster_ties))
                .unwrap_or(state.order.len());
            state.order.insert(place, moved);
            // A place above the rows still to come pushes them down by one. A place among
            // them is one of them, after its turn here.
            if place > state.cursor {
                from = state.cursor;
            }
        }
        let present = |i: &usize| state.participants[*i].present;
        state.cursor = match state.order[from.min(state.order.len())..]
            .iter()
            .position(present)
        {
            Some(at) => from + at,
            None => {
                let Some(round) = state.round.checked_add(1) else {
                    state.order = original_order.expect("order kept at the round limit");
                    return Err("Round limit reached.".into());
                };
                state.round = round;
                state.order.iter().position(present).ok_or(NOBODY_PRESENT)?
            }
        };
        Ok(())
    }
}

/// A d20 for initiative, with the bonus and the roll mode. Returns the die and the total.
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
    #[serde(default)]
    pub closed_order: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<Uuid>,
    #[serde(default)]
    pub copy_number: u64,
}

impl Recovery {
    pub fn number(&self, name: &str) -> u64 {
        let legacy = name
            .split_once(" · saved ")
            .map(|(_, suffix)| {
                suffix
                    .strip_suffix(')')
                    .and_then(|suffix| suffix.rsplit_once(" ("))
                    .and_then(|(_, number)| number.parse().ok())
                    .unwrap_or(1)
            })
            .unwrap_or(0);
        self.copy_number.max(legacy)
    }
}

#[derive(Serialize, Deserialize)]
pub struct SavedRun {
    #[serde(default)]
    pub rest_order: u64,
    pub version: u32,
    #[serde(default)]
    pub recovery: Recovery,
    pub campaign: Uuid,
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Uuid>,
    pub initiative: Initiative,
    /// Saves from before this have none, and offer no inspiration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspiration: Option<Inspiration>,
    pub state: State,
    pub setup_details: String,
    /// Saves from before this choice load with it off. The DM can start sync from the run.
    #[serde(default)]
    pub keep_party_synced: bool,
    /// A stop on any older sheet becomes one stop for the fight when it opens.
    #[serde(default, skip_serializing)]
    pub stopped_players: Vec<String>,
    /// Participants whose spent inspiration their sheet does not show yet.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spent_inspiration: BTreeSet<String>,
    /// The Undo steps, in the form `undo` writes and reads. Saves from before this have none.
    /// It stays as text here, so that a list of runs does not read steps it will not use, and
    /// so that steps this version cannot read do not stop the run from loading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Box<serde_json::value::RawValue>>,
}
const WRONG_RUN: &str = "Unsupported run version or wrong campaign.";

impl SavedRun {
    /// A run file's text as a run: of this campaign, or of any campaign when a folder is
    /// checked with no campaign open. Every reader of a run file comes through here.
    fn parse(bytes: &[u8], campaign: Option<Uuid>) -> Result<Self, String> {
        let mut saved: Self = serde_json::from_slice(bytes).map_err(|e| invalid_run(bytes, &e))?;
        // An individual stop used to override the fight default. Respect it
        // even when another operation copies this run before the DM opens it.
        if !saved.stopped_players.is_empty() {
            saved.keep_party_synced = false;
            saved.stopped_players.clear();
        }
        saved.state.keep_sides();
        if campaign.is_none() && saved.version != 1 {
            return Err("Unsupported run version.".into());
        }
        if saved.version != 1 || campaign.is_some_and(|campaign| saved.campaign != campaign) {
            return Err(WRONG_RUN.into());
        }
        // Only a row of an Undo step may leave its definition out.
        if saved
            .state
            .participants
            .iter()
            .any(|p| undo::is_same_definition(&p.definition))
        {
            return Err("Invalid saved run: a participant has no definition.".into());
        }
        Ok(saved)
    }

    /// Read a run that can be reopened, of the given campaign when one is open.
    pub fn reopen(bytes: &[u8], campaign: Option<Uuid>) -> Result<Self, String> {
        let saved = Self::parse(bytes, campaign)?;
        if saved.id.is_nil() {
            return Err(WRONG_RUN.into());
        }
        if !valid_state(&saved.state) {
            return Err("Saved run state is invalid; its file has not been changed.".into());
        }
        Ok(saved)
    }
}
/// What `Run::open` requires of a saved state, and of each state an Undo step gives back.
fn valid_state(state: &State) -> bool {
    let count = state.participants.len();
    let order: BTreeSet<_> = state.order.iter().copied().collect();
    count > 0
        && count <= MAX_PARTICIPANTS
        && state.order.len() == count
        && order == (0..count).collect()
        && state.cursor < count
        && state.participants.iter().all(|p| {
            p.temporary_hp >= 0
                && p.successes <= 3
                && p.failures <= 3
                && (-1..=1).contains(&p.initiative_mode)
                // Concentration saves are owed only while the row concentrates, each DC as
                // `take_damage` gives it.
                && p.concentration != Concentration::Leftover
                && p.conc_saves().iter().all(|dc| (10..=30).contains(dc))
        })
        && (state.phase == Phase::Setup || (state.unfit_for_combat().is_none() && state.round > 0))
}

/// Where the party stands between fights in one session.
#[derive(Clone, Debug, PartialEq)]
pub struct Carry {
    pub rest_order: u64,
    /// The fight or the rest it comes from, in words.
    pub from: String,
    /// A long rest the DM said restored everyone. A later fight's values still come first.
    pub full: bool,
    /// HP and temporary HP, by the character's identity.
    pub values: BTreeMap<Uuid, (i64, i64)>,
    /// Fights whose runs could not be read.
    pub missing: Vec<String>,
}

/// One fight after the fact: how each participant ended, and what the log says.
pub struct FightSummary {
    pub id: Uuid,
    /// Combat ended, so these are the final values. A run can also be closed mid-fight.
    pub ended: bool,
    pub end_reason: String,
    pub rows: Vec<FightRow>,
    pub log: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FightRow {
    /// The participant's identity: a player's matches its party sheet.
    pub id: Uuid,
    pub name: String,
    pub player: bool,
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub temporary_hp: i64,
    pub conditions: Vec<Condition>,
    pub present: bool,
    /// Concentration was marked when the run was saved.
    pub concentration: bool,
}

/// A player's character, rather than a creature: the run's one test of "is this participant a
/// party member", the partner of `members::source` (which admits the member to the fight).
pub fn is_player(p: &Participant) -> bool {
    party_member(&p.definition)
}

/// A party member's note: a D&D Beyond copy (`splat_external`) or a member made by hand on the
/// Party page (`splat_party` with a sheet). Only sync asks for the copy alone
/// (`remote_identity`).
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
            conditions: p.conditions.clone(),
            present: p.present,
            concentration: p.concentrates(),
        }
    }
}

/// Check the same saved-run model as normal loading, without opening a campaign.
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

/// A saved run's file, within the size limit, including a file that grows during the read.
pub fn read_saved_bytes(path: &Path) -> Result<Vec<u8>, String> {
    #[cfg(any(test, feature = "test-support"))]
    BODY_READS.set(BODY_READS.get() + 1);
    const LIMIT: u64 = 64 * 1024 * 1024;
    let too_large = "Saved run exceeds the size limit.";
    let file = fs::File::open(path).map_err(splat_content::file_fault::on_read(path))?;
    if file
        .metadata()
        .map_err(splat_content::file_fault::on_read(path))?
        .len()
        > LIMIT
    {
        return Err(too_large.into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(splat_content::file_fault::on_read(path))?;
    if bytes.len() as u64 > LIMIT {
        return Err(too_large.into());
    }
    Ok(bytes)
}

/// Every reader of a run file by its path comes through here, so a file that does not read is
/// named in the reason.
pub fn read_saved(path: &Path, campaign: Uuid) -> Result<SavedRun, String> {
    reopen_file(path, &read_saved_bytes(path)?, campaign)
}

/// The run in this file's bytes, of this campaign, with the file named in a reason.
pub fn reopen_file(path: &Path, bytes: &[u8], campaign: Uuid) -> Result<SavedRun, String> {
    SavedRun::reopen(bytes, Some(campaign)).map_err(|reason| run_problem(path, &reason))
}

/// A shared run folder can hold valid saves from more than one campaign.
/// Classify them without parsing the bytes a second time.
pub fn listed_file(path: &Path, bytes: &[u8], campaign: Uuid) -> Result<SavedRun, ListedFault> {
    let saved = SavedRun::reopen(bytes, None)
        .map_err(|reason| ListedFault::Invalid(run_problem(path, &reason)))?;
    if saved.campaign != campaign {
        return Err(ListedFault::Foreign(run_problem(path, WRONG_RUN)));
    }
    Ok(saved)
}

pub enum ListedFault {
    Foreign(String),
    Invalid(String),
}

fn run_problem(path: &Path, reason: &str) -> String {
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into(),
    );
    format!("{file}: {reason}")
}

/// Why a run file's text is not a run. A row's choice with a value Splat does not know is named
/// by the participant, the field and the value; any other fault keeps the reader's words. The
/// file stays as it is: an unknown value is never read as the default, which a later save would
/// write over the DM's words.
fn invalid_run(bytes: &[u8], error: &serde_json::Error) -> String {
    const CHOICES: [(&str, [&str; 2]); 2] = [
        ("initiative_by", ["roll", "score"]),
        ("hp_by", ["average", "rolled"]),
    ];
    let named = serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|run| {
            run.get("state")?
                .get("participants")?
                .as_array()?
                .iter()
                .find_map(|row| {
                    CHOICES.iter().find_map(|(field, known)| {
                        let value = row.get(*field)?;
                        (!value.as_str().is_some_and(|word| known.contains(&word))).then(|| {
                            let name = row.get("name").and_then(|n| n.as_str()).unwrap_or("?");
                            format!(
                                "the participant {name} has {field} {value}, which can be {} or {}",
                                known[0], known[1]
                            )
                        })
                    })
                })
        });
    match named {
        Some(words) => format!("Invalid saved run: {words}."),
        None => format!("Invalid saved run: {error}"),
    }
}

/// How the players stood when this run was last saved.
pub fn party_at_end(path: &Path, campaign: Uuid) -> Result<BTreeMap<Uuid, (i64, i64)>, String> {
    Ok(party_hp(&read_saved(path, campaign)?.state))
}

/// The same HP facts for the run index and a direct file read.
pub fn party_hp(state: &State) -> BTreeMap<Uuid, (i64, i64)> {
    state
        .participants
        .iter()
        .filter(|p| is_player(p))
        .filter_map(|p| Some((p.definition.id, (p.hp?, p.temporary_hp))))
        .collect()
}

/// A finished or interrupted fight, to read in place.
pub fn fight_summary(path: &Path, campaign: Uuid) -> Result<FightSummary, String> {
    let run = read_saved(path, campaign)?;
    Ok(saved_summary(&run))
}

/// A reader that also needs loot must use the same version of the run.
pub fn saved_summary(run: &SavedRun) -> FightSummary {
    let state = &run.state;
    FightSummary {
        id: run.id,
        ended: matches!(state.phase, Phase::Ended { .. }),
        end_reason: state.phase.outcome_words(),
        rows: state
            .order
            .iter()
            .filter_map(|index| state.participants.get(*index))
            .map(FightRow::from)
            .collect(),
        log: state.log.iter().rev().cloned().collect(),
    }
}

impl Participant {
    /// The key of the roster row this participant came from: its `slot`, else its own key.
    pub fn row_key(&self) -> &str {
        self.slot.as_deref().unwrap_or(&self.key)
    }
    /// What this creature carries, one line each.
    pub fn loot_lines(&self) -> Vec<String> {
        self.changes
            .as_ref()
            .and_then(|changes| changes.overrides.loot.as_deref())
            .map(crate::content::loot::parts)
            .unwrap_or_default()
    }

    /// The creature is down and has loot to take.
    pub fn loot_ready(&self) -> bool {
        self.hp == Some(0)
            && self
                .changes
                .as_ref()
                .is_some_and(|changes| changes.overrides.loot.is_some())
    }
}
