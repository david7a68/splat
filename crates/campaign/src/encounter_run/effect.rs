//! A condition on one participant of a run: an official condition, or words the DM pinned to
//! it, with the time, uses or recharge the DM gave. One entry holds a condition and its count,
//! so a count cannot outlive its condition. Every reader of a run's conditions takes this type
//! and reads it through these functions.
//!
//! An effect's life is one state machine: `Time` holds its state, and `Effect::step` is the one
//! function that moves it, for a turn's start or end (`Move::Turn`) and for the DM's presses
//! (`Move::Spend`, `Move::Recharge`, `Move::Refill`). Which turn moves it is its `Clock`.
use crate::content::overrides::same_condition;
use crate::content::spell_list;
use serde::{Deserialize, Serialize};
use splat_content::dice::Random;

/// A plain condition or label is a string in the run file, as before effects. An effect with a
/// time, uses or a recharge is one object in the same list.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Condition {
    Label(String),
    Effect(Effect),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Effect {
    pub name: String,
    /// The turn that moves it (`Clock`). None is the rule for its time: a count of rounds goes
    /// down at the end of its bearer's turn, and nothing else moves by itself. A run file
    /// without it reads as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    #[serde(flatten)]
    pub time: Time,
    /// Where the stat block made this counter (`from_stat_block`), or None for an effect the
    /// DM typed. See `Identity`. A run file without it reads as the DM's effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// What makes an entry the one it is. A counter the stat block made is its place there
/// (`spells 7.0.1`: paragraph, line, item), so two counters with one name (two list lines
/// with Fly) are two, and words the DM types never find it: `Fly 10 rounds` is a timer of
/// its own beside the counter, and each keeps its own Undo. Anything else is its name, so
/// words the DM types again change it (`Condition::named`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity<'a> {
    Counter { from: &'a str },
    Named(&'a str),
}

/// Whose turn moves an effect, and at which edge of that turn: a count of rounds goes down, all
/// uses come back, a spent recharge rolls.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clock {
    /// The key of the participant whose turn it follows, such as the caster. None: the
    /// bearer's own turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub at: Edge,
}

/// The start or the end of a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Time {
    /// `left` is the number of turns that it still covers, with the current one. It goes down
    /// when its clock's turn starts or ends, and stops at 0.
    Rounds { rounds: u32, left: u32 },
    /// The words show on each of the participant's turns.
    OnTurn { on_turn: bool },
    /// With a clock, every use comes back at its turn (legendary actions); without one the
    /// count only goes down by itself (uses a day).
    Uses { uses: u32, left: u32 },
    /// The lowest and highest roll on a d6 that makes it ready again. With a clock, a spent
    /// one rolls at its turn.
    Recharge { recharge: [u8; 2], spent: bool },
    /// A reminder when the turn passes this initiative count, after the rows on it (a lair
    /// action at 20).
    AtCount { at_count: i64 },
}

impl Time {
    /// Whether a clock can move this time.
    fn clocked(self) -> bool {
        matches!(
            self,
            Self::Rounds { .. } | Self::Uses { .. } | Self::Recharge { .. }
        )
    }
}

/// What moves an effect: an edge of someone's turn, or the DM's press.
#[derive(Clone, Copy, Debug)]
pub enum Move<'a> {
    /// This edge of the turn of the participant with this key.
    Turn { edge: Edge, whose: &'a str },
    /// One use spent. At none left it is refused: a counter at 0 stays at 0 until its turn
    /// or a `Refill` gives the uses back.
    Spend,
    /// A ready recharge is spent; a spent one rolls a d6 on the run's dice.
    Recharge,
    /// The DM's hand edit: every use back, or a spent recharge ready without a roll.
    Refill,
}

/// What a move changed: the Log's line and, for a press that rolled, its result (X4).
pub struct Stepped {
    pub line: String,
    pub roll: Option<RechargeRoll>,
}

/// A recharge roll's die, the accessible name of the dock's total, `Rolled 3 for Cinder
/// Drake: Fire Breath`, and the footer's words, which end with the result.
pub struct RechargeRoll {
    pub die: u32,
    pub name: String,
    pub words: String,
}

impl Effect {
    /// The one function that moves an effect, for its bearer (`bearer` is its key, `who` its
    /// name). A turn moves it only when it is its clock's turn and edge; a press that does
    /// not fit its time is refused. `None`: nothing changed.
    pub fn step(
        &mut self,
        bearer: &str,
        who: &str,
        to: Move<'_>,
        random: &mut Random,
    ) -> Result<Option<Stepped>, String> {
        let Effect {
            name, clock, time, ..
        } = self;
        let said = |line: String| Some(Stepped { line, roll: None });
        match to {
            Move::Turn { edge, whose } => {
                let moves = match clock {
                    Some(clock) => {
                        clock.at == edge && clock.by.as_deref().unwrap_or(bearer) == whose
                    }
                    None => {
                        matches!(time, Time::Rounds { .. }) && edge == Edge::End && whose == bearer
                    }
                };
                if !moves {
                    return Ok(None);
                }
                Ok(match time {
                    Time::Rounds { left, .. } if *left > 0 => {
                        *left -= 1;
                        if *left == 0 {
                            said(format!("{who}: {name} · time is up."))
                        } else {
                            None
                        }
                    }
                    Time::Uses { uses, left } if *left < *uses => {
                        *left = *uses;
                        said(format!("{who}: {name} back to {uses}."))
                    }
                    Time::Recharge {
                        recharge,
                        spent: spent @ true,
                    } => Some(roll(who, name, *recharge, spent, random)?),
                    _ => None,
                })
            }
            Move::Spend => {
                let Time::Uses { uses, left } = time else {
                    return Err("That effect has no uses.".into());
                };
                if *left == 0 {
                    return Err(format!(
                        "No use of {name} is left. Refill it to give the uses back."
                    ));
                }
                *left -= 1;
                Ok(said(format!("{name}: {left} of {uses} left.")))
            }
            Move::Refill => match time {
                Time::Uses { uses, left } if *left < *uses => {
                    *left = *uses;
                    Ok(said(format!("{who}: {name} back to {uses}.")))
                }
                Time::Recharge { spent, .. } if *spent => {
                    *spent = false;
                    Ok(said(format!("{who}: {name} ready.")))
                }
                Time::Uses { .. } | Time::Recharge { .. } => {
                    Err(format!("{name} is already full."))
                }
                _ => Err("That effect has no uses or recharge.".into()),
            },
            Move::Recharge => match time {
                Time::Recharge {
                    spent: spent @ false,
                    ..
                } => {
                    *spent = true;
                    Ok(said(format!("{who}: {name} spent.")))
                }
                Time::Recharge { recharge, spent } => {
                    Ok(Some(roll(who, name, *recharge, spent, random)?))
                }
                _ => Err("That effect has no recharge.".into()),
            },
        }
    }
}

/// A spent recharge's d6: ready again on a roll in its range.
fn roll(
    who: &str,
    name: &str,
    recharge: [u8; 2],
    spent: &mut bool,
    random: &mut Random,
) -> Result<Stepped, String> {
    let rolled = random.die(6)?;
    let ready = (u32::from(recharge[0])..=u32::from(recharge[1])).contains(&rolled);
    *spent = !ready;
    let state = if ready { "ready again" } else { "still spent" };
    let named = format!("Rolled {rolled} for {who}: {name}");
    Ok(Stepped {
        line: format!("{who}: {name}: Rolled {rolled} · {state}."),
        roll: Some(RechargeRoll {
            die: rolled,
            words: format!("{named} {state}."),
            name: named,
        }),
    })
}

/// The most rounds or uses that typed words can give: a day of rounds.
const MOST: u32 = 14_400;

impl Condition {
    /// The condition's name: the official name, or the DM's words without their time.
    pub fn name(&self) -> &str {
        match self {
            Self::Label(name) => name,
            Self::Effect(effect) => &effect.name,
        }
    }

    pub fn time(&self) -> Option<Time> {
        match self {
            Self::Label(_) => None,
            Self::Effect(effect) => Some(effect.time),
        }
    }

    pub fn clock(&self) -> Option<&Clock> {
        match self {
            Self::Label(_) => None,
            Self::Effect(effect) => effect.clock.as_ref(),
        }
    }

    /// Words the DM typed, as one entry, with no participant to name: `read_for`, where a
    /// turn named by a participant's name keeps all the words as a label.
    pub fn read(text: &str) -> Self {
        Self::read_for(text, |_| None)
            .unwrap_or_else(|_| Self::Label(text.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

    /// Words the DM typed, as one entry. A time, a count of uses or a recharge at their end is
    /// read, and after it the turn that moves it: `Bless 10 rounds, start of turn`,
    /// `Hold Person 10 rounds, end of Mara’s turn`, `Legendary actions 3 uses, start of turn`.
    /// `Dodge until the start of its next turn` covers one turn. `Lair action at 20` reminds at
    /// that initiative count. Anything else stays words: `Mage Armor 8 hours` is a label.
    /// `find` gives the key of the participant with a name; a name it does not know is refused.
    pub fn read_for(text: &str, find: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (head, clock) = match split_clock(&text) {
            Some((head, at, owner)) => {
                let by = owner
                    .map(|name| {
                        find(name).ok_or_else(|| format!("No one in this fight is named {name}."))
                    })
                    .transpose()?;
                (head, Some(Clock { by, at }))
            }
            None => (text.as_str(), None),
        };
        let read = match (split_time(head), &clock) {
            (Some((name, time)), Some(_)) if !time.clocked() => {
                return Err(format!(
                    "A turn moves only rounds, uses or a recharge: {name} has none."
                ));
            }
            (Some(read), _) => Some(read),
            // A turn with no time covers that one turn: `until the end of its next turn`.
            (None, Some(_)) if !head.is_empty() => {
                Some((head, Time::Rounds { rounds: 1, left: 1 }))
            }
            (None, _) => None,
        };
        Ok(match read {
            Some((name, time)) => Self::Effect(Effect {
                name: official_name(name).unwrap_or(name).to_owned(),
                clock,
                time,
                from: None,
            }),
            None => Self::Label(text),
        })
    }
    /// What makes this entry the one it is (`Identity`).
    pub fn identity(&self) -> Identity<'_> {
        match self {
            Self::Effect(Effect {
                from: Some(from), ..
            }) => Identity::Counter { from },
            _ => Identity::Named(self.name()),
        }
    }

    /// Whether words the DM typed (`Condition::read`) name this entry: only an entry that is
    /// its name (`Identity::Named`), never a counter the stat block made.
    pub fn named(&self, words: &str) -> bool {
        matches!(self.identity(), Identity::Named(_)) && self.same(words)
    }

    /// Two entries for one condition: `poisoned` and `Poisoned` are one, and so are
    /// `Exhaustion (2)` and `Exhaustion (3)`, which differ only by level.
    pub fn same(&self, other: &str) -> bool {
        let identity = |name: &str| {
            let exhaustion = name.trim().to_lowercase().starts_with("exhaustion");
            if exhaustion { "exhaustion" } else { name }.to_owned()
        };
        same_condition(&identity(self.name()), &identity(other))
    }

    /// The same entry under other words, such as Exhaustion at another level: its time stays.
    pub fn renamed(self, name: String) -> Self {
        match self {
            Self::Label(_) => Self::Label(name),
            Self::Effect(effect) => Self::Effect(Effect { name, ..effect }),
        }
    }

    /// The whole words, for the hover, the accessible name, the notice line and every reader
    /// outside the run: `Bless 9`, `Bless · last round`, `Legendary actions 2 of 3`.
    pub fn words(&self) -> String {
        match self.count() {
            Some(count) if self.rounds() && !count.starts_with(|c: char| c.is_ascii_digit()) => {
                format!("{} · {count}", self.name())
            }
            Some(count) => format!("{} {count}", self.name()),
            None => self.name().to_owned(),
        }
    }

    fn rounds(&self) -> bool {
        matches!(self.time(), Some(Time::Rounds { .. }))
    }

    /// The part after the name that changes: `9`, `last round`, `time is up`, `2 of 3`,
    /// `ready`, `spent`. None for a label and for words shown on each turn.
    pub fn count(&self) -> Option<String> {
        Some(match self.time()? {
            Time::Rounds { left: 0, .. } => "time is up".to_owned(),
            Time::Rounds { left: 1, .. } => "last round".to_owned(),
            Time::Rounds { left, .. } => left.to_string(),
            Time::OnTurn { .. } => return None,
            Time::Uses { uses, left } => format!("{left} of {uses}"),
            Time::Recharge { spent: false, .. } => "ready".to_owned(),
            Time::Recharge { spent: true, .. } => "spent".to_owned(),
            Time::AtCount { at_count } => format!("at {at_count}"),
        })
    }

    /// When its clock moves it, in words, with `name_of` giving a participant's name by its
    /// key: `goes down at the start of its turn`, `all back at the start of Mara’s turn`. None
    /// for an effect that its turn does not move.
    pub fn clock_words(&self, name_of: impl Fn(&str) -> Option<String>) -> Option<String> {
        let Self::Effect(effect) = self else {
            return None;
        };
        let verb = match effect.time {
            Time::Rounds { .. } => "goes down",
            Time::Uses { .. } => "all back",
            Time::Recharge { .. } => "rolls",
            Time::OnTurn { .. } | Time::AtCount { .. } => return None,
        };
        let clock = effect.clock.as_ref()?;
        let edge = match clock.at {
            Edge::Start => "start",
            Edge::End => "end",
        };
        let whose = match &clock.by {
            None => "its".to_owned(),
            Some(key) => name_of(key).map_or_else(
                || "a participant who left’s".to_owned(),
                |name| format!("{name}’s"),
            ),
        };
        Some(format!("{verb} at the {edge} of {whose} turn"))
    }

    /// Every form the count can take, so that its place is as wide as the widest one and a
    /// change of count moves no word.
    pub fn count_forms(&self) -> Vec<String> {
        match self.time() {
            Some(Time::Rounds { rounds, .. }) => vec![
                rounds.to_string(),
                "· last round".to_owned(),
                "· time is up".to_owned(),
            ],
            Some(Time::Uses { uses, .. }) => vec![format!("{uses} of {uses}")],
            Some(Time::Recharge { .. }) => vec!["ready".to_owned(), "spent".to_owned()],
            Some(Time::AtCount { at_count }) => vec![format!("at {at_count}")],
            Some(Time::OnTurn { .. }) | None => Vec::new(),
        }
    }

    /// The words of the notice line on the participant's turn. Only an effect with a time
    /// reminds: a count of rounds, or `on its turn`.
    pub fn reminder(&self) -> Option<String> {
        matches!(self.time()?, Time::Rounds { .. } | Time::OnTurn { .. }).then(|| self.words())
    }

    /// True for words that show on each of the participant's turns, such as a save to make:
    /// on its turn they lead its row (W1-D1).
    pub fn due(&self) -> bool {
        matches!(self.time(), Some(Time::OnTurn { .. }))
    }

    /// True for an entry with a time, uses or a recharge: it takes the effects' place on its
    /// row, before plain conditions.
    pub fn is_effect(&self) -> bool {
        matches!(self, Self::Effect(_))
    }
}

/// Tests compare a row's conditions with the words it shows.
#[cfg(any(test, feature = "test-support"))]
impl PartialEq<str> for Condition {
    fn eq(&self, other: &str) -> bool {
        self.words() == other
    }
}
#[cfg(any(test, feature = "test-support"))]
impl PartialEq<&str> for Condition {
    fn eq(&self, other: &&str) -> bool {
        self.words() == *other
    }
}
#[cfg(any(test, feature = "test-support"))]
impl PartialEq<String> for Condition {
    fn eq(&self, other: &String) -> bool {
        self.words() == *other
    }
}

impl From<String> for Condition {
    fn from(name: String) -> Self {
        Self::Label(name)
    }
}

impl From<&str> for Condition {
    fn from(name: &str) -> Self {
        Self::Label(name.to_owned())
    }
}

/// The DM's press on the effect at `at` of the participant at `index`: `Move::Spend`,
/// `Move::Recharge` or `Move::Refill`, through `Effect::step`.
pub fn press<C>(
    state: &mut super::State<C>,
    index: usize,
    at: usize,
    to: Move<'_>,
) -> Result<Stepped, String> {
    let refused = || match to {
        Move::Spend => "That effect has no uses.",
        Move::Refill => "That effect has no uses or recharge.",
        _ => "That effect has no recharge.",
    };
    let p = state
        .participants
        .get_mut(index)
        .ok_or("Participant is missing.")?;
    let (key, name) = (p.key.clone(), p.shown_name());
    let Some(Condition::Effect(effect)) = p.conditions.get_mut(at) else {
        return Err(refused().into());
    };
    effect
        .step(&key, &name, to, &mut state.random)?
        .ok_or_else(|| refused().into())
}

/// An edge of the turn of the participant at `whose`: every effect, on every participant,
/// whose clock follows that turn moves (`Effect::step`). Splat removes nothing. An absent
/// participant's turn moves nothing. Returns what moved, each with its Log line.
pub fn turn<C>(
    state: &mut super::State<C>,
    edge: Edge,
    whose: usize,
) -> Result<Vec<Stepped>, String> {
    let Some(turn) = state.participants.get(whose).filter(|p| p.present) else {
        return Ok(Vec::new());
    };
    let whose = turn.key.clone();
    let mut lines = Vec::new();
    for p in &mut state.participants {
        let (key, name) = (p.key.clone(), p.shown_name());
        for condition in &mut p.conditions {
            if let Condition::Effect(effect) = condition
                && let Some(stepped) = effect.step(
                    &key,
                    &name,
                    Move::Turn {
                        edge,
                        whose: &whose,
                    },
                    &mut state.random,
                )?
            {
                lines.push(stepped);
            }
        }
    }
    Ok(lines)
}

/// The reminders at an initiative count that the turn passed, going from a turn on `from` to
/// the turn at `to`, through the end of a round when `wrapped`: a count is passed when the
/// rows on it have had their turn and the next row is below it. `Lair action at 20.` A row
/// with no initiative stands at the end of the order, below every count, so each count is
/// passed once a round.
pub fn passed<C>(
    state: &super::State<C>,
    from: Option<i64>,
    wrapped: bool,
    to: usize,
) -> Vec<String> {
    let Some(to) = state.participants.get(to) else {
        return Vec::new();
    };
    let (from, to) = (from.unwrap_or(i64::MIN), to.initiative.unwrap_or(i64::MIN));
    let crossed = |count: i64| {
        if wrapped {
            from >= count || to < count
        } else {
            from >= count && to < count
        }
    };
    state
        .participants
        .iter()
        .flat_map(|p| &p.conditions)
        .filter(|condition| {
            matches!(condition.time(), Some(Time::AtCount { at_count }) if crossed(at_count))
        })
        .map(|condition| format!("{}.", condition.words()))
        .collect()
}

/// The counters a creature's stat block gives it, made when it joins a run: its legendary
/// actions (`Legendary Action Uses: 3`, or `can take 3 legendary actions`), all back at the
/// start of its turn; each action with `(Recharge 5–6)`, which rolls at the start of its turn;
/// and each with `(2/Day)`, which only goes down. The DM can change each as any other effect.
pub fn from_stat_block(body: &str) -> Vec<Condition> {
    let start = || {
        Some(Clock {
            by: None,
            at: Edge::Start,
        })
    };
    let number = |word: &str| {
        word.trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<u32>()
            .ok()
            .filter(|uses| (1..=9).contains(uses))
    };
    let mut found = Vec::new();
    let lower = body.to_lowercase();
    let legendary = lower
        .find("legendary action uses:")
        .map(|at| &lower[at + "legendary action uses:".len()..])
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(number)
        .or_else(|| {
            lower
                .match_indices(" legendary actions")
                .find_map(|(at, _)| lower[..at].rsplit(' ').next().and_then(number))
        });
    if let Some(uses) = legendary {
        found.push(Condition::Effect(Effect {
            name: "Legendary actions".to_owned(),
            clock: start(),
            time: Time::Uses { uses, left: uses },
            from: Some("legendary".to_owned()),
        }));
    }
    for (at, paragraph) in body.split("\n\n").enumerate() {
        let plain = paragraph
            .trim_start_matches(['>', ' ', '-', '*', '_'])
            .replace(['*', '_'], "");
        let Some((title, _)) = plain.split_once(". ").or_else(|| plain.split_once(".\n")) else {
            continue;
        };
        let Some((name, note)) = title.split_once(" (") else {
            continue;
        };
        let note = note.trim_end_matches(')').to_lowercase();
        let name = name.trim();
        // The printed copy of the stat block (a quote) names the same action again: the first
        // is the counter.
        if name.is_empty() || name.len() > 60 || found.iter().any(|c: &Condition| c.same(name)) {
            continue;
        }
        let time = if let Some(range) = note.strip_prefix("recharge ") {
            let (low, high) = match range.split_once(['-', '–']) {
                Some((low, high)) => (low.trim().parse().ok(), high.trim().parse().ok()),
                None => (range.trim().parse().ok(), Some(6)),
            };
            match (low, high) {
                (Some(low), Some(high)) if (1..=6).contains(&low) && (low..=6).contains(&high) => (
                    start(),
                    Time::Recharge {
                        recharge: [low, high],
                        spent: false,
                    },
                ),
                _ => continue,
            }
        } else if let Some((uses, _)) = note.split_once("/day") {
            match uses.trim().parse::<u32>() {
                Ok(uses) if (1..=9).contains(&uses) => (None, Time::Uses { uses, left: uses }),
                _ => continue,
            }
        } else {
            continue;
        };
        found.push(Condition::Effect(Effect {
            name: name.to_owned(),
            clock: time.0,
            time: time.1,
            from: Some(format!("action {at}")),
        }));
    }
    // A spell list's day uses, read as the stat block's spell tiles read the list
    // (`spell_list`): `2/Day Each: Detect Thoughts, Hold Person (level 3 version)` gives each
    // spell its own counter, as `each` says; `1/Day: Fly, Levitate` gives the list one counter,
    // which any of its spells spends. Each counter is its place in the list, so a spell on two
    // lines has two. A long name stays whole; the roster shortens it where it shows.
    for (at, paragraph) in body.split("\n\n").enumerate() {
        let Some(lines) = spell_list::lines(paragraph.trim()) else {
            continue;
        };
        for (row, line) in lines.iter().enumerate() {
            let Some(read) = spell_list::read(line) else {
                continue;
            };
            let spell_list::Allowance::PerDay { uses, each } = read.allowance else {
                continue;
            };
            let names: Vec<&str> = read.items.iter().map(|item| item.name).collect();
            let counters: Vec<(String, String)> = if each {
                names
                    .iter()
                    .enumerate()
                    .map(|(item, name)| ((*name).to_owned(), format!("spells {at}.{row}.{item}")))
                    .collect()
            } else if names.is_empty() {
                Vec::new()
            } else {
                vec![(names.join(" or "), format!("spells {at}.{row}"))]
            };
            for (name, from) in counters {
                found.push(Condition::Effect(Effect {
                    name,
                    clock: None,
                    time: Time::Uses { uses, left: uses },
                    from: Some(from),
                }));
            }
        }
    }
    found
}

/// The official name for these words, when they are one: `frightened` is `Frightened`.
/// The official names with the stable IDs used by sheet sync.
pub const CONDITIONS: [(u64, &str); 15] = [
    (1, "Blinded"),
    (2, "Charmed"),
    (3, "Deafened"),
    (4, "Exhaustion"),
    (5, "Frightened"),
    (6, "Grappled"),
    (7, "Incapacitated"),
    (8, "Invisible"),
    (9, "Paralyzed"),
    (10, "Petrified"),
    (11, "Poisoned"),
    (12, "Prone"),
    (13, "Restrained"),
    (14, "Stunned"),
    (15, "Unconscious"),
];

fn official_name(name: &str) -> Option<&'static str> {
    CONDITIONS
        .into_iter()
        .map(|(_, official)| official)
        .find(|official| same_condition(official, name))
}

/// The words before a turn at the end of `text`, the turn's edge, and whose turn it is by name
/// (None for the bearer's own): `Bless 10 rounds, start of turn`, `Hold Person 10 rounds, end
/// of Mara’s turn`, `Dodge until the start of its next turn`.
fn split_clock(text: &str) -> Option<(&str, Edge, Option<&str>)> {
    let lower = text.to_lowercase();
    // As in `split_time`, a cut at a byte of `lower` is a cut of `text`.
    if lower.len() != text.len() {
        return None;
    }
    let body = lower.strip_suffix(" turn")?;
    let (at, edge, len) = [("start of", Edge::Start), ("end of", Edge::End)]
        .into_iter()
        .filter_map(|(words, edge)| {
            let at = body.rfind(words)?;
            let alone = (at == 0 || body[..at].ends_with(' '))
                && (body.len() == at + words.len() || body[at + words.len()..].starts_with(' '));
            alone.then_some((at, edge, words.len()))
        })
        .max_by_key(|(at, ..)| *at)?;
    let owner = text[at + len..body.len()].trim();
    let owner = owner.strip_suffix(" next").unwrap_or(owner).trim();
    let owner = match owner.to_lowercase().as_str() {
        "" | "its" | "their" | "next" => None,
        _ => Some(
            owner
                .strip_suffix("’s")
                .or_else(|| owner.strip_suffix("'s"))?
                .trim(),
        ),
    };
    let mut head = text[..at].trim_end().trim_end_matches(',').trim_end();
    for until in [" until the", " until"] {
        if head.to_lowercase().ends_with(until) {
            head = head[..head.len() - until.len()]
                .trim_end()
                .trim_end_matches(',');
        }
    }
    Some((head, edge, owner.filter(|name| !name.is_empty())))
}

/// The words before a time at the end of `text`, and that time. `10 rounds`; `1 minute`, as
/// 10 rounds; `on its turn`; `3 uses`; `recharge 6`, `recharge 5–6` or `recharge 5-6`.
fn split_time(text: &str) -> Option<(&str, Time)> {
    let lower = text.to_lowercase();
    // Lowercase has the same byte lengths for the ASCII words read here, so a cut at a byte of
    // `lower` is a cut of `text`; other words are compared only as they end the text.
    if lower.len() != text.len() {
        return None;
    }
    let words: Vec<&str> = lower.split(' ').collect();
    let name_of = |taken: usize| {
        let kept: usize = words[..words.len() - taken]
            .iter()
            .map(|word| word.len() + 1)
            .sum();
        text[..kept.saturating_sub(1)].trim()
    };
    let number = |word: &str| word.parse::<u32>().ok().filter(|n| (1..=MOST).contains(n));
    let (taken, time) = match words.as_slice() {
        [.., "on", "its", "turn"] => (3, Time::OnTurn { on_turn: true }),
        [.., n, "round" | "rounds"] => {
            let rounds = number(n)?;
            (
                2,
                Time::Rounds {
                    rounds,
                    left: rounds,
                },
            )
        }
        [.., n, "minute" | "minutes"] => {
            let rounds = number(n)?.checked_mul(10).filter(|n| *n <= MOST)?;
            (
                2,
                Time::Rounds {
                    rounds,
                    left: rounds,
                },
            )
        }
        [.., "at", n] => {
            let at_count = n.parse::<i64>().ok().filter(|n| (0..=99).contains(n))?;
            (2, Time::AtCount { at_count })
        }
        [.., n, "use" | "uses"] => {
            let uses = number(n)?;
            (2, Time::Uses { uses, left: uses })
        }
        [.., "recharge", range] => {
            let (low, high) = match range.split_once(['-', '–']) {
                Some((low, high)) => (low.parse().ok()?, high.parse().ok()?),
                None => (range.parse().ok()?, 6),
            };
            if !(1..=6).contains(&low) || !(low..=6).contains(&high) {
                return None;
            }
            (
                2,
                Time::Recharge {
                    recharge: [low, high],
                    spent: false,
                },
            )
        }
        _ => return None,
    };
    let name = name_of(taken);
    (!name.is_empty()).then_some((name, time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_read_a_time_at_their_end_and_keep_anything_else_as_words() {
        let effect = |name: &str, time| {
            Condition::Effect(Effect {
                name: name.to_owned(),
                clock: None,
                time,
                from: None,
            })
        };
        let clocked = |name: &str, time, by: Option<&str>, at| {
            Condition::Effect(Effect {
                name: name.to_owned(),
                clock: Some(Clock {
                    by: by.map(str::to_owned),
                    at,
                }),
                time,
                from: None,
            })
        };
        let ten = Time::Rounds {
            rounds: 10,
            left: 10,
        };
        // A turn after the time says whose turn moves it; a name is the participant's key.
        let find = |name: &str| (name == "Mara").then(|| "key-mara".to_owned());
        for (typed, read) in [
            (
                "Bless 10 rounds, start of turn",
                clocked("Bless", ten, None, Edge::Start),
            ),
            (
                "Hold Person 10 rounds, end of Mara’s turn",
                clocked("Hold Person", ten, Some("key-mara"), Edge::End),
            ),
            (
                "Hold Person 10 rounds until the start of Mara's next turn",
                clocked("Hold Person", ten, Some("key-mara"), Edge::Start),
            ),
            (
                "Dodge until the start of its next turn",
                clocked(
                    "Dodge",
                    Time::Rounds { rounds: 1, left: 1 },
                    None,
                    Edge::Start,
                ),
            ),
            (
                "Legendary actions 3 uses, start of turn",
                clocked(
                    "Legendary actions",
                    Time::Uses { uses: 3, left: 3 },
                    None,
                    Edge::Start,
                ),
            ),
            (
                "Lair action at 20",
                effect("Lair action", Time::AtCount { at_count: 20 }),
            ),
        ] {
            assert_eq!(Condition::read_for(typed, find), Ok(read), "{typed}");
        }
        assert_eq!(
            Condition::read_for("Bless 10 rounds, end of Tobin’s turn", find),
            Err("No one in this fight is named Tobin.".to_owned())
        );
        assert!(
            Condition::read_for("Wis save on its turn, end of turn", find).is_err(),
            "a turn moves only rounds, uses or a recharge"
        );
        // With no participant to name, the words stay a label.
        assert_eq!(
            Condition::read("Bless 10 rounds, end of Mara’s turn"),
            Condition::Label("Bless 10 rounds, end of Mara’s turn".into())
        );
        for (typed, read) in [
            (
                "Wis save DC 15 (Hold Person) on its turn",
                effect(
                    "Wis save DC 15 (Hold Person)",
                    Time::OnTurn { on_turn: true },
                ),
            ),
            (
                "frightened 10 rounds",
                effect(
                    "Frightened",
                    Time::Rounds {
                        rounds: 10,
                        left: 10,
                    },
                ),
            ),
            (
                "Bless 1 minute",
                effect(
                    "Bless",
                    Time::Rounds {
                        rounds: 10,
                        left: 10,
                    },
                ),
            ),
            (
                "Fire Breath recharge 5–6",
                effect(
                    "Fire Breath",
                    Time::Recharge {
                        recharge: [5, 6],
                        spent: false,
                    },
                ),
            ),
            (
                "Fire Breath recharge 5-6",
                effect(
                    "Fire Breath",
                    Time::Recharge {
                        recharge: [5, 6],
                        spent: false,
                    },
                ),
            ),
            (
                "Fire Breath recharge 6",
                effect(
                    "Fire Breath",
                    Time::Recharge {
                        recharge: [6, 6],
                        spent: false,
                    },
                ),
            ),
            (
                "Legendary actions 3 uses",
                effect("Legendary actions", Time::Uses { uses: 3, left: 3 }),
            ),
            (
                "Mage Armor 8 hours",
                Condition::Label("Mage Armor 8 hours".into()),
            ),
            ("10 rounds", Condition::Label("10 rounds".into())),
            ("Bless 0 rounds", Condition::Label("Bless 0 rounds".into())),
            (
                "Breath recharge 7",
                Condition::Label("Breath recharge 7".into()),
            ),
            ("Poisoned", Condition::Label("Poisoned".into())),
        ] {
            assert_eq!(Condition::read(typed), read, "{typed}");
        }
    }

    #[test]
    fn a_count_says_its_rounds_then_last_round_then_time_is_up() {
        let mut bless = Condition::read("Bless 10 rounds");
        assert_eq!(bless.words(), "Bless 10");
        assert_eq!(bless.reminder().as_deref(), Some("Bless 10"));
        for (left, words) in [(1, "Bless · last round"), (0, "Bless · time is up")] {
            if let Condition::Effect(Effect {
                time: Time::Rounds { left: l, .. },
                ..
            }) = &mut bless
            {
                *l = left;
            }
            assert_eq!(bless.words(), words);
        }
        assert_eq!(Condition::read("Fire Breath recharge 5").reminder(), None);
        assert_eq!(Condition::from("Poisoned").reminder(), None);
    }

    #[test]
    fn a_run_file_keeps_a_label_as_a_string_and_an_effect_as_one_object() {
        let conditions = vec![
            Condition::from("Poisoned"),
            Condition::read("Frightened 10 rounds"),
            Condition::read("Wis save DC 15 (Hold Person) on its turn"),
            Condition::read("Fire Breath recharge 5–6"),
            Condition::read("Legendary actions 3 uses"),
        ];
        let text = serde_json::to_string(&conditions).unwrap();
        assert_eq!(
            text,
            r#"["Poisoned",{"name":"Frightened","rounds":10,"left":10},{"name":"Wis save DC 15 (Hold Person)","on_turn":true},{"name":"Fire Breath","recharge":[5,6],"spent":false},{"name":"Legendary actions","uses":3,"left":3}]"#
        );
        // A clock and a count are fields of the same object; a file without them reads as
        // before.
        let clocked = vec![
            Condition::read_for("Hold Person 10 rounds, start of Mara’s turn", |_| {
                Some("k1".into())
            })
            .unwrap(),
            Condition::read("Lair action at 20"),
        ];
        let clocked_text = serde_json::to_string(&clocked).unwrap();
        assert_eq!(
            clocked_text,
            r#"[{"name":"Hold Person","clock":{"by":"k1","at":"start"},"rounds":10,"left":10},{"name":"Lair action","at_count":20}]"#
        );
        assert_eq!(
            serde_json::from_str::<Vec<Condition>>(&clocked_text).unwrap(),
            clocked
        );
        let read: Vec<Condition> = serde_json::from_str(&text).unwrap();
        assert_eq!(read, conditions);
        // An object this version does not know is not read as another kind.
        assert!(serde_json::from_str::<Condition>(r#"{"name":"Bless","hours":8}"#).is_err());
    }

    #[test]
    fn a_turn_moves_each_effect_by_its_clock_and_a_stat_block_gives_its_counters() {
        let body = "## Actions\n\n**Fire Breath (Recharge 5–6).** *Dexterity Saving Throw:* DC 13.\n\n*Ember Spit (2/Day).* Ranged Attack Roll: +4.\n\nBite. Melee Attack Roll: +5.\n\n## Legendary Actions\n\nLegendary Action Uses: 3. Immediately after another creature’s turn, the drake can expend a use.";
        let counters = from_stat_block(body);
        assert_eq!(
            counters,
            vec![
                "Legendary actions 3 of 3",
                "Fire Breath ready",
                "Ember Spit 2 of 2"
            ]
        );
        let old_words = "The drake can take 2 legendary actions, choosing from the options below.";
        assert_eq!(from_stat_block(old_words), vec!["Legendary actions 2 of 2"]);
        assert!(from_stat_block("Bite. Melee Attack Roll: +5.").is_empty());
        // A spell list's day uses: one counter per spell for `Each`, one for the list without.
        let spells = "Spellcasting. The naga casts one of the following spells (spell save DC 14):\n\nAt Will: Mage Hand, Minor Illusion\\\n2/Day Each: Detect Thoughts, *Hold Person* (level 3 version)\\\n1/Day: Fly, Levitate";
        assert_eq!(
            from_stat_block(spells),
            vec![
                "Detect Thoughts 2 of 2",
                "Hold Person 2 of 2",
                "Fly or Levitate 1 of 1"
            ]
        );

        let mut random = Random::seeded(7);
        let Condition::Effect(mut legendary) = counters[0].clone() else {
            panic!("an effect");
        };
        let spend = |effect: &mut Effect| {
            effect
                .step("drake", "Drake", Move::Spend, &mut Random::seeded(1))
                .unwrap()
        };
        spend(&mut legendary);
        spend(&mut legendary);
        assert_eq!(
            Condition::Effect(legendary.clone()),
            "Legendary actions 1 of 3"
        );
        // At 0 a counter stays at 0: no use is left to spend, and a press gives none back.
        spend(&mut legendary);
        let mut at_zero = legendary.clone();
        assert_eq!(
            at_zero
                .step("drake", "Drake", Move::Spend, &mut random)
                .err(),
            Some("No use of Legendary actions is left. Refill it to give the uses back.".into())
        );
        assert_eq!(
            Condition::Effect(at_zero.clone()),
            "Legendary actions 0 of 3"
        );
        let refilled = at_zero
            .step("drake", "Drake", Move::Refill, &mut random)
            .unwrap()
            .unwrap();
        assert_eq!(refilled.line, "Drake: Legendary actions back to 3.");
        assert_eq!(
            at_zero
                .step("drake", "Drake", Move::Refill, &mut random)
                .err(),
            Some("Legendary actions is already full.".into())
        );
        let turn = |edge, whose| Move::Turn { edge, whose };
        // Another's turn, or the end of its own, gives nothing back; the start of its own
        // turn gives every use back.
        for (edge, whose) in [(Edge::Start, "mara"), (Edge::End, "drake")] {
            assert!(
                legendary
                    .step("drake", "Drake", turn(edge, whose), &mut random)
                    .unwrap()
                    .is_none()
            );
        }
        let back = legendary
            .step("drake", "Drake", turn(Edge::Start, "drake"), &mut random)
            .unwrap()
            .unwrap();
        assert_eq!(back.line, "Drake: Legendary actions back to 3.");
        // A count a day only goes down by itself.
        let Condition::Effect(mut spit) = counters[2].clone() else {
            panic!("an effect");
        };
        spend(&mut spit);
        assert!(
            spit.step("drake", "Drake", turn(Edge::Start, "drake"), &mut random)
                .unwrap()
                .is_none()
        );
        assert_eq!(Condition::Effect(spit), "Ember Spit 1 of 2");
        let mut ready = counters[1].clone();
        let Condition::Effect(breath) = &mut ready else {
            panic!("an effect");
        };
        breath
            .step("drake", "Drake", Move::Recharge, &mut random)
            .unwrap();
        let line = breath
            .step("drake", "Drake", Move::Refill, &mut random)
            .unwrap()
            .map(|stepped| (stepped.line, stepped.roll.is_none()));
        assert_eq!(
            line,
            Some(("Drake: Fire Breath ready.".into(), true)),
            "a refill makes a recharge ready without a roll"
        );
        // A spent recharge rolls at the start of its turn, and says the result.
        let Condition::Effect(mut breath) = counters[1].clone() else {
            panic!("an effect");
        };
        breath
            .step("drake", "Drake", Move::Recharge, &mut random)
            .unwrap();
        let rolled = breath
            .step("drake", "Drake", turn(Edge::Start, "drake"), &mut random)
            .unwrap()
            .unwrap();
        assert!(
            rolled.line.starts_with("Drake: Fire Breath: Rolled "),
            "{}",
            rolled.line
        );
        // A count on the caster's clock goes down at the caster's turn, not the bearer's.
        let Condition::Effect(mut hold) =
            Condition::read_for("Hold Person 2 rounds, end of Mara’s turn", |_| {
                Some("mara".into())
            })
            .unwrap()
        else {
            panic!("an effect");
        };
        let at_end = |hold: &mut Effect, whose, random: &mut Random| {
            hold.step("ogre", "Ogre", turn(Edge::End, whose), random)
                .unwrap()
        };
        assert!(at_end(&mut hold, "ogre", &mut random).is_none());
        assert_eq!(Condition::Effect(hold.clone()), "Hold Person 2");
        assert!(at_end(&mut hold, "mara", &mut random).is_none());
        assert_eq!(
            at_end(&mut hold, "mara", &mut random).map(|s| s.line),
            Some("Ogre: Hold Person · time is up.".to_owned())
        );
        assert_eq!(
            Condition::Effect(hold).clock_words(|_| Some("Mara".into())),
            Some("goes down at the end of Mara’s turn".to_owned())
        );
    }
}
