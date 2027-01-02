//! Rolls in a fight: arm an action, choose its targets, roll, and apply the damage.
use super::attack::{Stage, Strike};
use super::command::StepWords;
use super::dock::{Amount, By, Number, OpenSave};
use super::effect::{ActionPlace, Move};
use super::{Command, Condition, FocusTarget, Panel, Participant, Phase, Run};
use crate::design::{HasUndo, ResultOrder};
use crate::rolls::{
    self, ArmedAction, ArmedView, Ask, Chip, Mode, Natural, Occurrence, Outcome, Rolled,
};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, DamagePart, OnSave, RollLink, When};
use splat::content::inspiration::Inspiration;
use splat::dice::Random;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug)]
pub struct Armed {
    /// One attack or one save. Its number has the same id, and the step that cast its spell
    /// names it.
    pub(super) id: u64,
    pub actor: usize,
    pub link: RollLink,
    pub mode: Mode,
    pub inspired: bool,
    /// The damage that it rolled, by kind.
    kinds: Vec<Kind>,
    pub(super) usage: Option<Box<Usage>>,
    concentrates: bool,
    pub(super) stage: Stage,
}

/// Charge the turn in which the DM armed the action, even if a save waits until later.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum Allowance {
    Attack(u64),
    Strike {
        id: u64,
        round: u64,
        current: String,
    },
    Turn {
        round: u64,
        current: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Usage {
    actor: String,
    occurrence: Occurrence,
    allowance: Allowance,
    legendary: Option<usize>,
}

impl Allowance {
    fn turn(state: &super::State) -> Option<Self> {
        Some(Self::Turn {
            round: state.round,
            current: state.participants[state.current()?].key.clone(),
        })
    }
}

impl Usage {
    /// A delayed ruling still belongs to its original turn. A daily attack is always a new use.
    fn this_turn(&self, state: &super::State) -> Option<(String, String)> {
        (self.allowance == Allowance::turn(state)?).then(|| self.key())
    }

    fn key(&self) -> (String, String) {
        let source = match self.occurrence {
            Occurrence::Action(place) => place.source(),
            Occurrence::Spell(at) => format!("spells {}.{}.{}", at.paragraph, at.line, at.item),
        };
        (self.actor.clone(), source)
    }
}

/// The costs and spells of a roll or ruling. Commit these with its damage, as one Undo step.
#[derive(Default)]
pub(super) struct FirstUse {
    pub commands: Vec<Command>,
    spells: Vec<u64>,
    used: Vec<Usage>,
}

impl FirstUse {
    pub fn record(self, state: &mut super::State, step: &mut super::Step) {
        step.spells.extend(self.spells);
        for usage in self.used {
            if let Some(key) = usage.this_turn(state) {
                state.turn_counters.get_or_insert_default().paid.insert(key);
                step.rest[1].turn_counters.clone_from(&state.turn_counters);
            }
            step.used.push(usage);
        }
    }
}

/// What still stands after a sheet update or the Undo limit removes its step.
#[derive(Default)]
pub(super) struct Committed {
    /// A result that only the Log has.
    pub in_log: bool,
    spells: BTreeSet<u64>,
    used: HashMap<Allowance, BTreeSet<(String, String)>>,
}

impl Committed {
    pub fn keep(&mut self, step: &mut super::Step) {
        self.in_log |= step.only_in_log();
        self.spells.extend(step.spells.drain(..));
        for usage in step.used.drain(..) {
            let key = usage.key();
            self.used.entry(usage.allowance).or_default().insert(key);
        }
    }

    /// A turn can return through Next or history. Its snapshot predates later sheet updates.
    pub fn restore_turn(&self, state: &mut super::State) {
        if let Some(turn) = Allowance::turn(state)
            && let Some(paid) = self.used.get(&turn)
        {
            state
                .turn_counters
                .get_or_insert_default()
                .paid
                .extend(paid.iter().cloned());
        }
    }
}

impl Armed {
    pub(super) fn occurrence(&self) -> Option<Occurrence> {
        self.usage.as_ref().map(|usage| usage.occurrence)
    }

    pub(super) fn can_target(&self, row: usize) -> bool {
        self.actor != row || self.saves()
    }

    pub(super) fn saves(&self) -> bool {
        matches!(self.link, RollLink::SaveDc { .. })
    }

    pub(super) fn aims(&self) -> bool {
        matches!(self.stage, Stage::Aim)
    }

    pub(super) fn done(&self) -> bool {
        matches!(self.stage, Stage::Done(_))
    }

    /// The row's menu can roll the action on it. An attack that is rolled stays on its row.
    fn rolls_on(&self, row: usize) -> bool {
        let own = match &self.stage {
            Stage::Aim => true,
            Stage::Rolled(strike) => strike.row == row,
            Stage::Done(_) => false,
        };
        own && self.can_target(row)
    }
}

fn is_attack(link: &RollLink) -> bool {
    matches!(
        link,
        RollLink::D20 {
            what: D20::Attack,
            ..
        }
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Save {
    #[default]
    Pending,
    Roll(i64),
    Manual(bool),
}

impl Save {
    fn made(self, dc: i64) -> Option<bool> {
        match self {
            Self::Pending => None,
            Self::Roll(total) => Some(total >= dc),
            Self::Manual(made) => Some(made),
        }
    }
}

/// The part of the damage that a target takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    Full,
    Half,
    Zero,
    /// The DM chose No damage after typing. A new exact amount ends its priority.
    RuledZero,
    Defended(i64),
}

impl Share {
    pub(super) fn of(self, amount: i64) -> i64 {
        match self {
            Self::Full => amount,
            Self::Half => amount / 2,
            Self::Zero | Self::RuledZero => 0,
            Self::Defended(amount) => amount,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Asking {
    pub row: usize,
    choices: Answers,
}

/// The words of each answer to `Which applies?`, and its damage.
pub(super) type Answers = Vec<(String, Vec<DamagePart>)>;

#[derive(Clone, Debug)]
pub struct Reroll {
    actor: usize,
    outcome: Outcome,
    /// The targets of the armed action that rolled it. None: the actor's own check or dice.
    targets: Option<Vec<usize>>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Dock {
    pub armed: Option<Armed>,
    asking: Option<Asking>,
    asked: bool,
    pub reroll: Option<Reroll>,
    saves: BTreeMap<usize, Save>,
    pub shares: BTreeMap<usize, Share>,
    pub badges: BTreeMap<usize, String>,
    /// The number in Amount.
    pub held: Option<u64>,
    pub refused: Option<(String, String)>,
    /// What the DM did for the armed action since the last step of the fight, oldest first: the
    /// action, its targets and their rulings. Ctrl+Z takes these back before a step. A step takes the
    /// list with it, and gives it back at its Undo ([`super::step::Step::chosen`]).
    pub chosen: Vec<Chosen>,
}

/// One act of the DM on the armed action. It is in no file, so its Undo writes nothing.
pub(super) type Chosen = crate::design::acts::Step<Choice>;

/// Damage of one kind.
type Kind = (i64, Option<String>);

#[derive(Clone, Debug)]
pub(super) struct Choice {
    pub(super) short: [String; 2],
    /// The targets before the act and after it. None: the act armed the action.
    aims: Option<[Aim; 2]>,
}

/// The targets of the armed action, with their rulings.
#[derive(Clone, Debug)]
struct Aim {
    targets: Vec<usize>,
    selected: usize,
    also: BTreeSet<usize>,
    keyboard_row: Option<String>,
    stage: Stage,
    saves: BTreeMap<usize, Save>,
    shares: BTreeMap<usize, Share>,
    badges: BTreeMap<usize, String>,
    /// The damage of the action, and the kinds that it has.
    number: Option<Number>,
    kinds: Vec<Kind>,
}

impl Aim {
    fn strike(&self) -> Option<&Strike> {
        match &self.stage {
            Stage::Rolled(strike) => Some(strike),
            Stage::Aim | Stage::Done(_) => None,
        }
    }

    /// The attack has no roll and no ruling yet. A save takes targets to its end.
    fn open(&self) -> bool {
        let open = |strike: &Strike| strike.hit.is_none() && strike.total.is_none();
        self.strike().is_none_or(open)
    }

    /// The attack has the question `Which applies?`.
    fn asks(&self) -> bool {
        self.strike().is_some_and(|strike| !strike.asks.is_empty())
    }

    /// The DM answered the question of the attack with no dice.
    fn answered(&self, after: &Self) -> bool {
        let roll = |aim: &Self| aim.strike().map(|it| (it.row, it.total.clone()));
        roll(self) == roll(after)
            && self.asks()
            && !after.asks()
            && self.number.is_none()
            && after.number.is_none()
    }

    fn same(&self, other: &Self) -> bool {
        let strike = |aim: &Self| {
            let strike = aim.strike()?.clone();
            Some((strike.row, strike.hit, strike.total, aim.asks()))
        };
        (&self.targets, &self.saves, &self.shares) == (&other.targets, &other.saves, &other.shares)
            && (strike(self), self.number.is_some()) == (strike(other), other.number.is_some())
    }
}

impl Dock {
    fn share_of(&self, row: usize) -> Option<Share> {
        let RollLink::SaveDc { success, dc, .. } = &self.armed.as_ref()?.link else {
            return None;
        };
        match (self.saves.get(&row)?.made(*dc)?, success) {
            (false, _) => Some(Share::Full),
            (true, OnSave::Half) => Some(Share::Half),
            (true, OnSave::NoDamage) => Some(Share::Zero),
            _ => None,
        }
    }

    pub fn forget_defended(&mut self) {
        let rows: Vec<usize> = self.shares.keys().copied().collect();
        for row in rows {
            if matches!(self.shares[&row], Share::Defended(_)) {
                let share = self.share_of(row).unwrap_or(Share::Full);
                self.shares.insert(row, share);
            }
        }
    }

    fn forget_save_reroll(&mut self) {
        self.reroll.take_if(|kept| kept.targets.is_some());
    }
}

#[derive(Clone, Debug)]
pub struct Cast {
    pub(super) dock: Dock,
    selected: usize,
    also: BTreeSet<usize>,
    /// Its number as Undo gave it back, on the rows that it waits on. Empty when the DM changed it.
    returned: Vec<Number>,
}

impl Cast {
    /// Each row that the action names.
    pub(super) fn rows(&self) -> impl Iterator<Item = usize> {
        let dock = &self.dock;
        let rows = dock.saves.keys().chain(dock.badges.keys());
        let rows = rows.chain(&self.also).chain([&self.selected]).copied();
        rows.chain(dock.armed.iter().map(|armed| armed.actor))
    }

    /// The action without the rows that left. None: its actor or its last target is gone.
    fn without_those_that_left(mut self, here: &BTreeSet<usize>) -> Option<Self> {
        let dock = &mut self.dock;
        dock.saves.retain(|row, _| here.contains(row));
        dock.badges.retain(|row, _| here.contains(row));
        dock.shares.retain(|row, _| here.contains(row));
        self.also.retain(|row| here.contains(row));
        if !here.contains(&self.selected) {
            self.selected = self.also.pop_first()?;
        }
        if let Some(armed) = &mut dock.armed {
            let rolled =
                |stage: &Stage| matches!(stage, Stage::Rolled(it) if !here.contains(&it.row));
            if rolled(&armed.stage) {
                armed.stage = Stage::Aim;
            }
            return here.contains(&armed.actor).then_some(self);
        }
        Some(self)
    }

    pub(super) fn is_of(&self, id: u64) -> bool {
        self.dock.armed.as_ref().is_some_and(|armed| armed.id == id)
    }

    pub(super) fn owns_any(&self, numbers: &[Number]) -> bool {
        numbers.iter().any(|number| self.is_of(number.id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defended {
    pub words: String,
    pub damage: i64,
    pub otherwise: Option<i64>,
}

fn defended(entry: &Entry, kinds: &[Kind]) -> Option<Defended> {
    use splat::content::creature_filter::{Facet, defences};
    let defences = defences(entry);
    let total = |limited: bool, words: &mut Vec<String>| -> i64 {
        let mut sum = 0;
        for (amount, kind) in kinds {
            let mut amount = (*amount).max(0);
            for (facet, verb) in [
                (Facet::Immunities, "immune to"),
                (Facet::Resistances, "resists"),
                (Facet::Vulnerabilities, "vulnerable to"),
            ] {
                let Some(kind) = kind else {
                    break;
                };
                let holds = defences.iter().filter(|defence| {
                    defence.facet == facet
                        && defence.damage()
                        && defence.kind.eq_ignore_ascii_case(kind)
                        && (limited || defence.limit.is_none())
                });
                let Some(defence) = holds.min_by_key(|defence| defence.limit.is_some()) else {
                    continue;
                };
                let mut said = format!("{verb} {}", kind.to_lowercase());
                if let Some(limit) = &defence.limit {
                    said.push_str(&format!(" {limit}"));
                }
                if !words.contains(&said) {
                    words.push(said);
                }
                match facet {
                    Facet::Resistances => amount /= 2,
                    Facet::Vulnerabilities => amount *= 2,
                    _ => {
                        amount = 0;
                        break;
                    }
                }
            }
            sum += amount;
        }
        sum
    };
    let mut words = Vec::new();
    let damage = total(true, &mut words);
    let otherwise = total(false, &mut Vec::new());
    let words = words.join(", ");
    let mut letters = words.chars();
    let first = letters.next()?;
    Some(Defended {
        words: first.to_uppercase().chain(letters).collect(),
        damage,
        otherwise: (otherwise != damage).then_some(otherwise),
    })
}

type RowMenu = Vec<(String, Vec<(String, RowChoice)>)>;

#[derive(Clone, Debug, PartialEq)]
pub enum RowChoice {
    Roll(Mode, bool),
    Hit(bool),
    Save(bool),
    Share(Share),
    Damage(usize),
    Reroll(rolls::Die),
    Cancel,
    ConcSave(bool),
    ConcRoll,
    Defended(i64),
    Counter(Move<'static>, Condition),
    /// Apply the numbers that wait on the row, or drop them.
    Unapplied(bool),
    /// Bring one incomplete entry back to Amount for correction.
    Correct(Number),
    /// The DM's ruling on a number whose save was open.
    Rule(Number, Share),
}

fn counters(p: &Participant) -> Vec<(String, RowChoice)> {
    use super::effect::Time;
    let mut counters = Vec::new();
    for condition in &p.conditions {
        let name = p.counter_label(condition);
        let mut add = |words: String, press| {
            counters.push((words, RowChoice::Counter(press, condition.clone())));
        };
        match condition.time() {
            Some(Time::Uses { uses, left }) => {
                if left > 0 {
                    let words = format!("{name} · Spend one use ({left} of {uses} left)");
                    add(words, Move::Spend);
                }
                if left < uses {
                    add(format!("Refill {name}"), Move::Refill);
                }
            }
            Some(Time::Recharge { spent: false, .. }) => {
                add(format!("Mark {name} spent"), Move::Recharge);
            }
            Some(Time::Recharge { spent: true, .. }) => {
                // One with a clock rolls by itself at that turn.
                if condition.clock().is_none() {
                    add(format!("Roll the recharge of {name}"), Move::Recharge);
                }
                add(format!("Mark {name} ready"), Move::Refill);
            }
            _ => {}
        }
    }
    counters
}

fn with_damage(link: &RollLink, new: Vec<DamagePart>) -> RollLink {
    let mut link = link.clone();
    match &mut link {
        RollLink::D20 { damage, .. } => *damage = new,
        RollLink::Damage { parts, .. } => *parts = new,
        _ => {}
    }
    link
}

pub(super) fn damage_of(link: &RollLink) -> &[DamagePart] {
    match link {
        RollLink::D20 { damage, .. } | RollLink::SaveDc { damage, .. } => damage,
        RollLink::Damage { parts, .. } => parts,
        RollLink::Dice { .. } => &[],
    }
}

pub(super) fn save_bonus(entry: &Entry, ability: &str) -> Option<i64> {
    let ability = ability.to_lowercase();
    let modifier = |score: i64| (score - 10).div_euclid(2);
    let save = entry.stat(&format!("save_{ability}"));
    save.or_else(|| entry.stat(&ability).map(modifier))
}

fn action_place(occurrence: Occurrence) -> ActionPlace {
    match occurrence {
        Occurrence::Spell(at) => ActionPlace {
            paragraph: at.paragraph,
            item: 0,
        },
        Occurrence::Action(at) => at,
    }
}

fn legendary_cost(occurrence: Occurrence, body: &str) -> Option<usize> {
    let place = action_place(occurrence);
    let before = body.split("\n\n").take(place.paragraph).map(str::trim);
    let heading = before.filter(|words| words.starts_with('#')).last()?;
    if !heading.to_lowercase().contains("legendary actions") {
        return None;
    }
    let (words, line) = match occurrence {
        Occurrence::Spell(_) => {
            // A paragraph offers only the first spell it casts.
            let words = body.split("\n\n").nth(place.paragraph)?.trim_start();
            let cast = words.find(" casts ").unwrap_or_default();
            (words, words[..cast].matches('\n').count())
        }
        Occurrence::Action(at) => {
            let (_, words) = ActionPlace::in_body(body).find(|(place, _)| *place == at)?;
            (words, 0)
        }
    };
    Some(printed_cost(&item_at(words, line)).unwrap_or(1))
}

/// The item of a list with this line, from its title to the next one. Items with no empty line
/// between them are one paragraph.
fn item_at(paragraph: &str, line: usize) -> String {
    let lines: Vec<&str> = paragraph.lines().collect();
    let mark = |line: &str| {
        let bullet = splat::content::written::bullet(line).is_some();
        (bullet, !rolls::numbered(line).0.is_empty())
    };
    let titled = |at: &usize| {
        let plain = lines[*at].replace(rolls::STYLE, "");
        let words = plain.trim_start_matches(['-', '+', ' ']);
        crate::design::reader::run_in_title(rolls::numbered(words).1).is_some()
    };
    // Each item has the mark of the first one. Another mark or an indent is a choice inside an item.
    let marks = (0..lines.len()).find(titled).map(|at| mark(lines[at]));
    let starts = |at: &usize| {
        // With no mark, the first words of a wrapped line can look like a title.
        let ended = at.checked_sub(1).is_none_or(|before| {
            let before = lines[before].trim_end_matches([' ', '*', '_', ')', '"', '”']);
            before.ends_with(['.', '!', '?', '\\'])
        });
        let line = lines[*at];
        titled(at)
            && !line.starts_with([' ', '\t'])
            && marks == Some(mark(line))
            && (ended || mark(line) != (false, false))
    };
    let start = (0..=line).rfind(starts).unwrap_or(0);
    let end = (line + 1..lines.len()).find(starts).unwrap_or(lines.len());
    lines[start..end].join(" ")
}

/// `Wing Attack (Costs 2 Actions)`, `Gaze (Costs 2 Uses)`, `Gaze (Recharge 5–6; Costs Two Actions)`.
fn printed_cost(item: &str) -> Option<usize> {
    const WORDS: [&str; 5] = ["one", "two", "three", "four", "five"];
    let item = item.to_lowercase();
    item.match_indices("costs ").find_map(|(at, word)| {
        let (before, rest) = (&item[..at], &item[at + word.len()..]);
        let (number, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        let spelled = || Some(1 + WORDS.iter().position(|word| *word == number)?);
        let cost = number.parse().ok().or_else(spelled)?;
        // A hit-point cost is not a legendary cost, even at the start of the title.
        let noted = before.rfind('(') > before.rfind(')');
        let mut units = rest.split([',', ';', ')']).next()?.split_whitespace();
        let noted =
            noted && units.any(|unit| matches!(unit, "action" | "actions" | "use" | "uses" | "la"));
        noted.then_some(cost)
    })
}

pub(super) const SAVE_NEEDED: &str = "Save needed";

/// The two answers to an open save, and if it is made.
pub const SAVES: [(&str, bool); 2] = [("Failed", false), ("Saved", true)];

pub(super) fn ask_ruling(name: &str, question: &str) -> String {
    format!("{name} · {question}. Right-click or press Shift+F10.")
}

pub(super) fn damage_shares(command: &Command) -> Vec<(usize, i64)> {
    match command {
        Command::Damage(row, amount) | Command::Hit(row, amount, _) => vec![(*row, *amount)],
        Command::Several(commands) => commands.iter().flat_map(damage_shares).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn hit_chance(bonus: i64, armor: i64, mode: Mode) -> i64 {
    let faces = (21 - (armor - bonus)).clamp(1, 19) as f64;
    let one = faces / 20.0;
    let chance = match mode {
        Mode::Advantage => 1.0 - (1.0 - one) * (1.0 - one),
        Mode::Disadvantage => one * one,
        Mode::Normal | Mode::Critical => one,
    };
    (chance * 100.0).round() as i64
}

fn spent_lines(who: &str, inspired: bool, lines: Vec<String>) -> Vec<String> {
    let spent = inspired.then(|| format!("{who} expends inspiration for advantage."));
    spent.into_iter().chain(lines).collect()
}

impl Run {
    pub fn armed(&self) -> Option<&Armed> {
        self.dock.armed.as_ref().filter(|armed| !armed.done())
    }

    pub fn asking(&self) -> Option<&Asking> {
        self.dock.asking.as_ref()
    }

    pub fn take_ask_menu(&mut self) -> bool {
        self.dock.asking.is_some() && !std::mem::replace(&mut self.dock.asked, true)
    }

    pub fn cancel_question(&mut self) {
        self.dock.asking = None;
    }

    pub(super) fn ask(&mut self, row: usize, choices: Answers) {
        self.dock.asked = false;
        self.dock.asking = Some(Asking { row, choices });
    }

    fn settle(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    pub(super) fn badge(&mut self, row: usize, badge: impl Into<String>) {
        self.dock.badges.insert(row, badge.into());
    }

    fn roll_badge(&mut self, row: usize, roll: &Rolled) {
        // A death save stands beside the counts of successes and failures.
        let words = match roll.link {
            RollLink::D20 {
                what: D20::DeathSave,
                ..
            } => format!("Rolled {}", roll.total),
            _ => roll.headline(),
        };
        self.badge(row, words);
    }

    /// The number of the armed action: in Amount, or waiting on its rows.
    pub(super) fn own_number(&self) -> Option<&Number> {
        self.number_of(self.armed()?.id)
    }

    pub(super) fn end_own_number(&mut self) {
        if let Some(id) = self.armed().map(|armed| armed.id) {
            self.end_number(id);
        }
    }

    /// The armed action, while Amount has the damage that it rolled.
    fn rolled(&self) -> Option<&Armed> {
        let held = self.held().filter(|number| !number.typed())?;
        self.armed().filter(|armed| armed.id == held.id)
    }

    pub(super) fn keep_kinds(&mut self, outcome: &Outcome) {
        if let Some(armed) = &mut self.dock.armed {
            // A defence halves all the damage of one type together.
            armed.kinds.clear();
            for (amount, kind) in outcome.damage.iter().flat_map(|damage| &damage.by_kind) {
                let lower = |kind: &Option<String>| kind.as_ref().map(|kind| kind.to_lowercase());
                let mut kinds = armed.kinds.iter_mut();
                match kinds.find(|(_, other)| lower(other) == lower(kind)) {
                    Some((sum, _)) => *sum += amount,
                    None => armed.kinds.push((*amount, kind.clone())),
                }
            }
        }
    }

    /// The DM chose another row. The action goes on without the targets and the number that it had.
    pub(super) fn leave_targets(&mut self) {
        self.leave_amount();
        self.dock.forget_save_reroll();
        self.dock.saves.clear();
        self.dock.chosen.retain(|choice| choice.aims.is_none());
        if self.strike().is_none() {
            self.begin_again();
        }
    }

    /// The armed action is another attack or save from here. The number that it gave stays where
    /// it waits, and its spell does not start again.
    fn begin_again(&mut self) {
        let id = self.next_id();
        let Some(armed) = &mut self.dock.armed else {
            return;
        };
        let old = std::mem::replace(&mut armed.id, id);
        if self.committed.spells.contains(&old) {
            self.committed.spells.insert(id);
        }
        for step in &mut self.steps {
            if step.spells.contains(&old) {
                step.spells.push(id);
            }
        }
    }

    pub fn copyable_roll(&self) -> Option<i64> {
        let roll = self.card_roll()?;
        let free = self.amount().is_empty() && self.armed().is_none();
        (free && roll.total > 0 && matches!(roll.link, RollLink::Damage { .. }))
            .then_some(roll.total)
    }

    pub fn copy_roll(&mut self, total: i64, key: &str) {
        if let Some(row) = self.row_of(key)
            && self.copyable_roll() == Some(total)
        {
            self.select(row);
            self.begin_number(total.to_string(), By::Roll);
            self.dock.refused = None;
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    pub fn roll_link(&mut self, ask: Ask) {
        let Some(actor) = self.existing(ask.roller) else {
            return;
        };
        let inspired = ask.inspired && self.can_buy_advantage(actor);
        let mode = if ask.inspired { Mode::Normal } else { ask.mode };
        let number = ask.intent == rolls::Intent::Number;
        let alone = match &ask.link {
            RollLink::Damage { parts, .. } => number && parts.len() == 1,
            link if is_attack(link) => number && damage_of(link).is_empty(),
            RollLink::SaveDc { .. } => false,
            RollLink::D20 { .. } | RollLink::Dice { .. } => true,
        };
        if alone {
            let rolled = self.roll_alone(actor, &ask.link, mode, inspired);
            self.settle(rolled);
        } else {
            self.arm(actor, ask.link, ask.occurrence, mode, inspired);
        }
    }

    pub fn existing(&self, row: Option<usize>) -> Option<usize> {
        row.filter(|row| self.state.has(*row))
    }

    pub fn concentrate_on(&mut self, caster: usize, spell: &str) {
        if let Some(command) = self.concentration_command(caster, spell) {
            self.run_command(command);
        }
    }

    pub(super) fn concentration_command(&self, caster: usize, spell: &str) -> Option<Command> {
        let p = self.rows().get(caster)?;
        (self.state.phase == Phase::Running && p.conc_spell() != Some(spell))
            .then(|| Command::Concentrate(caster, spell.to_owned()))
    }

    /// A step that stands cast the spell of this attack or save.
    pub(super) fn is_cast(&self, id: u64) -> bool {
        let mut stands = self.steps.iter().filter(|step| step.applied());
        self.committed.spells.contains(&id) || stands.any(|step| step.spells.contains(&id))
    }

    fn uncast(&self) -> Option<&Armed> {
        self.armed()
            .filter(|armed| armed.concentrates && !self.is_cast(armed.id))
    }

    fn uncast_attack(&self, row: usize) -> Option<&Armed> {
        let hits = |armed: &&Armed| is_attack(&armed.link) && armed.can_target(row);
        self.uncast().filter(hits)
    }

    /// The first roll of the armed action spends its use and starts its spell, in one step.
    pub(super) fn cast_armed_spell(&mut self) {
        let Some(armed) = self.armed() else {
            return;
        };
        let mut first = FirstUse::default();
        let spell = self.spell_of(armed);
        self.first_use(&mut first, armed.id, armed.usage.as_deref(), spell.as_ref());
        let commands = std::mem::take(&mut first.commands);
        let changes = !commands.is_empty();
        if (!changes || self.try_command(super::view::on_each(commands)))
            && let Some(step) = self.steps.iter_mut().rfind(|step| step.applied())
        {
            first.record(&mut self.state, step);
            if changes {
                // This step belongs to the action, so the choices for the action stay.
                self.dock.chosen = std::mem::take(&mut step.chosen);
            }
        }
    }

    pub(super) fn has_used(&self, usage: &Usage) -> bool {
        if let Some(key) = usage.this_turn(&self.state) {
            return self
                .state
                .turn_counters
                .as_ref()
                .is_some_and(|turn| turn.paid.contains(&key));
        }
        self.steps
            .iter()
            .any(|step| step.applied() && step.used.contains(usage))
            || self
                .committed
                .used
                .get(&usage.allowance)
                .is_some_and(|paid| paid.contains(&usage.key()))
    }

    /// Both a live roll and a later ruling can be the first decision on this action.
    pub(super) fn first_use(
        &self,
        first: &mut FirstUse,
        id: u64,
        usage: Option<&Usage>,
        spell: Option<&(String, String)>,
    ) {
        if self.is_cast(id) || first.spells.contains(&id) {
            return;
        }
        let cast = spell.and_then(|(key, name)| Some((self.row_of(key)?, name)));
        let holds = cast.is_some_and(|(row, name)| self.rows()[row].conc_spell() == Some(name));
        // A spell that the caster still holds is the same cast. A legendary action casts it again.
        if let Some(usage) = usage
            && (!holds || usage.legendary.is_some())
            && !self.has_used(usage)
            && !first.used.contains(usage)
            && let Some(actor) = self.row_of(&usage.actor)
        {
            let commands = self.uses_of(actor, usage, &first.commands);
            if !commands.is_empty() {
                first.commands.extend(commands);
                // A save printed in this attack shares its cost. The next attack has its own id.
                let mut paid = usage.clone();
                if let Allowance::Strike { round, current, .. } = paid.allowance {
                    first.used.push(usage.clone());
                    paid.allowance = Allowance::Turn { round, current };
                }
                first.used.push(paid);
            }
        }
        if let Some((caster, name)) = cast {
            first.spells.push(id);
            first
                .commands
                .extend(self.concentration_command(caster, name));
        }
    }

    /// Spend the action's own recharge or daily use and any legendary uses it costs.
    fn uses_of(&self, actor: usize, usage: &Usage, pending: &[Command]) -> Vec<Command> {
        use super::effect::{Effect, Time};
        let source = action_place(usage.occurrence).source();
        let own = |effect: &Effect| {
            let Some(from) = effect.from.as_deref() else {
                return false;
            };
            if from == source {
                return true;
            }
            usage.occurrence.spell().is_some_and(|at| {
                let line = format!("spells {}.{}", at.paragraph, at.line);
                from == line || from == format!("{line}.{}", at.item)
            })
        };
        // The DM can type the counter too.
        let shared = |effect: &Effect| match effect.from.as_deref() {
            Some(from) => from == "legendary",
            None => effect.name.eq_ignore_ascii_case("legendary actions"),
        };
        let spend = |own: &dyn Fn(&Effect) -> bool, cost: usize| {
            let conditions = self.rows()[actor].conditions.iter();
            conditions.enumerate().find_map(|(at, condition)| {
                let Condition::Effect(effect) = condition else {
                    return None;
                };
                let (press, left): (_, usize) = match effect.time {
                    _ if !own(effect) => return None,
                    Time::Recharge { spent: false, .. } => (Move::Recharge, 1),
                    Time::Uses { left, .. } => (Move::Spend, left.try_into().unwrap_or(1)),
                    _ => return None,
                };
                // A batch can already have spent this shared counter. A second Recharge
                // command would roll for a new charge.
                let reserved = pending.iter().filter(|command| {
                    matches!(command, Command::Counter(row, slot, _) if *row == actor && *slot == at)
                }).count();
                let times = cost.min(left.saturating_sub(reserved));
                Some(vec![Command::Counter(actor, at, press); times])
            })
        };
        let mut commands = spend(&own, 1).unwrap_or_default();
        if let Some(shared) = usage.legendary.and_then(|cost| spend(&shared, cost)) {
            commands.extend(shared);
        }
        commands
    }

    /// The spell of the action, if it needs concentration: its caster's key and its name.
    pub(super) fn spell_of(&self, armed: &Armed) -> Option<(String, String)> {
        let caster = self.rows().get(armed.actor)?.key.clone();
        let spell = || (caster, rolls::link_label(&armed.link).to_owned());
        armed.concentrates.then(spell)
    }

    /// Who does what: `Cinder Wolf 1, Bite`.
    pub(super) fn source_of(&self, armed: &Armed) -> String {
        let actor = self.rows()[armed.actor].shown_name();
        format!("{actor}, {}", rolls::link_label(&armed.link))
    }

    pub fn arm(
        &mut self,
        actor: usize,
        link: RollLink,
        occurrence: Option<Occurrence>,
        mode: Mode,
        inspired: bool,
    ) {
        // The next attack of a Multiattack starts at the same target.
        let rolled = self.dock.armed.as_ref().filter(|armed| !armed.aims());
        let target = rolled.filter(|armed| armed.actor == actor);
        let target = target.map(|_| self.page.selected);
        self.leave_amount();
        self.page.acted = true;
        if self.page.selected != actor {
            self.select(actor);
        }
        if self.armed().is_some() || matches!(link, RollLink::SaveDc { .. }) {
            self.clear_targets();
        }
        let concentrates = occurrence.and_then(Occurrence::spell).is_some_and(|at| {
            if let Some(record) = self.actor_sheet(actor) {
                return crate::party::sheet_concentration(record, at);
            }
            let mut chips = self.chips(actor).into_iter();
            chips.any(|chip| chip.occurrence == occurrence && chip.concentration)
        });
        let id = self.next_id();
        let usage = occurrence.map(|occurrence| {
            let row = &self.rows()[actor];
            let legendary = legendary_cost(occurrence, &row.definition.shown_body());
            let shared = legendary.is_some()
                || matches!(link, RollLink::SaveDc { .. })
                || occurrence.spell().is_some();
            let allowance = match self.current() {
                Some(current) if shared || is_attack(&link) => {
                    let round = self.state.round;
                    let current = self.rows()[current].key.clone();
                    if shared {
                        Allowance::Turn { round, current }
                    } else {
                        Allowance::Strike { id, round, current }
                    }
                }
                _ => Allowance::Attack(id),
            };
            Box::new(Usage {
                actor: row.key.clone(),
                occurrence,
                allowance,
                legendary,
            })
        });
        let words = format!("choose {}", rolls::link_label(&link));
        self.dock = Dock {
            armed: Some(Armed {
                id,
                usage,
                actor,
                link,
                mode,
                inspired,
                kinds: Vec::new(),
                concentrates,
                stage: Stage::Aim,
            }),
            ..Dock::default()
        };
        if let Some(row) = target {
            self.set_key_row(row);
        }
        self.keep_choice(words.into(), None);
    }

    fn keep_choice(&mut self, label: StepWords, aims: Option<[Aim; 2]>) {
        let undo = Some(format!("Undo: {}", label.whole));
        let short = label.short;
        // It is no step of the fight, so it does not end Redo.
        let id = ResultOrder::issue();
        let choice = Choice { short, aims };
        self.dock
            .chosen
            .push(Chosen::new(id, label.whole, undo, choice));
    }

    fn aim_now(&self) -> Option<Aim> {
        let armed = self.armed()?;
        Some(Aim {
            targets: self.sorted_targets(),
            selected: self.page.selected,
            also: self.page.also.clone(),
            keyboard_row: self.page.keyboard_row.clone(),
            stage: armed.stage.clone(),
            saves: self.dock.saves.clone(),
            shares: self.dock.shares.clone(),
            badges: self.dock.badges.clone(),
            number: self.own_number().cloned(),
            kinds: armed.kinds.clone(),
        })
    }

    /// The one way for an act of the DM on the targets of the armed action. Ctrl+Z takes the whole
    /// act back.
    pub(super) fn choose_targets<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        let (before, kept) = (self.aim_now(), self.dock.chosen.len());
        let done = act(self);
        // The act can be made of others.
        self.dock.chosen.truncate(kept);
        let aims = before.zip(self.aim_now());
        let aims = aims
            .filter(|(before, after)| (before.open() && after.open()) || before.answered(after));
        if let Some((before, after)) = aims.filter(|(before, after)| !before.same(after)) {
            self.keep_choice(self.words_between(&before, &after), Some([before, after]));
        }
        done
    }

    fn words_between(&self, before: &Aim, after: &Aim) -> StepWords {
        let new = |now: &Aim, then: &Aim| {
            let mut rows = now.targets.clone();
            rows.retain(|row| !then.targets.contains(row));
            rows
        };
        let (came, left) = (new(after, before), new(before, after));
        let (act, link, rows) = if before.answered(after) {
            ("answer", " for", after.targets.clone())
        } else if !came.is_empty() {
            ("target", "", came)
        } else if !left.is_empty() {
            ("remove target", "", left)
        } else {
            let ruling =
                |aim: &Aim, row| (aim.saves.get(&row).copied(), aim.shares.get(&row).copied());
            let mut rows = after.targets.clone();
            rows.retain(|row| ruling(before, *row) != ruling(after, *row));
            ("ruling", " on", rows)
        };
        let who = match rows[..] {
            [row] => self.rows()[row].shown_name(),
            _ => format!("{} targets", rows.len()),
        };
        StepWords {
            whole: format!("{act}{link} {who}"),
            short: [act.into(), format!(" on {who}")],
        }
    }

    /// The newest choice that still stands: the targets and the rulings are as it left them. The
    /// damage of the action and the roll of its attack end the choices before them. Only the answer
    /// with no dice comes after that roll.
    pub(super) fn last_choice(&self) -> Option<&Chosen> {
        let now = self.aim_now()?;
        self.dock.chosen.iter().rfind(|choice| match &choice.aims {
            None => now.open() && now.number.is_none(),
            Some([before, after]) => {
                let mut rows = before.targets.iter().chain([&before.selected]);
                after.same(&now) && rows.all(|row| self.state.has(*row))
            }
        })
    }

    /// Takes back the newest choice for the armed action. False: this is not its id.
    pub(super) fn take_choice_back(&mut self, id: ResultOrder) -> bool {
        let Some(choice) = self.last_choice().filter(|choice| choice.id == id) else {
            return false;
        };
        let aims = choice.aims.clone();
        self.dock.chosen.retain(|other| other.id < id);
        self.cancel_question();
        let Some([before, _]) = aims else {
            self.disarm();
            return true;
        };
        self.retarget(|run| {
            run.page.restore_targets(before.selected, before.also);
            run.page.keyboard_row = before.keyboard_row;
            let dock = &mut run.dock;
            (dock.saves, dock.shares, dock.badges) = (before.saves, before.shares, before.badges);
            if let Some(armed) = &mut dock.armed {
                armed.stage = before.stage;
            }
        });
        // Damage with a condition went when the targets changed. It is for these targets.
        if let Some(number) = before.number.filter(|_| self.own_number().is_none()) {
            self.hold(number);
            if let Some(armed) = &mut self.dock.armed {
                armed.kinds = before.kinds;
            }
        }
        self.ask_damage();
        self.dock.refused = None;
        true
    }

    pub fn disarm(&mut self) {
        self.end_cast(false);
    }

    pub fn roll_alone(
        &mut self,
        actor: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let mode = if inspired { Mode::Advantage } else { mode };
        let outcome = self.roll(actor, None, link, mode, (0, 0), inspired)?;
        if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            let key = self.rows()[actor].key.clone();
            self.dying = None;
            if matches!(
                link,
                RollLink::D20 {
                    what: D20::DeathSave,
                    ..
                }
            ) {
                self.keep_death_save(actor, first);
            }
            self.roll_badge(actor, first);
            self.standalone = Some((Some(key), first.clone()));
            self.natural = Natural::of(Some(first)).map(|natural| (natural, false));
        }
        self.keep_for_reroll(actor, outcome, None);
        Ok(())
    }

    fn attacked(&self, row: usize) -> (String, Option<i64>) {
        let p = &self.rows()[row];
        (p.shown_name(), p.armor_class)
    }

    fn roll(
        &mut self,
        actor: usize,
        on: Option<usize>,
        link: &RollLink,
        mode: Mode,
        changes: (i64, i64),
        inspired: bool,
    ) -> Result<Outcome, String> {
        let who = self.rows()[actor].shown_name();
        let on = on.map(|row| self.attacked(row));
        let outcome = self.record(
            |random| rolls::make(&who, link, mode, changes, random),
            |outcome: &Outcome| spent_lines(&who, inspired, outcome.lines(on.as_ref())),
        )?;
        if inspired {
            self.spend_inspiration(actor);
        }
        Ok(outcome)
    }

    pub fn roll_dice(&mut self, expression: &str) -> Result<(), String> {
        let link = RollLink::Dice {
            label: String::new(),
            dice: expression.to_owned(),
        };
        let rolled = self.record(
            |random| rolls::roll("DM", &link, Mode::Normal, 0, random),
            |rolled| vec![rolled.line()],
        )?;
        self.dice_rolls += 1;
        self.standalone = Some((None, rolled));
        Ok(())
    }

    fn has_inspiration(&self, row: usize) -> bool {
        if self.inspiration.is_none()
            || !self.player(row)
            || self.spent_inspiration.contains(&self.rows()[row].key)
        {
            return false;
        }
        let sync = self.syncs.get(&row);
        match sync.and_then(|sync| sync.values().get("inspiration")) {
            Some(group) => group["inspiration"] == true,
            None => self.sheet_inspiration.get(&row) == Some(&true),
        }
    }

    pub(super) fn note_sheet_inspiration(&mut self, row: usize, has: bool) {
        self.sheet_inspiration.insert(row, has);
        if !has
            && self
                .spent_inspiration
                .remove(&self.state.participants[row].key)
        {
            self.changed();
        }
    }

    /// A Party refresh can confirm a spend while another row or page is open.
    /// A running sync checks its own confirmed values instead.
    pub(crate) fn confirm_spends(&mut self, confirmed: impl Fn(&str) -> bool) {
        if self.spent_inspiration.is_empty() || self.ended() {
            return;
        }
        for row in 0..self.rows().len() {
            let p = &self.rows()[row];
            if self.spent_inspiration.contains(&p.key)
                && !self.syncs.get(&row).is_some_and(|sync| sync.enabled)
                && let Some((_, id)) = super::remote_identity(p)
                && confirmed(&id)
            {
                self.note_sheet_inspiration(row, false);
            }
        }
    }

    pub fn can_buy_advantage(&self, row: usize) -> bool {
        self.inspiration == Some(Inspiration::Advantage) && self.has_inspiration(row)
    }

    pub(super) fn spend_inspiration(&mut self, row: usize) {
        let key = self.rows()[row].key.clone();
        self.spent_inspiration.insert(key);
        self.changed();
        self.settle_spent_inspiration();
    }

    fn keep_for_reroll(&mut self, actor: usize, outcome: Outcome, targets: Option<Vec<usize>>) {
        let can = self.inspiration == Some(Inspiration::Reroll) && self.has_inspiration(actor);
        self.dock.reroll = can.then_some(Reroll {
            actor,
            outcome,
            targets,
        });
    }

    fn reroll_with_inspiration(&mut self, die: rolls::Die) -> Result<(), String> {
        let Some(kept) = self.dock.reroll.take() else {
            return Ok(());
        };
        if !self.has_inspiration(kept.actor) || !self.reroll_stands(&kept) {
            return Ok(());
        }
        let who = self.rows()[kept.actor].shown_name();
        let changes = self.changes(kept.actor);
        let on = kept
            .targets
            .as_ref()
            .filter(|_| self.save_caster().is_none());
        let on = on.map(|rows| self.attacked(rows[0]));
        let (outcome, ..) = self.record(
            |random| rolls::reroll(&who, &kept.outcome, die, changes, random),
            |(outcome, old, new): &(Outcome, i64, i64)| {
                let mut lines = vec![format!(
                    "{who} expends inspiration to reroll a die: {old} becomes {new}."
                )];
                let mut changed = outcome.clone();
                changed
                    .first
                    .take_if(|new| Some(&*new) == kept.outcome.first.as_ref());
                changed
                    .damage
                    .take_if(|new| Some(&*new) == kept.outcome.damage.as_ref());
                lines.extend(changed.lines(on.as_ref()));
                lines
            },
        )?;
        self.spend_inspiration(kept.actor);
        if let Some(targets) = kept.targets {
            if self.save_caster().is_some() {
                self.show_save_damage(&outcome);
            } else {
                // The DM's ruling is about the d20.
                let strike = self.strike().cloned().unwrap_or_default();
                let ruled = strike.hit.filter(|_| die.damage);
                self.show_attack(targets[0], &outcome, strike.asks);
                ruled.into_iter().for_each(|hit| self.make_it(hit));
            }
        } else if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            let old = kept.outcome.first.as_ref().or(kept.outcome.damage.as_ref());
            if let Some((Some(key), roll)) = &mut self.standalone
                && *key == self.state.participants[kept.actor].key
                && Some(&*roll) == old
            {
                *roll = first.clone();
                self.natural = Natural::of(Some(first)).map(|natural| (natural, false));
            }
            if let Some(save) = &mut self.dying
                && Some(&save.rolled) == old
            {
                save.rolled = first.clone();
            }
            self.roll_badge(kept.actor, first);
        }
        // The d20 stands.
        self.natural.take_if(|_| die.damage);
        Ok(())
    }

    /// The roll of an action stands while the action has the same targets.
    fn reroll_stands(&self, kept: &Reroll) -> bool {
        let same =
            |targets: &Vec<usize>| self.armed().is_some() && self.sorted_targets() == *targets;
        kept.targets.as_ref().is_none_or(same)
    }

    fn sorted_targets(&self) -> Vec<usize> {
        let mut rows = self.targets();
        rows.sort_unstable();
        rows
    }

    pub fn changes(&self, actor: usize) -> (i64, i64) {
        let changes = self.rows()[actor].changes.as_ref();
        changes.map_or((0, 0), |changes| {
            let bonus = |bonus: Option<i64>| bonus.unwrap_or(0);
            let own = &changes.overrides;
            (bonus(own.attack_bonus), bonus(own.damage_bonus))
        })
    }

    pub fn record<T>(
        &mut self,
        roll: impl FnOnce(&mut Random) -> Result<T, String>,
        lines: impl Fn(&T) -> Vec<String>,
    ) -> Result<T, String> {
        if self.ended() {
            return Err(super::command::ENDED.into());
        }
        let mut random = self.state.random.clone();
        let made = roll(&mut random)?;
        self.state.log.extend(lines(&made));
        // No Undo takes the roll out of the Log, so this file stays.
        self.prepared = None;
        self.state.random = random;
        self.natural = None;
        let id = super::ResultOrder::step(HasUndo::No("a roll stays in the log"));
        self.last_act = super::RunAct::Done(id.number());
        self.changed();
        self.error = None;
        Ok(made)
    }

    pub fn panel_row(&self) -> usize {
        let actor = self.dock.armed.as_ref().map(|armed| armed.actor);
        let actor = self.existing(actor);
        actor.unwrap_or(self.page.selected)
    }

    /// The creature of the card and its actions, when the panel's title does not name it: the
    /// title names its target, or counts them.
    pub fn card_apart(&self) -> Option<usize> {
        let row = self.panel_row();
        (row != self.page.selected || self.several().is_some()).then_some(row)
    }

    pub fn player(&self, row: usize) -> bool {
        let p = &self.rows()[row];
        p.of_party()
    }

    pub fn target(&mut self, row: usize, mode: Option<Mode>) -> bool {
        self.choose_targets(|run| run.click_target(row, mode))
    }

    fn click_target(&mut self, row: usize, mode: Option<Mode>) -> bool {
        let Some(armed) = self.armed().filter(|armed| armed.aims()).cloned() else {
            return false;
        };
        if !armed.can_target(row) {
            return true;
        }
        self.cancel_question();
        let mode = mode.unwrap_or(armed.mode);
        if let RollLink::SaveDc { ability, .. } = &armed.link {
            self.toggle_save_target(row, ability, mode);
        } else if self.player(armed.actor) {
            self.aim(row);
            self.set_stage(Stage::Rolled(Strike {
                row,
                mode: Some(mode),
                ..Strike::default()
            }));
        } else {
            let rolled = self.attack(armed.actor, row, &armed.link, mode, false);
            self.settle(rolled);
        }
        true
    }

    pub fn row_choice(&mut self, row: usize, choice: RowChoice) {
        // A correction can resume another action with its own history of choices.
        if matches!(choice, RowChoice::Correct(_)) {
            return self.rule(row, choice);
        }
        self.choose_targets(|run| run.rule(row, choice));
    }

    fn rule(&mut self, row: usize, choice: RowChoice) {
        let saves = self.save_caster().is_some();
        let result = match choice {
            RowChoice::Cancel => return self.cancel_question(),
            RowChoice::Reroll(die) => self.reroll_with_inspiration(die),
            RowChoice::Defended(damage) => {
                if saves {
                    self.set_share(row, Share::Defended(damage));
                } else {
                    self.deal(damage.to_string(), By::Roll);
                }
                self.page.focus = Some(FocusTarget::Amount);
                return;
            }
            RowChoice::ConcRoll => {
                self.roll_conc_save(row);
                return self.follow_with_keyboard();
            }
            RowChoice::ConcSave(made) => {
                self.run_command(Command::ConcSave(row, made));
                return self.follow_with_keyboard();
            }
            RowChoice::Counter(press, shown) => {
                self.on_condition(row, &shown, |row, at| Command::Counter(row, at, press));
                return self.follow_with_keyboard();
            }
            RowChoice::Unapplied(apply) => return self.request_unapplied(Some(row), apply),
            RowChoice::Correct(number) => return self.correct_amount(row, number),
            RowChoice::Rule(number, share) => return self.settle_numbers(vec![number], share),
            RowChoice::Damage(index) => match self.dock.asking.take() {
                Some(asking) if asking.row == row => self.answer(asking, index),
                _ => Ok(()),
            },
            RowChoice::Hit(hit) => {
                let armed = self.uncast_attack(row);
                if armed.is_some_and(|armed| armed.rolls_on(row)) {
                    self.rule_attack(row, hit);
                }
                Ok(())
            }
            RowChoice::Save(made) if saves => {
                self.add_save_target(row);
                self.set_save(row, Save::Manual(made));
                Ok(())
            }
            RowChoice::Share(share) if saves && self.is_target(row) => {
                let share = match share {
                    Share::Zero if self.amount_typed() => Share::RuledZero,
                    share => share,
                };
                self.set_share(row, share);
                Ok(())
            }
            RowChoice::Share(_) | RowChoice::Save(_) => return,
            RowChoice::Roll(mode, inspired) => {
                let armed = self.armed().filter(|armed| armed.rolls_on(row));
                let Some(armed) = armed.cloned() else {
                    return;
                };
                self.cancel_question();
                if let RollLink::SaveDc { ability, .. } = &armed.link {
                    self.add_save_target(row);
                    self.roll_save(row, ability, mode);
                    Ok(())
                } else {
                    let bought = inspired && self.can_buy_advantage(armed.actor);
                    let mode = if inspired { Mode::Normal } else { mode };
                    self.attack(armed.actor, row, &armed.link, mode, bought)
                }
            }
        };
        self.settle(result);
    }

    fn armed_choices(&self, armed: &Armed, row: usize) -> Vec<(String, RowChoice)> {
        let mut items: Vec<(String, RowChoice)> = Vec::new();
        match &armed.link {
            RollLink::SaveDc {
                ability, damage, ..
            } => {
                if self.save_modifier(row, ability).is_some() {
                    let modes = rolls::mode_choices("Roll its save", false).into_iter();
                    items.extend(
                        modes.map(|(words, mode, _)| (words, RowChoice::Roll(mode, false))),
                    );
                }
                items.push(("Save made".into(), RowChoice::Save(true)));
                items.push(("Save failed".into(), RowChoice::Save(false)));
                if self.is_target(row) && (!damage.is_empty() || self.has_save_amount()) {
                    items.push(("No damage".into(), RowChoice::Share(Share::Zero)));
                    items.push(("Full damage".into(), RowChoice::Share(Share::Full)));
                }
            }
            RollLink::D20 { .. } => {
                let player = self.player(armed.actor);
                let again = self.strike().is_some_and(|strike| strike.total.is_some());
                let verb = match player {
                    _ if again => "Roll again",
                    true => "Roll for them",
                    false => "Roll",
                };
                let modes = rolls::mode_choices(verb, self.can_buy_advantage(armed.actor));
                let modes = modes.into_iter();
                items.extend(
                    modes.map(|(words, mode, inspired)| (words, RowChoice::Roll(mode, inspired))),
                );
                if self.uncast_attack(row).is_some() {
                    items.push(("Record hit".into(), RowChoice::Hit(true)));
                    items.push(("Record miss".into(), RowChoice::Hit(false)));
                }
            }
            _ => {}
        }
        items
    }

    pub fn row_menu(&self, row: usize) -> RowMenu {
        if let Some(asking) = self.asking().filter(|asking| asking.row == row) {
            let choices = asking.choices.iter().enumerate();
            let choices = choices.map(|(at, (words, _))| (words.clone(), RowChoice::Damage(at)));
            let cancel = ("Cancel".to_owned(), RowChoice::Cancel);
            return vec![(
                "Which applies?".to_owned(),
                choices.chain([cancel]).collect(),
            )];
        }
        let mut sections = Vec::new();
        let p = &self.rows()[row];
        let name = p.shown_name();
        if let Some(armed) = self.armed().filter(|armed| armed.rolls_on(row)) {
            let heading = match &armed.link {
                RollLink::SaveDc { label, ability, .. } => {
                    format!("{name}’s {ability} save against {label}")
                }
                link => format!("{} against {name}", rolls::link_label(link)),
            };
            sections.push((heading, self.armed_choices(armed, row)));
        }
        if let Some(kept) = self.dock.reroll.as_ref().filter(|kept| {
            let targets = kept.targets.as_ref();
            targets.map_or(kept.actor == row, |targets| targets.contains(&row))
                && self.reroll_stands(kept)
                && self.has_inspiration(kept.actor)
        }) {
            let dice = kept.outcome.dice().into_iter();
            let dice = dice.map(|(words, die)| (words, RowChoice::Reroll(die)));
            sections.push(("Inspiration: reroll one die".into(), dice.collect()));
        }
        let saves = self.save_caster().is_some();
        if self.is_target(row)
            && (saves || self.page.also.is_empty())
            && let Some(Defended {
                words,
                damage,
                otherwise,
            }) = self.defence(row)
        {
            let to = if saves {
                "for this target"
            } else {
                "in Amount"
            };
            let mut choices = vec![(format!("Use {damage} {to}"), RowChoice::Defended(damage))];
            if let Some(otherwise) = otherwise {
                choices[0].0.push_str(": it holds");
                let words = format!("Use {otherwise} {to}: it does not");
                choices.push((words, RowChoice::Defended(otherwise)));
            }
            sections.push((words, choices));
        }
        if let Some(dc) = self.conc_save_dc(row) {
            let more = match self.state.conc_saves_after(row) {
                0 => String::new(),
                n => format!(", {n} more due after it"),
            };
            let mut choices = Vec::new();
            if let Some(bonus) = self.conc_save_bonus(row) {
                let words = format!("Roll the save ({})", crate::design::signed(bonus));
                choices.push((words, RowChoice::ConcRoll));
            }
            choices.push(("Save made".into(), RowChoice::ConcSave(true)));
            let failed = "Save failed: concentration ends".into();
            choices.push((failed, RowChoice::ConcSave(false)));
            sections.push((format!("Concentration save, DC {dc}{more}"), choices));
        }
        sections.extend(self.unapplied_choices(row));
        sections.push((format!("{name} · Counters"), counters(p)));
        sections.retain(|(_, items)| !items.is_empty());
        sections
    }

    fn condition_holds(&self, when: &When, mode: Mode, actor: usize, row: usize) -> Option<bool> {
        use crate::design::HpState;
        if let Some(holds) = rolls::condition_by_mode(when, mode) {
            return Some(holds);
        }
        let words = when.text.to_lowercase();
        if words.ends_with("is bloodied") {
            let target = words.contains("the target");
            let p = &self.rows()[if target { row } else { actor }];
            return match crate::design::hp_state(p.hp(), p.max_hp) {
                HpState::Unknown => None,
                state => Some(matches!(state, HpState::Bloodied | HpState::Zero)),
            };
        }
        let limit = words
            .strip_prefix("if the target has more than ")
            .and_then(|rest| rest.strip_suffix(" hit points"))?;
        let limit = limit.parse::<i64>().ok()?;
        self.rows()[row].hp().map(|hp| hp > limit)
    }

    fn damage_for(
        &self,
        link: &RollLink,
        mode: Mode,
        actor: usize,
        rows: &[usize],
    ) -> Result<Vec<DamagePart>, Answers> {
        let parts = damage_of(link);
        let holds = |when: &When| {
            let mut answers = rows
                .iter()
                .map(|row| self.condition_holds(when, mode, actor, *row));
            let first = answers.next()??;
            answers.all(|answer| answer == Some(first)).then_some(first)
        };
        let conditions = dice_text::conditions(parts).into_iter();
        let unknown: Vec<&When> = conditions.filter(|when| holds(when).is_none()).collect();
        let settle = |yes: Option<&When>| {
            dice_text::resolve(parts, |when| holds(when).unwrap_or(Some(when) == yes))
        };
        if unknown.is_empty() {
            return Ok(settle(None));
        }
        // Enter takes the first answer, so it is the one that adds nothing.
        let answers = [None].into_iter().chain(unknown.into_iter().map(Some));
        Err(answers
            .map(|when| {
                let parts = settle(when);
                let dice = match parts.as_slice() {
                    [] => "no dice".to_owned(),
                    parts => rolls::parts_text(parts),
                };
                let words = when.map_or("None applies", |when| when.text.trim());
                (format!("{words} · {dice}"), parts)
            })
            .collect())
    }

    fn answer(&mut self, asking: Asking, index: usize) -> Result<(), String> {
        let (Some(armed), Some((_, parts))) = (self.armed().cloned(), asking.choices.get(index))
        else {
            return Ok(());
        };
        if armed.saves() {
            return self.roll_save_damage(&armed, parts);
        }
        // The attack hit, so only its damage rolls now.
        let mode = match self.strike().and_then(|strike| strike.natural) {
            Some(20) => Mode::Critical,
            _ => Mode::Normal,
        };
        let label = rolls::link_label(&armed.link).to_owned();
        let (parts, answered) = (parts.clone(), parts.clone());
        let damage = RollLink::Damage { label, parts };
        let changes = self.changes(armed.actor);
        let mut outcome = self.roll(armed.actor, None, &damage, mode, changes, false)?;
        self.deal_strike(&outcome);
        self.end_question_of_strike();
        if let Some(kept) = &mut self.dock.reroll {
            outcome.first = kept.outcome.first.take();
            outcome.link = with_damage(&armed.link, answered);
            kept.outcome = outcome;
        }
        self.page.focus = Some(FocusTarget::Amount);
        Ok(())
    }

    /// The armed attack goes to `row`. A new roll on the same row takes the place of its number.
    pub(super) fn aim(&mut self, row: usize) {
        if self.strike().is_some_and(|strike| strike.row == row) {
            self.end_own_number();
        } else {
            self.begin_again();
        }
        self.leave_amount();
        self.dock.shares.clear();
        self.dock.refused = None;
        self.page.attack_target(row);
    }

    pub fn attack(
        &mut self,
        actor: usize,
        row: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let mode = if inspired { Mode::Advantage } else { mode };
        // A miss needs no answer, so the damage waits for a hit.
        let (parts, asks) = match self.damage_for(link, mode, actor, &[row]) {
            Ok(parts) => (parts, Vec::new()),
            Err(asks) => (Vec::new(), asks),
        };
        let (link, changes) = (with_damage(link, parts), self.changes(actor));
        let outcome = self.roll(actor, Some(row), &link, mode, changes, inspired)?;
        if let Some(armed) = self.dock.armed.as_mut().filter(|_| inspired) {
            armed.inspired = false;
        }
        self.cast_armed_spell();
        self.show_attack(row, &outcome, asks);
        self.keep_for_reroll(actor, outcome, Some(vec![row]));
        Ok(())
    }

    fn toggle_save_target(&mut self, row: usize, ability: &str, mode: Mode) {
        if !self.is_target(row) {
            self.add_save_target(row);
            self.roll_save(row, ability, mode);
        } else {
            self.remove_save_target(row);
        }
    }

    fn remove_save_target(&mut self, row: usize) {
        self.retarget(|run| {
            if !run.page.remove_target(row) {
                run.clear_targets();
                if let Some(caster) = run.save_caster() {
                    run.page.select_row(caster);
                }
            }
            run.dock.saves.remove(&row);
        });
        self.dock.refused = None;
        self.dock.shares.remove(&row);
        self.dock.badges.remove(&row);
        self.save_targets_changed();
    }

    fn add_save_target(&mut self, row: usize) {
        if self.is_target(row) {
            return;
        }
        self.retarget(|run| {
            if run.is_target(run.page.selected) {
                run.page.add_target(row);
            } else {
                run.page.select_row(row);
                run.page.focus = Some(FocusTarget::Amount);
            }
            run.dock.saves.insert(row, Save::Pending);
        });
        self.dock.refused = None;
        self.save_targets_changed();
    }

    fn save_targets_changed(&mut self) {
        self.dock.forget_save_reroll();
        let conditional =
            |armed: &&Armed| !dice_text::conditions(damage_of(&armed.link)).is_empty();
        let save = self.rolled().filter(|armed| armed.saves());
        if save.filter(conditional).is_some() {
            self.end_own_number();
            self.dock.forget_defended();
            for row in self.targets() {
                self.dock.badges.remove(&row);
            }
        }
    }

    pub(super) fn save_modifier(&self, row: usize, ability: &str) -> Option<i64> {
        if self.player(row) {
            return None;
        }
        save_bonus(&self.rows()[row].definition, ability)
    }

    fn save_roll(
        &mut self,
        row: usize,
        bonus: i64,
        ability: &str,
        mode: Mode,
        against: Option<String>,
    ) -> Result<i64, String> {
        let save = RollLink::d20(D20::Save, bonus, ability);
        let name = self.rows()[row].shown_name();
        let rolled = self.record(
            |random| rolls::roll(&name, &save, mode, 0, random),
            |rolled: &Rolled| match &against {
                Some(against) => vec![format!("{} Against {against}.", rolled.line())],
                None => vec![rolled.line()],
            },
        );
        Ok(rolled?.total)
    }

    fn roll_save(&mut self, row: usize, ability: &str, mode: Mode) {
        if let Some(bonus) = self.save_modifier(row, ability) {
            let against = self.armed().and_then(|armed| {
                let RollLink::SaveDc { dc, .. } = armed.link else {
                    return None;
                };
                Some(format!("{}, DC {dc}", self.source_of(armed)))
            });
            match self.save_roll(row, bonus, ability, mode, against) {
                Ok(total) => self.set_save(row, Save::Roll(total)),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn set_save(&mut self, row: usize, save: Save) {
        self.dock.saves.insert(row, save);
        match self.dock.share_of(row) {
            Some(share) => self.set_share(row, share),
            None => {
                self.dock.shares.remove(&row);
                self.save_settled();
            }
        }
    }

    pub(super) fn set_share(&mut self, row: usize, share: Share) {
        self.dock.shares.insert(row, share);
        if self.save_caster().is_some() {
            self.dock.saves.entry(row).or_default();
            self.save_settled();
        }
    }

    fn save_settled(&mut self) {
        self.cast_armed_spell();
        self.dock.refused = None;
        if self.has_save_amount() {
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    pub(super) fn has_save(&self, row: usize) -> bool {
        self.dock.saves.contains_key(&row)
    }

    pub fn save_open(&self, row: usize) -> bool {
        self.save_question(row) == Some(SAVE_NEEDED)
    }

    /// The save of this target has its result, from a roll or from the DM.
    pub fn save_ruled(&self, row: usize) -> bool {
        self.save_caster().is_some() && self.is_target(row) && !self.save_open(row)
    }

    /// The DM said how the save went, or how much the row takes. Splat cannot roll that again.
    pub fn ruled_by_dm(&self, row: usize) -> bool {
        let rolled = matches!(self.dock.saves.get(&row), Some(Save::Roll(_)));
        let share = self.dock.shares.get(&row).copied();
        self.save_ruled(row) && !(rolled && share == self.dock.share_of(row))
    }

    /// The row asks for its ruling again, and stays a target.
    pub fn ask_again(&mut self, row: usize) {
        if self.save_ruled(row) {
            self.choose_targets(|run| {
                run.dock.saves.insert(row, Save::Pending);
                run.dock.shares.remove(&row);
                run.dock.badges.remove(&row);
            });
            self.dock.refused = None;
            self.set_key_row(row);
            self.follow_with_keyboard();
        }
    }

    /// The targets with an open save, from the keyboard's row on.
    pub fn open_saves(&self) -> Vec<usize> {
        let (mut rows, key) = (self.state.listed(), self.key_row());
        let at = rows.iter().position(|row| *row == key).unwrap_or(0);
        rows.rotate_left(at);
        rows.retain(|row| self.save_open(*row));
        rows
    }

    /// The open save that F and H record.
    pub fn next_save(&self) -> Option<usize> {
        self.open_saves().first().copied()
    }

    /// The keys of the next open save, and none while a letter goes to the note.
    pub(super) fn save_keys(&self) -> Option<String> {
        let super::view::FightAction::Save(row, _) = self.ruling_key(false)? else {
            return None;
        };
        let name = self.rows()[row].shown_name();
        Some(format!("{name}: F failed, H saved."))
    }

    /// The keyboard goes on to the next open save.
    pub(super) fn record_save_by_key(&mut self, row: usize, made: bool) {
        self.set_key_row(row);
        self.row_choice(row, RowChoice::Save(made));
        if let Some(next) = self.next_save() {
            self.set_key_row(next);
            self.page.scroll = true;
        }
    }

    pub fn fail_open_saves(&mut self) {
        self.choose_targets(|run| {
            for row in run.open_saves() {
                run.rule(row, RowChoice::Save(false));
            }
        });
    }

    fn save_question(&self, row: usize) -> Option<&'static str> {
        if self.save_caster().is_none() || !self.is_target(row) {
            return None;
        }
        match self.dock.saves.get(&row) {
            _ if self.dock.shares.contains_key(&row) => None,
            None | Some(Save::Pending) => Some(SAVE_NEEDED),
            Some(_) => self.has_save_amount().then_some("Saved · choose damage"),
        }
    }

    pub(super) fn pending_save(&self) -> Option<String> {
        let open = self.open_saves();
        if !open.is_empty() {
            let names = open.iter().map(|row| self.rows()[*row].shown_name());
            let names: Vec<_> = names.collect();
            let names = splat_campaign::name_list(&names);
            return Some(format!("{SAVE_NEEDED}: {names}."));
        }
        let mut targets = self.targets().into_iter();
        targets.find_map(|row| {
            let question = self.save_question(row)?;
            Some(ask_ruling(&self.rows()[row].shown_name(), question))
        })
    }

    pub(super) fn open_save(&self, row: usize, unfinished: bool) -> Option<OpenSave> {
        let RollLink::SaveDc { success, .. } = &self.armed()?.link else {
            return None;
        };
        // A row cannot keep a computed share until the amount is readable.
        if !unfinished {
            self.save_question(row)?;
        }
        Some(OpenSave {
            half: !matches!(success, OnSave::NoDamage),
        })
    }

    pub fn conc_save_bonus(&self, row: usize) -> Option<i64> {
        self.save_modifier(self.existing(Some(row))?, "Constitution")
    }

    pub fn roll_conc_save(&mut self, row: usize) {
        let (Some(dc), Some(bonus)) = (self.conc_save_dc(row), self.conc_save_bonus(row)) else {
            self.error = Some("No concentration save is due for this participant.".into());
            return;
        };
        match self.save_roll(row, bonus, "Constitution", Mode::Normal, None) {
            Ok(total) => self.run_command(Command::ConcSave(row, total >= i64::from(dc))),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn target_mode(&self) -> Option<Mode> {
        let armed = self.armed()?;
        let clicked = self.strike().and_then(|strike| strike.mode);
        Some(clicked.unwrap_or(armed.mode))
    }

    pub fn armed_view(&self) -> Option<ArmedView> {
        let armed = self.armed()?;
        let mut actions = Vec::new();
        let verdict = self.strike().map(|strike| strike.words().join(" · "));
        let verdict = verdict.unwrap_or_default();
        let mut status = match &armed.link {
            RollLink::SaveDc { damage, .. } => {
                let targets = self.targets();
                if !targets.is_empty() && !damage.is_empty() {
                    let roll = if self.own_number().is_some_and(|number| !number.typed()) {
                        "Reroll damage"
                    } else {
                        "Roll damage"
                    };
                    actions.push((roll, ArmedAction::RollDamage));
                }
                if targets.is_empty() {
                    "Click each target.".to_owned()
                } else if let Some(hint) = self.save_amount_hint(targets.len()) {
                    hint
                } else {
                    let count = crate::design::count(targets.len(), "target", "targets");
                    let hint = if self.has_save_amount() {
                        "Enter applies the damage shown for each target.".to_owned()
                    } else if let Some(keys) = self.save_keys() {
                        format!("Click more. {keys}")
                    } else if damage.is_empty() {
                        "Click more or stop.".to_owned()
                    } else {
                        "Click more or roll damage.".to_owned()
                    };
                    format!("{count}. {hint}")
                }
            }
            _ if !verdict.is_empty() => verdict,
            _ if self.player(armed.actor) => {
                if self.page.selected != armed.actor {
                    actions.push(("Roll for them", ArmedAction::RollForThem));
                }
                let status = match self.strike() {
                    Some(_) => "Type the player’s damage.",
                    None => "Click a target, then type the player’s damage.",
                };
                status.to_owned()
            }
            _ => {
                let modes = "Shift: advantage. Ctrl: disadvantage.";
                format!("Click a target to roll against it. {modes}")
            }
        };
        match self.target_mode() {
            Some(Mode::Advantage) => status.insert_str(0, "With advantage. "),
            Some(Mode::Disadvantage) => status.insert_str(0, "With disadvantage. "),
            _ => {}
        }
        let stop = match armed.saves() {
            true => "Stop action",
            false => "Stop attack",
        };
        actions.push((stop, ArmedAction::Stop));
        Some(ArmedView {
            link: armed.link.clone(),
            occurrence: armed.occurrence(),
            status,
            actions,
        })
    }

    pub fn save_caster(&self) -> Option<usize> {
        let armed = self.armed().filter(|armed| armed.saves())?;
        Some(armed.actor)
    }

    pub(super) fn has_save_amount(&self) -> bool {
        self.save_caster().is_some() && self.held().is_some()
    }

    pub fn armed_action(&mut self, action: ArmedAction) {
        let Some(armed) = self.armed().cloned() else {
            return;
        };
        let result = match action {
            ArmedAction::Stop => return self.disarm(),
            ArmedAction::RollForThem => {
                let inspired = armed.inspired && self.can_buy_advantage(armed.actor);
                let mode = self.target_mode().unwrap_or(armed.mode);
                self.attack(armed.actor, self.page.selected, &armed.link, mode, inspired)
            }
            ArmedAction::RollDamage if armed.saves() => self.save_damage(&armed),
            ArmedAction::RollDamage => return self.ask_damage(),
        };
        self.settle(result);
    }

    fn save_damage(&mut self, armed: &Armed) -> Result<(), String> {
        let targets = self.targets();
        let &[first, ..] = targets.as_slice() else {
            return Err("Choose a target first.".into());
        };
        match self.damage_for(&armed.link, Mode::Normal, armed.actor, &targets) {
            Ok(parts) => self.roll_save_damage(armed, &parts),
            Err(question) => {
                self.ask(first, question);
                Ok(())
            }
        }
    }

    fn roll_save_damage(&mut self, armed: &Armed, parts: &[DamagePart]) -> Result<(), String> {
        if parts.is_empty() {
            if self.rolled().is_some() {
                self.end_own_number();
            }
            self.leave_amount();
            self.dock.reroll = None;
            for row in self.targets() {
                self.badge(row, "No damage · see the text");
            }
            return Ok(());
        }
        let link = RollLink::Damage {
            label: rolls::link_label(&armed.link).to_owned(),
            parts: parts.to_vec(),
        };
        let changes = self.changes(armed.actor);
        let outcome = self.roll(armed.actor, None, &link, Mode::Normal, changes, false)?;
        self.cast_armed_spell();
        self.show_save_damage(&outcome);
        self.keep_for_reroll(armed.actor, outcome, Some(self.sorted_targets()));
        Ok(())
    }

    fn show_save_damage(&mut self, outcome: &Outcome) {
        let Some(rolled) = &outcome.damage else {
            return;
        };
        self.dock.forget_defended();
        for row in self.targets() {
            self.dock.badges.remove(&row);
        }
        self.deal(rolled.total.max(0).to_string(), By::Roll);
        self.keep_kinds(outcome);
        self.page.focus = Some(FocusTarget::Amount);
    }

    /// The ruling and the exact damage, also for a row too narrow for the explanation.
    pub fn save_preview(&self, row: usize) -> Option<(Option<&'static str>, i64)> {
        let RollLink::SaveDc { dc, .. } = self.armed()?.link else {
            return None;
        };
        if !self.is_target(row) || self.save_question(row).is_some() {
            return None;
        }
        let amount = Amount::read(self.amount()).ok()?.damage()?;
        let save = self.dock.saves.get(&row);
        let made = save.and_then(|save| save.made(dc));
        let ruling = made.map(|made| SAVES[usize::from(made)].0);
        Some((ruling, self.damage_share(row, amount)))
    }

    fn save_result(&self, row: usize) -> Option<String> {
        let (ruling, share) = self.save_preview(row)?;
        let made = ruling.map(|word| format!("{word} · ")).unwrap_or_default();
        let why = match self.share(row) {
            Share::Defended(_) => " (defence)",
            Share::Half => " (half)",
            _ => "",
        };
        Some(format!("{made}{share} damage{why}"))
    }

    pub(super) fn cast_now(&self) -> Cast {
        Cast {
            dock: Dock {
                asking: None,
                reroll: None,
                refused: None,
                ..self.dock.clone()
            },
            selected: self.page.selected,
            also: self.page.also.clone(),
            returned: Vec::new(),
        }
    }

    /// Another spell of the caster ends the armed one.
    pub(super) fn replaced_cast(&self, command: &Command) -> Option<Cast> {
        let armed = self.armed()?;
        let replaced = matches!(command, Command::Concentrate(caster, spell)
            if *caster == armed.actor
                && armed.concentrates
                && rolls::link_label(&armed.link) != spell);
        replaced.then(|| {
            let mut cast = self.cast_now();
            cast.dock.held = None;
            cast
        })
    }

    /// The armed action has dealt its damage, or it ends before. Another number in Amount waits
    /// on the targets.
    pub(super) fn end_cast(&mut self, dealt: bool) {
        let Some(armed) = self.armed() else {
            return;
        };
        let (actor, done) = (armed.actor, dealt && !armed.saves());
        self.leave_amount();
        self.clear_targets();
        self.dock.asking = None;
        self.dock.chosen.clear();
        if done {
            let row = self
                .strike()
                .map_or(self.page.selected, |strike| strike.row);
            return self.set_stage(Stage::Done(row));
        }
        self.dock.saves.clear();
        self.dock.armed = None;
        if actor < self.rows().len() {
            self.page.select_row(actor);
        }
    }

    pub(super) fn resume_cast(&mut self, cast: Cast) {
        if cast.dock.armed.is_none() || !cast.rows().all(|row| self.state.has(row)) {
            return;
        }
        self.leave_amount();
        self.page.keyboard_row = None;
        self.dock = cast.dock;
        self.page.restore_targets(cast.selected, cast.also);
    }

    pub fn row_badge(&self, row: usize) -> Option<String> {
        let words = match self.row_chance(row) {
            Some(chance) => format!("{chance} to hit"),
            None => self.badge_words(row)?,
        };
        Some(match self.defence(row) {
            Some(defended) => {
                let damage = match defended.otherwise {
                    Some(otherwise) => format!("{} or {otherwise}", defended.damage),
                    None => defended.damage.to_string(),
                };
                format!("{words} · {}: {damage}", defended.words)
            }
            None => words,
        })
    }

    fn badge_words(&self, row: usize) -> Option<String> {
        let badge = self.dock.badges.get(&row);
        if let Some(words) = self.save_question(row).filter(|_| badge.is_none()) {
            return Some(words.into());
        }
        if self.has_save_amount() && self.is_target(row) {
            return self.save_result(row);
        }
        let strike = self.strike().filter(|strike| strike.row == row);
        let pending = strike.and_then(|_| self.pending_words());
        pending.or_else(|| badge.cloned())
    }

    pub fn row_chance(&self, row: usize) -> Option<String> {
        let armed = self.armed().filter(|_| self.aims(row))?;
        let RollLink::D20 {
            what: D20::Attack,
            bonus,
            ..
        } = armed.link
        else {
            return None;
        };
        let p = &self.rows()[row];
        if !p.present || self.player(armed.actor) {
            return None;
        }
        let bonus = bonus + self.changes(armed.actor).0;
        Some(match hit_chance(bonus, p.armor_class?, armed.mode) {
            0 => "<1%".into(),
            100 => ">99%".into(),
            percent => format!("{percent}%"),
        })
    }

    fn defence(&self, row: usize) -> Option<Defended> {
        let p = self.rows().get(row)?;
        let armed = self.rolled().filter(|_| self.is_target(row))?;
        if !armed.saves() {
            let strike = self.strike().filter(|strike| strike.row == row);
            return strike.and_then(|_| defended(&p.definition, &armed.kinds));
        }
        let share = self.dock.shares.get(&row);
        if !matches!(share, Some(Share::Full | Share::Half)) {
            return None;
        }
        let mut kinds = armed.kinds.clone();
        if self.takes_half(row) {
            kinds.iter_mut().for_each(|(amount, _)| *amount /= 2);
        }
        defended(&p.definition, &kinds)
    }

    pub fn save_outcome(&self, row: usize) -> Option<String> {
        let RollLink::SaveDc { dc, .. } = self.armed()?.link else {
            return None;
        };
        Some(match self.dock.saves.get(&row)? {
            // The DM can choose the damage before the save has a result.
            Save::Pending => match self.dock.shares.get(&row).map(|_| self.share(row))? {
                Share::Zero | Share::RuledZero => "No damage".into(),
                Share::Full => "Full damage".into(),
                Share::Half => "Half damage".into(),
                Share::Defended(_) => return None,
            },
            Save::Manual(true) => "Save made".into(),
            Save::Manual(false) => "Save failed".into(),
            Save::Roll(total) if *total >= dc => format!("Saved ({total})"),
            Save::Roll(total) => format!("Failed ({total})"),
        })
    }

    fn actor_sheet(&self, row: usize) -> Option<&splat::character::EntitySnapshot> {
        self.sheet
            .as_deref()
            .filter(|_| self.sheet_for == Some(row))
    }

    pub fn chips(&self, row: usize) -> Vec<Chip> {
        if let Some(record) = self.actor_sheet(row) {
            return crate::party::sheet_chips(record);
        }
        let links = self.content.as_deref();
        let links = links.map(|index| index as &dyn crate::library::view::Links);
        crate::library::spells::ordered_actions(&self.rows()[row].definition, links)
    }

    pub fn cast_next(&mut self, row: usize) -> bool {
        let (Some(index), Some(p)) = (self.content.as_deref(), self.rows().get(row)) else {
            return false;
        };
        let spells = crate::library::spells::run_casts(&p.definition, index);
        let now = p.conc_spell();
        let at = now.and_then(|now| spells.iter().position(|spell| spell == now));
        let next = at.map_or(0, |at| at + 1) % spells.len().max(1);
        let Some(spell) = spells.get(next) else {
            return false;
        };
        let spell = spell.clone();
        self.concentrate_on(row, &spell);
        true
    }

    pub fn arm_by_number(&mut self, number: usize) {
        let row = self.panel_row();
        if let Some(chip) = self.chips(row).into_iter().nth(number.saturating_sub(1)) {
            self.arm(row, chip.link, chip.occurrence, Mode::Normal, false);
        }
    }

    /// The action that the DM left for another row. The next turn, Undo or Redo ends it.
    pub fn waiting_action(&self) -> Option<String> {
        let armed = self.waiting.as_ref()?.dock.armed.as_ref()?;
        let idle = self.armed().is_none() && self.amount().is_empty();
        idle.then(|| format!("Resume {}", rolls::link_label(&armed.link)))
    }

    pub fn resume_action(&mut self) {
        if let Some(mut cast) = self.waiting.take() {
            let number = cast.dock.held.take();
            let returned = self.as_undo_left_it(&cast);
            self.resume_cast(cast);
            number.into_iter().for_each(|id| self.take_back(id));
            self.returned = self.field_now().filter(|_| returned);
            self.page.show(Panel::Reference);
            self.page.scroll = true;
        }
    }

    /// The number of an action that waits is still as Undo gave it back.
    pub(super) fn as_undo_left_it(&self, cast: &Cast) -> bool {
        let own = self.numbers.iter().filter(|number| cast.is_of(number.id));
        !cast.returned.is_empty() && own.eq(&cast.returned)
    }

    /// The DM goes on without the action that waits. A number that Undo gave it back goes with it.
    pub(super) fn end_waiting(&mut self) {
        if let Some(cast) = self.waiting.take()
            && self.as_undo_left_it(&cast)
        {
            self.numbers.retain(|number| !cast.is_of(number.id));
        }
    }

    pub(super) fn put_action_aside(&mut self) {
        let own = self.own_number().map(|number| number.id);
        let own = own.filter(|id| self.dock.held == Some(*id));
        // The action comes back with its number, so this does not end what Undo gave back.
        let returned = self.returned.take_if(|_| own.is_some());
        let returned = returned.is_some() && returned == self.field_now();
        if self.armed().is_some() {
            self.end_waiting();
            self.waiting = Some(self.cast_now());
        }
        self.leave_amount();
        if let Some(cast) = self.waiting.as_mut().filter(|_| returned) {
            let left = self.numbers.iter().filter(|number| Some(number.id) == own);
            cast.returned = left.cloned().collect();
        }
        self.dock = Dock::default();
        self.clear_targets();
    }

    /// Only the rows that left stop being targets, also of an action that was put aside.
    pub(super) fn drop_targets_that_left(&mut self, here: &BTreeSet<usize>) {
        // A share of the damage went with an arrival, so another roll would deal it twice. The
        // number in Amount goes on with the targets that are left.
        let split = |cast: &Cast| {
            let mut own = self.waits().filter(|number| cast.is_of(number.id));
            own.any(|number| self.left_with_its_row(number))
        };
        let stays = |cast: Cast| cast.without_those_that_left(here).filter(|it| !split(it));
        let waiting = self.waiting.clone().and_then(stays);
        let now = stays(self.cast_now());
        self.waiting = waiting;
        let Some(cast) = now else {
            return self.end_action();
        };
        self.retarget(|run| {
            run.dock = cast.dock;
            run.page.set_other_targets(cast.also);
            if cast.selected != run.page.selected {
                run.page.select_row(cast.selected);
            }
        });
    }

    pub(super) fn end_action(&mut self) {
        self.leave_amount();
        if let Some(armed) = self.armed() {
            let action = rolls::link_label(&armed.link);
            self.tell(format!("{action} ended."));
        }
        self.dock = Dock::default();
        self.clear_targets();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{guard_group, linked, started, stored, with_field};
    use super::super::{Joins, dock};
    use super::*;
    use crate::combat_sync::{CombatSync, SyncState};
    use crate::encounter_run::attack::Enter;
    use serde_json::json;
    use std::sync::Arc;

    /// Three guards; the first one's turn.
    const ACTOR: usize = 0;

    fn part(dice: &str, kind: &str) -> DamagePart {
        let (dice, kind) = (dice.into(), Some(kind.into()));
        DamagePart {
            dice,
            kind,
            when: None,
        }
    }

    fn save(label: &str, dice: &str, success: OnSave) -> RollLink {
        let damage = vec![part(dice, "Fire")];
        RollLink::SaveDc {
            label: label.into(),
            ability: "Dexterity".into(),
            dc: 14,
            success,
            damage,
        }
    }

    fn breath() -> RollLink {
        save("Fire Breath", "4d6", OnSave::Half)
    }

    fn spear() -> RollLink {
        let damage = vec![part("2d6+2", "Piercing")];
        RollLink::D20 {
            what: D20::Attack,
            bonus: 4,
            label: "Spear".into(),
            damage,
        }
    }

    fn read(text: &str) -> RollLink {
        let mut links = dice_text::find(text, "Bite")
            .into_iter()
            .map(|span| span.link);
        links
            .find(|link| matches!(link, RollLink::D20 { .. } | RollLink::SaveDc { .. }))
            .unwrap()
    }

    fn death_glare() -> RollLink {
        read(
            "Death Glare. Wisdom Saving Throw: DC 11, one Frightened creature. Failure: If the target has 20 Hit Points or fewer, it drops to 0 Hit Points. Otherwise, the target takes 13 (3d8) Psychic damage.",
        )
    }

    fn check() -> RollLink {
        RollLink::d20(D20::Check, 2, "Strength")
    }

    impl Run {
        fn start(&mut self, link: RollLink, roller: usize, mode: Mode, inspired: bool) {
            let (intent, entry) = (rolls::Intent::Action, "Guard".into());
            let roller = Some(roller);
            self.roll_link(Ask {
                intent,
                link,
                occurrence: None,
                mode,
                roller,
                entry,
                inspired,
            });
        }

        fn use_link(&mut self, link: RollLink) {
            self.start(link, ACTOR, Mode::Normal, false);
        }

        fn faces(&mut self, faces: impl IntoIterator<Item = u32>) {
            self.fixture_state().random = Random::controlled(faces);
        }

        /// Arm a save, give each target its total, and roll the damage.
        fn saves(&mut self, link: RollLink, totals: &[(usize, i64)], faces: &[u32]) {
            self.use_link(link);
            for (row, total) in totals {
                self.add_save_target(*row);
                self.set_save(*row, Save::Roll(*total));
            }
            self.damage(faces);
        }

        fn damage(&mut self, faces: &[u32]) {
            self.faces(faces.iter().copied());
            self.armed_action(ArmedAction::RollDamage);
        }

        fn badge_of(&self, row: usize) -> String {
            self.row_badge(row).unwrap_or_default()
        }

        fn hps(&self) -> Vec<Option<i64>> {
            self.rows().iter().map(Participant::hp).collect()
        }

        fn logged(&self, words: &str) -> usize {
            self.state()
                .log
                .iter()
                .filter(|line| line.contains(words))
                .count()
        }

        fn choice(&self, row: usize, label: &str) -> Option<RowChoice> {
            let mut items = self.row_menu(row).into_iter().flat_map(|(_, items)| items);
            items
                .find(|(words, _)| words == label)
                .map(|(_, choice)| choice)
        }

        #[track_caller]
        fn choose(&mut self, row: usize, label: &str) {
            let choice = self.choice(row, label);
            self.row_choice(
                row,
                choice.unwrap_or_else(|| panic!("{label}: {:?}", self.row_menu(row))),
            );
        }

        /// Row `row` is a player whose sheet says whether they have inspiration.
        fn sheet_says(&mut self, row: usize, has: bool) {
            self.fixture_row(row).side = "party".into();
            let sync = CombatSync::simulated_state(SyncState::Matching, 7, 30, 0);
            let sync = self.syncs.entry(row).or_insert(sync);
            sync.simulate_sheet(7, 30, &json!({"id": 7, "canEdit": true, "removedHitPoints": 0, "temporaryHitPoints": 0, "deathSaves": {"successCount": 0, "failCount": 0}, "conditions": [], "inspiration": has}));
        }

        fn rerolls(&self, row: usize) -> bool {
            self.row_menu(row)
                .iter()
                .any(|(words, _)| words.starts_with("Inspiration"))
        }
    }

    /// The keyboard goes to the next row, or from the last one to the row before. An action goes with
    /// its actor or its last target, also one that the DM put aside.
    #[test]
    fn nothing_acts_for_a_creature_that_left() {
        // The same keys again take the next row on screen out, whatever is chosen or armed.
        // The rows that leave are the chosen one, one more target, and one that has the turn.
        for (armed, chosen, also, turn) in [
            (false, 1, None, 0),
            (false, 1, Some(2), 0),
            (true, 1, Some(2), 0),
            (false, 2, None, 0),
            (false, 2, Some(1), 0),
            (false, 2, None, 2),
            (false, 1, None, 2),
            (false, 1, Some(4), 2),
        ] {
            let case = format!("armed {armed}, {chosen} and {also:?}, turn {turn}");
            let mut run = started();
            run.play(Command::Join(guard_group("Late", 2), Some(5), Joins::Group));
            (0..turn).for_each(|_| run.play(Command::Next));
            run.select(chosen);
            if armed {
                run.use_link(breath());
                run.add_save_target(chosen);
            }
            also.into_iter().for_each(|row| match armed {
                true => run.add_save_target(row),
                false => run.toggle_target(row),
            });
            run.set_key_row(2);
            let mut stay = vec![0, 1, 2, 3, 4];
            let mut targets: BTreeSet<_> = also.into_iter().chain([chosen]).collect();
            let mut first = chosen;
            for (leaves, keyboard) in [(2, 3), (3, 4), (4, 1)] {
                assert_eq!(run.key_row(), leaves, "{case}");
                run.remove_row(run.key_row());
                stay.retain(|row| *row != leaves);
                targets.remove(&leaves);
                for again in [false, true] {
                    if again {
                        run.undo();
                        run.redo();
                    }
                    let case = format!("{case}, {leaves} leaves, again {again}");
                    assert_eq!(run.state().order, stay, "{case}");
                    assert_eq!(run.key_row(), keyboard, "{case}");
                    // The other targets stay, and the action with them. The turn is the last resort.
                    if targets.is_empty() {
                        targets.extend(run.current());
                    }
                    if !targets.contains(&first) {
                        first = *targets.first().unwrap();
                    }
                    assert_eq!(run.page.selected, first, "{case}");
                    assert_eq!(BTreeSet::from_iter(run.targets()), targets, "{case}");
                    assert_eq!(run.armed().is_some(), armed, "{case}");
                }
            }
        }
        for leaves in [ACTOR, 2] {
            for aside in [false, true] {
                let mut run = started();
                run.use_link(breath());
                run.add_save_target(2);
                if aside {
                    run.put_action_aside();
                    run.select(1);
                }
                assert_eq!(run.waiting.is_some(), aside);
                run.remove_row(leaves);
                assert_eq!(run.error, None);
                run.resume_action();
                assert!(run.armed().is_none() && run.targets().len() == 1);
                assert!(run.cast_now().rows().all(|row| row != leaves));
            }
        }
    }

    fn inspired(rule: Inspiration) -> Run {
        let mut run = started();
        run.inspiration = Some(rule);
        run.sheet_says(ACTOR, true);
        run
    }

    #[test]
    fn spent_inspiration_stays_with_the_run_until_the_sheet_shows_none() {
        let mut run = started();
        run.inspiration = Some(Inspiration::Reroll);
        run.fixture_row(0).side = "party".into();
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(reopened.spent_inspiration.len(), 1);
        run.note_sheet_inspiration(0, true);
        assert!(!run.has_inspiration(0), "this read is older than the spend");
        run.note_sheet_inspiration(0, false);
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0), "a later grant counts again");

        // A sync that starts later is sent the spend, which stays until the sheet confirms it.
        run.spend_inspiration(0);
        run.sheet_says(0, true);
        for _ in 0..3 {
            run.settle_spent_inspiration();
            assert!(!run.has_inspiration(0) && run.spent_inspiration.len() == 1);
        }
        let sync = &run.syncs()[&0];
        assert!(sync.dirty() && sync.values()["inspiration"]["inspiration"] == false);
        run.sheet_says(0, false);
        run.settle_spent_inspiration();
        assert!(run.spent_inspiration.is_empty());

        // A grant that waits to be sent is spent once.
        let sync = run.syncs.get_mut(&0).unwrap();
        sync.set_group("inspiration", json!({"inspiration": true}));
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        run.settle_spent_inspiration();
        assert!(!run.has_inspiration(0));
        assert_eq!(
            run.syncs()[&0].values()["inspiration"]["inspiration"],
            false
        );
    }

    #[test]
    fn inspiration_buys_advantage_on_one_roll_under_its_rule() {
        let mut run = started();
        run.sheet_says(ACTOR, true);
        assert!(!run.has_inspiration(ACTOR), "no rule, no inspiration");
        run.start(check(), ACTOR, Mode::Normal, true);
        assert_eq!(run.logged("inspiration"), 0);

        let mut run = inspired(Inspiration::Advantage);
        run.start(spear(), ACTOR, Mode::Advantage, true);
        for (row, rolls) in [(1, 1), (2, 1)] {
            run.target(row, None);
            run.armed_action(ArmedAction::RollForThem);
            run.enter();
            run.repeat();
            let spent = run.logged("expends inspiration for advantage");
            assert_eq!(
                (run.logged("2d20kh1"), spent),
                (rolls, 1),
                "{:?}",
                run.state().log
            );
        }
        assert!(!run.has_inspiration(ACTOR) && !run.rerolls(2));
    }

    #[test]
    fn inspiration_rerolls_any_one_die_after_the_roll() {
        let mut run = inspired(Inspiration::Reroll);
        run.faces([3, 17]);
        run.start(check(), ACTOR, Mode::Normal, true);
        assert_eq!(
            (run.logged("expends"), run.badge_of(ACTOR).as_str()),
            (0, "5 Strength check")
        );
        run.choose(ACTOR, "3 on the d20");
        assert_eq!(
            run.logged("expends inspiration to reroll a die: 3 becomes 17."),
            1
        );
        assert_eq!(run.badge_of(ACTOR), "19 Strength check");
        assert!(!run.has_inspiration(ACTOR) && !run.rerolls(ACTOR));

        // A death save has the answer of the new die, and Enter marks that one.
        let mut run = inspired(Inspiration::Reroll);
        let rule = run.initiative().clone();
        run.fixture_row(ACTOR).follow_rule(&rule);
        run.fixture_row(ACTOR).set_hp(Some(0));
        run.play(Command::DeathSaves(ACTOR, 1, 1));
        run.select(ACTOR);
        run.faces([5, 17]);
        run.use_link(RollLink::d20(D20::DeathSave, 0, ""));
        assert_eq!(run.badge_of(ACTOR), "Rolled 5");
        run.choose(ACTOR, "5 on the d20");
        assert_eq!(run.badge_of(ACTOR), "Rolled 17");
        run.enter();
        let hero = run.row(ACTOR);
        assert_eq!((hero.successes, hero.failures), (2, 1));

        // A die of a player's attack. The DM's ruling stays with the d20 that it is about.
        for (die, face, amount) in [
            ("1 on 1d6 fire", 6, "15"),
            ("11 on the d20", 6, ""),
            ("11 on the d20", 11, ""),
        ] {
            let mut run = inspired(Inspiration::Reroll);
            run.fixture_row(1).armor_class = Some(30);
            let mut link = spear();
            if let RollLink::D20 { damage, .. } = &mut link {
                *damage = vec![part("2d8", "Piercing"), part("1d6", "Fire")];
            }
            run.use_link(link);
            run.target(1, Some(Mode::Disadvantage));
            let status = run.armed_view().unwrap().status;
            assert!(status.ends_with("Type the player’s damage."), "{status}");
            assert_eq!(run.enter_does(), None, "Enter waits for the damage");
            run.faces([11, 13, 4, 5, 1, face]);
            run.armed_action(ArmedAction::RollForThem);
            assert_eq!((run.logged("2d20kl1"), run.amount()), (1, ""));
            run.make_it(true);
            assert_eq!(run.amount(), "10");
            let lines = run.log_len();
            run.choose(1, die);
            let logged = lines + 1 + usize::from(face == 6);
            assert_eq!((run.amount(), run.log_len()), (amount, logged), "{die}");
            assert_eq!(run.unapplied(1), None, "one number");
        }

        // One die of a save's damage, for all of its targets. The half marks stay.
        let mut run = inspired(Inspiration::Reroll);
        run.saves(breath(), &[(1, 15), (2, 9)], &[1, 2, 3, 4]);
        run.damage(&[4, 4, 3, 1, 6]);
        assert!(run.rerolls(1) && run.rerolls(2) && !run.rerolls(ACTOR));
        run.choose(2, "1 on 4d6 fire");
        assert_eq!(run.amount(), "17");
        let badges = [run.badge_of(1), run.badge_of(2)];
        assert_eq!(badges, ["Saved · 8 damage (half)", "Failed · 17 damage"]);
    }

    #[test]
    fn a_reroll_ends_with_its_targets_its_action_and_its_damage() {
        type End = fn(&mut Run);
        let ends: [(&str, End); 4] = [
            ("a target leaves and comes back", |run| {
                run.target(1, None);
                run.target(1, None);
            }),
            ("the action stops", Run::disarm),
            ("the keyboard selects", |run| {
                run.select(2);
                run.select(1);
            }),
            ("the damage is applied", |run| run.use_amount(None)),
        ];
        for (case, end) in ends {
            let mut run = inspired(Inspiration::Reroll);
            run.saves(breath(), &[(1, 15), (2, 9)], &[1, 2, 3, 4, 6]);
            let choice = run.choice(2, "1 on 4d6 fire").expect(case);
            end(&mut run);
            assert!(!run.rerolls(1) && !run.rerolls(2), "{case}");
            let (lines, amount) = (run.log_len(), run.amount().to_owned());
            run.row_choice(2, choice);
            assert_eq!((run.log_len(), run.amount()), (lines, &*amount), "{case}");
            assert!(run.has_inspiration(ACTOR), "{case}: nothing was spent");
        }
    }

    #[test]
    fn a_rows_menu_rolls_its_save_again_and_a_click_takes_the_target_away() {
        let mut run = started();
        let aboleth = "definitions/creatures/aboleth.md";
        let source = splat::content::definitions::source_file(aboleth).unwrap();
        let aboleth = Arc::new(Entry::parse(aboleth, source).unwrap());
        for row in [1, 2] {
            run.fixture_row(row).definition = aboleth.clone();
        }
        run.use_link(breath());
        run.target(1, None);
        run.target(2, None);
        for row in [1, 2] {
            let lines = run.log_len();
            run.row_choice(row, RowChoice::Roll(Mode::Advantage, false));
            assert_eq!(
                (run.sorted_targets(), run.log_len()),
                (vec![1, 2], lines + 1)
            );
            assert!(run.last_log().contains("2d20kh1"));
        }
        // A new save replaces the share of the old one.
        run.damage(&[1, 2, 3, 4]);
        for (face, half) in [(20, true), (1, false)] {
            run.faces([face]);
            run.row_choice(2, RowChoice::Roll(Mode::Normal, false));
            assert_eq!(run.takes_half(2), half);
        }
        // A click keeps a target whose share the DM chose, and takes out one that Splat rolled.
        run.toggle_half(1);
        run.row_click(1, None);
        assert!(run.is_target(1));
        run.toggle_half(1);
        run.row_click(1, None);
        assert_eq!((run.targets(), run.has_save(1)), (vec![2], false));
        run.toggle_key_row_target();
        assert_eq!((run.targets(), run.page.selected), (vec![], ACTOR));
    }

    #[test]
    fn amount_keeps_the_whole_roll_and_each_row_shows_its_share() {
        let mut run = started();
        run.saves(breath(), &[(1, 9), (2, 14)], &[1, 2, 3, 5]);
        assert_eq!(
            (run.amount(), run.badge_of(1), run.badge_of(2)),
            (
                "11",
                "Failed · 11 damage".into(),
                "Saved · 5 damage (half)".into()
            )
        );
        run.target(1, None);
        assert_eq!(
            (run.amount(), run.badge_of(2)),
            ("11", "Saved · 5 damage (half)".into())
        );
        // The DM's own share, and an amount from physical dice, stay through a change of targets.
        run.toggle_half(run.key_row());
        assert_eq!(run.badge_of(2), "Saved · 11 damage");
        run.toggle_half(run.key_row());
        run.edit_amount("15".into());
        run.row_choice(1, RowChoice::Save(false));
        assert_eq!(
            (run.amount(), run.badge_of(1), run.badge_of(2)),
            (
                "15",
                "Failed · 15 damage".into(),
                "Saved · 7 damage (half)".into()
            )
        );
        // What the DM types for the only target is what it loses.
        run.target(1, None);
        assert_eq!(run.badge_of(2), "Saved · 15 damage");
        assert!(!run.takes_half(2) && !run.can_toggle_half(2));
        run.enter();
        assert_eq!(run.logged("15 damage to Guard 3"), 1);
        run.undo();
        run.row_choice(1, RowChoice::Save(false));
        assert_eq!(run.badge_of(2), "Saved · 7 damage (half)");
        // A refused step and a note apply no amount.
        assert!(run.apply(Command::Damage(99, 1)).is_err());
        run.play(Command::Note(ACTOR, "Out of breath.".into()));
        assert_eq!(run.amount(), "15");
        run.damage(&[1, 1, 1, 1]);
        assert_eq!(run.amount(), "4", "a new roll replaces a typed amount");
        // A second number that the DM types for the only target is exact too, also after Undo,
        // which puts the save aside.
        let mut one = started();
        one.saves(breath(), &[(2, 14)], &[1, 2, 3, 5]);
        one.leave_amount();
        one.edit_amount("9".into());
        for press in ["Enter", "Enter after Undo"] {
            one.enter();
            let line = "9 damage to Guard 3, 3 from temporary HP; 11 HP left.";
            assert_eq!(one.logged(line), 1, "{press}");
            assert_eq!((one.row(2).hp(), one.row(2).temporary_hp), (Some(11), 0));
            one.undo();
            assert_eq!(one.amount(), "9");
        }
        // The arrow keys leave the save's targets, and its one number waits there.
        run.select(1);
        assert_eq!(run.amount(), "");
        assert_eq!(
            [1, 2].map(|row| run.unapplied(row).unwrap()),
            ["4 damage", "2 damage"]
        );
        // The first target takes nothing and leaves the fight. The roll goes on with the others.
        let mut run = started();
        run.play(Command::Join(guard_group("Late", 1), Some(5), Joins::Group));
        run.saves(breath(), &[(1, 9), (2, 9), (3, 14)], &[1, 2, 3, 5]);
        run.row_choice(1, RowChoice::Share(Share::Zero));
        assert_eq!((run.page.selected, run.amount()), (1, "11"));
        let before = run.hps();
        run.remove_row(1);
        assert!(!run.state().has(1) && run.armed().is_some());
        assert_eq!((run.amount(), run.targets()), ("11", vec![2, 3]));
        assert_eq!(
            [2, 3].map(|row| run.badge_of(row)),
            ["Failed · 11 damage", "Saved · 5 damage (half)"]
        );
        run.enter();
        let lost = [0, 1, 2, 3].map(|row| before[row].unwrap() - run.hps()[row].unwrap());
        assert_eq!(lost, [0, 0, 8, 2], "3 of each from temporary HP");

        // A ruling after typing wins. Undo restores both the words and the ruling.
        let mut run = started();
        run.use_link(breath());
        run.add_save_target(1);
        run.edit_amount("10".into());
        run.choose(1, "No damage");
        assert_eq!(run.badge_of(1), "0 damage");
        let life = |run: &Run| (run.row(1).hp(), run.row(1).temporary_hp);
        let before = life(&run);
        run.enter();
        assert_eq!(life(&run), before);
        assert_eq!(run.logged("0 damage to Guard 2"), 1);
        run.undo();
        assert_eq!((run.amount(), run.badge_of(1)), ("10", "0 damage".into()));
        run.edit_amount("9".into());
        assert_eq!(run.badge_of(1), "9 damage");
        run.enter();
        assert_eq!(life(&run), (Some(11), 0));

        // Changing the shared total leaves the rulings in order, with the new total on Undo.
        let mut run = started();
        run.use_link(breath());
        for row in [1, 2] {
            run.add_save_target(row);
        }
        run.edit_amount("10".into());
        run.choose(2, "Full damage");
        run.choose(1, "No damage");
        run.edit_amount("9".into());
        assert_eq!(run.badge_of(1), "0 damage");
        assert_eq!(run.undo_label(), "Undo: ruling on Guard 2");
        run.undo();
        assert_eq!(run.amount(), "9");
        assert_eq!(
            [run.badge_of(1), run.badge_of(2)],
            ["Save needed", "9 damage"]
        );
        assert_eq!(run.undo_label(), "Undo: ruling on Guard 3");
    }

    #[test]
    fn a_save_with_no_success_rule_needs_a_ruling() {
        let mut run = started();
        run.use_link(save("Odd Light", "2d6", OnSave::Unknown));
        run.edit_amount("9".into());
        run.use_amount(None);
        assert_eq!(
            run.amount_refusal().as_deref(),
            Some("Choose a target first.")
        );
        let before = run.hps();
        for (row, total) in [(1, 20), (2, 18)] {
            run.add_save_target(row);
            assert_eq!(run.badge_of(row), "Save needed");
            run.set_save(row, Save::Roll(total));
            assert_eq!(run.badge_of(row), "Saved · choose damage");
        }
        run.use_amount(None);
        assert!(run.amount_refusal().unwrap().contains("choose damage"));
        assert_eq!(run.hps(), before, "one open save blocks the whole step");
        run.choose(1, "Full damage");
        run.set_share(2, Share::Half);
        assert_eq!(
            [run.badge_of(1), run.badge_of(2)],
            ["Saved · 9 damage", "Saved · 4 damage (half)"]
        );
        run.use_amount(None);
        assert_eq!(run.hps(), [Some(17), Some(11), Some(16)]);
        run.undo();
        assert_eq!(
            (run.hps(), run.amount(), run.takes_half(2)),
            (before.clone(), "9", true)
        );
        // Stop does not answer an open save. The DM answers it on the row, which is one step.
        run.disarm();
        run.settle_unapplied(None, false);
        run.use_link(save("Odd Light", "2d6", OnSave::Unknown));
        run.edit_amount("9".into());
        run.disarm();
        assert_eq!(
            (run.amount(), run.unapplied_note().as_deref()),
            ("", Some("Not applied: 9 damage with no target."))
        );
        run.use_link(save("Odd Light", "2d6", OnSave::Unknown));
        run.add_save_target(1);
        run.take_untargeted();
        assert_eq!(run.amount(), "9");
        run.disarm();
        run.settle_unapplied(None, true);
        let refused = run
            .error
            .take()
            .is_some_and(|why| why.contains("Save needed"));
        assert!(refused && run.hps() == before);
        run.choose(1, "Half: apply 4 damage");
        let done = (run.hps()[1], run.row(1).temporary_hp, run.unapplied_note());
        assert_eq!(done, (Some(16), 0, None));

        // Correcting an entry left on the row does not settle the action's open save.
        run.use_link(breath());
        run.add_save_target(1);
        run.edit_amount("5-".into());
        run.leave_amount();
        assert!(run.choice(1, "Correct “5-”").is_some());
        run.choose(1, "Correct “5-”");
        assert_eq!(run.amount(), "5-");
        run.edit_amount("5".into());
        run.enter();
        assert!(run.amount_refusal().unwrap().contains("Save needed"));
        assert_eq!(run.hps()[1], Some(16));

        // Stop leaves only the row. A correction needs a fresh ruling, even after recovery.
        let stopped = |reopen: bool, ruled: bool| {
            let mut run = started();
            run.use_link(breath());
            run.add_save_target(1);
            if ruled {
                run.set_save(1, Save::Manual(true));
            }
            run.edit_amount("5-".into());
            run.disarm();
            if reopen {
                let key = run.row(1).key.clone();
                let draft = serde_json::to_string(&run.numbers_to_keep(Some(&key))).unwrap();
                run = started();
                run.recover_numbers(Some(&key), serde_json::from_str(&draft).unwrap());
            }
            run.choose(1, "Correct “5-”");
            if reopen {
                run.edit_amount(String::new());
            }
            run.edit_amount("5".into());
            run.enter();
            run
        };
        let mut cases = [
            stopped(false, false),
            stopped(true, false),
            stopped(false, true),
        ];
        // An action put aside still has both targets and their different rulings.
        let mut aside = started();
        aside.use_link(breath());
        aside.edit_amount("5-".into());
        for row in [1, 2] {
            aside.row_choice(row, RowChoice::Save(row == 1));
        }
        let ruling = aside.last_choice().unwrap().id;
        aside.put_action_aside();
        aside.choose(1, "Correct “5-”");
        assert_eq!(aside.last_choice().map(|step| step.id), Some(ruling));
        aside.edit_amount("10".into());
        aside.enter();
        let life = |run: &Run| (run.row(1).hp(), run.row(1).temporary_hp);
        assert_eq!(
            (cases.each_ref().map(life), aside.hps()),
            ([(Some(17), 3); 3], vec![Some(17), Some(15), Some(10)]),
            "stopped, recovered, previously ruled and put aside"
        );
        for run in &mut cases {
            assert_eq!(run.unruled(1).as_deref(), Some("5 damage"));
            run.choose(1, "Half: apply 2 damage");
            assert_eq!(life(run), (Some(17), 1));
            assert!(run.last_log().contains("Guard 1, Fire Breath"));
            run.undo();
            assert_eq!(run.unruled(1).as_deref(), Some("5 damage"));
            run.redo();
            assert_eq!(life(run), (Some(17), 1));
            assert_eq!(run.unapplied_note(), None);
        }

        // A draft from before action ids still has the ruling, source and concentration.
        let mut old = started();
        let key = old.row(1).key.clone();
        let draft = json!([{
            "words": "6", "from": "Guard 1, Moonbeam", "open": {"half": true},
            "spell": [old.row(ACTOR).key, "Moonbeam"]
        }]);
        old.recover_numbers(Some(&key), serde_json::from_value(draft).unwrap());
        let converted = serde_json::to_value(old.numbers_to_keep(Some(&key))).unwrap();
        assert!(converted[0]["origin"].as_u64().unwrap() > 0);
        old.choose(1, "Half: apply 3 damage");
        assert_eq!(old.row(1).temporary_hp, 0);
        assert_eq!(old.row(ACTOR).conc_spell(), Some("Moonbeam"));
        assert!(old.last_log().contains("Guard 1, Moonbeam"));

        // Same target and amount, different casters. The chosen save owns the Log line.
        let repeated = |words: &str| {
            let mut run = started();
            for (actor, action) in [(0, "Odd Light"), (2, "Fire Breath")] {
                run.arm(
                    actor,
                    save(action, "2d6", OnSave::Half),
                    None,
                    Mode::Normal,
                    false,
                );
                run.add_save_target(1);
                run.edit_amount(words.into());
                run.disarm();
            }
            run
        };
        let mut run = repeated("6");
        let headings = |run: &Run| {
            run.row_menu(1)
                .into_iter()
                .map(|(heading, _)| heading)
                .collect::<Vec<_>>()
        };
        let both = [
            "Save needed for 6 damage · 1 of 2 · Guard 1, Odd Light",
            "Save needed for 6 damage · 2 of 2 · Guard 3, Fire Breath",
        ];
        assert_eq!(headings(&run), both);
        run.choose(1, "Full: apply 6 damage");
        assert!(
            run.last_log()
                .contains("6 damage to Guard 2 (Guard 1, Odd Light)")
        );
        run.undo();
        assert_eq!(headings(&run), both);
        let key = run.row(1).key.clone();
        let saved = run.numbers_to_keep(Some(&key));
        let mut reopened = started();
        reopened.recover_numbers(Some(&key), saved);
        assert_eq!(headings(&reopened), both);
        let second = run.row_menu(1).remove(1).1;
        let half = second
            .into_iter()
            .find(|(label, _)| label == "Half: apply 3 damage");
        run.row_choice(1, half.unwrap().1);
        assert!(
            run.last_log()
                .contains("3 damage to Guard 2 (Guard 3, Fire Breath)")
        );
        run.choose(1, "Drop 6 damage");
        let (lines, _) = run.dropping().unwrap();
        assert_eq!(
            lines,
            ["6 damage for Guard 2 (save needed) · Guard 1, Odd Light"]
        );

        // A correction gets a separate amount while the second target still waits.
        // The menu and Drop must keep the actions in the order in which they started.
        let mut split = started();
        for words in ["5-", "6"] {
            split.use_link(breath());
            split.add_save_target(1);
            if words == "5-" {
                split.add_save_target(2);
            }
            split.edit_amount(words.into());
            split.disarm();
        }
        split.choose(1, "Correct “5-”");
        assert!(split.choice(2, "Correct “5-”").is_some());
        split.edit_amount("8".into());
        split.enter();
        let ordered = [
            "Save needed for 8 damage · 1 of 2 · Guard 1, Fire Breath",
            "Save needed for 6 damage · 2 of 2 · Guard 1, Fire Breath",
        ];
        assert_eq!(headings(&split), ordered);
        let mut restored = started();
        restored.recover_numbers(Some(&key), split.numbers_to_keep(Some(&key)));
        assert_eq!(headings(&restored), ordered);
        restored.choose(1, "Drop 8 damage");
        let (lines, _) = restored.dropping().unwrap();
        assert_eq!(
            lines,
            ["8 damage for Guard 2 (save needed) · 1 of 2 · Guard 1, Fire Breath"]
        );

        // Two actions left the same unfinished words. Correct the second after recovery.
        let run = repeated("5-");
        let mut reopened = started();
        reopened.recover_numbers(Some(&key), run.numbers_to_keep(Some(&key)));
        let first = "“5-” · 1 of 2 · Guard 1, Odd Light";
        let second = "“5-” · 2 of 2 · Guard 3, Fire Breath";
        for run in [&run, &reopened] {
            for entry in [first, second] {
                for act in ["Correct", "Drop"] {
                    let label = format!("{act} {entry}");
                    assert!(run.choice(1, &label).is_some(), "{label}");
                }
            }
        }
        reopened.choose(1, &format!("Correct {second}"));
        reopened.edit_amount("8".into());
        reopened.enter();
        reopened.choose(1, "Half: apply 4 damage");
        assert!(reopened.last_log().contains("Guard 3, Fire Breath"));
        reopened.choose(1, "Correct “5-”");
        assert_eq!(reopened.amount(), "5-");
    }

    #[test]
    fn a_checkpoint_keeps_a_save_open_while_the_dm_corrects_it() {
        for words in ["5-", "", "8"] {
            let mut run = started();
            run.use_link(breath());
            run.add_save_target(1);
            run.add_save_target(2);
            run.edit_amount("5-".into());
            run.disarm();
            let dir = tempfile::tempdir().unwrap();
            let campaign = stored(&mut run, dir.path());
            let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
            run.recover(&mut drafts);
            run.choose(1, "Correct “5-”");
            run.edit_amount(words.into());
            run.recover(&mut drafts);
            assert_eq!(run.amount(), words);
            assert_eq!(run.targets(), [1]);
            assert_eq!(run.incomplete(2).as_deref(), Some("“5-”"));
            let mut reopened = Run::open(run.path().unwrap(), campaign).unwrap();
            drafts.restart();
            reopened.recover(&mut drafts);
            assert_eq!(reopened.hps(), run.hps());
            assert_eq!(reopened.incomplete(2).as_deref(), Some("“5-”"));
            if words == "8" {
                assert_eq!(reopened.unruled(1).as_deref(), Some("8 damage"));
                reopened.choose(1, "Half: apply 4 damage");
                assert_eq!(reopened.row(1).hp(), Some(16));
                assert_eq!(reopened.unruled(1), None);
            } else {
                assert_eq!(reopened.incomplete(1), Some(format!("“{words}”")));
            }
        }
    }

    type Owed = BTreeMap<String, i64>;

    /// What each row took since `before`, and what waits for it, by its key. A number with no
    /// target has none.
    fn owed(run: &Run, before: &Owed) -> [Owed; 2] {
        let mut took = before.clone();
        for p in run.rows() {
            *took.get_mut(&p.key).unwrap() -= p.hp().unwrap() + p.temporary_hp;
        }
        took.retain(|key, _| run.row_of(key).is_some());
        let mut waits = Owed::new();
        for number in run.waits().cloned().chain(run.shares_to_leave()) {
            let amount = number.words.parse::<i64>().unwrap();
            *waits.entry(number.row.unwrap_or_default()).or_default() += amount;
        }
        took.retain(|_, amount| *amount != 0);
        [took, waits]
    }

    /// Each way that a number begins, by each way that the fight goes on. The number stays whole
    /// and with its row, until the DM applies it once or drops it.
    #[test]
    fn a_number_is_never_lost_and_never_another_rows() {
        type Act = fn(&mut Run, usize);
        // Row 2 goes, unless a number waits for it.
        fn one_goes(run: &mut Run) {
            let key = Some(run.row(2).key.clone());
            let numbers: Vec<_> = run.waits().cloned().chain(run.shares_to_leave()).collect();
            let stays = numbers.iter().any(|number| number.row == key);
            run.remove_row(2);
            assert_eq!(run.state().has(2), stays);
        }
        fn read_again(run: &mut Run) {
            let dir = tempfile::tempdir().unwrap();
            let campaign = stored(run, dir.path());
            let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
            assert!(run.request_close());
            run.recover(&mut drafts);
            drafts.restart();
            *run = Run::open(run.path().unwrap(), campaign).unwrap();
            run.recover(&mut drafts);
        }
        let begins: [(&str, Act); 7] = [
            ("typed", |run, row| {
                run.select(row);
                run.edit_amount("6".into());
            }),
            ("rolled", |run, row| {
                run.use_link(spear());
                run.faces([19, 1, 2]);
                run.target(row, None);
            }),
            ("defence", |run, row| {
                let resists = "Piercing".into();
                with_field(run, row, "splat_creature", "resistances_text", resists);
                run.use_link(spear());
                run.faces([19, 5, 5]);
                run.target(row, None);
                run.choose(row, "Use 6 in Amount");
            }),
            ("save shares", |run, row| {
                run.saves(breath(), &[(row, 9), (2, 15)], &[1, 2, 3, 5]);
            }),
            ("open save", |run, row| {
                run.use_link(breath());
                run.edit_amount("6".into());
                run.add_save_target(row);
            }),
            ("no target", |run, _| {
                run.use_link(breath());
                run.edit_amount("6".into());
            }),
            ("half of one", |run, row| {
                run.select(2);
                run.toggle_target(row);
                run.toggle_half(2);
                run.edit_amount("1".into());
            }),
        ];
        // The row that takes the number, and what the DM does next.
        let ways: [(&str, usize, Act); 23] = [
            ("another row", 1, |run, _| run.select(0)),
            ("Conditions of another row", 1, |run, _| {
                run.conditions_for(0)
            }),
            ("Correct of another row", 1, |run, _| {
                run.inspect_record(0, super::super::RowFocus::Changes);
            }),
            ("the next turn", 1, |run, _| run.next_turn()),
            ("apply", 1, |run, _| run.enter()),
            ("apply, Undo and Redo", 1, |run, _| {
                run.enter();
                run.undo();
                run.redo();
            }),
            ("apply, Undo, Stop and Redo", 1, |run, _| {
                run.enter();
                run.undo();
                run.disarm();
                run.redo();
            }),
            ("leave, apply, Undo and Redo", 1, |run, _| {
                run.leave_amount();
                run.settle_unapplied(None, true);
                run.undo();
                run.redo();
            }),
            ("Undo", 1, |run, _| {
                run.play(Command::Note(0, "Unrelated".into()));
                run.undo();
            }),
            ("Redo", 1, |run, _| {
                run.play(Command::Note(0, "Unrelated".into()));
                run.undo();
                run.redo();
            }),
            ("the row goes", 3, |run, _| run.undo()),
            ("the row goes and comes back", 3, |run, row| {
                run.undo();
                run.redo();
                run.select(row);
            }),
            ("another row goes", 1, |run, _| one_goes(run)),
            ("another row goes and comes back", 1, |run, _| {
                one_goes(run);
                run.undo();
            }),
            ("another row goes, apply", 1, |run, _| {
                one_goes(run);
                run.enter();
            }),
            ("Setup again", 1, |run, _| {
                run.undo();
                run.undo();
                assert_eq!(run.state().phase, Phase::Setup);
                assert!(run.has_inputs(), "the close keeps this file");
                run.page.select_setup(2);
                run.play(Command::Begin);
            }),
            ("Stop", 1, |run, _| run.disarm()),
            ("Escape, then Reroll damage", 1, |run, _| {
                run.leave_amount();
                if run.logged("4d6") == 1 {
                    run.damage(&[1, 2, 3, 5]);
                    assert_eq!(run.logged("4d6"), 2);
                }
            }),
            ("End fight", 1, |run, _| run.ask_end()),
            ("a conflict", 1, |run, _| {
                run.put_action_aside();
                run.resume_action();
            }),
            ("a part applied, then Resume", 1, |run, row| {
                run.put_action_aside();
                run.settle_unapplied(Some(row), true);
                run.resume_action();
            }),
            ("Pause and read again", 1, |run, _| read_again(run)),
            ("another row goes, Pause and read again", 1, |run, _| {
                one_goes(run);
                read_again(run);
            }),
        ];
        for (begin, start) in begins {
            for (way, row, go_on) in ways {
                let mut run = started();
                let group = guard_group("Late", 1);
                run.play(Command::Join(group, Some(1), Joins::Group));
                let life = |p: &Participant| (p.key.clone(), p.hp().unwrap() + p.temporary_hp);
                let before = run.rows().iter().map(life).collect();
                start(&mut run, row);
                let [none, number] = owed(&run, &before);
                let rows = 1 + usize::from(begin == "save shares");
                assert_eq!((none.len(), number.len()), (0, rows), "{begin}");
                // An open save and a missing target let nothing apply.
                let takes: &[usize] = match way {
                    _ if ["open save", "no target"].contains(&begin) => &[],
                    "a part applied, then Resume" => &[1],
                    way if way.contains("apply") => &[1, 2],
                    _ => &[],
                };
                let takes: Vec<_> = takes.iter().map(|row| run.row(*row).key.clone()).collect();
                go_on(&mut run, row);
                if !takes.is_empty() {
                    // The attack is done, so no ruling deals its damage again.
                    run.make_it(false);
                    run.make_it(true);
                }
                let expected = number.into_iter().partition(|(key, _)| takes.contains(key));
                assert_eq!(
                    owed(&run, &before),
                    <[Owed; 2]>::from(expected),
                    "{begin}, then {way}"
                );
                if way == "the row goes" {
                    continue;
                }
                if (begin, way) == ("rolled", "Pause and read again") {
                    run.settle_unapplied(None, true);
                    let from = format!(" ({}, ", run.row(0).shown_name());
                    assert!(run.last_log().contains(&from), "{}", run.last_log());
                    continue;
                }
                run.leave_amount();
                run.settle_unapplied(None, false);
                let dealt = run.rows().iter().map(life).collect();
                let nothing = [Owed::new(), Owed::new()];
                assert_eq!(owed(&run, &dealt), nothing, "{begin}, {way}, then Drop");
            }
        }
    }

    #[test]
    fn a_condition_picks_the_damage_or_asks_the_dm() {
        let mut run = started();
        let bite = "Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied.";
        for (hp, dice) in [(20, "1d4"), (10, "1d8")] {
            run.use_link(read(bite));
            run.fixture_row(1).set_hp(Some(hp));
            run.target(1, None);
            assert!(
                run.logged(dice) == 1 && run.asking().is_none(),
                "{:?}",
                run.state().log
            );
        }
        let goat = read(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 9 (2d6 + 2) Bludgeoning damage, or 11 (2d8 + 2) Bludgeoning damage if the goat moved 20+ feet straight toward the target immediately before the hit.",
        );
        let attack = |run: &mut Run, faces: &[u32]| {
            run.fixture_row(1).armor_class = Some(16);
            run.use_link(goat.clone());
            run.faces(faces.iter().copied());
            run.target(1, None);
        };
        attack(&mut run, &[2, 3, 4]);
        assert!(run.asking().is_none(), "a miss asks nothing");
        run.make_it(true);
        let (question, choices) = run.row_menu(1).remove(0);
        assert_eq!(question, "Which applies?");
        let moved = "the goat moved 20+ feet straight toward the target immediately before the hit";
        assert_eq!(choices[0].0, "None applies · 2d6+2 bludgeoning");
        assert!(
            choices[1].0.contains(moved) && choices[1].0.ends_with(" · 2d8+2 bludgeoning"),
            "{choices:?}"
        );
        run.cancel_question();
        run.enter();
        run.row_choice(1, RowChoice::Damage(1));
        assert!(run.logged("2d8") == 1 && run.asking().is_none());
        assert_eq!(run.amount(), "9");
        attack(&mut run, &[20, 1, 1, 1, 1]);
        run.row_choice(1, RowChoice::Damage(0));
        assert_eq!(run.amount(), "6", "twice the dice of a critical hit");

        // Death Glare: damage above 20 HP, none at 20, and one question for two targets that differ.
        run.fixture_row(1).set_hp(Some(30));
        run.saves(death_glare(), &[(1, 1)], &[2, 3, 4]);
        assert_eq!(run.amount(), "9");
        run.enter();
        run.fixture_row(1).set_hp(Some(20));
        run.saves(death_glare(), &[(1, 1)], &[]);
        assert_eq!(
            (run.amount(), run.badge_of(1)),
            ("", "No damage · see the text".into())
        );
        run.settle_unapplied(None, false);
        run.edit_amount("5".into());
        run.damage(&[]);
        let numbers = (run.amount(), run.unapplied(1));
        assert_eq!(numbers, ("", Some("5 damage".into())), "no dice");
        run.fixture_row(2).set_hp(Some(30));
        run.add_save_target(2);
        run.set_save(2, Save::Roll(1));
        run.damage(&[1, 1, 1]);
        let row = run.asking().unwrap().row;
        assert!(run.row_menu(row)[0].1[0].0.ends_with(" · no dice"));
        run.row_choice(row, RowChoice::Damage(1));
        assert_eq!(run.amount(), "3");
        // Damage that a condition settled is not for other targets.
        for (row, act) in [(1, "a target that goes"), (ACTOR, "a new target")] {
            run.target(row, None);
            assert_eq!(run.amount(), "", "{act}");
            run.undo();
            assert_eq!(run.amount(), "3", "Undo of {act}");
        }
        // The number comes back with its own kinds, also after another roll.
        with_field(
            &mut run,
            2,
            "splat_creature",
            "resistances_text",
            "Psychic".into(),
        );
        let resists = run.badge_of(2);
        assert!(resists.ends_with("Resists psychic: 1"), "{resists}");
        run.target(ACTOR, None);
        run.damage(&[8, 8, 8]);
        let row = run.asking().unwrap().row;
        run.row_choice(row, RowChoice::Damage(1));
        assert_eq!(run.amount(), "24");
        run.edit_amount(String::new());
        run.undo();
        assert_eq!((run.amount(), run.badge_of(2)), ("3", resists));
        run.fixture_row(2).set_hp(Some(20));
        let steps = run.step_count();
        run.enter();
        let done = (run.amount(), run.step_count());
        assert_eq!(done, ("", steps + 1), "Enter deals it");

        // Damage only with a condition: the answer that adds nothing ends the attack.
        run.use_link(read(
            "Melee Attack Roll: +4, reach 5 ft. Hit: 7 (2d6) Fire damage if the target is on oiled ground.",
        ));
        run.faces([15]);
        run.target(1, None);
        run.row_choice(1, RowChoice::Damage(0));
        assert_eq!((run.amount(), run.asking().is_none()), ("", true));
        assert_eq!(run.enter_does(), Some(Enter::Pass), "it asks one time");
        let answered = format!("Undo: answer for {}", run.row(1).shown_name());
        assert_eq!(run.undo_label(), answered);
        run.undo();
        assert_eq!(run.asking().map(|asking| asking.row), Some(1));
        run.faces([3, 4]);
        run.row_choice(1, RowChoice::Damage(1));
        assert_eq!(run.amount(), "7", "the other answer");
    }

    #[test]
    fn the_chance_to_hit_counts_natural_ones_and_twenties_and_advantage() {
        for bonus in [-5, 0, 7] {
            for armor in (-2..=22).map(|threshold| bonus + threshold) {
                let hits = |face: i64| face == 20 || (face != 1 && face + bonus >= armor);
                let pairs = (1..=20).flat_map(|first| (1..=20).map(move |second| (first, second)));
                let percent = |wins: usize| (100 * wins + 200) / 400;
                let wins = |keep: fn(i64, i64) -> i64| {
                    percent(pairs.clone().filter(|(a, b)| hits(keep(*a, *b))).count()) as i64
                };
                assert_eq!(hit_chance(bonus, armor, Mode::Normal), wins(|a, _| a));
                assert_eq!(hit_chance(bonus, armor, Mode::Advantage), wins(i64::max));
                assert_eq!(hit_chance(bonus, armor, Mode::Disadvantage), wins(i64::min));
            }
        }
    }

    /// One key goes from the action to its target, the roll, the damage and no further.
    #[test]
    fn one_press_makes_one_attack_and_enter_goes_through_it() {
        let mut run = started();
        let words = |run: &Run| run.strike().map(|strike| strike.words().join(" · "));
        let lost = |run: &Run| run.hp_change(1).unwrap_or(0);
        let mut target = None;
        for (armor, face, verdict, deals) in [
            (Some(16), 11, "Miss · 15 vs AC 16", 0),
            (Some(16), 12, "Hit · 16 vs AC 16", 4),
            (Some(4), 1, "Miss · Natural 1", 0),
            (None, 12, "16 to hit", 4),
            (None, 20, "Hit · Natural 20", 6),
        ] {
            run.fixture_row(1).armor_class = armor;
            run.use_link(spear());
            run.faces([face, 1, 1, 1, 1]);
            let (lines, steps) = (run.log_len(), run.step_count());
            let (actor, on) = (run.row(ACTOR).name.clone(), run.row(1).name.clone());
            assert_eq!(run.enter_does(), target, "the actor is no target");
            target = Some(Enter::Target(1));
            assert_eq!(run.row_chance(1).is_some(), armor.is_some());
            run.set_key_row(1);
            run.enter();
            assert_eq!(words(&run).as_deref(), Some(verdict));
            assert_eq!((run.page.selected, run.panel_row()), (1, ACTOR));
            assert!(run.row_chance(1).is_none() && !run.aims(2), "{verdict}");
            assert_eq!(run.log_len(), lines + 2);
            // The Log says who did it, to whom and against which armor class.
            let line = &run.state().log[lines];
            let start = format!("{actor}, Spear \u{2192} {on}: ");
            let armor = armor.map_or("to hit".to_owned(), |armor| format!("vs AC {armor}"));
            assert!(line.starts_with(&start) && line.contains(&armor), "{line}");
            let amount = [String::new(), deals.to_string()][usize::from(deals > 0)].clone();
            assert_eq!(run.amount(), amount, "{verdict}");
            run.enter();
            let dealt = run.step_count() - steps;
            assert_eq!((dealt, words(&run)), (usize::from(deals > 0), None));
            if deals > 0 {
                assert_eq!(lost(&run), -deals, "{verdict}");
                let line = run.last_log();
                let words = format!("{deals} damage to {on} ({actor}, Spear)");
                assert!(line.starts_with(&words), "{line}");
            }
            let done = (run.log_len(), run.hps());
            run.enter();
            assert_eq!((run.log_len(), run.hps()), done, "{verdict}: once");
            assert_eq!(run.again().unwrap().0, "Spear again");
        }
        // The next attack starts at the same target. A click on another row only shows it.
        run.repeat();
        assert_eq!(run.enter_does(), Some(Enter::Target(1)));
        for ended in [false, true] {
            run.use_link(spear());
            run.faces([20, 1, 1, 1, 1]);
            run.target(1, None);
            ended.then(|| run.enter());
            let lines = run.log_len();
            run.row_click(2, None);
            assert_eq!((run.log_len(), run.panel_row()), (lines, 2));
            assert!(run.armed().is_none() && run.again().is_none());
            let waits = (!ended).then(|| "6 damage".to_owned());
            assert_eq!(run.unapplied(1), waits, "the hit waits on its row");
            run.settle_unapplied(None, false);
        }
        // The next step ends the trace of the last one.
        run.fixture_row(1).set_hp(Some(17));
        run.play(Command::Damage(1, 2));
        assert_eq!(lost(&run), -2);
        run.play(Command::Note(2, "Unrelated".into()));
        assert_eq!(lost(&run), 0);
        // Undo gives the roll back as it was, and the next turn ends it.
        run.use_link(spear());
        run.faces([20, 1, 1, 1, 1]);
        run.target(1, None);
        let before = (words(&run), run.amount().to_owned(), run.hps());
        run.enter();
        run.undo();
        assert_eq!((words(&run), run.amount().to_owned(), run.hps()), before);
        run.redo();
        assert!(words(&run).is_none() && run.amount().is_empty() && run.again().is_some());
        run.play(Command::Next);
        assert!(run.again().is_none() && run.unapplied_note().is_none());
    }

    #[test]
    fn the_dm_overrules_the_roll_and_the_damage_goes_with_it() {
        let mut run = started();
        let roll = |run: &mut Run, armor: Option<i64>, face: u32| {
            run.fixture_row(1).armor_class = armor;
            run.use_link(spear());
            run.faces([face, 1, 1, 1, 1]);
            run.target(1, None);
        };
        let shows = |run: &Run| (run.strike().unwrap().hit, run.amount().to_owned());
        for (armor, face) in [(Some(16), 2), (Some(16), 12), (None, 12)] {
            roll(&mut run, armor, face);
            for hit in [true, true, false, false, true] {
                run.make_it(hit);
                let amount = if hit { "4" } else { "" };
                assert_eq!(shows(&run), (Some(hit), amount.to_owned()), "{face}");
            }
            run.leave_amount();
            run.make_it(false);
            assert_eq!(run.unapplied_note(), None, "a miss deals nothing later");
        }
        // The number that the DM typed for a miss stays when the DM makes it a hit.
        roll(&mut run, Some(16), 2);
        run.edit_amount("9".into());
        run.make_it(true);
        assert_eq!(shows(&run), (Some(true), "9".into()));
        run.use_link(spear());
        assert_eq!(run.enter_does(), Some(Enter::Target(1)), "the same target");
        run.settle_unapplied(None, false);
        // A ruling takes the attack's own number, also as the DM changed it, and no other one.
        roll(&mut run, Some(16), 12);
        run.leave_amount();
        run.edit_amount("+5".into());
        run.make_it(false);
        assert_eq!((run.amount(), run.unapplied(1)), ("+5", None));
        run.make_it(true);
        let heal = Some("5 healing".to_owned());
        assert_eq!((run.amount(), run.unapplied(1)), ("4", heal.clone()));
        run.edit_amount("3".into());
        run.make_it(false);
        assert_eq!((run.amount(), run.unapplied(1)), ("", heal));
        run.settle_unapplied(None, false);

        // Defences: a plain one gives one number, a limited one both, and the DM decides.
        for (words, badge, choices) in [
            ("Piercing", "Resists piercing: 2", &["Use 2 in Amount"][..]),
            (
                "Cold; Piercing damage from magic weapons",
                "Resists piercing from magic weapons: 2 or 4",
                &["Use 2 in Amount: it holds", "Use 4 in Amount: it does not"],
            ),
        ] {
            let resists = words.into();
            with_field(&mut run, 1, "splat_creature", "resistances_text", resists);
            roll(&mut run, Some(16), 12);
            assert_eq!(run.badge_of(1), format!("4 damage · {badge}"));
            for words in choices {
                assert!(run.choice(1, words).is_some(), "{words}");
            }
            run.edit_amount("9".into());
            assert!(run.choice(1, choices[0]).is_none(), "9 is not the roll");
        }
        // It takes the place of its own roll, and not of an equal number.
        run.settle_unapplied(None, false);
        run.edit_amount("4".into());
        run.leave_amount();
        roll(&mut run, Some(16), 12);
        run.choose(1, "Use 2 in Amount: it holds");
        let numbers = (run.amount(), run.unapplied(1));
        assert_eq!(numbers, ("2", Some("4 damage".into())));
        // A roll with the mode that the DM forgot takes the place of the first one.
        run.faces([2, 12, 1, 1]);
        run.choose(1, "Roll again with advantage");
        assert_eq!(shows(&run), (Some(true), "4".into()));
        assert_eq!(run.unapplied(1).as_deref(), Some("4 damage"));
        assert!(run.choice(2, "Roll again").is_none());

        // The DM takes the target away: the number goes to the row that stays.
        run.toggle_target(2);
        run.toggle_target(1);
        assert!(run.strike().is_none() && run.amount() == "4");
        run.enter();
        assert_eq!(run.hp_change(2), Some(-4));

        // Two parts of one type are halved together.
        let mut link = spear();
        if let RollLink::D20 { damage, .. } = &mut link {
            *damage = vec![part("1d6 + 2", "Piercing"), part("1d4", "piercing")];
        }
        run.use_link(link);
        run.faces([16, 3, 3]);
        run.target(1, None);
        assert_eq!(run.amount(), "8");
        assert!(run.choice(1, "Use 4 in Amount: it holds").is_some());
    }

    /// Ctrl+click aims with disadvantage, and adds a target when nothing is aimed.
    #[test]
    fn a_click_gives_the_mode_and_a_half_ends_with_its_action() {
        let mut run = started();
        run.start(spear(), ACTOR, Mode::Advantage, false);
        let status = run.armed_view().unwrap().status;
        assert!(status.starts_with("With advantage. Click a target"));
        run.faces([20, 12, 1, 1]);
        run.row_click(1, Some(Mode::Disadvantage));
        assert!(run.logged("2d20kl1") == 1 && run.page.also.is_empty());
        run.row_click(2, Some(Mode::Disadvantage));
        assert!(run.logged("2d20kl1") == 1 && run.targets() == [1, 2]);
        run.toggle_half(1);
        assert!(run.takes_half(1));
        run.use_link(spear());
        assert!(!run.takes_half(1));
        run.toggle_target(1);
        run.edit_amount("8".into());
        run.toggle_half(1);
        assert!(run.takes_half(1));
        run.fixture_row(1).armor_class = Some(16);
        run.fixture_row(1).temporary_hp = 0;
        run.faces([16, 3, 3]);
        run.target(1, None);
        run.enter();
        assert_eq!(run.hp_change(1), Some(-8), "not half of it");
        run.use_link(breath());
        run.ruling_key(true).unwrap().apply(&mut run);
        assert_eq!(run.error.as_deref(), Some("Choose a target first."));
        // The DM can choose the damage before the save has a result.
        (1..3).for_each(|row| run.add_save_target(row));
        run.choose(1, "No damage");
        run.toggle_half(2);
        let shown = [1, 2].map(|row| run.save_outcome(row).unwrap());
        assert_eq!(shown, ["No damage", "Half damage"]);
        // The keys go on from the same row when another one goes.
        run.play(Command::Join(guard_group("Late", 1), Some(5), Joins::Group));
        run.set_key_row(2);
        run.remove_by_menu(3);
        assert_eq!(run.key_row(), 2);
    }

    #[test]
    fn a_save_applies_as_one_step_and_undo_arms_it_again() {
        let mut run = started();
        with_field(
            &mut run,
            1,
            "splat_creature",
            "resistances_text",
            "Fire".into(),
        );
        with_field(
            &mut run,
            2,
            "splat_creature",
            "immunities_text",
            "Poison, Fire; Charmed".into(),
        );
        run.saves(breath(), &[(1, 15), (2, 9)], &[1, 2, 3, 4]);
        let badges = |run: &Run| [run.badge_of(1), run.badge_of(2)];
        let none = || [String::new(), String::new()];
        assert_eq!(
            badges(&run),
            [
                "Saved · 5 damage (half) · Resists fire: 2",
                "Failed · 10 damage · Immune to fire: 0"
            ]
        );
        // A defence is a decision for one row; it holds until the amount changes.
        run.choose(1, "Use 2 for this target");
        let shown = badges(&run);
        assert!(
            shown[0].starts_with("Saved · 2 damage (defence)"),
            "{shown:?}"
        );
        let (before, steps) = (run.hps(), run.step_count());
        run.use_amount(None);
        let applied = run.hps();
        assert_eq!(
            (&applied, run.step_count()),
            (&vec![Some(17), Some(17), Some(10)], steps + 1)
        );
        assert!(
            run.logged("2 damage to Guard 2 (Guard 1, Fire Breath)") == 1
                && run.logged(
                    "10 damage to Guard 3 (Guard 1, Fire Breath), 3 from temporary HP; 10 HP left."
                ) == 1,
            "{:?}",
            run.state().log
        );
        assert!(run.armed().is_none() && run.amount().is_empty() && run.targets() == [ACTOR]);
        let trace = |run: &Run| [1, 2].map(|row| run.hp_change(row));
        assert_eq!((badges(&run), trace(&run)), (none(), [Some(-2), Some(-10)]));
        run.undo();
        assert_eq!(
            (run.hps(), run.amount(), badges(&run)),
            (before, "10", shown)
        );
        assert_eq!(
            (
                run.save_outcome(1).as_deref(),
                run.save_outcome(2).as_deref()
            ),
            (Some("Saved (15)"), Some("Failed (9)"))
        );
        for parked in [false, true] {
            if parked {
                run.put_action_aside();
                assert!(run.waiting_action().is_some());
            }
            for row in [1, 2] {
                assert!(run.numbers_to_keep(Some(&run.row(row).key)).is_empty());
            }
            if parked {
                run.resume_action();
                assert_eq!(run.amount(), "10");
            }
        }
        // Redo spends the damage again: Enter after it hurts nobody.
        run.redo();
        run.use_amount(None);
        assert!(run.hps() == applied && run.armed().is_none() && run.amount().is_empty());
        run.play(Command::Next);
        assert_eq!(trace(&run), [None, None]);
        run.undo();
        run.undo();
        run.edit_amount("14".into());
        assert_eq!(
            run.badge_of(1),
            "Saved · 7 damage (half)",
            "a typed amount ends the defence"
        );
        // Redo spends the number of the save, also when the DM changed it.
        run.redo();
        let waits = [1, 2].map(|row| run.unapplied(row).unwrap_or_default());
        assert_eq!(
            (run.hps(), waits),
            (applied, [String::new(), String::new()])
        );
        // A sheet update that dropped the step also drops its cast.
        run.end_steps([2].into());
        assert!(run.steps.iter().all(|step| step.cast.is_none()));

        // A sign changes what Enter does, both on the action and beside the Log.
        for (words, hint, hp) in [
            ("+5", "Enter heals 2 targets.", 15),
            ("=12", "Enter sets current HP on 2 targets.", 12),
        ] {
            let mut run = started();
            for row in [1, 2] {
                run.fixture_row(row).set_hp(Some(10));
            }
            run.saves(breath(), &[(1, 15), (2, 9)], &[1, 2, 3, 4]);
            run.edit_amount(words.into());
            assert_eq!(run.armed_view().unwrap().status, hint);
            assert_eq!(run.target_hint(Panel::Log).as_deref(), Some(hint));
            run.enter();
            assert_eq!([1, 2].map(|row| run.row(row).hp()), [Some(hp); 2]);
        }
    }

    #[test]
    fn an_action_waits_for_a_conflict_review_and_goes_on() {
        let mut run = started();
        run.saves(breath(), &[(1, 15), (2, 9)], &[1, 2, 3, 4]);
        linked(&mut run, ACTOR, "11");
        run.syncs
            .insert(ACTOR, CombatSync::simulated_conflict(11, 10, 1));
        let (before, badges) = (run.hps(), [run.badge_of(1), run.badge_of(2)]);
        let ready = (run.sorted_targets(), run.amount().to_owned());
        assert_eq!(run.review_conflict(None), Some(ACTOR));
        assert!(run.armed().is_none() && run.amount().is_empty());
        run.enter();
        assert_eq!(run.hps(), before);
        assert_eq!(run.waiting_action().unwrap(), "Resume Fire Breath");
        run.resume_action();
        assert_eq!([run.badge_of(1), run.badge_of(2)], badges);
        assert_eq!((run.sorted_targets(), run.amount().to_owned()), ready);
        // The next act ends the wait: Undo, Redo, or any other.
        run.enter();
        let before = run.hps();
        for act in [Run::undo, Run::redo, Run::next_turn, Run::undo] {
            run.armed().is_none().then(|| run.use_link(breath()));
            run.review_conflict(None);
            assert!(run.waiting_action().is_some());
            act(&mut run);
            assert!(run.waiting_action().is_none());
        }
        assert_eq!(run.hps(), before);
    }

    /// Undo of a save's damage, then of an older number, puts the save aside. It can come back, and
    /// when the DM goes on without it, its number does not wait. A number that the DM changed does.
    #[test]
    fn undo_ends_the_number_of_a_save_that_is_put_aside() {
        type Act = fn(&mut Run);
        let cases: [(&str, Act, bool); 4] = [
            ("no change", |_| {}, false),
            ("back and on", Run::resume_action, false),
            ("another undo", Run::undo, false),
            (
                "another number",
                |run| {
                    run.resume_action();
                    run.edit_amount("14".into());
                },
                true,
            ),
        ];
        for (why, act, waits) in cases {
            let mut run = started();
            run.play(Command::Damage(2, 1));
            run.select(1);
            run.edit_amount("5".into());
            run.use_amount(None);
            let before = run.hps();
            run.saves(breath(), &[(1, 1), (2, 20)], &[1, 2, 3, 5]);
            run.use_amount(None);
            assert_ne!(run.hps(), before, "{why}");
            run.undo();
            run.undo();
            assert_eq!(run.amount(), "5", "{why}");
            assert!(run.unapplied(2).is_some(), "{why}: the save can come back");
            act(&mut run);
            run.next_turn();
            assert_eq!(run.unapplied_note().is_some(), waits, "{why}");
        }
    }

    #[test]
    fn a_result_stays_with_its_participant_when_rows_move_or_go() {
        let mut run = started();
        run.play(Command::Join(
            guard_group("Tied", 2),
            Some(15),
            Joins::Group,
        ));
        run.saves(breath(), &[(1, 1), (3, 20)], &[1, 2, 3, 5]);
        let badges = [run.badge_of(1), run.badge_of(3)];
        let order = run.state().order.clone();
        run.play(Command::MoveArrivalBefore(3, 1));
        assert_ne!(run.state().order, order);
        assert_eq!([run.badge_of(1), run.badge_of(3)], badges);
        run.undo();
        run.use_amount(None);
        run.undo();
        assert_eq!((run.sorted_targets(), run.amount()), (vec![1, 3], "11"));
        // The arrival goes, and with it the save that names it. No other row takes its damage.
        run.undo();
        assert_eq!(
            (run.rows().len(), run.amount(), run.armed().is_none()),
            (3, "", true)
        );
        assert!(run.dock.saves.is_empty() && run.dock.badges.is_empty() && run.page.selected < 3);
        run.enter();
        assert_eq!(run.hps(), [Some(17); 3]);
    }

    /// Only the item that acts names its cost, with or without empty lines between the items.
    #[test]
    fn a_legendary_action_costs_what_its_own_item_says() {
        for (title, cost) in [
            ("Gaze", None),
            ("Gaze (Costs 2 Actions)", Some(2)),
            ("Gaze (Costs Two Actions)", Some(2)),
            ("Gaze (Costs 2 Legendary Actions)", Some(2)),
            ("Gaze (Costs 2 Uses)", Some(2)),
            ("Gaze (Costs 2 Legendary Uses)", Some(2)),
            ("Gaze (Costs 2 LA)", Some(2)),
            ("Gaze (Recharge 5–6; Costs 2 Hit Points)", None),
            ("Gaze (Recharge 5–6; Costs 2 Actions)", Some(2)),
            ("Gaze (Recharge 5–6; Costs 2 Actions, Lair Only)", Some(2)),
            (
                "Gaze (Recharge 5–6; Costs 2 Hit Points, Bonus Action)",
                None,
            ),
            ("Gaze (2/Day; Costs Two Uses)", Some(2)),
            ("Gaze (Recharge 5–6, Costs 2 Actions, Lair Only)", Some(2)),
            ("Gaze (Costs 2 Hit Points, 3/Day)", None),
            ("**Gaze (Recharge 5–6; Costs Three Actions)**", Some(3)),
        ] {
            let gaze = format!(
                "{title}. The dragon looks at one Humanoid or\nBeast. The dragon casts Fear."
            );
            let tail = "Tail (Costs 5 Actions). The dragon casts Fly.";
            let choices = format!("{title}. The dragon picks one:");
            let [sleep, dread] = ["Sleep. It sleeps.", "Dread. The dragon casts Fear."];
            for (list, line) in [
                (gaze.clone(), 1),
                (format!("{gaze}\n{tail}"), 1),
                (format!("{tail}\n{gaze}"), 2),
                (format!("- {tail}\n- {gaze}"), 2),
                (format!("- Move. The dragon moves\n- {gaze}\n- {tail}"), 2),
                (format!("1. {tail}\n2. {gaze}"), 2),
                (format!("The dragon has 3 uses:\n- {tail}\n- {gaze}"), 3),
                (
                    format!("Tail (Costs 5 Actions). The dragon turns\\\n{gaze}"),
                    2,
                ),
                (format!("{choices}\n- {sleep}\n- {dread}\n- {sleep}"), 2),
                (format!("{choices}\n1. {sleep}\n2. {dread}"), 2),
                (format!("{choices}\n  {sleep}\n  {dread}"), 2),
                (format!("- {choices}\n  - {sleep}\n  - {dread}"), 2),
                (format!("{choices}\n{dread}"), 1),
            ] {
                assert_eq!(printed_cost(&item_at(&list, line)), cost, "{list}");
            }
            assert_eq!(
                printed_cost(&item_at(&format!("{gaze}\n{tail}"), 2)),
                Some(5)
            );
        }
    }

    #[test]
    fn actions_with_the_same_name_spend_only_their_own_limits() {
        let regular = "Gaze (Recharge 5–6). Wisdom Saving Throw: DC 14.";
        let legendary = "Gaze (Costs 2 Actions). Wisdom Saving Throw: DC 17.";
        let body = format!(
            "## Actions\n\n{regular}\n\n## Legendary Actions\n\nLegendary Action Uses: 4.\n\n{legendary}"
        );
        let mut run = started();
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(&body);
        Arc::make_mut(&mut row.definition).body = body.into();
        let left = |run: &Run| {
            run.row(ACTOR)
                .conditions
                .iter()
                .map(Condition::words)
                .collect::<Vec<_>>()
        };
        let roll = |run: &mut Run, label| {
            let chip = run
                .chips(ACTOR)
                .into_iter()
                .find(|chip| chip.label == label)
                .unwrap();
            run.arm(ACTOR, chip.link, chip.occurrence, Mode::Normal, false);
            run.row_choice(1, RowChoice::Save(true));
            run.disarm();
        };
        roll(&mut run, "Gaze DC 17");
        assert_eq!(left(&run), ["Legendary actions 2 of 4", "Gaze ready"]);
        run.undo();
        assert_eq!(left(&run), ["Legendary actions 4 of 4", "Gaze ready"]);
        run.redo();
        assert_eq!(left(&run), ["Legendary actions 2 of 4", "Gaze ready"]);
        roll(&mut run, "Gaze DC 14");
        assert_eq!(left(&run), ["Legendary actions 2 of 4", "Gaze spent"]);

        // The same DC also gives identical roll links. Re-arming the legendary Gaze is
        // still the same use in this turn. The ordinary Gaze has its own use.
        let mut run = started();
        let body = format!(
            "## Actions\n\n{regular}\n\n## Legendary Actions\n\nLegendary Action Uses: 4.\n\n{}",
            legendary.replace("17", "14")
        );
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(&body);
        Arc::make_mut(&mut row.definition).body = body.into();
        for row in [1, 2] {
            run.arm_by_number(2);
            run.row_choice(row, RowChoice::Save(false));
            run.disarm();
            assert_eq!(left(&run), ["Legendary actions 2 of 4", "Gaze ready"]);
        }
        run.undo();
        assert_eq!(left(&run), ["Legendary actions 4 of 4", "Gaze ready"]);
        run.redo();
        run.arm_by_number(1);
        run.row_choice(1, RowChoice::Save(true));
        assert_eq!(left(&run), ["Legendary actions 2 of 4", "Gaze spent"]);

        // Two items of one paragraph each have a personal limit.
        let body = "- **Gaze (Recharge 6).** Wisdom Saving Throw: DC 14.\n- **Gaze (3/Day).** Wisdom Saving Throw: DC 17.";
        let mut run = started();
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(body);
        Arc::make_mut(&mut row.definition).body = body.into();
        roll(&mut run, "Gaze DC 17");
        assert_eq!(left(&run), ["Gaze ready", "Gaze 2 of 3"]);

        // Manual spends must identify the same place as the action on the card.
        let mut run = started();
        let body = "Gaze (3/Day). Wisdom Saving Throw: DC 14.\n\nGaze (3/Day). Wisdom Saving Throw: DC 17.";
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(body);
        Arc::make_mut(&mut row.definition).body = body.into();
        let spend = |dc| format!("Gaze DC {dc} · Spend one use (3 of 3 left)");
        assert!(run.choice(ACTOR, &spend(14)).is_some());
        run.choose(ACTOR, &spend(17));
        assert_eq!(left(&run), ["Gaze 3 of 3", "Gaze 2 of 3"]);
        assert_eq!(run.undo_label(), "Undo: spend Gaze DC 17 on Guard 1");
        assert_eq!(run.last_log(), "Guard 1: Gaze DC 17: 2 of 3 left.");
        let effects = super::super::view::other_effects(run.row(ACTOR), |_| None);
        assert_eq!(
            effects,
            [
                (0, "Gaze DC 14 3 of 3".to_owned()),
                (1, "Gaze DC 17 2 of 3".to_owned())
            ]
        );
        run.undo();
        assert_eq!(left(&run), ["Gaze 3 of 3", "Gaze 3 of 3"]);
        run.redo();
        run.choose(ACTOR, "Refill Gaze DC 17");
        assert_eq!(left(&run), ["Gaze 3 of 3", "Gaze 3 of 3"]);

        let body = "Gaze (3/Day). Wisdom Saving Throw: DC 14.\n\nGaze (3/Day). Dexterity Saving Throw: DC 14.";
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(body);
        Arc::make_mut(&mut row.definition).body = body.into();
        run.choose(ACTOR, "Gaze · 1 of 2 · Spend one use (3 of 3 left)");
        assert_eq!(left(&run), ["Gaze 2 of 3", "Gaze 3 of 3"]);
    }

    #[test]
    fn only_the_printed_recharge_that_rolled_reports_its_result() {
        let mut run = started();
        let body = "Gaze (Recharge 6). Wisdom Saving Throw: DC 14.\n\nGaze (Recharge 6). Wisdom Saving Throw: DC 17.";
        let row = run.fixture_row(1);
        row.conditions = super::super::effect::from_stat_block(body);
        Arc::make_mut(&mut row.definition).body = body.into();
        let results = |run: &Run| {
            [0, 1].map(|at| {
                super::super::effect::rolled_now(run.state(), 1, &run.row(1).conditions[at])
            })
        };
        run.play(Command::Counter(1, 1, Move::Recharge));
        run.faces([6]);
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        assert_eq!(results(&run), [false, true]);
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut run = Run::open(run.path().unwrap(), campaign).unwrap();
        assert_eq!(results(&run), [false, true]);
        run.play(Command::Next);
        assert_eq!(results(&run), [false, false]);
        run.undo();
        assert_eq!(results(&run), [false, true]);
    }

    #[test]
    fn repeating_a_bonus_attack_spends_its_own_daily_use() {
        let claw = "Claw (3/Day). Melee Attack Roll: +4. Hit: 7 (2d6) Slashing damage, and the target must make a DC 12 Constitution saving throw.";
        let body = format!(
            "## Actions\n\nClaw. Melee Attack Roll: +4. Hit: 3 (1d6) Slashing damage.\n\n## Bonus Actions\n\n{claw}\n\n## Source text\n\n{claw}"
        );
        let fight = || {
            let mut run = started();
            let row = run.fixture_row(ACTOR);
            row.conditions = super::super::effect::from_stat_block(&body);
            Arc::make_mut(&mut row.definition).body = body.clone().into();
            run
        };
        let mut run = fight();
        let left = |run: &Run| run.row(ACTOR).conditions[0].words();
        let claws = run.chips(ACTOR);
        assert_eq!(
            claws.len(),
            2,
            "only a copy of the whole rule shares its shortcut"
        );
        assert_eq!(left(&run), "Claw 3 of 3");
        run.arm_by_number(2);
        let view = run.armed_view().unwrap();
        assert!(!view.marks(&claws[0]) && view.marks(&claws[1]));
        run.faces([1, 2, 3]);
        run.target(1, None);
        assert_eq!(left(&run), "Claw 2 of 3");
        run.enter(); // A natural 1 misses, so Enter finishes this attack.
        assert!(run.again().is_some());
        run.faces([1, 3, 4]);
        run.attack_again();
        assert_eq!(left(&run), "Claw 1 of 3");
        run.disarm();
        run.undo();
        assert_eq!(left(&run), "Claw 2 of 3");
        run.redo();
        assert_eq!(left(&run), "Claw 1 of 3");
        run.select(ACTOR);
        run.arm_by_number(1);
        assert!(run.armed_view().unwrap().marks(&claws[0]));
        run.faces([1, 3]);
        run.target(2, None);
        assert_eq!(run.strike().unwrap().row, 2);
        assert_eq!(left(&run), "Claw 1 of 3");

        // The hit and the save printed in the same Claw share its use. Another hit does not.
        let mut run = fight();
        with_field(
            &mut run,
            1,
            "splat_stats",
            "constitution",
            serde_yaml_ng::from_str("value: 10").unwrap(),
        );
        let save = dice_text::find(claw, "Claw")
            .into_iter()
            .map(|span| span.link)
            .find(|link| matches!(link, RollLink::SaveDc { dc: 12, .. }))
            .unwrap();
        for (remaining, hp) in [("Claw 2 of 3", 15), ("Claw 1 of 3", 10)] {
            run.select(ACTOR);
            run.arm_by_number(2);
            run.faces([15, 2, 3]);
            run.target(1, None);
            run.enter();
            assert_eq!(run.row(1).hp(), Some(hp));
            assert_eq!(left(&run), remaining);
            run.arm(
                ACTOR,
                save.clone(),
                claws[1].occurrence,
                Mode::Normal,
                false,
            );
            run.faces([3]);
            run.target(1, None);
            assert_eq!(run.save_outcome(1).as_deref(), Some("Failed (3)"));
            assert_eq!(left(&run), remaining, "the hit paid for this save");
            run.disarm();
        }
    }

    /// The first roll spends what the stat block gives the action, one time.
    #[test]
    fn the_first_roll_of_an_action_spends_its_use() {
        let mut run = started();
        let body = "Fire Breath (Recharge 5–6). Dexterity Saving Throw: DC 14. Failure: 14 (4d6) Fire damage. Success: Half damage.\n\nSpear (2/Day). Melee Attack Roll: +4. Hit: 9 (2d6 + 2) Piercing damage.";
        Arc::make_mut(&mut run.fixture_row(ACTOR).definition).body = body.into();
        let counters = super::super::effect::from_stat_block(body);
        run.fixture_row(ACTOR).conditions = counters;
        let left = |run: &Run| {
            let conditions = run.row(ACTOR).conditions.iter();
            conditions.map(Condition::words).collect::<Vec<_>>()
        };
        run.arm_by_number(1);
        run.add_save_target(1);
        assert_eq!(left(&run), ["Fire Breath ready", "Spear 2 of 2"]);
        run.damage(&[3, 3, 3, 3]);
        assert_eq!(left(&run), ["Fire Breath spent", "Spear 2 of 2"]);
        run.set_save(1, Save::Roll(20));
        let steps = run.step_count();
        run.enter();
        run.undo();
        run.enter();
        assert_eq!(run.step_count(), steps + 1, "one use is one step");
        run.undo();
        run.undo();
        assert_eq!(left(&run)[0], "Fire Breath ready", "Undo gives it back");

        for (now, faces) in [
            ("1 of 2", [9, 3, 3]),
            ("0 of 2", [9, 3, 3]),
            ("0 of 2", [2, 3, 3]),
        ] {
            run.select(ACTOR);
            run.arm_by_number(2);
            run.faces(faces);
            run.target(1, None);
            assert_eq!(
                left(&run),
                ["Fire Breath ready".to_owned(), format!("Spear {now}")]
            );
            run.disarm();
        }
        assert_eq!(run.error, None, "a spent action still rolls");

        // The DM typed the counter. An action can cost more than one use.
        let wings_cost = |run: &mut Run, cost: &str| {
            let wings = format!(
                "Wing Attack ({cost}). Dexterity Saving Throw: DC 14, each creature in a 10-foot Emanation. Failure: 7 (2d6) Bludgeoning damage."
            );
            let mut drake = (*run.row(ACTOR).definition).clone();
            drake.body =
                format!("## Legendary Actions\n\nLegendary Action Uses: 4.\n\n{wings}\n").into();
            run.fixture_row(ACTOR).definition = Arc::new(drake);
        };
        wings_cost(&mut run, "Costs 2 Actions");
        run.fixture_row(ACTOR).conditions = Vec::new();
        run.play(Command::Condition(ACTOR, "Legendary actions 4 uses".into()));
        let turns = [
            ("2 of 4", false),
            ("2 of 4", true),
            ("0 of 4", true),
            ("0 of 4", false),
        ];
        for (now, next) in turns {
            let chip = run.chips(ACTOR).remove(0);
            run.arm(ACTOR, chip.link, chip.occurrence, Mode::Normal, false);
            let steps = run.step_count();
            run.row_choice(1, RowChoice::Save(true));
            assert!(run.step_count() <= steps + 1, "two uses are one step");
            assert_eq!(left(&run), [format!("Legendary actions {now}")]);
            run.disarm();
            if next {
                run.play(Command::Next);
                wings_cost(&mut run, "Recharge 5–6; Costs Two Actions");
            }
        }

        // This time the stat block supplies both counters. Re-arming before the next turn
        // spends neither again. Undo restores both together.
        for (cost, full, spent, next) in [
            ("Recharge 5–6; Costs Two Actions", "ready", "spent", "ready"),
            ("2/Day; Costs 2 Uses", "2 of 2", "1 of 2", "1 of 2"),
            ("Recharge 5–6, Costs 2 Actions", "ready", "spent", "ready"),
            ("Costs 2 Actions, 3/Day", "3 of 3", "2 of 3", "2 of 3"),
        ] {
            let mut run = started();
            wings_cost(&mut run, cost);
            let counters = super::super::effect::from_stat_block(&run.row(ACTOR).definition.body);
            run.fixture_row(ACTOR).conditions = counters;
            let both = |uses, own: &str| {
                [
                    format!("Legendary actions {uses} of 4"),
                    format!("Wing Attack {own}"),
                ]
            };
            assert_eq!(left(&run), both(4, full));
            let steps = run.step_count();
            for _ in 0..2 {
                let chip = run.chips(ACTOR).remove(0);
                run.arm(ACTOR, chip.link, chip.occurrence, Mode::Normal, false);
                run.row_choice(1, RowChoice::Save(true));
                run.disarm();
                assert_eq!(left(&run), both(2, spent));
                assert_eq!(run.step_count(), steps + 1);
            }
            run.undo();
            assert_eq!(left(&run), both(4, full));
            run.redo();
            assert_eq!(left(&run), both(2, spent));
            run.faces([6]);
            for _ in 0..3 {
                run.play(Command::Next);
            }
            assert_eq!(run.current(), Some(ACTOR));
            assert_eq!(left(&run), both(4, next));
            if next == "ready" {
                assert!(run.last_log().contains("Wing Attack: rolled 6"));
            }
            run.undo();
            assert_eq!(left(&run), both(2, spent));
        }
    }

    /// Ctrl+Z takes back what the DM did for the action, one act at a time, and nothing else.
    #[test]
    fn undo_takes_back_the_targets_and_the_rulings_of_the_armed_action() {
        let aimed = || {
            let mut run = started();
            run.use_link(breath());
            run.row_choice(1, RowChoice::Save(true));
            run.row_choice(2, RowChoice::Save(false));
            run
        };
        let undone = |run: &mut Run| {
            let label = run.undo_label();
            run.undo();
            (label, run.sorted_targets())
        };
        let names: Vec<_> = started()
            .rows()
            .iter()
            .map(Participant::shown_name)
            .collect();
        let took = |act: &str, row: usize| format!("Undo: {act} {}", names[row]);

        // An arrow key leaves the targets, so none of them comes back.
        let mut run = aimed();
        run.toggle_target(1);
        run.select(2);
        assert_eq!(run.undo_label(), "Undo: choose Fire Breath");
        run.undo();
        assert!(run.armed().is_none() && !run.is_target(1));

        // Another step, also while the action waits, keeps the choices.
        for aside in [false, true] {
            let mut run = aimed();
            if aside {
                run.put_action_aside();
                run.resume_action();
            }
            run.play(Command::Note(1, "Unrelated".into()));
            run.undo();
            assert_eq!(undone(&mut run), (took("target", 2), vec![1]), "{aside}");
            assert_eq!(undone(&mut run).0, took("target", 1), "{aside}");
            assert_eq!(undone(&mut run).0, "Undo: choose Fire Breath", "{aside}");
            assert!(run.armed().is_none(), "{aside}");
        }

        // Undo of the damage brings the breath back with its own choices, not with those of the
        // attack that the DM chose since. Redo keeps them for the next Undo.
        let mut run = aimed();
        run.edit_amount("7".into());
        run.use_amount(None);
        for again in [false, true] {
            if again {
                run.redo();
            }
            assert!(run.armed().is_none(), "the breath is done: {again}");
            run.use_link(spear());
            run.target(1, None);
            run.edit_amount("3".into());
            run.undo();
            assert_eq!(run.armed().map(|it| it.link.clone()), Some(breath()));
        }
        run.edit_amount(String::new());
        assert_eq!(undone(&mut run), (took("target", 2), vec![1]));

        // F on the wrong row: the save is open again, and the keyboard is on its row.
        let mut run = started();
        run.use_link(breath());
        for row in [1, 2] {
            run.fixture_row(row).side = "party".into();
            run.target(row, None);
        }
        run.set_key_row(1);
        run.ruling_key(false).unwrap().apply(&mut run);
        assert_eq!((run.save_open(1), run.key_row()), (false, 2));
        run.ask_again(1);
        run.ruling_key(true).unwrap().apply(&mut run);
        for open in [true, false, true] {
            assert_eq!(undone(&mut run), (took("ruling on", 1), vec![1, 2]));
            assert_eq!(run.save_open(1), open);
        }
        assert_eq!(run.key_row(), 1);
        assert_eq!(undone(&mut run), (took("target", 2), vec![1]));

        // A player's attack: Ctrl+click adds a row, and Undo takes that row out.
        let mut run = started();
        run.fixture_row(ACTOR).side = "party".into();
        run.use_link(spear());
        run.target(1, None);
        run.toggle_target(2);
        assert_eq!(undone(&mut run), (took("target", 2), vec![1]));
        assert_eq!(run.strike().map(|strike| strike.row), Some(1));
    }

    fn moonbeam() -> Run {
        let mut run = started();
        let druid = "definitions/creatures/druid.md";
        let source = splat::content::definitions::source_file(druid).unwrap();
        let row = run.fixture_row(ACTOR);
        row.definition = Arc::new(Entry::parse(druid, source).unwrap());
        row.conditions = super::super::effect::from_stat_block(&row.definition.body);
        run.content = Some(Arc::new(
            crate::lookup::ContentIndex::load(&[], None).unwrap(),
        ));
        let at = run
            .chips(ACTOR)
            .iter()
            .position(|chip| chip.label == "Moonbeam DC 13")
            .unwrap();
        run.arm_by_number(at + 1);
        run.fixture_row(1).side = "party".into();
        run.target(1, None);
        assert!(run.save_open(1));
        run
    }

    #[test]
    fn ruling_on_a_stopped_spell_spends_its_use_with_the_damage() {
        let left = |run: &Run| {
            run.row(ACTOR)
                .conditions
                .iter()
                .find(|it| it.name() == "Moonbeam")
                .unwrap()
                .words()
        };
        for recover in [false, true] {
            let mut run = moonbeam();
            run.type_amount("6");
            run.armed_action(ArmedAction::Stop);
            let dir = tempfile::tempdir().unwrap();
            let campaign = stored(&mut run, dir.path());
            if recover {
                let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
                assert!(run.request_close());
                run.recover(&mut drafts);
                drafts.restart();
                run = Run::open(run.path().unwrap(), campaign).unwrap();
                run.recover(&mut drafts);
            }
            assert_eq!(run.unruled(1).as_deref(), Some("6 damage"));
            assert_eq!(run.row(ACTOR).conc_spell(), None);
            assert_eq!(left(&run), "Moonbeam 1 of 1");
            run.play(Command::Note(2, "Unrelated".into()));
            let before = run.step_count();
            run.choose(1, "Full: apply 6 damage");
            assert_eq!(run.step_count(), before + 1);
            assert_eq!(run.row(1).hp(), Some(14));
            assert_eq!(run.row(ACTOR).conc_spell(), Some("Moonbeam"));
            assert_eq!(left(&run), "Moonbeam 0 of 1");
            run.undo();
            assert_eq!(run.row(1).hp(), Some(17));
            assert_eq!(run.row(ACTOR).conc_spell(), None);
            assert_eq!(left(&run), "Moonbeam 1 of 1");
            assert_eq!(run.unruled(1).as_deref(), Some("6 damage"));
            assert!(run.row(2).notes.contains("Unrelated"));
            run.redo();
            assert_eq!(run.row(1).hp(), Some(14));
            assert_eq!(run.row(ACTOR).conc_spell(), Some("Moonbeam"));
            assert_eq!(left(&run), "Moonbeam 0 of 1");
            assert_eq!(run.unruled(1), None);

            // A refused Undo leaves the first-use decision on the original step.
            let mut outside = Run::open(run.path().unwrap(), campaign).unwrap();
            outside.play(Command::Note(2, "Outside change".into()));
            outside.save().unwrap();
            run.undo();
            assert!(run.has_disk_conflict());
            assert_eq!(run.row(1).hp(), Some(14));
            assert_eq!(run.unruled(1), None);
            assert_eq!(left(&run), "Moonbeam 0 of 1");
        }
    }

    #[test]
    fn a_stopped_save_spends_both_limits_once_across_targets() {
        let mut run = started();
        let body = "## Legendary Actions\n\nLegendary Action Uses: 4.\n\nGaze (Recharge 5–6; Costs 2 Actions). Wisdom Saving Throw: DC 14. Failure: 7 (2d6) Psychic damage. Success: Half damage.";
        let row = run.fixture_row(ACTOR);
        row.conditions = super::super::effect::from_stat_block(body);
        Arc::make_mut(&mut row.definition).body = body.into();
        let limits = |run: &Run| {
            run.row(ACTOR)
                .conditions
                .iter()
                .map(Condition::words)
                .collect::<Vec<_>>()
        };
        let full = ["Legendary actions 4 of 4", "Gaze ready"];
        let spent = ["Legendary actions 2 of 4", "Gaze spent"];
        run.fixture_row(1).name = "Mira".into();
        run.play(Command::Next);
        assert_eq!(run.current(), Some(1));
        run.select(ACTOR);
        run.arm_by_number(1);
        for row in [1, 2] {
            run.fixture_row(row).side = "party".into();
            run.target(row, None);
        }
        run.type_amount("6");
        run.armed_action(ArmedAction::Stop);
        assert_eq!(limits(&run), full);
        run.choose(1, "Half: apply 3 damage");
        assert_eq!(run.row(1).temporary_hp, 0);
        assert_eq!(limits(&run), spent);
        run.undo();
        assert_eq!(limits(&run), full);
        run.redo();
        assert_eq!(limits(&run), spent);

        // Sync takes the first ruling out of Undo, but the caster has paid for both targets.
        let steps = run.step_count();
        run.note_sheet_update(&["Mira: HP changed".into()]);
        assert!(run.step_count() < steps);
        run.choose(2, "Full: apply 6 damage");
        assert_eq!(run.row(2).hp(), Some(14));
        assert_eq!(limits(&run), spent);
        run.undo();
        assert_eq!(run.unruled(2).as_deref(), Some("6 damage"));
        assert_eq!(limits(&run), spent);

        // Undo of Next changes the turn, but Mira’s ruling still stands when that turn returns.
        run.undo();
        assert_eq!(run.current(), Some(ACTOR));
        assert_eq!(run.row(1).temporary_hp, 0);
        assert_eq!(limits(&run), spent);
        run.redo();
        assert_eq!(run.current(), Some(1));
        assert_eq!(run.unruled(2).as_deref(), Some("6 damage"));
        run.choose(2, "Full: apply 6 damage");
        assert_eq!(run.row(2).hp(), Some(14));
        assert_eq!(limits(&run), spent, "Redo of Next must keep the paid use");
        run.undo();
        assert_eq!(run.unruled(2).as_deref(), Some("6 damage"));

        // Re-arming in the same turn and a remaining share after a restart are both free.
        run.select(ACTOR);
        run.arm_by_number(1);
        run.row_choice(1, RowChoice::Save(true));
        run.disarm();
        assert_eq!(limits(&run), spent);
        let dir = tempfile::tempdir().unwrap();
        let campaign = stored(&mut run, dir.path());
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign));
        assert!(run.request_close());
        run.recover(&mut drafts);
        drafts.restart();
        let mut reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        reopened.recover(&mut drafts);
        reopened.choose(2, "Full: apply 6 damage");
        assert_eq!(reopened.row(2).hp(), Some(14));
        assert_eq!(limits(&reopened), spent);
        reopened.select(ACTOR);
        reopened.arm_by_number(1);
        reopened.row_choice(1, RowChoice::Save(true));
        assert_eq!(
            limits(&reopened),
            spent,
            "the saved turn keeps the paid use"
        );
    }

    #[test]
    fn correcting_one_share_does_not_cast_a_broken_spell_again() {
        let mut run = moonbeam();
        run.row_choice(2, RowChoice::Save(false));
        assert_eq!(run.row(ACTOR).conc_spell(), Some("Moonbeam"));
        run.edit_amount("5-".into());
        run.armed_action(ArmedAction::Stop);
        run.play(Command::Concentration(ACTOR, false));
        run.choose(1, "Correct “5-”");
        assert_eq!(run.incomplete(2).as_deref(), Some("“5-”"));
        run.edit_amount("8".into());
        run.enter();
        run.choose(1, "Full: apply 8 damage");
        assert_eq!(run.row(1).hp(), Some(12));
        assert_eq!(
            run.row(ACTOR).conc_spell(),
            None,
            "the cast already happened"
        );
        run.undo();
        assert_eq!(run.unruled(1).as_deref(), Some("8 damage"));
        run.concentrate_on(ACTOR, "Hold Person");
        let key = run.row(1).key.clone();
        let saved = serde_json::to_string(&run.numbers_to_keep(Some(&key))).unwrap();
        let mut reopened = started();
        reopened.concentrate_on(ACTOR, "Hold Person");
        reopened.recover_numbers(Some(&key), serde_json::from_str(&saved).unwrap());
        reopened.choose(1, "Full: apply 8 damage");
        assert_eq!(reopened.row(1).hp(), Some(12));
        assert_eq!(reopened.row(ACTOR).conc_spell(), Some("Hold Person"));

        // A sheet change can remove the step that first cast a stopped spell.
        let mut run = moonbeam();
        run.fixture_row(1).name = "Mira".into();
        run.fixture_row(2).side = "party".into();
        run.target(2, None);
        run.type_amount("6");
        run.armed_action(ArmedAction::Stop);
        run.choose(1, "Full: apply 6 damage");
        assert_eq!(run.row(ACTOR).conc_spell(), Some("Moonbeam"));
        run.note_sheet_update(&["Mira: HP changed".into()]);
        run.concentrate_on(ACTOR, "Hold Person");
        run.choose(2, "Full: apply 6 damage");
        assert_eq!(run.row(2).hp(), Some(14));
        assert_eq!(run.row(ACTOR).conc_spell(), Some("Hold Person"));
    }

    #[test]
    fn a_spell_marks_its_caster_when_it_is_cast_and_undo_gives_the_old_one_back() {
        let mut run = started();
        let druid = "definitions/creatures/druid.md";
        let source = splat::content::definitions::source_file(druid).unwrap();
        let entry = |source: &str| Arc::new(Entry::parse(druid, source).unwrap());
        run.fixture_row(ACTOR).definition = entry(source);
        let index = crate::lookup::ContentIndex::load(&[], None).unwrap();
        let index = Some(Arc::new(index));
        run.content.clone_from(&index);
        let number = |run: &Run, label: &str| {
            1 + run
                .chips(ACTOR)
                .iter()
                .position(|chip| chip.label == label)
                .unwrap()
        };
        let labels: Vec<_> = run
            .chips(ACTOR)
            .into_iter()
            .map(|chip| chip.label)
            .collect();
        assert_eq!(
            labels[..3],
            ["Vine Staff +5", "Verdant Wisp +5", "Entangle DC 13"]
        );
        let spell = |run: &Run| run.row(ACTOR).conc_spell().map(str::to_owned);
        let moonbeam = number(&run, "Moonbeam DC 13");
        run.arm_by_number(moonbeam);
        let view = run.armed_view().unwrap();
        let marked = run
            .chips(ACTOR)
            .iter()
            .filter(|chip| view.marks(chip))
            .count();
        assert_eq!((marked, spell(&run)), (1, None), "arming is no cast");
        run.row_choice(1, RowChoice::Save(true));
        let name = run.row(ACTOR).name.clone();
        assert_eq!(spell(&run).as_deref(), Some("Moonbeam"));
        let cast = format!("concentration on Moonbeam for {name}");
        assert_eq!(run.last_step(), Some(&*cast));
        assert_eq!(
            run.undo_label(),
            format!("Undo: target {}", run.row(1).name),
            "the target goes before the cast"
        );
        let steps = run.step_count();
        run.row_choice(2, RowChoice::Save(true));
        assert_eq!(run.step_count(), steps, "one cast is one step");

        // A second spell ends the first one, its save and its armed action, as one step.
        run.play(Command::Damage(ACTOR, 13));
        assert_eq!(run.row(ACTOR).conc_saves(), [10]);
        run.concentrate_on(ACTOR, "Hold Person");
        assert!(run.armed().is_none() && run.row(ACTOR).conc_saves().is_empty());
        run.play(Command::Note(1, "Unrelated".into()));
        run.undo();
        assert_eq!(spell(&run).as_deref(), Some("Hold Person"));
        run.undo();
        assert_eq!(
            (spell(&run).as_deref(), run.row(ACTOR).conc_saves()),
            (Some("Moonbeam"), &[10][..])
        );
        assert!(run.armed().is_some());
        run.play(Command::Concentration(ACTOR, false));
        run.row_choice(1, RowChoice::Save(true));
        assert_eq!(
            spell(&run),
            None,
            "a later target does not start a broken spell again"
        );

        // One step spends the use and starts the spell. The use can be of the action around it.
        let cases = [
            ("druid", "Entangle", ["2 of 2", "1 of 2", "1 of 2"], true),
            (
                "cultist_fanatic",
                "Spiritual Weapon",
                ["2 of 2", "1 of 2", "1 of 2"],
                true,
            ),
            ("mage", "Fireball", ["2 of 2", "1 of 2", "0 of 2"], false),
            (
                "cultist_fanatic",
                "Command",
                ["2 of 2", "1 of 2", "0 of 2"],
                false,
            ),
            ("pit_fiend", "Fireball", ["ready", "spent", "spent"], false),
            ("vampire", "Command", ["3 of 3", "2 of 3", "1 of 3"], false),
            (
                "adult_black_dragon",
                "Cloud of Insects",
                ["3 of 3", "2 of 3", "1 of 3"],
                false,
            ),
            // `Frightful Presence` casts Fear again while the dragon holds it.
            (
                "adult_white_dragon",
                "Fear",
                ["3 of 3", "2 of 3", "1 of 3"],
                true,
            ),
        ];
        // The last dragon also has its actions in one list: the cost of another one is not its own.
        let list = |source: &str| {
            let lines = source.replace("\n\nFrightful", "\nFrightful");
            let lines = lines.replace("\n\nPounce", "\nPounce");
            lines.replace("Freezing Burst.", "Freezing Burst (Costs 2 Actions).")
        };
        let cases = cases.map(|case| (case, false));
        let again = [(cases[cases.len() - 1].0, true)];
        for ((file, spell, [before, spent, later], starts), in_list) in
            cases.into_iter().chain(again)
        {
            let mut run = started();
            run.content.clone_from(&index);
            run.fixture_state().random = Random::seeded(1);
            let path = format!("definitions/creatures/{file}.md");
            let source = splat::content::definitions::source_file(&path).unwrap();
            let listed = list(source);
            assert_eq!(
                listed.contains("Freezing Burst (Costs"),
                file == "adult_white_dragon"
            );
            let source = if in_list { &listed } else { source };
            let entry = Arc::new(Entry::parse(&path, source).unwrap());
            let p = run.fixture_row(ACTOR);
            p.conditions = super::super::effect::from_stat_block(&entry.body);
            p.definition = entry;
            let counter = match file {
                "pit_fiend" => "Hellfire Spellcasting",
                "vampire" | "adult_black_dragon" | "adult_white_dragon" => "Legendary actions",
                _ => spell,
            };
            let is = |run: &Run, left: &str, holds: bool, case: &str| {
                let p = run.row(ACTOR);
                let words = format!("{counter} {left}");
                let has = p.conditions.iter().any(|it| it.words() == words);
                let held = p.conc_spell().is_some();
                assert_eq!((has, held), (true, holds), "{case} of {words}");
            };
            let roll = |run: &mut Run| {
                let mut chips = run.chips(ACTOR).into_iter();
                let chip = chips.find(|chip| chip.label.starts_with(spell)).unwrap();
                let attack = is_attack(&chip.link);
                run.arm(ACTOR, chip.link, chip.occurrence, Mode::Normal, false);
                if attack {
                    run.target(1, None);
                } else {
                    run.row_choice(1, RowChoice::Save(true));
                }
            };
            roll(&mut run);
            is(&run, spent, starts, "the first roll");
            while run.last_choice().is_some() {
                run.undo();
                is(&run, spent, starts, "Undo of a choice");
            }
            run.undo();
            is(&run, before, false, "one Undo");
            roll(&mut run);
            // The DM can arm the action again in its turn.
            roll(&mut run);
            is(&run, spent, starts, "another roll in the same turn");
            // Fireball has a counter per spell. Command is alone on a line without “Each”.
            if file == "mage" || (file == "cultist_fanatic" && spell == "Command") {
                run.disarm();
                let dir = tempfile::tempdir().unwrap();
                let campaign = stored(&mut run, dir.path());
                let path = run.path().unwrap();
                let bytes = std::fs::read(path).unwrap();
                let mut old: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                old["state"]
                    .as_object_mut()
                    .unwrap()
                    .remove("turn_counters");
                for (kind, bytes) in [
                    ("resumed", bytes),
                    ("converted", serde_json::to_vec(&old).unwrap()),
                ] {
                    splat_campaign::file_batch::outside::write(path, bytes).unwrap();
                    let mut resumed = Run::open(path, campaign).unwrap();
                    resumed.content.clone_from(&index);
                    assert_eq!(resumed.step_count(), 0);
                    roll(&mut resumed);
                    is(&resumed, spent, starts, kind);
                    resumed.disarm();
                    resumed.play(Command::Note(2, "Unrelated".into()));
                    resumed.save().unwrap();
                    let saved: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                    assert_eq!(
                        saved["state"]["turn_counters"]["paid"]
                            .as_array()
                            .unwrap()
                            .len(),
                        1
                    );
                    resumed.play(Command::Next);
                    roll(&mut resumed);
                    is(&resumed, later, starts, "after advancing the resumed turn");
                    assert!(resumed.row(2).notes.contains("Unrelated"));
                }
            }
            run.play(Command::Next);
            roll(&mut run);
            is(&run, later, starts, "a roll on a later turn");
        }

        // A player's spell attack at the table: only a hit, a miss or applied damage casts it.
        run.fixture_row(ACTOR).definition = entry(&source.replace("Moonbeam", "Vampiric Touch"));
        run.fixture_row(ACTOR).side = "party".into();
        run.concentrate_on(ACTOR, "Hold Person");
        let touch = run
            .chips(ACTOR)
            .iter()
            .position(|chip| chip.label.starts_with("Vampiric Touch"))
            .unwrap()
            + 1;
        let old = run.row(1).hp();
        type Case = (&'static str, fn(&mut Run), bool);
        let acts: [Case; 9] = [
            ("Stop", |run| run.disarm(), false),
            (
                "damage, Undo and damage",
                |run| {
                    run.enter();
                    run.undo();
                    assert_eq!(run.amount(), "9");
                    run.edit_amount("8".into());
                    run.enter();
                },
                true,
            ),
            (
                "damage that waited, Undo and damage",
                |run| {
                    run.leave_amount();
                    run.settle_unapplied(Some(1), true);
                    run.undo();
                    run.edit_amount("8".into());
                    run.enter();
                },
                true,
            ),
            (
                "a refused hit",
                |run| {
                    run.fixture_row(1).set_hp(None);
                    run.enter();
                },
                false,
            ),
            ("damage", |run| run.enter(), true),
            (
                "damage that waited",
                |run| {
                    run.leave_amount();
                    run.settle_unapplied(Some(1), true);
                },
                true,
            ),
            ("hit", |run| run.choose(1, "Record hit"), true),
            (
                "miss",
                |run| {
                    run.choose(1, "Record miss");
                    assert_eq!(run.unapplied_note(), None, "a miss deals nothing");
                },
                true,
            ),
            (
                "the key for a miss, then Enter",
                |run| {
                    run.make_it(false);
                    run.enter();
                    assert!(run.armed().is_none() && run.unapplied_note().is_none());
                },
                true,
            ),
        ];
        for (case, act, casts) in acts {
            run.select(ACTOR);
            run.arm_by_number(touch);
            run.target(1, None);
            run.edit_amount("9".into());
            act(&mut run);
            let now = if casts {
                "Vampiric Touch"
            } else {
                "Hold Person"
            };
            assert_eq!(spell(&run).as_deref(), Some(now), "{case}");
            if casts {
                run.undo();
            }
            run.fixture_row(1).set_hp(old);
            run.leave_amount();
            run.settle_unapplied(None, false);
            assert_eq!(
                spell(&run).as_deref(),
                Some("Hold Person"),
                "Undo of {case}"
            );
        }

        // The caster leaves while the damage waits: it is dealt, and starts no spell for a
        // creature that is gone.
        run.select(ACTOR);
        run.arm_by_number(touch);
        run.target(1, None);
        run.edit_amount("9".into());
        run.leave_amount();
        run.remove_row(ACTOR);
        let hit = old.map(|hp| hp + run.row(1).temporary_hp - 9);
        run.settle_unapplied(Some(1), true);
        let now = |run: &Run| (spell(run).unwrap(), run.row(1).hp());
        assert_eq!(
            (run.error.clone(), now(&run)),
            (None, ("Hold Person".into(), hit))
        );
        run.undo();
        run.undo();
        assert_eq!(now(&run), ("Hold Person".into(), old));
        run.settle_unapplied(Some(1), true);
        assert_eq!(now(&run), ("Vampiric Touch".into(), hit));
    }

    /// One press of an action: an attack, or a save with the targets that it has now.
    type Press = Option<usize>;

    /// What a step did, as the DM read it before the key: the press, the row and the damage.
    #[derive(Clone, Default)]
    struct Stood {
        deals: Vec<(Press, usize, i64)>,
        /// The spell of each row after it.
        spells: Vec<Option<String>>,
        log: String,
        /// The press that it ended, and that its Undo gives back. Next turn gives none back.
        ended: Press,
        /// It dealt the number in Amount, and its Undo puts the targets back.
        from_amount: bool,
    }

    /// The fight as somebody at the table remembers it, beside the run.
    struct Walk {
        run: Run,
        seed: u64,
        press: Press,
        /// The press that waits behind Resume.
        aside: Press,
        presses: usize,
        /// The press of each number. None: the DM typed it, and it is no action's.
        of: BTreeMap<u64, Press>,
        /// The presses of a spell: the caster, its name, and how many steps stood then.
        spells: BTreeMap<usize, (usize, String, usize)>,
        steps: Vec<Stood>,
        undone: Vec<Stood>,
        /// Undo took a number away that waited.
        lost: bool,
    }

    const FULL: i64 = 10_000;

    /// An act that stands here twice comes twice as often.
    #[rustfmt::skip]
    const ACTS: [&str; 32] = [
        "a creature's attack", "a player's attack", "a spell attack", "a spell attack", "a save",
        "a click", "a click", "Ctrl+click", "I", "I", "M", "M", "a number", "a number", "clear",
        "Escape", "Stop", "Enter", "Enter", "Enter", "Apply on a row", "Apply on a row", "a menu",
        "Undo", "Undo", "Redo", "Redo", "Next turn", "another spell", "Put in Amount",
        "aside and back", "an arrow key",
    ];

    impl Walk {
        fn new(seed: u64) -> Self {
            let mut run = started();
            run.inspiration = Some(Inspiration::Reroll);
            run.fixture_row(ACTOR).side = "party".into();
            run.note_sheet_inspiration(ACTOR, true);
            for row in 0..3 {
                let p = run.fixture_row(row);
                (p.temporary_hp, p.armor_class) = (0, (row != 2).then_some(14));
                p.set_health(Some(FULL), Some(2 * FULL)).unwrap();
            }
            run.fixture_state().random = Random::seeded(seed);
            run.steps.clear();
            Self {
                run,
                seed,
                press: None,
                aside: None,
                presses: 0,
                of: BTreeMap::new(),
                spells: BTreeMap::new(),
                steps: Vec::new(),
                undone: Vec::new(),
                lost: false,
            }
        }

        fn any(&mut self, count: usize) -> usize {
            let seed = self.seed.wrapping_mul(6_364_136_223_846_793_005);
            self.seed = seed.wrapping_add(1_442_695_040_888_963_407);
            (self.seed >> 33) as usize % count
        }

        /// The action is another one from here: a new press, or the same one on another row.
        fn begins(&mut self) {
            self.presses += 1;
            let old = self.press.replace(self.presses);
            let spell = old.and_then(|old| self.spells.get(&old).cloned());
            self.spells.extend(spell.map(|spell| (self.presses, spell)));
        }

        fn arm(&mut self, link: RollLink, actor: usize, spell: bool) {
            let name = rolls::link_label(&link).to_owned();
            self.run.start(link, actor, Mode::Normal, false);
            self.run.dock.armed.as_mut().unwrap().concentrates = spell;
            self.press = None;
            self.begins();
            let cast = (actor, name, self.steps.len());
            self.spells.extend(spell.then_some((self.presses, cast)));
        }

        /// The press, the row and the damage of a number. Healing is no press's damage.
        fn deal(&self, number: &Number) -> Option<(Press, usize, i64)> {
            let row = self.run.row_of(number.row.as_ref()?)?;
            let (act, amount) = Amount::read(&number.words).unwrap().act(None).unwrap();
            Some(match act {
                dock::Act::Damage => (self.of[&number.id], row, amount),
                _ => (None, row, -amount),
            })
        }

        /// The press that a number of the DM belongs to when it begins and `old` goes.
        fn begins_by_hand(&self, old: Option<u64>) -> Press {
            let armed = self.run.armed();
            let own = armed.is_some_and(|armed| armed.can_target(self.run.page.selected));
            let mut beside = self.run.numbers.iter().filter(|it| Some(it.id) != old);
            let taken = beside.any(|number| self.of[&number.id] == self.press);
            self.press.filter(|_| own && !taken)
        }

        /// The panel names a row again. An action with no roll goes on there as another press.
        fn moved(&mut self, before: &[usize]) {
            let stays = before == [self.run.page.selected] && self.run.save_caster().is_none();
            if !stays && self.run.armed().is_some() && self.run.strike().is_none() {
                self.begins();
            }
        }

        fn act(&mut self) -> &'static str {
            let what = ACTS[self.any(ACTS.len())];
            let (row, yes) = (self.any(3), self.any(2) == 0);
            let run = &self.run;
            let held = run.held().map(|number| number.id);
            let shares = run.amount_shares(None);
            let shown: Vec<_> = shares.iter().filter_map(|it| self.deal(it)).collect();
            let waits = run.waits_for(Some(&run.row(row).key)).into_iter();
            let waits: Vec<_> = waits.filter_map(|number| self.deal(number)).collect();
            let was = (run.armed().is_some(), run.strike().map(|strike| strike.row));
            let before = run.targets();
            let (mut typed, mut deals) = (None, Vec::new());
            match what {
                "a creature's attack" => self.arm(spear(), 1, false),
                "a player's attack" => self.arm(spear(), ACTOR, false),
                "a spell attack" => {
                    let mut touch = spear();
                    if let RollLink::D20 { label, .. } = &mut touch {
                        *label = "Vampiric Touch".into();
                    }
                    self.arm(touch, if row == 2 { 1 } else { ACTOR }, true);
                }
                "a save" => {
                    self.arm(breath(), ACTOR, yes);
                    for target in 0..=row {
                        let made = self.any(2) == 0;
                        self.run.row_choice(target, RowChoice::Save(made));
                    }
                }
                "a click" => self.run.row_click(row, None),
                "Ctrl+click" => self.run.row_click(row, Some(Mode::Disadvantage)),
                "I" => self.run.make_it(true),
                "M" => self.run.make_it(false),
                "a number" => {
                    let new = self.begins_by_hand(None);
                    typed = Some(held.map_or(new, |held| self.of[&held]));
                    let sign = if self.any(8) == 0 { "+" } else { "" };
                    let words = format!("{sign}{}", 1 + self.any(99));
                    self.run.edit_amount(words);
                }
                "clear" => self.run.edit_amount(String::new()),
                "Escape" => self.run.leave_amount(),
                "Stop" => self.run.disarm(),
                "Enter" => {
                    self.run.set_key_row(row);
                    if self.run.enter_does() == Some(Enter::Apply) {
                        deals = shown;
                    }
                    self.run.enter();
                }
                "Apply on a row" if self.run.unruled(row).is_none() => {
                    deals = waits;
                    self.run.settle_unapplied(Some(row), true);
                }
                "a menu" => {
                    let choices = self.run.row_menu(row).into_iter().flat_map(|(_, all)| all);
                    let choices = choices.filter(|(_, choice)| match choice {
                        RowChoice::Reroll(_) => true,
                        RowChoice::Hit(_) | RowChoice::Roll(..) => yes,
                        _ => false,
                    });
                    let choices: Vec<_> = choices.collect();
                    if !choices.is_empty() {
                        let at = self.any(choices.len());
                        self.run.row_choice(row, choices[at].1.clone());
                    }
                    self.run.spent_inspiration.clear();
                }
                "Undo" => {
                    // A number that comes back is known, but for healing: it is no press's.
                    typed = Some(None);
                    // A roll with no target goes with its action. The Log keeps it.
                    let waits = run
                        .numbers
                        .iter()
                        .filter(|it| it.typed() || it.row.is_some());
                    // The number that is still as Undo gave it back goes at the next Undo: Undo
                    // ended it, and the DM did nothing with it. It can be of an action put aside.
                    let same = run.returned.is_some() && run.returned == run.field_now();
                    let given_back = held.filter(|_| same);
                    let aside = run
                        .waiting
                        .as_ref()
                        .filter(|cast| run.as_undo_left_it(cast));
                    let aside = |id: u64| aside.is_some_and(|cast| cast.is_of(id));
                    let waits = waits.map(|number| number.id);
                    let waits = waits.filter(|id| Some(*id) != given_back && !aside(*id));
                    let waits: Vec<_> = waits.collect();
                    self.run.undo();
                    self.lost = waits.iter().any(|id| self.run.number_of(*id).is_none());
                }
                "Redo" => self.run.redo(),
                "Next turn" => self.run.next_turn(),
                "another spell" => self.run.concentrate_on(ACTOR, "Hold Person"),
                "Put in Amount" => {
                    let old = self.run.untargeted().map(|number| number.id);
                    typed = Some(self.begins_by_hand(old));
                    self.run.take_untargeted();
                }
                "aside and back" => {
                    if !was.0 && self.run.waiting.is_some() {
                        self.press = self.aside;
                    }
                    self.run.put_action_aside();
                    self.run.resume_action();
                }
                "an arrow key" => {
                    self.run.step_selection(if yes { -1 } else { 1 });
                    self.moved(&before);
                }
                _ => {}
            }
            self.follow(what, was, typed, deals, &before);
            what
        }

        /// Brings what the table remembers up to date.
        fn follow(
            &mut self,
            what: &str,
            (armed, strike): (bool, Option<usize>),
            typed: Option<Press>,
            deals: Vec<(Press, usize, i64)>,
            before: &[usize],
        ) {
            let count = self.run.step_count();
            match what {
                "Undo" if count < self.steps.len() => {
                    let step = self.steps.pop().unwrap();
                    self.press = step.ended.or(self.press);
                    if step.from_amount && step.ended.is_none() {
                        self.aside = self.press.filter(|_| self.run.waiting.is_some());
                        self.moved(before);
                    }
                    self.undone.push(step);
                    for (.., since) in self.spells.values_mut() {
                        *since = count.min(*since);
                    }
                }
                "Redo" if count > self.steps.len() => self.steps.extend(self.undone.pop()),
                _ => {
                    let now = self.run.strike().map(|strike| strike.row);
                    if now.is_some() && now != strike {
                        self.begins();
                    }
                    let spells = self.run.rows().iter();
                    let spells = spells.map(|p| p.conc_spell().map(str::to_owned));
                    let ended = armed && self.run.armed().is_none() && what != "Next turn";
                    let log = self.run.next_step(false);
                    let log = log.map(|step| step.log.1.join(" "));
                    let step = Stood {
                        spells: spells.collect(),
                        log: log.unwrap_or_default(),
                        ended: self.press.filter(|_| ended),
                        from_amount: what == "Enter" && !deals.is_empty(),
                        ..Stood::default()
                    };
                    let new = count > self.steps.len();
                    self.steps.resize(count, step);
                    if let Some(last) = self.steps.last_mut().filter(|_| new) {
                        last.deals = deals;
                    }
                }
            }
            if self.run.next_step(true).is_none() {
                self.undone.clear();
            }
            for number in &self.run.numbers {
                let press = typed.unwrap_or(self.press);
                self.of.entry(number.id).or_insert(press);
            }
        }

        fn check(&self) -> Result<(), String> {
            let deals = self.steps.iter().flat_map(|step| &step.deals);
            let mut hp = [FULL; 3];
            for (_, row, amount) in deals.clone() {
                hp[*row] -= amount;
            }
            let now = [0, 1, 2].map(|row| self.run.row(row).hp().unwrap());
            if now != hp {
                return Err(format!("HP is {now:?}, and the damage gives {hp:?}"));
            }
            if self.lost {
                return Err("Undo takes a number away".into());
            }
            let shares = self.run.amount_shares(None);
            let waits = self.run.waits().chain(&shares);
            let waits: Vec<_> = waits.filter_map(|number| self.deal(number)).collect();
            let uses = deals.chain(&waits).map(|(press, row, _)| (*press, *row));
            let mut uses: Vec<_> = uses.collect();
            uses.retain(|(press, _)| press.is_some());
            uses.sort_unstable();
            if let Some(twice) = uses.windows(2).find(|two| two[0] == two[1]) {
                return Err(format!("press and row {:?} have two numbers", twice[0]));
            }
            for (at, step) in self.steps.iter().enumerate() {
                let casts = step.deals.iter();
                for (caster, name, since) in casts.filter_map(|deal| self.spells.get(&deal.0?)) {
                    // One step can cast two spells of one caster. The Log has both.
                    let line = format!("on {name} for {}", self.run.row(*caster).shown_name());
                    let mut stood = self.steps[since.saturating_sub(1)..=at].iter();
                    if !stood.any(|step| {
                        step.spells[*caster].as_ref() == Some(name) || step.log.contains(&line)
                    }) {
                        return Err(format!("step {at} deals the damage of {name}, not cast"));
                    }
                }
            }
            Ok(())
        }
    }

    /// Whatever the DM does, in any order: each number is dealt once, Undo and Redo give and take
    /// exactly it, and a spell stands while its damage does.
    #[test]
    fn no_order_of_acts_deals_a_number_twice_or_without_its_spell() {
        let mut dealt = 0;
        for seed in 0..200 {
            let (mut walk, mut acts) = (Walk::new(seed), Vec::new());
            for _ in 0..100 {
                acts.push(walk.act());
                if let Err(fault) = walk.check() {
                    panic!("{fault}, walk {seed}, after: {}", acts.join(", "));
                }
            }
            dealt += walk
                .steps
                .iter()
                .filter(|step| !step.deals.is_empty())
                .count();
        }
        assert!(dealt > 200, "the walks deal damage: {dealt}");
    }
}
