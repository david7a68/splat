use crate::content::overrides::same_condition;
use crate::content::spell_list;
use serde::{Deserialize, Serialize};
use splat_content::dice::Random;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Condition {
    Label(String),
    Effect(Effect),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Effect {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<Clock>,
    #[serde(flatten)]
    pub time: Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity<'a> {
    Counter { from: &'a str },
    Named(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clock {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub at: Edge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Time {
    Rounds { rounds: u32, left: u32 },
    OnTurn { on_turn: bool },
    Uses { uses: u32, left: u32 },
    Recharge { recharge: [u8; 2], spent: bool },
    AtCount { at_count: i64 },
}

impl Time {
    fn clocked(self) -> bool {
        matches!(
            self,
            Self::Rounds { .. } | Self::Uses { .. } | Self::Recharge { .. }
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Move<'a> {
    Turn { edge: Edge, whose: &'a str },
    Spend,
    Recharge,
    Refill,
}

pub struct Stepped {
    pub line: String,
    pub roll: Option<RechargeRoll>,
}

pub struct RechargeRoll {
    pub die: u32,
    pub name: String,
    pub words: String,
}

impl Effect {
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

const MOST: u32 = 14_400;

impl Condition {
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

    pub fn read(text: &str) -> Self {
        Self::read_for(text, |_| None)
            .unwrap_or_else(|_| Self::Label(text.split_whitespace().collect::<Vec<_>>().join(" ")))
    }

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
    pub fn identity(&self) -> Identity<'_> {
        match self {
            Self::Effect(Effect {
                from: Some(from), ..
            }) => Identity::Counter { from },
            _ => Identity::Named(self.name()),
        }
    }

    pub fn named(&self, words: &str) -> bool {
        matches!(self.identity(), Identity::Named(_)) && self.same(words)
    }

    pub fn same(&self, other: &str) -> bool {
        let identity = |name: &str| {
            let exhaustion = name.trim().to_lowercase().starts_with("exhaustion");
            if exhaustion { "exhaustion" } else { name }.to_owned()
        };
        same_condition(&identity(self.name()), &identity(other))
    }

    pub fn renamed(self, name: String) -> Self {
        match self {
            Self::Label(_) => Self::Label(name),
            Self::Effect(effect) => Self::Effect(Effect { name, ..effect }),
        }
    }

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

    pub fn reminder(&self) -> Option<String> {
        matches!(self.time()?, Time::Rounds { .. } | Time::OnTurn { .. }).then(|| self.words())
    }

    pub fn due(&self) -> bool {
        matches!(self.time(), Some(Time::OnTurn { .. }))
    }

    pub fn is_effect(&self) -> bool {
        matches!(self, Self::Effect(_))
    }
}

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

pub fn press(
    state: &mut super::State,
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

pub fn turn(state: &mut super::State, edge: Edge, whose: usize) -> Result<Vec<Stepped>, String> {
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

pub fn passed(state: &super::State, from: Option<i64>, wrapped: bool, to: usize) -> Vec<String> {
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

fn split_clock(text: &str) -> Option<(&str, Edge, Option<&str>)> {
    let lower = text.to_ascii_lowercase();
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
    let owner = match owner.to_ascii_lowercase().as_str() {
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
        if head.to_ascii_lowercase().ends_with(until) {
            head = head[..head.len() - until.len()]
                .trim_end()
                .trim_end_matches(',');
        }
    }
    Some((head, edge, owner.filter(|name| !name.is_empty())))
}

fn split_time(text: &str) -> Option<(&str, Time)> {
    let lower = text.to_ascii_lowercase();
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
        let timed = |name: &str, time, clock: Option<(Option<&str>, Edge)>| {
            Condition::Effect(Effect {
                name: name.into(),
                clock: clock.map(|(by, at)| Clock {
                    by: by.map(str::to_owned),
                    at,
                }),
                time,
                from: None,
            })
        };
        let rounds = |count| Time::Rounds {
            rounds: count,
            left: count,
        };
        let uses = Time::Uses { uses: 3, left: 3 };
        let recharge = |low| Time::Recharge {
            recharge: [low, 6],
            spent: false,
        };
        let caster = Some("key-mara");
        let find = |name: &str| match name {
            "Mara" => Some("key-mara".to_owned()),
            "K" => Some("key-k".to_owned()),
            _ => None,
        };
        for (typed, read) in [
            (
                "Bless 10 rounds, start of turn",
                timed("Bless", rounds(10), Some((None, Edge::Start))),
            ),
            (
                "Hold Person 10 rounds, end of Mara’s turn",
                timed("Hold Person", rounds(10), Some((caster, Edge::End))),
            ),
            (
                "Hold Person 10 rounds until the start of Mara's next turn",
                timed("Hold Person", rounds(10), Some((caster, Edge::Start))),
            ),
            (
                "Dodge until the start of its next turn",
                timed("Dodge", rounds(1), Some((None, Edge::Start))),
            ),
            (
                "İİ start of K's turn",
                timed("İİ", rounds(1), Some((Some("key-k"), Edge::Start))),
            ),
            (
                "Legendary actions 3 uses, start of turn",
                timed("Legendary actions", uses, Some((None, Edge::Start))),
            ),
        ] {
            assert_eq!(Condition::read_for(typed, find), Ok(read), "{typed}");
        }
        assert_eq!(
            Condition::read_for("Bless 10 rounds, end of Tobin’s turn", find),
            Err("No one in this fight is named Tobin.".to_owned())
        );
        assert!(Condition::read_for("Wis save on its turn, end of turn", find).is_err());

        for (typed, read) in [
            (
                "Lair action at 20",
                timed("Lair action", Time::AtCount { at_count: 20 }, None),
            ),
            (
                "Wis save DC 15 (Hold Person) on its turn",
                timed(
                    "Wis save DC 15 (Hold Person)",
                    Time::OnTurn { on_turn: true },
                    None,
                ),
            ),
            (
                "frightened 10 rounds",
                timed("Frightened", rounds(10), None),
            ),
            ("Bless 1 minute", timed("Bless", rounds(10), None)),
            ("İ 2 ROUNDS", timed("İ", rounds(2), None)),
            (
                "Fire Breath recharge 5–6",
                timed("Fire Breath", recharge(5), None),
            ),
            (
                "Fire Breath recharge 5-6",
                timed("Fire Breath", recharge(5), None),
            ),
            (
                "Fire Breath recharge 6",
                timed("Fire Breath", recharge(6), None),
            ),
            (
                "Legendary actions 3 uses",
                timed("Legendary actions", uses, None),
            ),
        ] {
            assert_eq!(Condition::read(typed), read, "{typed}");
        }
        for label in [
            "Bless 10 rounds, end of Mara’s turn",
            "Mage Armor 8 hours",
            "10 rounds",
            "Bless 0 rounds",
            "Breath recharge 7",
            "Poisoned",
        ] {
            assert_eq!(
                Condition::read(label),
                Condition::Label(label.into()),
                "{label}"
            );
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
        let mut step =
            |effect: &mut Effect, action| effect.step("drake", "Drake", action, &mut random);
        let effect_at = |index: usize| match &counters[index] {
            Condition::Effect(effect) => effect.clone(),
            condition => panic!("expected an effect at {index}: {condition:?}"),
        };
        let turn = |edge, whose| Move::Turn { edge, whose };
        let start = turn(Edge::Start, "drake");
        let mut legendary = effect_at(0);
        for left in (0..3).rev() {
            step(&mut legendary, Move::Spend).unwrap();
            assert_eq!(
                Condition::Effect(legendary.clone()).words(),
                format!("Legendary actions {left} of 3")
            );
        }
        assert_eq!(
            step(&mut legendary, Move::Spend).err().as_deref(),
            Some("No use of Legendary actions is left. Refill it to give the uses back.")
        );
        assert_eq!(
            Condition::Effect(legendary.clone()),
            "Legendary actions 0 of 3"
        );
        let mut empty = legendary.clone();
        for (effect, action) in [(&mut empty, Move::Refill), (&mut legendary, start)] {
            if matches!(action, Move::Turn { .. }) {
                for wrong_turn in [turn(Edge::Start, "mara"), turn(Edge::End, "drake")] {
                    assert!(step(effect, wrong_turn).unwrap().is_none());
                }
            }
            let back = step(effect, action).unwrap().unwrap();
            assert_eq!(back.line, "Drake: Legendary actions back to 3.");
            assert_eq!(
                step(effect, Move::Refill).err().as_deref(),
                Some("Legendary actions is already full.")
            );
        }

        let mut spit = effect_at(2);
        step(&mut spit, Move::Spend).unwrap();
        assert!(step(&mut spit, start).unwrap().is_none());
        assert_eq!(Condition::Effect(spit), "Ember Spit 1 of 2");

        for (action, prefix, rolls) in [
            (Move::Refill, "Drake: Fire Breath ready.", false),
            (start, "Drake: Fire Breath: Rolled ", true),
        ] {
            let mut breath = effect_at(1);
            step(&mut breath, Move::Recharge).unwrap();
            let result = step(&mut breath, action).unwrap().unwrap();
            let words = result.line.as_str();
            if rolls {
                assert!(words.starts_with(prefix), "{words}");
                assert!(result.roll.is_some());
            } else {
                assert_eq!(words, prefix);
                assert!(result.roll.is_none());
            }
        }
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
