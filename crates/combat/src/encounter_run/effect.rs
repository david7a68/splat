//! A condition on one participant of a run, with the time, uses or recharge the DM gave.
use super::State;
use serde::{Deserialize, Serialize};
pub use splat_content::combat::CONDITIONS;
pub use splat_content::content::dice_text::ActionPlace;
use splat_content::content::overrides::{one_condition, same_condition};
use splat_content::content::spell_list;
use splat_content::dice::Random;
use std::collections::{BTreeMap, BTreeSet};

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move<'a> {
    Turn { edge: Edge, whose: &'a str },
    Spend,
    Recharge,
    Refill,
}

/// The Log's line of a move, and whether it rolled a recharge.
pub type Stepped = (String, bool);

impl super::Participant {
    /// Keep the printed name for rules and matching. Identify namesakes wherever the DM
    /// can spend or restore one, including the Log and the name of the Undo step.
    pub fn counter_label(&self, condition: &Condition) -> String {
        let name = condition.name();
        let printed = |c: &Condition| match c {
            Condition::Effect(e) if e.name == name => e.from.clone(),
            _ => None,
        };
        let Some(source) = printed(condition) else {
            return name.to_owned();
        };
        let same: Vec<_> = self.conditions.iter().filter_map(printed).collect();
        if same.len() < 2 {
            return name.to_owned();
        }
        // A repeated DC or an attack with the same bonus still has its own printed place.
        let dcs = action_dcs(&self.definition.body);
        if let Some(dc) = dcs.get(&source)
            && !same
                .iter()
                .any(|other| *other != source && dcs.get(other) == Some(dc))
        {
            return format!("{name} DC {dc}");
        }
        let at = same
            .iter()
            .position(|other| *other == source)
            .unwrap_or_default();
        format!("{name} · {} of {}", at + 1, same.len())
    }
}

fn action_dcs(body: &str) -> std::sync::Arc<BTreeMap<String, i64>> {
    use splat_content::content::dice_text::{self, RollLink};
    use splat_content::memo::Memo;
    use std::sync::Arc;
    static DCS: Memo<Arc<BTreeMap<String, i64>>> = Memo::new(128);
    DCS.get_or(&[body.as_bytes()], || {
        let shown = splat_content::content::written::shown(body);
        let dcs = ActionPlace::in_body(&shown).filter_map(|(place, words)| {
            let plain = words.replace(['*', '_'], "");
            dice_text::find(&plain, "")
                .into_iter()
                .find_map(|roll| match roll.link {
                    RollLink::SaveDc { dc, .. } => Some((place.source(), dc)),
                    _ => None,
                })
        });
        Arc::new(dcs.collect())
    })
}

impl Effect {
    /// A turn moves an effect only at its clock's turn and edge. `None`: nothing changed.
    pub fn step(
        &mut self,
        bearer: &str,
        who: &str,
        name: &str,
        to: Move<'_>,
        random: &mut Random,
    ) -> Result<Option<Stepped>, String> {
        let Effect { clock, time, .. } = self;
        let to = match to {
            Move::Turn { edge, whose } => {
                let (by, at) = match clock {
                    Some(clock) => (clock.by.as_deref().unwrap_or(bearer), clock.at),
                    None if matches!(time, Time::Rounds { .. }) => (bearer, Edge::End),
                    None => return Ok(None),
                };
                match time {
                    _ if by != whose || at != edge => return Ok(None),
                    Time::Rounds { left, .. } if *left > 0 => {
                        *left -= 1;
                        let up = format!("{who}: {name} · time is up.");
                        return Ok((*left == 0).then_some((up, false)));
                    }
                    Time::Uses { uses, left } if *left < *uses => Move::Refill,
                    Time::Recharge { spent: true, .. } => Move::Recharge,
                    _ => return Ok(None),
                }
            }
            press => press,
        };
        let line = match (to, time) {
            (Move::Spend, Time::Uses { left: 0, .. }) => {
                return Err(format!(
                    "No use of {name} is left. Refill it to give the uses back."
                ));
            }
            (Move::Spend, Time::Uses { uses, left }) => {
                *left -= 1;
                format!("{name}: {left} of {uses} left.")
            }
            (Move::Refill, Time::Uses { uses, left }) if *left < *uses => {
                *left = *uses;
                format!("{who}: {name} back to {uses}.")
            }
            (Move::Refill, Time::Recharge { spent, .. }) if *spent => {
                *spent = false;
                format!("{who}: {name} ready.")
            }
            (Move::Refill, Time::Uses { .. } | Time::Recharge { .. }) => {
                return Err(format!("{name} is already full."));
            }
            (Move::Recharge, Time::Recharge { recharge, spent }) if *spent => {
                let rolled = random.die(6)?;
                let ready = (u32::from(recharge[0])..=u32::from(recharge[1])).contains(&rolled);
                *spent = !ready;
                let line = format!("{who}: {name}{ROLLED}{rolled}, {}.", rolled_to(*spent));
                return Ok(Some((line, true)));
            }
            (Move::Recharge, Time::Recharge { spent, .. }) => {
                *spent = true;
                format!("{who}: {name} spent.")
            }
            _ => return Err(NO_COUNTER.into()),
        };
        Ok(Some((line, false)))
    }
}

const ROLLED: &str = ": rolled ";

fn rolled_to(spent: bool) -> &'static str {
    if spent { "still spent" } else { "ready again" }
}

/// Only the current turn. Charges belong to a creature and a printed action. Recharge
/// results belong to the creature whose turn began, by counter source.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCounters {
    pub paid: BTreeSet<(String, String)>,
    recharges: BTreeMap<String, bool>,
}

impl TurnCounters {
    /// Earlier files kept only the Log and reminders. Accept a spend only when one
    /// printed counter explains the whole line and its remaining count still agrees.
    pub(super) fn from_log(state: &State) -> Self {
        let mut found = Self::default();
        let lines = state
            .log
            .iter()
            .rev()
            .take_while(|line| super::turn_in(line).is_none());
        let lines: BTreeSet<_> = lines.map(String::as_str).collect();
        for (row, p) in state.participants.iter().enumerate() {
            let who = p.shown_name();
            for condition in &p.conditions {
                let Condition::Effect(effect) = condition else {
                    continue;
                };
                let name = &effect.name;
                if p.conditions
                    .iter()
                    .filter(|other| other.name() == name)
                    .count()
                    != 1
                {
                    continue;
                }
                match effect.time {
                    Time::Uses { left, uses } if left < uses => {
                        let Some(source) = &effect.from else { continue };
                        let line = format!("{who}: {name}: {left} of {uses} left.");
                        if source != "legendary"
                            && lines.contains(line.as_str())
                            && let Some(key) = Self::logged_source(p, source)
                        {
                            found.paid.insert((p.key.clone(), key));
                        }
                    }
                    Time::Recharge { spent, .. } if state.current() == Some(row) => {
                        let roll = format!("{name}{ROLLED}");
                        if state
                            .said
                            .iter()
                            .any(|line| line.starts_with(&roll) && line.ends_with(rolled_to(spent)))
                        {
                            found.recharges.insert(effect.source(), spent);
                        }
                    }
                    _ => {}
                }
            }
        }
        found
    }

    /// Without “Each” the counter names the line. Only a single spell identifies the paid item.
    fn logged_source(actor: &super::Participant, source: &str) -> Option<String> {
        let Some(list) = source.strip_prefix("spells ") else {
            return Some(source.to_owned());
        };
        let (paragraph, row) = list.split_once('.')?;
        if row.contains('.') {
            return Some(source.to_owned());
        }
        let body = actor.definition.shown_body();
        let words = body.split("\n\n").nth(paragraph.parse().ok()?)?;
        let lines = spell_list::lines(words.trim())?;
        let line = spell_list::read(lines.get(row.parse::<usize>().ok()?)?)?;
        (line.items.len() == 1).then(|| format!("{source}.0"))
    }
}

impl Effect {
    fn source(&self) -> String {
        self.from
            .clone()
            .unwrap_or_else(|| format!("typed {}", self.name))
    }
}

/// The start of this turn rolled the recharge, and the action still has that result.
pub fn rolled_now(state: &State, row: usize, condition: &Condition) -> bool {
    let Condition::Effect(effect) = condition else {
        return false;
    };
    let Time::Recharge { spent, .. } = effect.time else {
        return false;
    };
    state.current() == Some(row)
        && state
            .turn_counters
            .as_ref()
            .is_some_and(|turn| turn.recharges.get(&effect.source()) == Some(&spent))
}

const NO_COUNTER: &str = "That effect has no uses or recharge.";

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

    pub fn read_for<I: IntoIterator<Item = String>>(
        text: &str,
        find: impl Fn(&str) -> I,
    ) -> Result<Self, String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let (head, clock) = match split_clock(&text) {
            Some((head, at, owner)) => {
                let by = owner
                    .map(|name| {
                        let mut keys = find(name).into_iter();
                        match (keys.next(), keys.next()) {
                            (None, _) => Err(format!("No one in this fight is named {name}.")),
                            (Some(key), None) => Ok(key),
                            _ => Err(format!("More than one participant is named {name}. Choose a different turn.")),
                        }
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

    /// Whether words the DM typed name this entry: never a counter that the stat block made.
    pub fn named(&self, words: &str) -> bool {
        !matches!(self, Self::Effect(Effect { from: Some(_), .. })) && self.same(words)
    }

    pub fn same(&self, other: &str) -> bool {
        one_condition(self.name(), other)
    }

    pub fn renamed(self, name: String) -> Self {
        match self {
            Self::Label(_) => Self::Label(name),
            Self::Effect(effect) => Self::Effect(Effect { name, ..effect }),
        }
    }

    pub fn words(&self) -> String {
        self.words_as(self.name())
    }

    pub fn words_as(&self, name: &str) -> String {
        match self.count() {
            Some(count) if self.rounds() && !count.starts_with(|c: char| c.is_ascii_digit()) => {
                format!("{name} · {count}")
            }
            Some(count) => format!("{name} {count}"),
            None => name.to_owned(),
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
    let p = state.participants.get_mut(index);
    let p = p.ok_or("Participant is missing.")?;
    let (key, name) = (p.key.clone(), p.shown_name());
    let label = p.counter_label(p.conditions.get(at).ok_or(NO_COUNTER)?);
    let Some(Condition::Effect(effect)) = p.conditions.get_mut(at) else {
        return Err(NO_COUNTER.into());
    };
    let stepped = effect.step(&key, &name, &label, to, &mut state.random)?;
    stepped.ok_or_else(|| NO_COUNTER.into())
}

pub fn turn(state: &mut super::State, edge: Edge, whose: usize) -> Result<Vec<Stepped>, String> {
    let Some(turn) = state.participants.get(whose).filter(|p| p.present) else {
        return Ok(Vec::new());
    };
    let (whose, acts) = (turn.key.clone(), turn.takes_turns());
    let mut lines = Vec::new();
    // Time stands still for a removed creature. One that is out rolls no recharge and gets no uses
    // back.
    let order = &state.order;
    let rows = state.participants.iter_mut().enumerate();
    let rows = rows.filter(|(row, p)| order.contains(row) && (acts || p.key != whose));
    for (_, p) in rows {
        let (key, name) = (p.key.clone(), p.shown_name());
        for at in 0..p.conditions.len() {
            let label = p.counter_label(&p.conditions[at]);
            if let Condition::Effect(effect) = &mut p.conditions[at]
                && let Some(stepped) = effect.step(
                    &key,
                    &name,
                    &label,
                    Move::Turn {
                        edge,
                        whose: &whose,
                    },
                    &mut state.random,
                )?
            {
                if stepped.1
                    && key == whose
                    && edge == Edge::Start
                    && let Time::Recharge { spent, .. } = effect.time
                    && let Some(turn) = &mut state.turn_counters
                {
                    turn.recharges.insert(effect.source(), spent);
                }
                lines.push(stepped);
            }
        }
    }
    Ok(lines)
}

/// The reminders at the counts that the round passes, from the highest. Each span has its first
/// count, and the total where the next turn starts: that creature goes before a reminder at it.
pub fn passed(state: &super::State, spans: &[(i64, i64)]) -> Vec<String> {
    let acts = state.participants.iter().filter(|p| p.takes_turns());
    let timed = acts.flat_map(|p| &p.conditions);
    let mut timed: Vec<_> = timed
        .filter_map(|condition| match condition.time() {
            Some(Time::AtCount { at_count }) => Some((at_count, condition)),
            _ => None,
        })
        .collect();
    timed.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    let own = |(from, to): &(i64, i64)| {
        let passed = timed
            .iter()
            .filter(|(count, _)| from >= count && to < count);
        Vec::from_iter(passed.map(|(_, condition)| condition.words()))
    };
    spans.iter().flat_map(own).collect()
}

/// The counters of the words that the reader shows. A counter says its paragraph there, and the
/// reader finds it by that number.
pub fn from_stat_block(body: &str) -> Vec<Condition> {
    let body = &*splat_content::content::written::shown(body);
    let counter = |name: &str, time, from| {
        let own = Clock {
            by: None,
            at: Edge::Start,
        };
        let turns = from == "legendary" || matches!(time, Time::Recharge { .. });
        Condition::Effect(Effect {
            name: name.to_owned(),
            clock: turns.then_some(own),
            time,
            from: Some(from),
        })
    };
    let uses = |word: &str| {
        let uses = word.trim_matches(|c: char| !c.is_ascii_digit()).parse();
        let uses = uses.ok().filter(|uses| (1..=9).contains(uses))?;
        Some(Time::Uses { uses, left: uses })
    };
    let mut found = Vec::new();
    let lower = body.to_lowercase();
    let after = lower.split_once("legendary action uses:");
    let after = after.and_then(|(_, rest)| uses(rest.split_whitespace().next()?));
    let mut named = lower.match_indices(" legendary actions");
    let before = || named.find_map(|(at, _)| uses(lower[..at].rsplit(' ').next()?));
    if let Some(time) = after.or_else(before) {
        found.push(counter("Legendary actions", time, "legendary".to_owned()));
    }
    let mut printed = std::collections::HashSet::new();
    for (place, paragraph) in ActionPlace::in_body(body) {
        let plain = splat_content::content::dice_text::numbered(paragraph)
            .1
            .trim_start_matches(['>', ' ', '-', '*', '_'])
            .replace(['*', '_'], "");
        let title = plain.split_once(". ").or_else(|| plain.split_once(".\n"));
        let Some((name, note)) = title.and_then(|(title, _)| title.split_once(" (")) else {
            continue;
        };
        let (name, note) = (name.trim(), note.trim_end_matches(')').to_lowercase());
        if name.is_empty() || name.len() > 60 {
            continue;
        }
        // The same title can also say what the action costs in legendary uses.
        let time = note.split([';', ',']).map(str::trim).find_map(|term| {
            match term.strip_prefix("recharge ") {
                Some(range) => recharge(range),
                None => term.split_once("/day").and_then(|(count, _)| uses(count)),
            }
        });
        // A printed copy repeats the whole rule. Two different actions can share a name.
        if let Some(time) = time
            && printed.insert(plain.clone())
        {
            found.push(counter(name, time, place.source()));
        }
    }
    // `each` gives each spell its own counter. A counter is its place in the list.
    for (at, paragraph) in body.split("\n\n").enumerate() {
        let lines = spell_list::lines(paragraph.trim()).unwrap_or_default();
        for (row, line) in lines.iter().enumerate() {
            let Some(read) = spell_list::read(line) else {
                continue;
            };
            let spell_list::Allowance::PerDay { uses, each } = read.allowance else {
                continue;
            };
            let time = Time::Uses { uses, left: uses };
            let names: Vec<&str> = read.items.iter().map(|item| item.name).collect();
            let place = format!("spells {at}.{row}");
            if each {
                let names = names.iter().enumerate();
                found.extend(
                    names.map(|(item, name)| counter(name, time, format!("{place}.{item}"))),
                );
            } else if !names.is_empty() {
                found.push(counter(&names.join(" or "), time, place));
            }
        }
    }
    found
}

fn official_name(name: &str) -> Option<&'static str> {
    CONDITIONS
        .into_iter()
        .map(|(_, official)| official)
        .find(|official| same_condition(official, name))
}

fn split_clock(text: &str) -> Option<(&str, Edge, Option<&str>)> {
    // Fold only the English keywords. Each byte offset still belongs to the original name.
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
    let number = |word: &str| word.parse::<u32>().ok().filter(|n| (1..=MOST).contains(n));
    let rounds = |rounds| Time::Rounds {
        rounds,
        left: rounds,
    };
    let words: Vec<&str> = lower.split(' ').collect();
    let (time, taken) = match words.as_slice() {
        [.., "on", "its", "turn"] => (Time::OnTurn { on_turn: true }, 3),
        [.., n, "round" | "rounds"] => (rounds(number(n)?), 2),
        [.., n, "minute" | "minutes"] => (
            rounds(number(n)?.checked_mul(10).filter(|n| *n <= MOST)?),
            2,
        ),
        [.., "at", n] => {
            let at_count = n.parse::<i64>().ok().filter(|n| (0..=99).contains(n))?;
            (Time::AtCount { at_count }, 2)
        }
        [.., n, "use" | "uses"] => {
            let uses = number(n)?;
            (Time::Uses { uses, left: uses }, 2)
        }
        [.., "recharge", range] => (recharge(range)?, 2),
        _ => return None,
    };
    let taken = words[words.len() - taken..].join(" ").len();
    let name = text[..text.len() - taken].trim();
    (!name.is_empty()).then_some((name, time))
}

/// The rolls on a d6 that make it ready: `6`, `5–6` or `5-6`.
fn recharge(range: &str) -> Option<Time> {
    let (low, high) = range.split_once(['-', '–']).unwrap_or((range, "6"));
    let recharge: [u8; 2] = [low.trim().parse().ok()?, high.trim().parse().ok()?];
    let fits = 1 <= recharge[0] && recharge[0] <= recharge[1] && recharge[1] <= 6;
    fits.then_some(Time::Recharge {
        recharge,
        spent: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typed words, and the condition's saved form.
    #[test]
    fn typed_words_read_a_time_at_their_end_and_keep_anything_else_as_words() {
        let find = |name: &str| matches!(name, "Mara" | "K").then(|| format!("key-{name}"));
        for (typed, saved) in [
            ("Poisoned", r#""Poisoned""#),
            (
                "frightened 10 rounds",
                r#"{"name":"Frightened","rounds":10,"left":10}"#,
            ),
            (
                "Bless 1 minute",
                r#"{"name":"Bless","rounds":10,"left":10}"#,
            ),
            ("İ 2 ROUNDS", r#"{"name":"İ","rounds":2,"left":2}"#),
            (
                "Wis save DC 15 (Hold Person) on its turn",
                r#"{"name":"Wis save DC 15 (Hold Person)","on_turn":true}"#,
            ),
            (
                "Fire Breath recharge 5–6",
                r#"{"name":"Fire Breath","recharge":[5,6],"spent":false}"#,
            ),
            (
                "Fire Breath recharge 6",
                r#"{"name":"Fire Breath","recharge":[6,6],"spent":false}"#,
            ),
            (
                "Legendary actions 3 uses, start of turn",
                r#"{"name":"Legendary actions","clock":{"at":"start"},"uses":3,"left":3}"#,
            ),
            (
                "Lair action at 20",
                r#"{"name":"Lair action","at_count":20}"#,
            ),
            (
                "Hold Person 10 rounds, end of Mara’s turn",
                r#"{"name":"Hold Person","clock":{"by":"key-Mara","at":"end"},"rounds":10,"left":10}"#,
            ),
            (
                "Hold Person 10 rounds until the start of Mara's next turn",
                r#"{"name":"Hold Person","clock":{"by":"key-Mara","at":"start"},"rounds":10,"left":10}"#,
            ),
            (
                "Dodge until the start of its next turn",
                r#"{"name":"Dodge","clock":{"at":"start"},"rounds":1,"left":1}"#,
            ),
            (
                "İİ start of K's turn",
                r#"{"name":"İİ","clock":{"by":"key-K","at":"start"},"rounds":1,"left":1}"#,
            ),
        ] {
            let read = Condition::read_for(typed, find).unwrap();
            assert_eq!(serde_json::to_string(&read).unwrap(), saved, "{typed}");
            assert_eq!(serde_json::from_str::<Condition>(saved).unwrap(), read);
        }
        let stranger = Condition::read_for("Bless 10 rounds, end of Tobin’s turn", find);
        assert_eq!(
            stranger.unwrap_err(),
            "No one in this fight is named Tobin."
        );
        assert!(Condition::read_for("Wis save on its turn, end of turn", find).is_err());
        for label in [
            "Bless 10 rounds, end of Mara’s turn",
            "Mage Armor 8 hours",
            "10 rounds",
            "Bless 0 rounds",
            "Breath recharge 7",
        ] {
            assert_eq!(
                Condition::read(label),
                Condition::Label(label.into()),
                "{label}"
            );
        }
        assert!(serde_json::from_str::<Condition>(r#"{"name":"Bless","hours":8}"#).is_err());
    }

    #[test]
    fn a_stat_block_gives_its_counters() {
        let body = "## Actions\n\n**Fire Breath (Recharge 5–6).** *Dexterity Saving Throw:* DC 13.\n\n*Ember Spit (2/Day).* Ranged Attack Roll: +4.\n\nBite. Melee Attack Roll: +5.\n\n## Legendary Actions\n\nLegendary Action Uses: 3. Immediately after another creature’s turn, the drake can expend a use.";
        let list = "- **Toll (Recharge 6).** *Wisdom Saving Throw:* DC 12.\n- **Echo (2/Day).** *Hit:* 7 (2d6) Thunder damage.";
        let spells = "Spellcasting. The naga casts one of the following spells (spell save DC 14):\n\nAt Will: Mage Hand, Minor Illusion\\\n2/Day Each: Detect Thoughts, *Hold Person* (level 3 version)\\\n1/Day: Fly, Levitate";
        for (body, counters) in [
            (
                body,
                &[
                    "Legendary actions 3 of 3",
                    "Fire Breath ready",
                    "Ember Spit 2 of 2",
                ][..],
            ),
            (
                "The drake can take 2 legendary actions, choosing from the options below.",
                &["Legendary actions 2 of 2"],
            ),
            ("Bite. Melee Attack Roll: +5.", &[]),
            (
                "Wing Attack (Recharge 5–6; Costs Two Actions). Dexterity Saving Throw: DC 14.\n\nGaze (Costs 2 Actions; 3/Day). Wisdom Saving Throw: DC 16.",
                &["Wing Attack ready", "Gaze 3 of 3"],
            ),
            (
                "Wing Attack (Recharge 5–6, Costs 2 Actions). Dexterity Saving Throw: DC 14.\n\nGaze (Costs 2 Actions, 3/Day). Wisdom Saving Throw: DC 16.",
                &["Wing Attack ready", "Gaze 3 of 3"],
            ),
            (list, &["Toll ready", "Echo 2 of 2"]),
            (
                "1. Gaze (3/Day). Wisdom Saving Throw: DC 14.\n\n12. **Toll (Recharge 6).** Wisdom Saving Throw: DC 12.",
                &["Gaze 3 of 3", "Toll ready"],
            ),
            (
                spells,
                &[
                    "Detect Thoughts 2 of 2",
                    "Hold Person 2 of 2",
                    "Fly or Levitate 1 of 1",
                ],
            ),
        ] {
            assert_eq!(from_stat_block(body), counters);
        }
        // The first item keeps the place that a saved fight has for its paragraph.
        let from = from_stat_block(list)
            .into_iter()
            .map(|counter| match counter {
                Condition::Effect(effect) => effect.from,
                Condition::Label(_) => None,
            });
        let places = ["action 0", "action 0.1"].map(|place| Some(place.to_owned()));
        assert_eq!(from.collect::<Vec<_>>(), places);
    }

    /// Each move of an effect: its words after the move, and the Log's line or the refusal.
    #[test]
    fn a_press_or_a_turn_moves_an_effect_by_its_clock() {
        let turn = |edge, whose| Move::Turn { edge, whose };
        let (own, other) = (turn(Edge::Start, "drake"), turn(Edge::Start, "mara"));
        let (end, mara) = (turn(Edge::End, "drake"), turn(Edge::End, "mara"));
        let find = |_: &str| Some("mara".to_owned());
        let mut random = Random::controlled([2, 5]);
        for (typed, moves) in [
            (
                "Legendary actions 2 uses, start of turn",
                &[
                    (Move::Refill, "2 of 2", "Legendary actions is already full."),
                    (Move::Spend, "1 of 2", "Legendary actions: 1 of 2 left."),
                    (Move::Spend, "0 of 2", "Legendary actions: 0 of 2 left."),
                    (
                        Move::Spend,
                        "0 of 2",
                        "No use of Legendary actions is left. Refill it to give the uses back.",
                    ),
                    (other, "0 of 2", ""),
                    (end, "0 of 2", ""),
                    (own, "2 of 2", "Drake: Legendary actions back to 2."),
                ][..],
            ),
            (
                "Fire Breath recharge 5-6, start of turn",
                &[
                    (Move::Recharge, "spent", "Drake: Fire Breath spent."),
                    (own, "spent", "Drake: Fire Breath: rolled 2, still spent."),
                    (
                        Move::Recharge,
                        "ready",
                        "Drake: Fire Breath: rolled 5, ready again.",
                    ),
                    (own, "ready", ""),
                    (Move::Recharge, "spent", "Drake: Fire Breath spent."),
                    (Move::Refill, "ready", "Drake: Fire Breath ready."),
                    (Move::Spend, "ready", "That effect has no uses or recharge."),
                ],
            ),
            (
                "Hold Person 2 rounds, end of Mara’s turn",
                &[
                    (end, "2", ""),
                    (mara, "· last round", ""),
                    (mara, "· time is up", "Drake: Hold Person · time is up."),
                    (mara, "· time is up", ""),
                ],
            ),
            (
                "Bless 1 round",
                &[
                    (own, "· last round", ""),
                    (end, "· time is up", "Drake: Bless · time is up."),
                ],
            ),
            (
                "Ember Spit 2 uses",
                &[
                    (Move::Spend, "1 of 2", "Ember Spit: 1 of 2 left."),
                    (own, "1 of 2", ""),
                ],
            ),
        ] {
            let Condition::Effect(mut effect) = Condition::read_for(typed, find).unwrap() else {
                panic!("{typed} is an effect");
            };
            for (to, count, line) in moves {
                let label = effect.name.clone();
                let step = effect.step("drake", "Drake", &label, *to, &mut random);
                let said = step.map(|step| step.map_or(String::new(), |(line, _)| line));
                let said = said.unwrap_or_else(|refused| refused);
                let words = Condition::Effect(effect.clone()).words();
                assert_eq!(
                    (said.as_str(), words),
                    (*line, format!("{} {count}", effect.name)),
                    "{to:?}"
                );
            }
        }
        let hold = Condition::read_for("Hold Person 2 rounds, end of Mara’s turn", find).unwrap();
        let words = hold.clock_words(|_| Some("Mara".into()));
        assert_eq!(
            words.as_deref(),
            Some("goes down at the end of Mara’s turn")
        );
        assert_eq!(hold.reminder().as_deref(), Some("Hold Person 2"));
        assert_eq!(Condition::read("Fire Breath recharge 5").reminder(), None);
    }
}
