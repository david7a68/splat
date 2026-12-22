//! Rolls in a fight: arm an action, choose its targets, roll, and apply the damage.
use super::dock::{Act, Amount, StandaloneRoll};
use super::{Command, FocusTarget, Participant, Phase, Run};
use crate::rolls::{
    self, ArmedAction, ArmedView, Ask, Chip, Mode, Outcome, Rolled, SpellOccurrence,
};
use splat::content::Entry;
use splat::content::dice_text::{self, D20, DamagePart, OnSave, RollLink, When};
use splat::content::inspiration::Inspiration;
use splat::execution::dice::Random;
use std::collections::{BTreeMap, BTreeSet};

/// Who wrote the words in Amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AmountSource {
    #[default]
    Action,
    Typed,
    Copied,
}

/// The action that waits for its targets.
#[derive(Clone, Debug)]
pub struct Armed {
    pub actor: usize,
    pub link: RollLink,
    pub mode: Mode,
    pub inspired: bool,
    /// The rolled damage of a save.
    pub damage: Option<i64>,
    kinds: Vec<(i64, Option<String>)>,
    occurrence: Option<SpellOccurrence>,
    concentrates: bool,
    /// The spell is cast: its caster concentrates on it.
    cast: bool,
}

impl Armed {
    fn pending_attack(&self, row: usize) -> bool {
        self.concentrates && !self.cast && is_attack(&self.link) && self.can_target(row)
    }

    fn can_target(&self, row: usize) -> bool {
        self.actor != row || self.saves()
    }

    fn saves(&self) -> bool {
        matches!(self.link, RollLink::SaveDc { .. })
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Share {
    #[default]
    Decide,
    Full,
    Zero,
    Defended(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) struct TargetSave {
    result: Save,
    share: Share,
}

/// What a roll shows on its row.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Badge {
    /// The mode that the DM chose for a player's own roll.
    mode: Option<Mode>,
    pub words: String,
    pub detail: Option<String>,
    pub kinds: Vec<(i64, Option<String>)>,
}

impl From<&str> for Badge {
    fn from(words: &str) -> Self {
        Self {
            words: words.to_owned(),
            ..Self::default()
        }
    }
}

/// A question that the damage needs answered first.
#[derive(Clone, Debug)]
pub struct Asking {
    pub row: usize,
    pub question: String,
    mode: Mode,
    inspired: bool,
    choices: Vec<(String, Vec<DamagePart>)>,
}

type Question = (String, Vec<(String, Vec<DamagePart>)>);

/// The last roll, while inspiration can roll one of its dice again.
#[derive(Clone, Debug)]
pub struct Reroll {
    actor: usize,
    shown: usize,
    outcome: Outcome,
    save: Option<(Armed, Vec<usize>)>,
}

/// Damage of an attack that perhaps did not hit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitOffer {
    pub key: String,
    pub damage: i64,
    reason: &'static str,
}

/// The action in progress and Amount.
#[derive(Clone, Debug, Default)]
pub(super) struct Dock {
    pub armed: Option<Armed>,
    asking: Option<Asking>,
    /// The question already opened its menu.
    asked: bool,
    pub reroll: Option<Reroll>,
    saves: BTreeMap<usize, TargetSave>,
    pub badges: BTreeMap<usize, Badge>,
    pub amount: String,
    pub source: AmountSource,
    /// The words that Splat refused, and why.
    pub refused: Option<(String, String)>,
    pub offer: Option<HitOffer>,
}

impl Dock {
    /// The action is done.
    fn finish(&mut self) {
        self.saves.clear();
        self.clear_amount();
        (self.armed, self.asking, self.offer) = (None, None, None);
    }

    /// A new turn starts with nothing in progress.
    pub fn turn(&mut self) {
        *self = Self::default();
    }

    fn clear_amount(&mut self) {
        self.amount.clear();
        self.source = AmountSource::Action;
    }

    fn aim(&mut self) {
        self.clear_amount();
        (self.offer, self.refused) = (None, None);
    }

    /// A defence's share holds for one amount only.
    fn forget_defended(&mut self) {
        for save in self.saves.values_mut() {
            if matches!(save.share, Share::Defended(_)) {
                save.share = Share::Full;
            }
        }
    }

    pub fn targets_changed(&mut self, fresh: bool) {
        self.refused = None;
        if fresh || self.source != AmountSource::Typed {
            self.amount.clear();
        }
    }

    fn fill(&mut self, total: i64, source: AmountSource) {
        self.amount = total.to_string();
        self.source = source;
        self.offer = None;
    }

    fn forget_save_damage(&mut self) {
        let damage = self.armed.as_mut().and_then(|armed| armed.damage.take());
        if damage.is_some() && self.source == AmountSource::Action {
            self.amount.clear();
        }
    }

    fn forget_save_reroll(&mut self) {
        self.reroll.take_if(|kept| kept.save.is_some());
    }

    pub fn leave_save(&mut self) {
        self.forget_save_reroll();
        if self.armed.is_some() {
            self.saves.clear();
            self.forget_save_damage();
        }
    }

    pub fn review_sync(&mut self) {
        self.amount.clear();
        self.saves.clear();
        self.reroll = None;
    }
}

/// An action as it was before a step or a review took it away.
#[derive(Clone, Debug)]
pub struct Cast {
    dock: Dock,
    selected: usize,
    also: BTreeSet<usize>,
    halved: BTreeSet<usize>,
}

pub(super) struct Interrupted {
    cast: Cast,
    round: u64,
    turn: usize,
    owners: Vec<(usize, String)>,
}

/// What a row's defences make of the damage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defended {
    pub words: String,
    pub damage: i64,
    /// The damage where a defence with a limit does not hold.
    pub otherwise: Option<i64>,
}

fn defended(entry: &Entry, kinds: &[(i64, Option<String>)]) -> Option<Defended> {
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

/// A row's menu: a question about the damage, or what the row can do now.
pub struct RowMenu {
    pub question: Option<String>,
    pub sections: Vec<(String, Vec<RowAction>)>,
}

#[derive(Clone, Debug)]
pub struct RowAction {
    pub words: String,
    /// The name for a screen reader, where the words alone do not say it.
    pub spoken: Option<String>,
    key: String,
    choice: RowChoice,
}

impl RowAction {
    pub fn press(&self, run: &mut Run) {
        if let Some(row) = run.row_of(&self.key) {
            run.row_choice(row, self.choice.clone());
        }
    }

    pub fn is_counter(&self) -> bool {
        matches!(self.choice, RowChoice::Counter(..))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowChoice {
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
    /// A press on the effect with this name.
    Counter(Counter, String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Counter {
    Spend,
    Recharge,
    Refill,
}

impl Counter {
    pub fn command(self, row: usize, at: usize) -> Command {
        match self {
            Self::Spend => Command::Spend(row, at),
            Self::Recharge => Command::Recharge(row, at),
            Self::Refill => Command::Refill(row, at),
        }
    }
}

fn counters(p: &Participant) -> Vec<(String, RowChoice)> {
    use super::effect::Time;
    let mut counters = Vec::new();
    for condition in &p.conditions {
        let name = condition.name();
        let mut add = |words: String, press| {
            counters.push((words, RowChoice::Counter(press, name.to_owned())));
        };
        match condition.time() {
            Some(Time::Uses { uses, left }) => {
                if left > 0 {
                    let words = format!("{name} · Spend one use ({left} of {uses} left)");
                    add(words, Counter::Spend);
                }
                if left < uses {
                    add(format!("Refill {name}"), Counter::Refill);
                }
            }
            Some(Time::Recharge { spent: false, .. }) => {
                add(format!("Mark {name} spent"), Counter::Recharge);
            }
            Some(Time::Recharge { spent: true, .. }) => {
                add(format!("Roll the recharge of {name}"), Counter::Recharge);
                add(format!("Mark {name} ready"), Counter::Refill);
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

fn damage_of(link: &RollLink) -> &[DamagePart] {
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

pub(super) fn damage_shares(command: &Command) -> Vec<(usize, i64)> {
    match command {
        Command::Damage(row, amount) => vec![(*row, *amount)],
        Command::Several(commands) | Command::FromSheets(commands) => {
            commands.iter().flat_map(damage_shares).collect()
        }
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
    pub fn amount(&self) -> &str {
        &self.dock.amount
    }

    /// The number that the DM typed before the keys for a note or an effect.
    pub fn take_note_prefix(&mut self) -> String {
        if self.dock.source != AmountSource::Typed {
            return String::new();
        }
        std::mem::take(&mut self.dock.amount)
    }

    pub fn armed(&self) -> Option<&Armed> {
        self.dock.armed.as_ref()
    }

    pub fn asking(&self) -> Option<&Asking> {
        self.dock.asking.as_ref()
    }

    /// A new question opens its menu once.
    pub fn take_ask_menu(&mut self) -> bool {
        self.dock.asking.is_some() && !std::mem::replace(&mut self.dock.asked, true)
    }

    pub fn cancel_question(&mut self) {
        self.dock.asking = None;
    }

    fn ask(&mut self, row: usize, roll: (Mode, bool), (question, choices): Question) {
        let (mode, inspired) = roll;
        self.dock.asked = false;
        self.dock.asking = Some(Asking {
            row,
            question,
            mode,
            inspired,
            choices,
        });
    }

    fn settle(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.error = Some(error);
        }
    }

    pub(super) fn badge(&mut self, row: usize, badge: impl Into<Badge>) {
        self.dock.badges.insert(row, badge.into());
    }

    pub fn hit_offer(&self) -> Option<&HitOffer> {
        let selected = self.rows().get(self.page.selected)?;
        self.dock.offer.as_ref().filter(|offer| {
            self.page.also.is_empty() && self.dock.amount.is_empty() && selected.key == offer.key
        })
    }

    pub fn edit_amount(&mut self, words: String) {
        if self.dock.amount == words {
            return;
        }
        let row = self.page.selected;
        let damage = Amount::read(&words).ok().and_then(Amount::damage);
        if damage.is_some()
            && self.page.also.is_empty()
            && self.takes_half(row)
            && self.save_caster().is_some()
        {
            self.page.mark_half(row, false);
        }
        self.dock.forget_defended();
        self.dock.amount = words;
        self.dock.source = AmountSource::Typed;
        (self.dock.refused, self.dock.offer) = (None, None);
    }

    pub fn copyable_roll(&self) -> Option<i64> {
        let roll = self.card_roll()?;
        let free = self.dock.amount.is_empty() && self.armed().is_none();
        (free && roll.total > 0 && matches!(roll.link, RollLink::Damage { .. }))
            .then_some(roll.total)
    }

    pub fn copy_roll(&mut self, total: i64, key: &str) {
        if let Some(row) = self.row_of(key)
            && self.copyable_roll() == Some(total)
        {
            self.select(row);
            self.dock.fill(total, AmountSource::Copied);
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    pub(super) fn forget_copy(&mut self) {
        if self.dock.source == AmountSource::Copied {
            self.dock.clear_amount();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn offer_for_test(&mut self, damage: i64) {
        self.offer(self.page.selected, damage, "Below AC");
    }

    fn offer(&mut self, row: usize, damage: i64, reason: &'static str) {
        let key = self.rows()[row].key.clone();
        self.dock.amount.clear();
        self.dock.offer = Some(HitOffer {
            key,
            damage,
            reason,
        });
    }

    pub fn take_hit_offer(&mut self) {
        if let Some(damage) = self.hit_offer().map(|offer| offer.damage) {
            self.dock.fill(damage, AmountSource::Action);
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
        row.filter(|row| *row < self.rows().len())
    }

    pub fn concentrate_on(&mut self, caster: usize, spell: &str) {
        if let Some(command) = self.concentration_command(caster, spell) {
            self.run_command(command);
        }
    }

    fn concentration_command(&self, caster: usize, spell: &str) -> Option<Command> {
        let p = self.rows().get(caster)?;
        (self.state.phase == Phase::Running && p.conc_spell() != Some(spell))
            .then(|| Command::Concentrate(caster, spell.to_owned()))
    }

    /// The first roll or save of a concentration spell casts it.
    fn cast_armed_spell(&mut self) {
        let waits = |armed: &&Armed| armed.concentrates && !armed.cast;
        let Some(armed) = self.armed().filter(waits) else {
            return;
        };
        let command = self.concentration_command(armed.actor, rolls::link_label(&armed.link));
        if command.is_none_or(|command| self.try_command(command)) {
            self.mark_cast();
        }
    }

    fn mark_cast(&mut self) {
        if let Some(armed) = &mut self.dock.armed {
            armed.cast = true;
        }
    }

    pub(super) fn apply_amount(&mut self, command: Command) -> Result<(), String> {
        let attack = |armed: &&Armed| match &command {
            Command::Damage(row, _) => armed.pending_attack(*row),
            _ => false,
        };
        let typed = self.dock.source == AmountSource::Typed;
        let Some(armed) = self.armed().filter(|_| typed).filter(attack) else {
            return self.apply(command);
        };
        let cast = self.concentration_command(armed.actor, rolls::link_label(&armed.link));
        self.apply(match cast {
            Some(cast) => Command::Several(vec![cast, command]),
            None => command,
        })?;
        self.mark_cast();
        Ok(())
    }

    pub fn arm(
        &mut self,
        actor: usize,
        link: RollLink,
        occurrence: Option<SpellOccurrence>,
        mode: Mode,
        inspired: bool,
    ) {
        self.interrupted = None;
        self.state.roll_results.clear();
        if self.page.selected != actor {
            self.select(actor);
        }
        if self.armed().is_some() || matches!(link, RollLink::SaveDc { .. }) {
            self.clear_targets();
            self.dock.aim();
        }
        self.forget_copy();
        let concentrates = occurrence.is_some_and(|occurrence| {
            if let Some(record) = self.actor_sheet(actor) {
                return crate::party::sheet_concentration(record, occurrence);
            }
            let mut chips = self.chips(actor).into_iter();
            chips.any(|chip| chip.spell_occurrence == Some(occurrence) && chip.concentration)
        });
        self.dock.saves.clear();
        self.dock.badges.clear();
        (self.dock.asking, self.dock.reroll) = (None, None);
        self.dock.armed = Some(Armed {
            actor,
            link,
            mode,
            inspired,
            damage: None,
            kinds: Vec::new(),
            occurrence,
            concentrates,
            cast: false,
        });
    }

    pub fn disarm(&mut self) {
        if self.save_caster().is_some() {
            self.end_cast();
        }
        (self.dock.armed, self.dock.asking, self.dock.offer) = (None, None, None);
    }

    pub fn roll_alone(
        &mut self,
        actor: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let mode = if inspired { Mode::Advantage } else { mode };
        let outcome = self.roll(actor, link, mode, (0, 0), inspired)?;
        if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            let key = self.rows()[actor].key.clone();
            self.badge(actor, &*first.headline());
            self.standalone = Some(StandaloneRoll::Card {
                key,
                roll: first.clone(),
            });
        }
        self.keep_for_reroll(actor, actor, outcome, None);
        Ok(())
    }

    fn roll(
        &mut self,
        actor: usize,
        link: &RollLink,
        mode: Mode,
        changes: (i64, i64),
        inspired: bool,
    ) -> Result<Outcome, String> {
        let who = self.rows()[actor].shown_name();
        let outcome = self.record(
            |random| rolls::make(&who, link, mode, changes, None, random),
            |outcome: &Outcome| spent_lines(&who, inspired, outcome.lines()),
        )?;
        if inspired {
            self.spend_inspiration(actor);
        }
        Ok(outcome)
    }

    /// Dice that no participant owns.
    pub fn roll_dice(&mut self, expression: &str) -> Result<(), String> {
        let link = RollLink::Dice {
            label: String::new(),
            dice: expression.to_owned(),
        };
        let rolled = self.record(
            |random| rolls::roll("DM", &link, Mode::Normal, 0, random),
            |rolled| vec![rolled.line()],
        )?;
        self.standalone = Some(StandaloneRoll::Dice(rolled));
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

    pub fn can_buy_advantage(&self, row: usize) -> bool {
        self.inspiration == Some(Inspiration::Advantage) && self.has_inspiration(row)
    }

    fn spend_inspiration(&mut self, row: usize) {
        let key = self.rows()[row].key.clone();
        self.spent_inspiration.insert(key);
        self.changed();
        self.settle_spent_inspiration();
    }

    fn keep_for_reroll(
        &mut self,
        actor: usize,
        shown: usize,
        outcome: Outcome,
        save: Option<(Armed, Vec<usize>)>,
    ) {
        let can = self.inspiration == Some(Inspiration::Reroll) && self.has_inspiration(actor);
        self.dock.reroll = can.then_some(Reroll {
            actor,
            shown,
            outcome,
            save,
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
        let (outcome, ..) = self.record(
            |random| rolls::reroll(&who, &kept.outcome, die, changes, random),
            |(outcome, old, new): &(Outcome, i64, i64)| {
                let mut lines = vec![format!(
                    "{who} expends inspiration to reroll a die: {old} becomes {new}."
                )];
                let changed = |new: &Option<Rolled>, old: &Option<Rolled>| {
                    new.as_ref().filter(|_| new != old).map(Rolled::line)
                };
                lines.extend(changed(&outcome.first, &kept.outcome.first));
                lines.extend(changed(&outcome.damage, &kept.outcome.damage));
                lines
            },
        )?;
        self.spend_inspiration(kept.actor);
        if kept.save.is_some() {
            self.show_save_damage(&outcome);
        } else if kept.shown != kept.actor {
            self.show_attack(kept.shown, &outcome);
        } else if let Some(first) = outcome.first.as_ref().or(outcome.damage.as_ref()) {
            let old = kept.outcome.first.as_ref().or(kept.outcome.damage.as_ref());
            if let Some(StandaloneRoll::Card { key, roll }) = &mut self.standalone
                && *key == self.state.participants[kept.actor].key
                && Some(&*roll) == old
            {
                *roll = first.clone();
            }
            self.badge(kept.shown, &*first.headline());
        }
        Ok(())
    }

    fn reroll_stands(&self, kept: &Reroll) -> bool {
        let Some((save, targets)) = &kept.save else {
            return true;
        };
        let same = |armed: &Armed| armed.actor == save.actor && armed.link == save.link;
        self.armed().is_some_and(same) && self.sorted_targets() == *targets
    }

    fn sorted_targets(&self) -> Vec<usize> {
        let mut rows = self.targets();
        rows.sort_unstable();
        rows
    }

    /// The row's own changes to attack and damage rolls.
    pub fn changes(&self, actor: usize) -> (i64, i64) {
        let changes = self.rows()[actor].changes.as_ref();
        changes.map_or((0, 0), |changes| {
            let bonus = |bonus: Option<i64>| bonus.unwrap_or(0);
            let own = &changes.overrides;
            (bonus(own.attack_bonus), bonus(own.damage_bonus))
        })
    }

    /// Roll and write the lines in the Log. Undo keeps a roll: its dice are gone from the cup.
    pub fn record<T>(
        &mut self,
        roll: impl FnOnce(&mut Random) -> Result<T, String>,
        lines: impl Fn(&T) -> Vec<String>,
    ) -> Result<T, String> {
        if self.ended() {
            return Err("This encounter has ended. Undo the ending to continue.".into());
        }
        let mut random = self.state.random.clone();
        let made = roll(&mut random)?;
        self.forget_copy();
        let lines = lines(&made);
        let steps = self.steps.iter_mut().map(|step| &mut step.state);
        for state in steps.chain([&mut self.state]) {
            state.log.extend(lines.iter().cloned());
            state.random = random.clone();
        }
        self.undone.clear();
        self.dm_steps += 1;
        self.dock.offer = None;
        self.changed();
        self.error = None;
        Ok(made)
    }

    pub fn panel_row(&self) -> usize {
        let actor = self.existing(self.armed().map(|armed| armed.actor));
        actor.unwrap_or(self.page.selected)
    }

    pub fn player(&self, row: usize) -> bool {
        let p = &self.rows()[row];
        p.side == "party" || super::is_player(p)
    }

    /// Use the armed action on a row. False when none is armed.
    pub fn target(&mut self, row: usize, mode: Option<Mode>) -> bool {
        let Some(armed) = self.armed().cloned() else {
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
            let words = "Player rolls · type the damage".to_owned();
            self.badge(
                row,
                Badge {
                    mode: Some(mode),
                    words,
                    ..Badge::default()
                },
            );
        } else {
            let rolled = self.attack(armed.actor, row, &armed.link, mode, false);
            self.settle(rolled);
        }
        true
    }

    pub fn row_menu(&self, index: usize) -> RowMenu {
        let name = self.rows()[index].shown_name();
        let bind = |(heading, items): (String, Vec<(String, RowChoice)>)| {
            let bind = |(words, choice): (String, RowChoice)| {
                let subject = match choice {
                    RowChoice::Counter(..) => Some(&name),
                    RowChoice::Save(_) | RowChoice::ConcSave(_) | RowChoice::Hit(_) => {
                        Some(&heading)
                    }
                    _ => None,
                };
                RowAction {
                    spoken: subject.map(|subject| format!("{subject} · {words}")),
                    key: self.rows()[index].key.clone(),
                    words,
                    choice,
                }
            };
            let items = items.into_iter().map(bind).collect();
            (heading, items)
        };
        if let Some(asking) = self.asking().filter(|asking| asking.row == index) {
            let choices = asking.choices.iter().enumerate();
            let choices = choices.map(|(at, (words, _))| (words.clone(), RowChoice::Damage(at)));
            let choices = choices
                .chain([("Cancel".to_owned(), RowChoice::Cancel)])
                .collect();
            return RowMenu {
                question: Some(asking.question.clone()),
                sections: vec![bind((String::new(), choices))],
            };
        }
        RowMenu {
            question: None,
            sections: self
                .row_menu_sections(index)
                .into_iter()
                .map(bind)
                .collect(),
        }
    }

    pub(super) fn row_choice(&mut self, row: usize, choice: RowChoice) {
        let saves = self.save_caster().is_some();
        let result = match choice {
            RowChoice::Cancel => return self.cancel_question(),
            RowChoice::Reroll(die) => self.reroll_with_inspiration(die),
            RowChoice::Defended(damage) => {
                if saves {
                    self.set_share(row, self.takes_half(row), Share::Defended(damage));
                } else {
                    self.dock.fill(damage, AmountSource::Action);
                    self.dock.refused = None;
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
            RowChoice::Counter(press, name) => {
                let conditions = &self.rows()[row].conditions;
                if let Some(at) = conditions.iter().position(|c| c.name() == name) {
                    self.run_command(press.command(row, at));
                }
                return self.follow_with_keyboard();
            }
            RowChoice::Damage(index) => match self.dock.asking.take() {
                Some(asking) if asking.row == row => self.answer(asking, index),
                _ => Ok(()),
            },
            RowChoice::Hit(hit) => {
                if self.armed().is_some_and(|armed| armed.pending_attack(row)) {
                    self.cast_armed_spell();
                    if !hit || self.page.selected != row {
                        self.aim(row);
                    }
                    self.badge(
                        row,
                        if hit {
                            "Hit · type the damage"
                        } else {
                            "Miss"
                        },
                    );
                }
                Ok(())
            }
            RowChoice::Save(made) if saves => {
                self.add_save_target(row);
                self.set_save(row, Save::Manual(made));
                Ok(())
            }
            RowChoice::Share(share) if saves && self.is_target(row) => {
                self.set_share(row, false, share);
                Ok(())
            }
            RowChoice::Share(_) | RowChoice::Save(_) => return,
            RowChoice::Roll(mode, inspired) => {
                let armed = self.armed().filter(|armed| armed.can_target(row));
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
                let verb = if player { "Roll for them" } else { "Roll" };
                let modes = rolls::mode_choices(verb, self.can_buy_advantage(armed.actor));
                let modes = modes.into_iter();
                items.extend(
                    modes.map(|(words, mode, inspired)| (words, RowChoice::Roll(mode, inspired))),
                );
                if armed.pending_attack(row) {
                    items.push(("Record hit".into(), RowChoice::Hit(true)));
                    items.push(("Record miss".into(), RowChoice::Hit(false)));
                }
            }
            _ => {}
        }
        items
    }

    fn row_menu_sections(&self, row: usize) -> Vec<(String, Vec<(String, RowChoice)>)> {
        let mut sections = Vec::new();
        let p = &self.rows()[row];
        let name = p.shown_name();
        if let Some(armed) = self.armed().filter(|armed| armed.can_target(row)) {
            let heading = match &armed.link {
                RollLink::SaveDc { label, ability, .. } => {
                    format!("{name}’s {ability} save against {label}")
                }
                link => format!("{} against {name}", rolls::link_label(link)),
            };
            sections.push((heading, self.armed_choices(armed, row)));
        }
        if let Some(kept) = self.dock.reroll.as_ref().filter(|kept| {
            let shown = match &kept.save {
                Some((_, targets)) => targets.contains(&row),
                None => kept.shown == row,
            };
            shown && self.reroll_stands(kept) && self.has_inspiration(kept.actor)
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
            let choices = match otherwise {
                Some(otherwise) => vec![
                    (
                        format!("Use {damage} {to}: it holds"),
                        RowChoice::Defended(damage),
                    ),
                    (
                        format!("Use {otherwise} {to}: it does not"),
                        RowChoice::Defended(otherwise),
                    ),
                ],
                None => vec![(format!("Use {damage} {to}"), RowChoice::Defended(damage))],
            };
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

    /// The damage parts that hold for all `rows`, or the question that only the DM can answer.
    fn damage_for(
        &self,
        link: &RollLink,
        mode: Mode,
        actor: usize,
        rows: &[usize],
    ) -> Result<Vec<DamagePart>, Question> {
        let parts = damage_of(link);
        let holds = |when: &When| {
            let mut rows = rows.iter();
            let mut answers = rows
                .by_ref()
                .map(|row| self.condition_holds(when, mode, actor, *row));
            let first = answers.next()??;
            answers.all(|answer| answer == Some(first)).then_some(first)
        };
        let conditions = dice_text::conditions(parts).into_iter();
        let unknown: Vec<&When> = conditions.filter(|when| holds(when).is_none()).collect();
        let settle = |yes: Option<&When>| {
            dice_text::resolve(parts, |when| holds(when).unwrap_or(Some(when) == yes))
        };
        let without = settle(None);
        if unknown.is_empty() {
            return Ok(without);
        }
        let sentence = |when: &When| {
            let text = when.text.trim();
            let start = text
                .get(..3)
                .filter(|start| start.eq_ignore_ascii_case("if "));
            let mut words = text[start.map_or(0, str::len)..].to_owned();
            if let Some(first) = words.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            words
        };
        let choice = |word: &str, parts: Vec<DamagePart>| {
            let dice = if parts.is_empty() {
                "no dice".to_owned()
            } else {
                rolls::parts_text(&parts)
            };
            (format!("{word} · {dice}"), parts)
        };
        if let [when] = unknown.as_slice() {
            let choices = vec![choice("Yes", settle(Some(when))), choice("No", without)];
            return Err((format!("{}:", sentence(when)), choices));
        }
        let mut question = "Which applies?".to_owned();
        let mut choices = Vec::new();
        for (letter, when) in ('A'..).zip(&unknown) {
            question.push_str(&format!("\n{letter}: {}", sentence(when)));
            choices.push(choice(&letter.to_string(), settle(Some(when))));
        }
        choices.push(choice("None", without));
        Err((question, choices))
    }

    fn answer(&mut self, asking: Asking, index: usize) -> Result<(), String> {
        let (Some(armed), Some((_, parts))) = (self.armed().cloned(), asking.choices.get(index))
        else {
            return Ok(());
        };
        if armed.saves() {
            return self.roll_save_damage(&armed, parts);
        }
        let link = with_damage(&armed.link, parts.clone());
        self.roll_attack(armed.actor, asking.row, &link, asking.mode, asking.inspired)
    }

    fn aim(&mut self, row: usize) {
        self.dock.aim();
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
        match self.damage_for(link, mode, actor, &[row]) {
            Ok(parts) => self.roll_attack(actor, row, &with_damage(link, parts), mode, inspired),
            Err(question) => {
                self.ask(row, (mode, inspired), question);
                Ok(())
            }
        }
    }

    fn roll_attack(
        &mut self,
        actor: usize,
        row: usize,
        link: &RollLink,
        mode: Mode,
        inspired: bool,
    ) -> Result<(), String> {
        let outcome = self.roll(actor, link, mode, self.changes(actor), inspired)?;
        if let Some(armed) = self.dock.armed.as_mut().filter(|_| inspired) {
            armed.inspired = false;
        }
        self.cast_armed_spell();
        self.show_attack(row, &outcome);
        self.keep_for_reroll(actor, row, outcome, None);
        Ok(())
    }

    fn show_attack(&mut self, row: usize, outcome: &Outcome) {
        self.aim(row);
        let armor = self.rows()[row].armor_class;
        let mut words = Vec::new();
        let mut doubt = None;
        if let Some(first) = &outcome.first {
            words.extend(first.natural_words().map(str::to_owned));
            words.push(match armor {
                Some(armor) => format!("{} vs AC {armor}", first.total),
                None => format!("{} to hit", first.total),
            });
            doubt = match (first.natural, armor) {
                (Some(20), _) => None,
                (Some(1), _) => Some("Natural 1"),
                (_, None) => Some("AC unknown"),
                (_, Some(armor)) => (first.total < armor).then_some("Below AC"),
            };
        }
        if let Some(damage) = &outcome.damage {
            let total = damage.total.max(0);
            if let Some(reason) = doubt {
                words.push(format!("if it hits, {total} damage"));
                self.offer(row, total, reason);
            } else {
                words.push(format!("{total} damage"));
                self.dock.amount = total.to_string();
            }
        }
        self.state.roll_results.remove(&row);
        let parts = rolls::plain::outcome_parts(outcome).into_iter();
        let hovers = parts.filter_map(|part| Some(format!("{}: {}", part.words, part.hover?)));
        let detail = hovers.collect::<Vec<_>>().join("\n");
        let kinds = outcome.damage.as_ref().map(|damage| damage.by_kind.clone());
        let badge = Badge {
            mode: None,
            words: words.join(" · "),
            detail: (!detail.is_empty()).then_some(detail),
            kinds: kinds.unwrap_or_default(),
        };
        self.badge(row, badge);
    }

    fn toggle_save_target(&mut self, row: usize, ability: &str, mode: Mode) {
        if !self.is_target(row) {
            self.add_save_target(row);
            self.roll_save(row, ability, mode);
            return;
        }
        if !self.page.remove_target(row) {
            self.clear_targets();
            if let Some(caster) = self.save_caster() {
                self.page.select_row(caster);
            }
            self.dock.leave_save();
        }
        (self.dock.refused, self.dock.offer) = (None, None);
        self.dock.saves.remove(&row);
        self.dock.badges.remove(&row);
        self.save_targets_changed();
    }

    fn add_save_target(&mut self, row: usize) {
        if self.is_target(row) {
            return;
        }
        if self.is_target(self.page.selected) {
            self.page.add_target(row);
        } else {
            self.page.select_row(row);
            self.page.focus = Some(FocusTarget::Amount);
        }
        self.dock.saves.insert(row, TargetSave::default());
        (self.dock.refused, self.dock.offer) = (None, None);
        self.save_targets_changed();
    }

    /// Damage with a condition holds for the targets that it was rolled for.
    fn save_targets_changed(&mut self) {
        self.dock.forget_save_reroll();
        let conditional = |armed: &Armed| !dice_text::conditions(damage_of(&armed.link)).is_empty();
        if !self.armed().is_some_and(conditional) {
            return self.refresh_save_damage();
        }
        if self.armed().is_some_and(|armed| armed.damage.is_some()) {
            self.dock.forget_defended();
            self.dock.forget_save_damage();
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
    ) -> Result<i64, String> {
        let save = RollLink::d20(D20::Save, bonus, ability);
        let name = self.rows()[row].shown_name();
        let rolled = self.record(
            |random| rolls::roll(&name, &save, mode, 0, random),
            |rolled: &Rolled| vec![rolled.line()],
        );
        Ok(rolled?.total)
    }

    fn roll_save(&mut self, row: usize, ability: &str, mode: Mode) {
        if let Some(bonus) = self.save_modifier(row, ability) {
            match self.save_roll(row, bonus, ability, mode) {
                Ok(total) => self.set_save(row, Save::Roll(total)),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn set_save(&mut self, row: usize, result: Save) {
        let Some(RollLink::SaveDc { success, dc, .. }) = self.armed().map(|a| &a.link) else {
            return;
        };
        let (half, share) = match (result.made(*dc), success) {
            (Some(false), _) => (false, Share::Full),
            (Some(true), OnSave::Half) => (true, Share::Full),
            (Some(true), OnSave::NoDamage) => (false, Share::Zero),
            _ => (false, Share::Decide),
        };
        self.resolve_save(row, TargetSave { result, share }, half);
    }

    pub(super) fn set_share(&mut self, row: usize, half: bool, share: Share) {
        let result = self.target_save(row).result;
        self.resolve_save(row, TargetSave { result, share }, half);
    }

    fn resolve_save(&mut self, row: usize, save: TargetSave, half: bool) {
        self.cast_armed_spell();
        self.dock.refused = None;
        self.dock.saves.insert(row, save);
        self.page.mark_half(row, half);
        self.refresh_save_damage();
    }

    fn target_save(&self, row: usize) -> TargetSave {
        self.dock.saves.get(&row).copied().unwrap_or_default()
    }

    pub(super) fn has_save(&self, row: usize) -> bool {
        self.dock.saves.contains_key(&row)
    }

    pub(super) fn fixed_damage(&self, row: usize) -> Option<i64> {
        self.save_caster()?;
        match self.target_save(row).share {
            Share::Zero => Some(0),
            Share::Defended(amount) => Some(amount),
            _ => None,
        }
    }

    fn save_question(&self, row: usize) -> Option<&'static str> {
        if self.save_caster().is_none() || !self.is_target(row) {
            return None;
        }
        let save = self.target_save(row);
        match (save.share, save.result) {
            (Share::Decide, Save::Pending) => Some("Save needed"),
            (Share::Decide, _) if self.has_save_amount() => Some("Saved · choose damage"),
            _ => None,
        }
    }

    pub(super) fn pending_save(&self) -> Option<String> {
        let mut targets = self.targets().into_iter();
        targets.find_map(|row| {
            let (name, question) = (self.rows()[row].shown_name(), self.save_question(row)?);
            Some(format!(
                "{name} · {question}. Right-click or press Shift+F10."
            ))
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
        match self.save_roll(row, bonus, "Constitution", Mode::Normal) {
            Ok(total) => self.run_command(Command::ConcSave(row, total >= i64::from(dc))),
            Err(error) => self.error = Some(error),
        }
    }

    pub fn target_mode(&self) -> Option<Mode> {
        let armed = self.armed()?;
        let badge = self.dock.badges.get(&self.page.selected);
        Some(badge.and_then(|badge| badge.mode).unwrap_or(armed.mode))
    }

    pub fn armed_view(&self) -> Option<ArmedView> {
        let armed = self.armed()?;
        let mut actions = Vec::new();
        let mut status = match &armed.link {
            RollLink::SaveDc {
                dc,
                success,
                damage,
                ..
            } => {
                let targets = self.targets();
                let half = *success == OnSave::Half;
                if !targets.is_empty() && !damage.is_empty() {
                    let rolled = armed.damage.is_some();
                    let roll = if rolled {
                        "Reroll damage"
                    } else {
                        "Roll damage"
                    };
                    actions.push((roll, ArmedAction::RollDamage));
                }
                if half && !self.dock.saves.is_empty() && targets.len() > 1 {
                    actions.push(("Half for those at or above DC", ArmedAction::HalfMade));
                }
                if targets.is_empty() {
                    "Click each target. Escape stops.".to_owned()
                } else {
                    let count = crate::design::count(targets.len(), "target", "targets");
                    let hint = if self.has_save_amount() {
                        self.save_hint(&targets, half, *dc, armed.damage)
                    } else if damage.is_empty() {
                        "Click more or stop.".to_owned()
                    } else {
                        "Click more or roll damage.".to_owned()
                    };
                    format!("{count}. {hint}")
                }
            }
            _ if self.player(armed.actor) => {
                if self.page.selected != armed.actor {
                    actions.push(("Roll for them", ArmedAction::RollForThem));
                }
                "Click a target, then type the player’s damage. Escape stops.".to_owned()
            }
            _ => {
                "Click a target to roll against it. Enter applies Amount. Escape stops.".to_owned()
            }
        };
        if let Some(HitOffer { reason, .. }) = self.hit_offer() {
            status = if self.page.lookup_open {
                format!("{reason}. Choose the damage to fill Amount, then press Enter.")
            } else {
                format!("{reason}. If it hits, press I to fill Amount, then Enter to apply damage.")
            };
        }
        if self.page.lookup_open || self.page.notes_open {
            status = status.replace("Escape stops.", "Choose Stop to finish.");
        }
        match self.target_mode() {
            Some(Mode::Advantage) => status.insert_str(0, "With advantage. "),
            Some(Mode::Disadvantage) => status.insert_str(0, "With disadvantage. "),
            _ => {}
        }
        actions.push(("Stop", ArmedAction::Stop));
        Some(ArmedView {
            link: armed.link.clone(),
            occurrence: armed.occurrence,
            status,
            actions,
        })
    }

    fn save_hint(&self, targets: &[usize], half: bool, dc: i64, total: Option<i64>) -> String {
        let amount = Amount::read(&self.dock.amount)
            .ok()
            .and_then(Amount::damage);
        let Some(amount) = amount else {
            return "Check Amount before applying damage.".into();
        };
        if let Some(question) = self.pending_save() {
            return question;
        }
        let each = "Enter applies the damage shown for each target.";
        if targets.iter().any(|&row| self.fixed_damage(row).is_some()) {
            return each.into();
        }
        if let &[row] = targets {
            let own = self.dock.source == AmountSource::Action;
            let halved = self.takes_half(row);
            return if halved && !own {
                let share = self.damage_share(row, amount);
                format!("Enter deals {share} damage (half).")
            } else if halved {
                "Enter applies half damage. Amount already includes it.".into()
            } else if own && Some(amount) == total {
                "Enter applies full damage to this target.".into()
            } else {
                "Enter applies Amount to this target.".into()
            };
        }
        let saved = |row: &&usize| self.target_save(**row).result.made(dc) == Some(true);
        let full = targets
            .iter()
            .filter(saved)
            .filter(|row| !self.takes_half(**row))
            .count();
        if half && full > 0 {
            return format!("Enter applies full damage to {full} who saved. Choose Half to reset.");
        }
        if self.page.halved.is_empty() {
            "Enter applies full damage to all targets.".into()
        } else {
            each.into()
        }
    }

    pub fn save_caster(&self) -> Option<usize> {
        let armed = self.armed().filter(|armed| armed.saves())?;
        Some(armed.actor)
    }

    pub(super) fn has_save_amount(&self) -> bool {
        let typed = self.dock.source == AmountSource::Typed && !self.dock.amount.trim().is_empty();
        let armed = self.armed().filter(|armed| armed.saves());
        armed.is_some_and(|armed| armed.damage.is_some() || typed)
    }

    pub fn armed_action(&mut self, action: ArmedAction) {
        let Some(armed) = self.armed().cloned() else {
            return;
        };
        let result = match action {
            ArmedAction::Stop => return self.disarm(),
            ArmedAction::HalfMade => {
                for row in self.targets() {
                    let result = self.target_save(row).result;
                    if result != Save::Pending {
                        self.set_save(row, result);
                    }
                }
                return;
            }
            ArmedAction::RollForThem => {
                let inspired = armed.inspired && self.can_buy_advantage(armed.actor);
                let mode = self.target_mode().unwrap_or(armed.mode);
                self.attack(armed.actor, self.page.selected, &armed.link, mode, inspired)
            }
            ArmedAction::RollDamage => self.save_damage(&armed),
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
                self.ask(first, (Mode::Normal, false), question);
                Ok(())
            }
        }
    }

    fn roll_save_damage(&mut self, armed: &Armed, parts: &[DamagePart]) -> Result<(), String> {
        if parts.is_empty() {
            self.dock.amount.clear();
            self.dock.reroll = None;
            if let Some(armed) = &mut self.dock.armed {
                armed.damage = None;
            }
            for row in self.targets() {
                self.badge(row, "No damage · see the text");
                self.state.roll_results.remove(&row);
            }
            return Ok(());
        }
        let link = RollLink::Damage {
            label: rolls::link_label(&armed.link).to_owned(),
            parts: parts.to_vec(),
        };
        let changes = self.changes(armed.actor);
        let outcome = self.roll(armed.actor, &link, Mode::Normal, changes, false)?;
        self.cast_armed_spell();
        self.show_save_damage(&outcome);
        let save = (armed.clone(), self.sorted_targets());
        self.keep_for_reroll(armed.actor, self.page.selected, outcome, Some(save));
        Ok(())
    }

    fn show_save_damage(&mut self, outcome: &Outcome) {
        let Some(rolled) = &outcome.damage else {
            return;
        };
        self.dock.forget_defended();
        self.dock.source = AmountSource::Action;
        for row in self.targets() {
            self.dock.badges.remove(&row);
            self.state.roll_results.remove(&row);
        }
        if let Some(armed) = &mut self.dock.armed {
            armed.damage = Some(rolled.total.max(0));
            armed.kinds = rolled.by_kind.clone();
        }
        self.refresh_save_damage();
    }

    /// Amount shows the damage of the one target, or the whole roll for several.
    fn refresh_save_damage(&mut self) {
        let Some(total) = self.armed().and_then(|armed| armed.damage) else {
            return;
        };
        if self.dock.source != AmountSource::Action {
            return;
        }
        let row = self.page.selected;
        let amount = if !self.page.also.is_empty() {
            total
        } else if let Some(fixed) = self.fixed_damage(row) {
            fixed
        } else if self.takes_half(row) {
            total / 2
        } else {
            total
        };
        self.dock.amount = amount.to_string();
        self.page.focus = Some(FocusTarget::Amount);
    }

    fn save_result(&self, row: usize, command: &Command) -> Option<String> {
        let RollLink::SaveDc { dc, .. } = &self.armed()?.link else {
            return None;
        };
        if !self.has_save_amount() || !self.is_target(row) {
            return None;
        }
        let mut shares = damage_shares(command).into_iter();
        let (_, share) = shares.find(|(target, _)| *target == row)?;
        let save = self.target_save(row);
        let mut words = match save.result.made(*dc) {
            Some(true) => format!("Saved · {share} damage"),
            Some(false) => format!("Failed · {share} damage"),
            None => format!("{share} damage"),
        };
        if matches!(save.share, Share::Defended(_)) {
            words.push_str(" (defence)");
        } else if self.takes_half(row) {
            words.push_str(" (half)");
        }
        Some(words)
    }

    pub(super) fn save_results(&self, command: &Command) -> Vec<(usize, String)> {
        let shares = damage_shares(command).into_iter();
        shares
            .filter_map(|(row, _)| Some((row, self.save_result(row, command)?)))
            .collect()
    }

    fn cast_now(&self) -> Cast {
        Cast {
            dock: Dock {
                asking: None,
                reroll: None,
                offer: None,
                refused: None,
                ..self.dock.clone()
            },
            selected: self.page.selected,
            also: self.page.also.clone(),
            halved: self.page.halved.clone(),
        }
    }

    /// The action that this step ends, so that Undo brings it back.
    pub(super) fn cast_for_step(
        &self,
        command: &Command,
        results: &[(usize, String)],
    ) -> Option<Cast> {
        let armed = self.armed()?;
        let applied = !results.is_empty() && armed.saves();
        let replaced = matches!(command, Command::Concentrate(caster, spell)
            if *caster == armed.actor
                && armed.concentrates
                && rolls::link_label(&armed.link) != spell);
        (applied || replaced).then(|| self.cast_now())
    }

    pub(super) fn interrupt_cast(&mut self) {
        let (Some(armed), Some(turn)) = (self.armed(), self.current()) else {
            return;
        };
        let rows = [turn, armed.actor, self.page.selected].into_iter();
        let rows = rows.chain(self.page.also.iter().copied());
        self.interrupted = Some(Interrupted {
            owners: rows
                .map(|row| (row, self.rows()[row].key.clone()))
                .collect(),
            cast: self.cast_now(),
            turn,
            round: self.state.round,
        });
    }

    fn resumable_cast(&self) -> Option<&Cast> {
        let pending = self.interrupted.as_ref()?;
        let same_turn = self.state.round == pending.round && self.current() == Some(pending.turn);
        let idle = self.armed().is_none() && self.amount().is_empty() && self.page.also.is_empty();
        let present = |(row, key): &(usize, String)| {
            let row = self.rows().get(*row);
            row.is_some_and(|p| p.present && p.key == *key)
        };
        (same_turn && idle && pending.owners.iter().all(present)).then_some(&pending.cast)
    }

    pub fn interrupted_action(&self) -> Option<String> {
        let armed = self.resumable_cast()?.dock.armed.as_ref()?;
        Some(format!("Resume {}", rolls::link_label(&armed.link)))
    }

    pub fn resume_action(&mut self) {
        if let Some(cast) = self.resumable_cast().cloned() {
            self.resume_cast(cast);
            self.page.show(super::Panel::Reference);
            self.page.scroll = true;
            self.follow_with_keyboard();
        }
    }

    pub(super) fn end_cast(&mut self) {
        let Some(actor) = self.armed().map(|armed| armed.actor) else {
            return;
        };
        self.dock.finish();
        self.clear_targets();
        if actor < self.rows().len() {
            self.page.select_row(actor);
        }
    }

    pub(super) fn resume_cast(&mut self, cast: Cast) {
        let actor = cast.dock.armed.as_ref().map(|armed| armed.actor);
        if self.existing(actor).is_none() || self.existing(Some(cast.selected)).is_none() {
            return;
        }
        self.interrupted = None;
        self.page.keyboard_row = None;
        self.dock = cast.dock;
        self.page
            .restore_targets(cast.selected, cast.also, cast.halved);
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

    /// The words of a save or a roll on this row.
    fn badge_words(&self, row: usize) -> Option<String> {
        let badge = self.dock.badges.get(&row);
        if let Some(words) = self.save_question(row).filter(|_| badge.is_none()) {
            return Some(words.into());
        }
        if self.has_save_amount() && self.is_target(row) {
            let amount = Amount::read(&self.dock.amount).ok()?.damage()?;
            return self.save_result(row, &self.amount_command(amount, Act::Damage));
        }
        let result = self.state.roll_results.get(&row);
        result.or(badge.map(|badge| &badge.words)).cloned()
    }

    pub fn row_badge_detail(&self, row: usize) -> Option<String> {
        let own = !self.state.roll_results.contains_key(&row)
            && !(self.has_save_amount() && self.is_target(row));
        self.dock.badges.get(&row).filter(|_| own)?.detail.clone()
    }

    pub fn row_chance(&self, row: usize) -> Option<String> {
        let armed = self.armed()?;
        let RollLink::D20 {
            what: D20::Attack,
            bonus,
            ..
        } = armed.link
        else {
            return None;
        };
        let p = &self.rows()[row];
        let used =
            self.state.roll_results.contains_key(&row) || self.dock.badges.contains_key(&row);
        if used || row == armed.actor || !p.present || self.player(armed.actor) {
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
        let damaged = |armed: &&Armed| armed.damage.is_some() && self.is_target(row);
        let Some(armed) = self.armed().filter(damaged) else {
            if self.state.roll_results.contains_key(&row) {
                return None;
            }
            return defended(&p.definition, &self.dock.badges.get(&row)?.kinds);
        };
        if self.dock.source != AmountSource::Action
            || self.target_save(row).share == Share::Zero
            || self.save_question(row).is_some()
        {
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
        Some(match self.target_save(row).result {
            Save::Pending => return None,
            Save::Manual(true) => "Save made".into(),
            Save::Manual(false) => "Save failed".into(),
            Save::Roll(total) if total >= dc => format!("Saved ({total})"),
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

    /// Concentrate on the next spell of the row in the panel.
    pub fn cast_next(&mut self) -> bool {
        let row = self.panel_row();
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
            self.arm(row, chip.link, chip.spell_occurrence, Mode::Normal, false);
        }
    }

    pub(super) fn forget_removed_rollers(&mut self) {
        let rows = self.rows().len();
        if self.armed().is_some_and(|armed| armed.actor >= rows) {
            self.end_cast();
        }
        self.dock.asking.take_if(|asking| asking.row >= rows);
        self.dock
            .reroll
            .take_if(|kept| kept.actor.max(kept.shown) >= rows);
        self.dock.badges.retain(|row, _| *row < rows);
        self.dock.saves.retain(|row, _| *row < rows);
        self.sheet_inspiration.retain(|row, _| *row < rows);
        let also = self.page.also.last().copied();
        let lost_target = self.page.selected.max(also.unwrap_or(0)) >= rows;
        if !self.page.keep_targets(rows) {
            self.dock.amount.clear();
            self.page.select_row(self.current().unwrap_or(0));
            self.end_cast();
        }
        if lost_target && self.save_caster().is_some() {
            self.save_targets_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Command, tests::started as live};
    use super::*;
    use splat::content::dice_text::DamagePart;

    fn live_actor() -> (Run, usize) {
        let run = live();
        let actor = run.current().unwrap();
        (run, actor)
    }

    fn live_with_targets() -> (Run, usize, Vec<usize>) {
        let (run, actor) = live_actor();
        (run, actor, other_rows(actor))
    }

    fn other_rows(actor: usize) -> Vec<usize> {
        (0..3).filter(|row| *row != actor).collect()
    }

    fn dex_save(label: &str, dice: &str, kind: &str) -> RollLink {
        RollLink::SaveDc {
            label: label.into(),
            ability: "Dexterity".into(),
            dc: 14,
            success: OnSave::Half,
            damage: vec![DamagePart {
                dice: dice.into(),
                kind: Some(kind.into()),
                when: None,
            }],
        }
    }

    fn death_glare() -> RollLink {
        let text = "Death Glare. Wisdom Saving Throw: DC 11, one Frightened creature. Failure: If the target has 20 Hit Points or fewer, it drops to 0 Hit Points. Otherwise, the target takes 13 (3d8) Psychic damage.";
        dice_text::find(text, "Death Glare")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::SaveDc { .. }).then_some(span.link))
            .unwrap()
    }

    #[track_caller]
    fn roll_damage(run: &mut Run, armed: &Armed, faces: impl IntoIterator<Item = u32>) {
        run.fixture_state().random = Random::controlled(faces);
        run.save_damage(armed).unwrap();
    }

    #[test]
    fn dock_moves_from_each_action() {
        let armed = || Armed {
            concentration: None,
            actor: 0,
            link: attack(),
            occurrence: None,
            mode: Mode::Normal,
            inspired: false,
            damage: None,
            kinds: vec![],
        };
        let question = || Asking {
            row: 1,
            mode: Mode::Normal,
            inspired: false,
            question: "Which damage?".into(),
            choices: vec![],
        };
        let fresh = Armed {
            actor: 2,
            ..armed()
        };
        let ask = Asking {
            row: 2,
            ..question()
        };
        let filled = DockState {
            action: Action::Idle,
            reroll: Some(Reroll {
                actor: 1,
                shown: 2,
                outcome: Outcome {
                    link: attack(),
                    first: None,
                    damage: None,
                },
                save: None,
            }),
            saves: BTreeMap::from([(
                1,
                TargetSave {
                    result: Save::Roll(15),
                    share: Share::Full,
                },
            )]),
            badges: BTreeMap::from([(1, Badge::from("Saved".to_owned()))]),
            amount: "9".into(),
            amount_source: AmountSource::Typed,
            amount_refused: Some(("9".into(), "Too much".into())),
            hit_offer: Some(HitOffer {
                key: "Guard".into(),
                damage: 7,
                reason: "Below AC",
            }),
        };
        let actor = armed();
        let armed = Action::Armed(actor.clone());
        let pending = Action::Question(actor.clone(), question(), Menu::Pending);
        let shown = Action::Question(actor.clone(), question(), Menu::Shown);
        let asking = Action::Question(actor.clone(), ask.clone(), Menu::Pending);
        // Start, ask, cancel, show, and whether Show opens the menu.
        for (start, asked, cancelled, opened, opens) in [
            (
                Action::Idle,
                Action::Idle,
                Action::Idle,
                Action::Idle,
                false,
            ),
            (
                armed.clone(),
                asking.clone(),
                armed.clone(),
                armed.clone(),
                false,
            ),
            (pending, asking.clone(), armed.clone(), shown.clone(), true),
            (shown.clone(), asking, armed, shown, false),
        ] {
            let idle = DockState {
                hit_offer: None,
                ..filled.clone()
            };
            let arm = DockState {
                action: Action::Armed(fresh.clone()),
                reroll: None,
                saves: BTreeMap::new(),
                badges: BTreeMap::new(),
                ..filled.clone()
            };
            let finish = DockState {
                saves: BTreeMap::new(),
                amount: String::new(),
                amount_source: AmountSource::Action,
                ..idle.clone()
            };
            for (change, expected, result) in [
                (Move::Arm(fresh.clone()), arm, false),
                (
                    Move::Ask(Some(ask.clone())),
                    DockState {
                        action: asked,
                        ..filled.clone()
                    },
                    false,
                ),
                (
                    Move::Ask(None),
                    DockState {
                        action: cancelled,
                        ..filled.clone()
                    },
                    false,
                ),
                (
                    Move::Show,
                    DockState {
                        action: opened,
                        ..filled.clone()
                    },
                    opens,
                ),
                (Move::Disarm, idle, false),
                (Move::Finish, finish, false),
                (Move::Turn, DockState::default(), false),
            ] {
                let mut dock = Dock::seeded(DockState {
                    action: start.clone(),
                    ..filled.clone()
                });
                let returned = dock.step(change);
                assert_eq!(
                    (&*dock, returned),
                    (&expected, result),
                    "dock moves from state {start:?}"
                );
            }

            // Check the whole dock after each move. Keep a refusal and an offer in
            // the fixture so that clearing either one by mistake is visible.
            for source in [
                AmountSource::Typed,
                AmountSource::Action,
                AmountSource::Copied,
            ] {
                for save_roll in [false, true] {
                    let action = |inspired, damage, kinds: Vec<(i64, Option<String>)>| {
                        let a = Armed {
                            inspired,
                            damage,
                            kinds,
                            ..actor.clone()
                        };
                        match start {
                            Action::Idle => Action::Idle,
                            Action::Armed(_) => Action::Armed(a),
                            Action::Question(_, _, Menu::Pending) => {
                                Action::Question(a, question(), Menu::Pending)
                            }
                            Action::Question(_, _, Menu::Shown) => {
                                Action::Question(a, question(), Menu::Shown)
                            }
                        }
                    };
                    let mut kept = filled.reroll.clone().unwrap();
                    kept.save = save_roll.then(|| (actor.clone(), vec![1]));
                    let before = DockState {
                        action: action(true, Some(9), vec![]),
                        amount_source: source,
                        reroll: Some(kept.clone()),
                        ..filled.clone()
                    };
                    let active = !matches!(start, Action::Idle);
                    let rolled = source == AmountSource::Action;
                    let typed = source == AmountSource::Typed;
                    let copied = source == AmountSource::Copied;
                    let empty = String::new();
                    let clear = DockState {
                        amount: empty.clone(),
                        ..before.clone()
                    };
                    let no_offer = DockState {
                        hit_offer: None,
                        ..before.clone()
                    };
                    let accepted = DockState {
                        amount_refused: None,
                        ..before.clone()
                    };
                    let applied = DockState {
                        amount_refused: None,
                        ..clear.clone()
                    };
                    let no_roll = DockState {
                        reroll: None,
                        ..before.clone()
                    };
                    let mut taken = None;
                    let mut number = String::new();
                    let mut reroll = None;
                    let check = |name: &str, change: Move<'_>, expected: DockState| {
                        let mut dock = Dock::seeded(before.clone());
                        let shown = dock.step(change);
                        assert_eq!(
                            (&*dock, shown),
                            (&expected, false),
                            "dock fields after {name} from {start:?}, {source:?}, save roll {save_roll}"
                        );
                    };

                    let after_question = if active {
                        Action::Armed(Armed {
                            inspired: true,
                            damage: Some(9),
                            ..actor.clone()
                        })
                    } else {
                        Action::Idle
                    };
                    check(
                        "take question",
                        Move::TakeQuestion(&mut taken),
                        DockState {
                            action: after_question,
                            ..before.clone()
                        },
                    );
                    check("take amount", Move::TakeAmount(&mut number), clear.clone());
                    check(
                        "take reroll",
                        Move::TakeReroll(&mut reroll),
                        no_roll.clone(),
                    );
                    assert_eq!(
                        (taken, number, reroll),
                        (
                            matches!(start, Action::Question(..)).then(question),
                            "9".to_owned(),
                            Some(kept.clone())
                        ),
                        "dock hands back the question, words and roll"
                    );

                    check("same words", Move::Edit("9".into()), before.clone());
                    check(
                        "edit",
                        Move::Edit("5".into()),
                        DockState {
                            amount: "5".into(),
                            amount_source: AmountSource::Typed,
                            amount_refused: None,
                            ..no_offer.clone()
                        },
                    );
                    check("clear", Move::ClearAmount, clear.clone());
                    check(
                        "refuse",
                        Move::Refuse("Wait".into()),
                        DockState {
                            amount_refused: Some(("9".into(), "Wait".into())),
                            ..before.clone()
                        },
                    );
                    check("applied", Move::Applied, applied.clone());
                    check(
                        "targets",
                        Move::TargetsChanged { fresh: false },
                        if typed {
                            accepted.clone()
                        } else {
                            applied.clone()
                        },
                    );
                    check(
                        "lookup",
                        Move::TargetsChanged { fresh: true },
                        applied.clone(),
                    );
                    check(
                        "copy",
                        Move::Copy(5),
                        DockState {
                            amount: "5".into(),
                            amount_source: AmountSource::Copied,
                            ..no_offer.clone()
                        },
                    );
                    check(
                        "forget copy",
                        Move::ForgetCopy,
                        if copied {
                            DockState {
                                amount_source: AmountSource::Action,
                                ..clear.clone()
                            }
                        } else {
                            before.clone()
                        },
                    );
                    let offer = HitOffer {
                        key: "Scout".into(),
                        damage: 5,
                        reason: "Below AC",
                    };
                    check(
                        "offer",
                        Move::Offer(offer.clone()),
                        DockState {
                            hit_offer: Some(offer),
                            ..clear.clone()
                        },
                    );
                    check("withdraw", Move::Withdraw, no_offer.clone());
                    let damage = DockState {
                        amount: "5".into(),
                        amount_source: AmountSource::Action,
                        ..no_offer.clone()
                    };
                    check("take offer", Move::TakeOffer(5), damage.clone());
                    check(
                        "defended",
                        Move::Defended(5),
                        DockState {
                            amount_refused: None,
                            ..damage
                        },
                    );
                    check(
                        "aim",
                        Move::Aim,
                        DockState {
                            amount_source: AmountSource::Action,
                            hit_offer: None,
                            ..applied
                        },
                    );
                    check(
                        "amount",
                        Move::Amount("5".into()),
                        DockState {
                            amount: "5".into(),
                            ..before.clone()
                        },
                    );
                    check(
                        "badge",
                        Move::Badge(1, "Hit".to_owned().into()),
                        DockState {
                            badges: BTreeMap::from([(1, "Hit".to_owned().into())]),
                            ..before.clone()
                        },
                    );
                    check("end reroll", Move::KeepReroll(&mut None), no_roll.clone());
                    kept.shown = 1;
                    check(
                        "keep reroll",
                        Move::KeepReroll(&mut Some(kept.clone())),
                        DockState {
                            reroll: Some(kept),
                            ..before.clone()
                        },
                    );
                    check(
                        "spent",
                        Move::SpentInspiration,
                        DockState {
                            action: action(false, Some(9), vec![]),
                            ..before.clone()
                        },
                    );
                    check(
                        "remove target",
                        Move::RemoveTarget(1),
                        DockState {
                            badges: BTreeMap::new(),
                            saves: BTreeMap::new(),
                            amount_refused: None,
                            ..no_offer
                        },
                    );
                    let targets = if save_roll {
                        no_roll.clone()
                    } else {
                        before.clone()
                    };
                    check(
                        "save targets",
                        Move::SaveTargets { conditional: None },
                        targets.clone(),
                    );
                    let lost_damage = DockState {
                        action: action(true, None, vec![]),
                        amount: if active && rolled { empty } else { "9".into() },
                        ..targets
                    };
                    check(
                        "conditional",
                        Move::SaveTargets {
                            conditional: Some(&[1]),
                        },
                        DockState {
                            badges: if active {
                                BTreeMap::new()
                            } else {
                                before.badges.clone()
                            },
                            ..lost_damage.clone()
                        },
                    );
                    check(
                        "leave save",
                        Move::LeaveSave,
                        DockState {
                            saves: if active {
                                BTreeMap::new()
                            } else {
                                before.saves.clone()
                            },
                            ..lost_damage
                        },
                    );
                    check(
                        "save",
                        Move::Save(
                            1,
                            TargetSave {
                                result: Save::Roll(3),
                                share: Share::Full,
                            },
                        ),
                        DockState {
                            saves: BTreeMap::from([(
                                1,
                                TargetSave {
                                    result: Save::Roll(3),
                                    share: Share::Full,
                                },
                            )]),
                            amount_refused: None,
                            ..before.clone()
                        },
                    );
                    check(
                        "no damage",
                        Move::NoDamage(&[1]),
                        DockState {
                            badges: BTreeMap::from([(
                                1,
                                "No damage · see the text".to_owned().into(),
                            )]),
                            action: action(true, None, vec![]),
                            reroll: None,
                            ..clear.clone()
                        },
                    );
                    let kinds = vec![(5, Some("Fire".into()))];
                    check(
                        "save damage",
                        Move::SaveDamage {
                            targets: &[1],
                            total: 5,
                            kinds: &kinds,
                        },
                        DockState {
                            action: action(true, Some(5), kinds.clone()),
                            amount_source: AmountSource::Action,
                            badges: BTreeMap::new(),
                            ..before.clone()
                        },
                    );
                    check(
                        "save amount",
                        Move::SaveAmount(4),
                        DockState {
                            amount: if rolled {
                                "4".into()
                            } else {
                                before.amount.clone()
                            },
                            ..before.clone()
                        },
                    );
                    let saves = BTreeMap::from([(
                        2,
                        TargetSave {
                            result: Save::Roll(16),
                            share: Share::Full,
                        },
                    )]);
                    let badges = BTreeMap::from([(2, "Miss".to_owned().into())]);
                    check(
                        "resume",
                        Move::Resume {
                            armed: fresh.clone(),
                            saves: saves.clone(),
                            badges: badges.clone(),
                            amount: "5".into(),
                            source: AmountSource::Action,
                        },
                        DockState {
                            action: Action::Armed(fresh.clone()),
                            saves,
                            badges,
                            amount: "5".into(),
                            amount_source: AmountSource::Action,
                            hit_offer: None,
                            ..no_roll.clone()
                        },
                    );
                    check("prune none", Move::Prune(3), before.clone());
                    check("prune shown", Move::Prune(2), no_roll.clone());
                    // The roller left, but the row the roll is shown on stays.
                    let mut gone = Dock::seeded(DockState {
                        reroll: Some(Reroll {
                            actor: 2,
                            shown: 1,
                            ..before.reroll.clone().unwrap()
                        }),
                        ..before.clone()
                    });
                    gone.step(Move::Prune(2));
                    assert_eq!(
                        &*gone, &no_roll,
                        "dock drops a roll whose roller left, from {start:?}, {source:?}, save roll {save_roll}"
                    );
                    check(
                        "prune all",
                        Move::Prune(1),
                        DockState {
                            saves: BTreeMap::new(),
                            badges: BTreeMap::new(),
                            ..no_roll
                        },
                    );
                    check(
                        "sync",
                        Move::ReviewSync,
                        DockState {
                            saves: BTreeMap::new(),
                            reroll: None,
                            ..clear
                        },
                    );
                }
            }
        }
    }

    fn attack() -> RollLink {
        RollLink::D20 {
            what: D20::Attack,
            bonus: 4,
            label: "Spear".into(),
            damage: vec![DamagePart {
                dice: "2d6+2".into(),
                kind: Some("Piercing".into()),
                when: None,
            }],
        }
    }

    fn ask(link: RollLink, roller: usize) -> Ask {
        Ask {
            intent: rolls::Intent::Action,
            link,
            occurrence: None,
            mode: Mode::Normal,
            roller: Some(roller),
            entry: rolls::RollSource::text("Guard"),
            inspired: false,
        }
    }

    /// Row `row` as a party member whose synced sheet says they have inspiration.
    fn inspired_player(run: &mut Run, row: usize) {
        run.fixture_row(row).side = "party".into();
        inspired_sync(run, row);
        assert!(run.inspiration.is_none() || run.has_inspiration(row));
    }

    /// A sync for `row` whose read says the character has inspiration.
    fn inspired_sync(run: &mut Run, row: usize) {
        use crate::combat_sync::{CombatSync, SyncState};
        let mut sync = CombatSync::simulated_state(SyncState::Matching, 7, 30, 0);
        sync.simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":true}),
        );
        run.syncs.insert(row, sync);
    }

    #[test]
    fn spent_inspiration_stays_with_the_run_until_the_sheet_shows_none() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fixture_row(0).side = "party".into();
        // No sync: the last read of the sheet says they have it.
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        assert!(!run.has_inspiration(0));
        let key = run.row(0).key.clone();
        assert!(run.spent_inspiration().contains(&key), "saved with the run");
        let dir = tempfile::tempdir().unwrap();
        let campaign = uuid::Uuid::new_v4();
        run.configure_storage(campaign, dir.path(), Default::default())
            .unwrap();
        run.save().unwrap();
        let reopened = Run::open(run.path().unwrap(), campaign).unwrap();
        assert!(
            reopened.spent_inspiration().contains(&key),
            "reopening keeps the pending spend"
        );
        // A read that still says they have it is older than the spend.
        run.note_sheet_inspiration(0, true);
        assert!(!run.has_inspiration(0));
        // The sheet caught up; a later grant counts again.
        run.note_sheet_inspiration(0, false);
        assert!(run.spent_inspiration().is_empty());
        run.note_sheet_inspiration(0, true);
        assert!(run.has_inspiration(0));
    }

    #[test]
    fn a_sync_that_starts_later_is_sent_the_spent_inspiration() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fixture_row(0).side = "party".into();
        run.note_sheet_inspiration(0, true);
        run.spend_inspiration(0);
        // The sync's first read still shows inspiration on the sheet.
        inspired_sync(&mut run, 0);
        assert!(
            !run.has_inspiration(0),
            "the run's spend wins over the read"
        );
        run.settle_spent_inspiration();
        let sync = &run.syncs()[&0];
        assert_eq!(sync.values()["inspiration"]["inspiration"], false);
        assert!(sync.dirty(), "the change waits to be sent");
        // A value that waits to be sent is not a confirmation: a run saved and reopened now
        // must still know the spend, or the old sheet would give the inspiration back.
        run.settle_spent_inspiration();
        run.settle_spent_inspiration();
        assert_eq!(run.spent_inspiration().len(), 1, "kept until confirmed");
        assert!(!run.has_inspiration(0));
        // D&D Beyond confirms that the sheet shows none.
        run.syncs.get_mut(&0).unwrap().simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":false}),
        );
        run.settle_spent_inspiration();
        assert!(run.spent_inspiration().is_empty(), "the sheet has it now");
    }

    fn log_has(run: &Run, words: &str) -> bool {
        run.state().log.iter().any(|line| line.contains(words))
    }

    fn check() -> RollLink {
        RollLink::d20(D20::Check, 2, "Strength")
    }

    #[test]
    fn without_an_inspiration_rule_nobody_has_inspiration() {
        let mut run = live();
        inspired_player(&mut run, 0);
        assert!(!run.has_inspiration(0));
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(!log_has(&run, "inspiration"));
    }

    #[test]
    fn a_rule_of_advantage_spends_inspiration_before_the_roll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Advantage);
        inspired_player(&mut run, 0);
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(log_has(&run, "expends inspiration for advantage"));
        assert!(log_has(&run, "2d20kh1"), "{:?}", run.state().log);
        assert!(!run.has_inspiration(0), "it is spent");
        assert!(run.dock.reroll.is_none(), "this rule has no reroll");
    }

    #[test]
    fn inspiration_pays_for_advantage_on_one_roll_of_an_armed_action() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Advantage);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        inspired_player(&mut run, actor);
        // The tile's menu: `Roll with inspiration (advantage)`.
        run.roll_link(Ask {
            mode: Mode::Advantage,
            inspired: true,
            ..ask(attack(), actor)
        });
        let advantage_rolls = |run: &Run| {
            run.state()
                .log
                .iter()
                .filter(|line| line.contains("2d20kh1"))
                .count()
        };
        let spends = |run: &Run| {
            run.state()
                .log
                .iter()
                .filter(|line| line.contains("expends inspiration"))
                .count()
        };
        run.target(others[0], None);
        run.armed_action(ArmedAction::RollForThem);
        assert_eq!((advantage_rolls(&run), spends(&run)), (1, 1));
        run.target(others[1], None);
        run.armed_action(ArmedAction::RollForThem);
        assert_eq!(
            (advantage_rolls(&run), spends(&run)),
            (1, 1),
            "the second attack has no advantage: {:?}",
            run.state().log
        );
    }

    #[test]
    fn a_rows_menu_rolls_a_targets_save_again_and_keeps_every_target() {
        let (mut run, actor, others) = live_with_targets();
        let save = fire_breath();
        // Targets with a stat block that has a Dexterity save to roll.
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fixture_state().participants[*row].definition = aboleth.clone();
        }
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        assert_eq!(run.dock.saves.len(), 2, "each new target rolls its save");
        let targets = |run: &Run| {
            let mut rows = run.targets();
            rows.sort_unstable();
            rows
        };
        assert_eq!(targets(&run), others);
        // The menu on each target, the dock's first one too, rolls one new save.
        for row in &others {
            let lines = run.log_len();
            run.row_choice(*row, RowChoice::Roll(Mode::Advantage, false));
            assert_eq!(targets(&run), others, "row {row} stays a target");
            assert_eq!(run.log_len(), lines + 1, "one new save");
            assert!(run.last_log().contains("2d20kh1"));
        }
        assert_eq!(run.dock.saves.len(), 2);
        // Click or Space removes the target and its save, including the last one.
        run.target(others[0], None);
        assert_eq!(targets(&run), vec![others[1]]);
        assert!(!run.dock.saves.contains_key(&others[0]));
        run.toggle_key_row_target();
        assert_eq!((targets(&run), run.page.selected), (vec![], actor));
    }

    /// A save armed by `actor` against the other two rows, which have a Dexterity save.
    fn armed_save(run: &mut Run, actor: usize) -> (Armed, Vec<usize>) {
        let others = other_rows(actor);
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fixture_state().participants[*row].definition = aboleth.clone();
        }
        let save = dex_save("Burning Hands", "3d6", "Fire");
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        (run.armed().cloned().unwrap(), others)
    }

    fn offers_reroll(run: &Run, row: usize) -> bool {
        run.row_menu_sections(row)
            .iter()
            .any(|(heading, _)| heading.starts_with("Inspiration"))
    }

    #[test]
    fn a_save_reroll_ends_when_its_action_stops_or_its_targets_change() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (armed, others) = armed_save(&mut run, actor);
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert!(offers_reroll(&run, others[0]) && offers_reroll(&run, others[1]));
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        // A target taken away: the roll was for both, so no row offers it now. Making it a
        // target again does not bring the roll back, by the menu or by the choice itself.
        let mut kept = run.dock.reroll.clone();
        run.target(others[0], None);
        assert!(!offers_reroll(&run, others[0]) && !offers_reroll(&run, others[1]));
        run.target(others[0], None);
        assert_eq!(run.sorted_save_targets(), others);
        assert!(!offers_reroll(&run, others[0]) && !offers_reroll(&run, others[1]));
        let lines = run.log_len();
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.log_len(), lines, "nothing rolls");
        assert!(run.has_inspiration(actor), "nothing was spent");
        // Stop, then select the caster: a reroll must not put the damage on the caster.
        run.dock.step(Move::KeepReroll(&mut kept));
        run.disarm();
        run.select(actor);
        assert!(!offers_reroll(&run, others[1]));
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.dock.badges.get(&actor), None);
        assert!(run.has_inspiration(actor), "nothing was spent");
    }

    #[test]
    fn a_grant_that_waits_to_be_sent_can_be_spent_only_once() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        run.fixture_row(0).side = "party".into();
        inspired_sync(&mut run, 0);
        // D&D Beyond confirms none; then the DM grants it here, and it waits to be sent.
        let sync = run.syncs.get_mut(&0).unwrap();
        sync.simulate_sheet(
            7,
            30,
            &serde_json::json!({"id":7,"canEdit":true,"removedHitPoints":0,"temporaryHitPoints":0,"deathSaves":{"successCount":0,"failCount":0},"conditions":[],"inspiration":false}),
        );
        sync.set_group("inspiration", serde_json::json!({"inspiration": true}));
        assert!(run.has_inspiration(0));
        run.spend_inspiration(0);
        run.settle_spent_inspiration();
        run.settle_spent_inspiration();
        assert!(!run.has_inspiration(0), "the grant was spent with it");
        assert_eq!(
            run.syncs()[&0].values()["inspiration"]["inspiration"],
            false
        );
    }

    #[test]
    fn amount_follows_the_targets_the_saves_and_the_half_marks() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 9);
        run.set_save_total(others[1], 14);
        assert_eq!(
            run.page.halved,
            &[others[1]].into(),
            "meeting the DC suffices"
        );
        roll_damage(&mut run, &armed, [1, 2, 3]);
        assert_eq!(run.dock.amount, "6");
        // The first target is taken away: the one left made its save, and takes half.
        run.target(others[0], None);
        assert_eq!(run.targets(), vec![others[1]]);
        assert_eq!(
            run.dock.amount, "3",
            "Enter applies Amount as it is to one target"
        );
        // Its save rolled again fails: the half mark from the save before goes.
        run.fixture_state().random = Random::controlled([1]);
        run.row_choice(others[1], RowChoice::Roll(Mode::Normal, false));
        assert!(run.save_on_row(others[1]).unwrap().1 < 14);
        assert!(!run.page.halved.contains(&others[1]));
        assert_eq!(run.dock.amount, "6");
        // With both targets again, `Half` marks only who is at or above the DC now.
        run.row_choice(others[0], RowChoice::Roll(Mode::Normal, false));
        run.set_save_total(others[0], 20);
        run.page.mark_half(others[1], true);
        run.half_made();
        assert_eq!(
            run.page.halved.iter().copied().collect::<Vec<_>>(),
            vec![others[0]]
        );
        // Applied damage is not put in Amount again by a later change of targets.
        run.play(Command::Damage(others[0], 3));
        run.dock.step(Move::ClearAmount);
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_save_with_no_success_rule_needs_a_ruling_before_applying_damage() {
        let (mut run, actor, others) = live_with_targets();
        let mut link = fire_breath();
        if let RollLink::SaveDc { success, .. } = &mut link {
            *success = OnSave::Unknown;
        }
        run.toggle_target(others[1]);
        run.roll_link(ask(link, actor));
        let before = health(&run);
        run.edit_amount("9".into());
        run.use_amount(super::super::dock::Press::Damage);
        assert_eq!(run.amount_refusal(), Some("Choose a target first."));
        assert_eq!(health(&run), before);
        let row = others[0];
        run.target(row, None);
        run.set_save_total(row, 20);
        assert_eq!(run.row_badge(row).as_deref(), Some("Saved · choose damage"));
        run.target(others[1], None);
        run.set_save_total(others[1], 18);
        assert!(run.page.halved.is_empty());
        run.use_amount(super::super::dock::Press::Enter);
        assert_eq!(
            health(&run),
            before,
            "unresolved saves block the whole step"
        );
        run.row_choice(others[1], RowChoice::Share(Share::Full));
        run.toggle_key_row_half();
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Saved · 4 damage (half)")
        );
        assert_eq!(health(&run), before);
        run.use_amount(super::super::dock::Press::Damage);
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Saved · 4 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Saved · 9 damage")
        );
        run.undo();
        assert_eq!(health(&run), before);
        assert!(run.takes_half(row));
        assert_eq!(run.dock.amount, "9");

        // One target leaves. The other keeps its half of the physical dice.
        run.target(others[1], None);
        assert!(
            run.targets() == [row]
                && run.amount() == "9"
                && run.row_badge(row).as_deref() == Some("Saved · 4 damage (half)")
                && run
                    .armed_view()
                    .unwrap()
                    .status
                    .contains("Enter deals 4 damage")
                && run
                    .target_hint(super::super::Panel::Conditions)
                    .is_some_and(|s| s.starts_with("Enter deals 4 damage")),
            "the survivor keeps half the typed total on the row, card and Conditions panel"
        );
        run.toggle_key_row_half();
        let full = run.row_badge(row);
        run.toggle_key_row_half();
        assert_eq!(
            (full.as_deref(), run.row_badge(row).as_deref()),
            (Some("Saved · 9 damage"), Some("Saved · 4 damage (half)")),
            "H switches the survivor to full damage and back without a roll"
        );
        run.row_choice(others[1], RowChoice::Save(false));
        assert_eq!(
            [row, others[1]].map(|r| run.row_badge(r)),
            [
                Some("Saved · 4 damage (half)".into()),
                Some("Failed · 9 damage".into())
            ],
            "adding a target back uses the original typed total"
        );
        run.target(others[1], None);
        run.enter();
        let mut expected = before;
        expected[row] = (Some(16), 0);
        assert_eq!(
            health(&run),
            expected,
            "only the survivor takes its four damage"
        );
    }

    #[test]
    fn ice_knife_can_include_its_caster_and_a_player_with_no_damage_on_success() {
        let (mut run, actor, others) = live_with_targets();
        let [player, failed] = [others[0], others[1]];
        inspired_player(&mut run, player);
        let mut link = dex_save("Ice Knife", "2d6", "Cold");
        if let RollLink::SaveDc { success, .. } = &mut link {
            *success = OnSave::NoDamage;
        }
        run.roll_link(ask(link, actor));
        run.target(actor, None);
        let choices = run.row_menu_sections(actor).remove(0).1;
        assert!(
            run.targets() == [actor]
                && run.row_badge(actor).as_deref() == Some("Save needed")
                && choices
                    .iter()
                    .any(|(_, choice)| *choice == RowChoice::Save(true))
                && !choices
                    .iter()
                    .any(|(_, choice)| matches!(choice, RowChoice::Roll(..))),
            "the caster alone has no Dexterity score and needs a manual save"
        );
        run.set_save_total(actor, 15);
        run.target(player, None);
        run.row_choice(failed, RowChoice::Save(false));
        let before = health(&run);
        run.edit_amount("9".into());
        run.enter();
        assert_eq!(
            (run.row_badge(player).as_deref(), health(&run)),
            (Some("Save needed"), before.clone()),
            "a missing save is not a full hit"
        );
        run.row_choice(player, RowChoice::Save(true));
        run.enter();
        let mut expected = before.clone();
        expected[failed] = (Some(11), 0); // 3 temporary HP absorb the first 3 of 9.
        assert_eq!(health(&run), expected, "only the failure takes damage");
        run.undo();
        assert_eq!(
            (
                health(&run),
                run.targets().len(),
                run.row_badge(player).as_deref()
            ),
            (before, 3, Some("Saved · 0 damage")),
            "Undo restores the mixed cast"
        );
        let absent = &mut run.fixture_state().participants[player];
        absent.present = false;
        absent.set_hp(None);
        let name = absent.shown_name();
        let before = health(&run);
        run.row_choice(player, RowChoice::Save(false));
        run.enter();
        assert_eq!(
            run.amount_refusal(),
            Some(format!("{name} · Set current HP first.").as_str()),
            "name the blocked target"
        );
        run.row_choice(player, RowChoice::Save(true));
        run.enter();
        assert_eq!(
            [player, failed].map(|row| health(&run)[row]),
            [(None, 3), (Some(11), 0)],
            "zero leaves unknown HP alone"
        );
        run.undo();
        assert_eq!(health(&run), before, "undo with an absent target");
        run.disarm();
    }

    #[test]
    fn a_step_that_applies_no_amount_and_a_typed_amount_leave_the_saves_damage_right() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 9);
        run.set_save_total(others[1], 15);
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3]);
        assert_eq!(run.dock.amount, "6");
        // A note is a step of the run, but it applies no amount.
        run.apply(Command::Note(actor, "Out of breath.".into()))
            .unwrap();
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "3", "the one target left made its save");
        // A step that is refused changes nothing either.
        assert!(run.apply(Command::Damage(99, 1)).is_err());
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "6");
        // An amount that the DM typed over the run's own stays through a change: the same
        // digits as the run's own too, which the DM cleared and typed again.
        run.dock.step(Move::ClearAmount);
        run.edit_amount("6".into());
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "6", "typed, so not made into 3");
        run.edit_amount("11".into());
        run.toggle_key_row_half();
        let half = run.row_badge(others[1]);
        run.row_choice(others[1], RowChoice::Share(Share::Full));
        let full = run.row_badge(others[1]);
        run.toggle_key_row_half();
        assert_eq!(
            (
                half.as_deref(),
                full.as_deref(),
                run.amount(),
                run.takes_half(others[1])
            ),
            (
                Some("Saved · 5 damage (half)"),
                Some("Saved · 11 damage"),
                "11",
                true
            ),
            "half and full use the edited amount even after an earlier roll"
        );
        run.dock.amount = "12".into();
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "12");
        // A new roll of the damage takes the place of a typed amount.
        roll_damage(&mut run, &armed, [1, 1, 1]);
        assert_eq!(run.dock.amount, "3");
        // Exhaustion is a batch of conditions: it applies no amount, so the damage stays.
        run.apply(Command::Several(vec![Command::Condition(
            actor,
            "Exhaustion 1".into(),
        )]))
        .unwrap();
        run.target(others[0], None);
        assert_eq!(run.dock.amount, "1", "half of 3 for the one target left");

        // Half on save also resets a success recorded from physical dice.
        let [manual, rolled] = [others[0], others[1]];
        run.row_choice(manual, RowChoice::Save(true));
        run.row_choice(manual, RowChoice::Share(Share::Full));
        run.set_save_total(rolled, 9);
        run.edit_amount("9".into());
        let before = health(&run);
        run.armed_action(ArmedAction::HalfMade);
        assert_eq!(
            [manual, rolled].map(|row| run.row_badge(row)),
            [
                Some("Saved · 4 damage (half)".into()),
                Some("Failed · 9 damage".into())
            ],
            "reset the recorded success only"
        );
        run.enter();
        assert_eq!(
            [manual, rolled].map(|row| health(&run)[row]),
            [(Some(16), 0), (Some(11), 0)],
            "apply the mixed shares"
        );
        run.undo();
        assert_eq!(health(&run), before, "undo both shares");
    }

    #[test]
    fn a_selection_by_the_keyboard_ends_the_saves_damage_and_its_reroll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (armed, others) = armed_save(&mut run, actor);
        run.target(others[1], None);
        assert_eq!(run.targets(), vec![others[0]]);
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert!(offers_reroll(&run, others[0]));
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        // The arrow keys select another row, then the first target again.
        run.select(others[1]);
        run.select(others[0]);
        assert_eq!(run.targets(), vec![others[0]], "the same targets as before");
        assert!(!offers_reroll(&run, others[0]));
        let lines = run.log_len();
        run.row_choice(others[0], RowChoice::Reroll(die));
        assert_eq!(run.log_len(), lines, "nothing rolls");
        assert!(run.has_inspiration(actor), "nothing was spent");
        // The damage is not put in Amount again for a row the keys selected.
        run.row_choice(others[0], RowChoice::Roll(Mode::Normal, false));
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_selection_by_the_keyboard_does_not_keep_damage_a_condition_settled() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let aboleth = std::sync::Arc::new(Entry::parse("Aboleth.md", source).unwrap());
        for row in &others {
            run.fixture_state().participants[*row].definition = aboleth.clone();
        }
        run.fixture_state().participants[others[0]].set_hp(Some(30));
        run.fixture_state().participants[others[1]].set_hp(Some(20));
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // The keys select the target that takes no damage; its save is rolled from its menu.
        run.select(others[1]);
        run.fixture_state().random = Random::controlled([10]);
        run.row_choice(others[1], RowChoice::Roll(Mode::Normal, false));
        assert!(run.dock.saves.contains_key(&others[1]), "its save rolled");
        assert_eq!(run.dock.amount, "", "the 9 was for the target before");
    }

    #[test]
    fn damage_that_a_condition_settled_is_rolled_again_for_new_targets() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        run.fixture_state().participants[others[0]].set_hp(Some(30));
        run.fixture_state().participants[others[1]].set_hp(Some(20));
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // The other target takes no damage by the condition, and the first is taken away:
        // the 9 was settled for the first, so it must not wait for Enter.
        run.target(others[1], None);
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.dock.badges.get(&others[0]), None);
        run.target(others[0], None);
        assert_eq!(run.targets(), vec![others[1]]);
        assert_eq!(run.dock.amount, "");
    }

    #[test]
    fn a_rule_of_reroll_rerolls_the_d20_after_the_roll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        inspired_player(&mut run, 0);
        // Asking for it before the roll does nothing under this rule.
        run.fixture_state().random = Random::controlled([3, 17]);
        run.roll_link(Ask {
            inspired: true,
            ..ask(check(), 0)
        });
        assert!(!log_has(&run, "expends"));
        assert_eq!(
            run.dock.badges.get(&0).map(|badge| badge.words.as_str()),
            Some("5 Strength check")
        );
        let kept = run.dock.reroll.clone().unwrap();
        assert_eq!(kept.shown, 0);
        let dice = kept.outcome.dice();
        assert_eq!(dice.len(), 1);
        assert_eq!(dice[0].0, "3 on the d20");
        run.row_choice(0, RowChoice::Reroll(dice[0].1));
        assert!(log_has(
            &run,
            "expends inspiration to reroll a die: 3 becomes 17."
        ));
        assert_eq!(
            run.dock.badges.get(&0).map(|badge| badge.words.as_str()),
            Some("19 Strength check")
        );
        assert!(!run.has_inspiration(0), "it is spent");
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_rule_of_reroll_rerolls_any_die_of_a_roll_made_for_a_player() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let target = (0..3).find(|row| *row != actor).unwrap();
        inspired_player(&mut run, actor);
        // An AC the roll meets, so its damage goes in Amount.
        run.fixture_row(target).armor_class = Some(5);
        run.roll_link(ask(attack(), actor));
        // A player's tile only targets; `Roll for them` rolls: d20 11, damage 1 and 5.
        run.target(target, None);
        assert!(run.dock.reroll.is_none());
        run.fixture_state().random = Random::controlled([11, 1, 5, 6]);
        run.row_choice(target, RowChoice::Roll(Mode::Normal, false));
        assert_eq!(run.dock.amount, "8");
        let words: Vec<String> = run
            .dock
            .reroll
            .as_ref()
            .unwrap()
            .outcome
            .dice()
            .into_iter()
            .map(|(words, _)| words)
            .collect();
        assert_eq!(
            words,
            [
                "11 on the d20",
                "1 on 2d6+2 piercing",
                "5 on 2d6+2 piercing"
            ]
        );
        let lines = run.log_len();
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[1].1;
        run.row_choice(target, RowChoice::Reroll(die));
        assert!(log_has(&run, "reroll a die: 1 becomes 6."));
        assert_eq!(run.log_len(), lines + 2, "only the damage is said again");
        assert_eq!(run.dock.amount, "13", "the new damage is in Amount");
        assert!(run.row_badge(target).unwrap().ends_with("13 damage"));
        assert!(!run.has_inspiration(actor));
    }

    #[test]
    fn a_players_target_keeps_its_mode_and_all_its_damage_dice() {
        let (mut run, actor, others) = live_with_targets();
        run.inspiration = Some(Inspiration::Reroll);
        inspired_player(&mut run, actor);
        let target = others[0];
        run.fixture_row(target).armor_class = Some(5);
        let mut link = attack();
        if let RollLink::D20 { damage, .. } = &mut link {
            damage[0].dice = "8d8".into();
            damage.push(DamagePart {
                dice: "1d6".into(),
                kind: Some("Fire".into()),
                when: None,
            });
        }
        run.roll_link(ask(link, actor));
        for (mode, notation) in [
            (Mode::Advantage, "2d20kh1"),
            (Mode::Disadvantage, "2d20kl1"),
        ] {
            run.target(target, Some(mode));
            run.fixture_state().random = Random::controlled([11, 13, 1, 2, 3, 4, 5, 6, 7, 8, 1, 6]);
            run.armed_action(ArmedAction::RollForThem);
            assert!(log_has(&run, notation), "takeover rolls {notation}");
        }
        let choice = run
            .row_menu_sections(target)
            .into_iter()
            .flat_map(|(_, items)| items)
            .find(|(words, _)| words == "1 on 1d6 fire")
            .expect("the last damage component")
            .1;
        run.row_choice(target, choice);
        assert_eq!(
            run.dock.amount, "42",
            "the last die changed from one to six"
        );
    }

    #[test]
    fn applied_damage_ends_the_chance_to_reroll() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let target = (0..3).find(|row| *row != actor).unwrap();
        inspired_player(&mut run, actor);
        // An AC every roll but a natural 1 meets, so its damage goes in Amount.
        run.fixture_row(target).armor_class = Some(1);
        run.fixture_state().random = Random::controlled([11, 1, 5, 6]);
        run.roll_link(ask(attack(), actor));
        run.target(target, None);
        run.row_choice(target, RowChoice::Roll(Mode::Normal, false));
        assert!(run.dock.reroll.is_some());
        // Enter applies the amount. A reroll after it would put damage in Amount again.
        let amount = run.dock.amount.parse().unwrap();
        run.play(Command::Damage(target, amount));
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_players_save_damage_can_reroll_a_die_for_all_of_its_targets() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        inspired_player(&mut run, actor);
        let save = dex_save("Burning Hands", "3d6", "Fire");
        run.roll_link(ask(save, actor));
        run.target(others[0], None);
        run.target(others[1], None);
        run.set_save_total(others[0], 15);
        run.set_save_total(others[1], 9);
        let armed = run.armed().cloned().unwrap();
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3, 6]);
        assert_eq!(run.dock.amount, "6");
        // Each target's row offers the one roll's dice.
        for row in &others {
            let sections = run.row_menu_sections(*row);
            let (_, items) = sections
                .iter()
                .find(|(heading, _)| heading.starts_with("Inspiration"))
                .expect("a reroll section");
            assert_eq!(items[0].0, "1 on 3d6 fire");
        }
        let die = run.dock.reroll.as_ref().unwrap().outcome.dice()[0].1;
        run.row_choice(others[1], RowChoice::Reroll(die));
        assert_eq!(run.dock.amount, "11");
        // Each row says what Enter gives it from the new amount.
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 5 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 11 damage")
        );
        assert_eq!(
            run.page.halved.iter().copied().collect::<Vec<_>>(),
            vec![others[0]],
            "the half marks stay"
        );
        let mut targets = run.targets();
        targets.sort_unstable();
        assert_eq!(targets, others, "the targets stay");
        assert!(!run.has_inspiration(actor));
    }

    fn bloodied_bite() -> RollLink {
        let text = "Melee Attack Roll: +4, reach 5 ft. Hit: 4 (1d4 + 2) Piercing damage, or 6 (1d8 + 2) Piercing damage if the target is Bloodied.";
        dice_text::find(text, "Bite")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::D20 { .. }).then_some(span.link))
            .unwrap()
    }

    #[test]
    fn a_condition_the_run_can_tell_picks_the_damage() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        run.roll_link(ask(bloodied_bite(), actor));
        run.target(target, None);
        assert!(log_has(&run, "1d4"), "{:?}", run.state().log);
        let max = run.row(target).max_hp.unwrap();
        run.fixture_row(target).set_hp(Some(max / 2));
        run.target(target, None);
        assert!(log_has(&run, "1d8"), "{:?}", run.state().log);
        assert!(run.asking().is_none());
    }

    #[test]
    fn a_condition_only_the_dm_knows_asks_before_the_roll() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let text = "Melee Attack Roll: +4, reach 5 ft. Hit: 9 (2d6 + 2) Bludgeoning damage, or 11 (2d8 + 2) Bludgeoning damage if the goat moved 20+ feet straight toward the target immediately before the hit.";
        let link = dice_text::find(text, "Ram")
            .into_iter()
            .find_map(|span| matches!(span.link, RollLink::D20 { .. }).then_some(span.link))
            .unwrap();
        run.roll_link(ask(link, actor));
        let lines = run.log_len();
        run.target(target, None);
        assert_eq!(run.log_len(), lines, "nothing rolls before the answer");
        let asking = run.asking().cloned().unwrap();
        assert_eq!(
            asking.question,
            "The goat moved 20+ feet straight toward the target immediately before the hit:"
        );
        assert_eq!(asking.choices[0].0, "Yes · 2d8+2 bludgeoning");
        assert_eq!(asking.choices[1].0, "No · 2d6+2 bludgeoning");
        run.row_choice(target, RowChoice::Damage(0));
        assert!(log_has(&run, "2d8"), "{:?}", run.state().log);
        assert!(run.asking().is_none());
        assert!(
            !run.dock.amount.is_empty() || run.hit_offer().is_some(),
            "the damage is in Amount, or offered when the total is short of the AC"
        );
    }

    #[test]
    fn the_chance_to_hit_counts_natural_ones_and_twenties_and_advantage() {
        for bonus in [-5, 0, 7] {
            for threshold in -2..=22 {
                let armor = bonus + threshold;
                let hits = |face: i64| face == 20 || (face != 1 && face + bonus >= armor);
                let mut single = 0;
                let mut higher = 0;
                let mut lower = 0;
                for first in 1..=20 {
                    single += i64::from(hits(first));
                    for second in 1..=20 {
                        higher += i64::from(hits(first.max(second)));
                        lower += i64::from(hits(first.min(second)));
                    }
                }
                for (mode, wins, outcomes) in [
                    (Mode::Normal, single, 20),
                    (Mode::Critical, single, 20),
                    (Mode::Advantage, higher, 400),
                    (Mode::Disadvantage, lower, 400),
                ] {
                    let expected = (100 * wins + outcomes / 2) / outcomes;
                    assert_eq!(
                        hit_chance(bonus, armor, mode),
                        expected,
                        "{mode:?}, bonus {bonus}, armor {armor}"
                    );
                }
            }
        }
        assert_eq!(
            [
                chance_words(hit_chance(14, 10, Mode::Advantage)),
                chance_words(hit_chance(4, 30, Mode::Disadvantage))
            ],
            [">99%", "<1%"]
        );
    }

    #[test]
    fn an_armed_attack_rolls_against_each_clicked_row_and_its_damage_fills_amount() {
        let (mut run, actor) = live_actor();
        run.roll_link(ask(attack(), actor));
        assert_eq!(run.panel_row(), actor);
        let target = (0..3).find(|row| *row != actor).unwrap();
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
        run.fixture_state().random = Random::controlled([20, 3, 4, 5, 6]);
        let steps = run.step_count();
        assert!(run.target(target, None));
        assert_eq!(run.step_count(), steps, "a roll is not an Undo step");
        assert_eq!(
            run.page.selected, target,
            "the target takes the dock's amount"
        );
        assert_eq!(run.panel_row(), actor, "the panel stays on the attacker");
        // A natural 20 doubles the dice and adds the bonus once.
        assert_eq!(run.dock.amount, "20");
        let armor = run.row(target).armor_class.unwrap();
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage"),
            "iter-19-R-ST2: the comparison stays beside the damage"
        );
        // Typed damage against a target that resists it: the row says so with the damage
        // after it, and its menu puts that in Amount; the DM decides. Another row's own
        // defence does not show here.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        let text = |words: &str| serde_yaml_ng::Value::String(words.into());
        super::super::tests::with_field(
            &mut run,
            other,
            "splat_creature",
            "resistances_text",
            text("Piercing"),
        );
        assert_eq!(run.defence(other), None, "no roll against it");
        super::super::tests::with_field(
            &mut run,
            target,
            "splat_creature",
            "resistances_text",
            text("Cold; Piercing"),
        );
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage · Resists piercing: 10")
        );
        assert!(run.row_menu_sections(target).contains(&(
            "Resists piercing".to_owned(),
            vec![("Use 10 in Amount".to_owned(), RowChoice::Defended(10))]
        )));
        // The same hit against a resistance with words that limit it: the row says them and
        // both numbers, never one as fact.
        super::super::tests::with_field(
            &mut run,
            target,
            "splat_creature",
            "resistances_text",
            text("Cold; Piercing damage from magic weapons"),
        );
        let limited = "Resists piercing from magic weapons";
        assert_eq!(
            run.row_badge(target).unwrap(),
            format!("Natural 20 · 24 vs AC {armor} · 20 damage · {limited}: 10 or 20")
        );
        assert!(run.row_menu_sections(target).contains(&(
            limited.to_owned(),
            vec![
                (
                    "Use 10 in Amount: it holds".to_owned(),
                    RowChoice::Defended(10)
                ),
                (
                    "Use 20 in Amount: it does not".to_owned(),
                    RowChoice::Defended(20)
                ),
            ]
        )));
        run.row_choice(target, RowChoice::Defended(10));
        assert_eq!(run.dock.amount, "10");
        run.dock.amount = "20".into();
        assert!(
            run.armed().is_some(),
            "the action stays armed for the next attack"
        );
        // One meaning per state: armed, a Ctrl+click rolls with disadvantage and adds no
        // target; with nothing armed, it adds a target and rolls nothing.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        let disadvantage = |run: &Run| {
            run.state()
                .log
                .iter()
                .filter(|line| line.contains("2d20kl1"))
                .count()
        };
        run.fixture_state().random = Random::controlled([2, 9, 3, 4, 5, 6]);
        run.row_click(other, super::super::view::RowClick::Ctrl);
        assert_eq!(disadvantage(&run), 1);
        assert!(
            run.page.also.is_empty(),
            "an armed Ctrl+click adds no target"
        );
        run.disarm();
        run.select(target);
        run.row_click(other, super::super::view::RowClick::Ctrl);
        assert_eq!(disadvantage(&run), 1, "an unarmed Ctrl+click rolls nothing");
        assert!(run.page.also.contains(&other));
        run.select(target);
        assert_eq!(run.panel_row(), target);
        run.play(Command::Next);
        assert!(run.dock.badges.is_empty() && run.armed().is_none());
    }

    #[test]
    fn a_save_applies_each_targets_damage_and_keeps_its_result() {
        let (mut run, actor) = live_actor();
        let save = fire_breath();
        run.roll_link(ask(save, actor));
        let others = other_rows(actor);
        run.target(others[0], None);
        run.target(others[1], None);
        let mut targets = run.targets();
        targets.sort_unstable();
        assert_eq!(targets, others);
        let [saved, failed] = [others[0], others[1]];
        run.set_save_total(saved, 15);
        run.set_save_total(failed, 9);
        let armed = run.armed().cloned().unwrap();
        assert_eq!(run.page.halved.iter().copied().collect::<Vec<_>>(), [saved]);
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(run.dock.amount, "10");
        let badges = |run: &Run| [saved, failed].map(|row| run.row_badge(row));
        let expected = [
            Some("Saved · 5 damage (half)".into()),
            Some("Failed · 10 damage".into()),
        ];
        assert_eq!(badges(&run), expected);
        // Each target's own defences against the save's typed damage, on its own share.
        let set_defence = |run: &mut Run, row, field, words: &str| {
            super::super::tests::with_field(run, row, "splat_creature", field, words.into());
        };
        let defences = [
            (saved, "resistances_text", "Fire"),
            (failed, "immunities_text", "Poison, Fire; Charmed"),
        ];
        for (row, field, words) in defences {
            set_defence(&mut run, row, field, words);
        }
        assert_eq!(
            badges(&run),
            [
                Some("Saved · 5 damage (half) · Resists fire: 2".into()),
                Some("Failed · 10 damage · Immune to fire: 0".into())
            ]
        );
        // A manual override changes the amount shown and its defence calculation together.
        let key = run.row(saved).key.clone();
        run.toggle_half(&key);
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 10 damage · Resists fire: 5")
        );
        run.edit_amount("13".into());
        assert_eq!(run.row_badge(saved).as_deref(), Some("Saved · 13 damage"));
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 10 damage · Resists fire: 5"),
            "the reroll keeps the DM’s mark and supplies new damage types"
        );
        run.half_made();
        for (row, field, _) in defences {
            set_defence(&mut run, row, field, "");
        }
        // What damage takes: temporary HP first, then HP.
        let hp = |run: &Run| {
            [saved, failed].map(|row| {
                let p = run.row(row);
                p.hp().unwrap() + p.temporary_hp
            })
        };
        // Temporary HP takes damage first: the row and the Log still name what the row took.
        run.fixture_row(saved).temporary_hp = 0;
        run.fixture_row(failed).temporary_hp = 3;
        let before = hp(&run);
        let log = run.log_len();
        // Enter: the dock applies Amount to its targets, then clears both.
        enter(&mut run);
        let after = hp(&run);
        assert_eq!(
            [before[0] - after[0], before[1] - after[1]],
            [5.min(before[0]), 10.min(before[1])],
            "each row loses its own amount"
        );
        assert_eq!(badges(&run), expected, "the result stays after Enter");
        let lines = run.state().log[log..].join("\n");
        assert!(
            lines.contains("5 damage applied;")
                && lines.contains("10 damage applied (3 absorbed by temporary HP)"),
            "the Log names each row's own amount, as the row does: {lines}"
        );
        // iter-19-R2-2: a later step on a target is not the save's result. The save's
        // damage is spent, so no row shows save words for it, and the first result stays.
        run.page.select_row(failed);
        run.dock.amount = "4".into();
        assert_eq!(
            badges(&run),
            expected,
            "typing an amount keeps both results"
        );
        run.play(Command::Damage(failed, 4));
        run.dock.step(Move::ClearAmount);
        assert_eq!(
            badges(&run),
            expected,
            "a later damage step keeps the save results"
        );
        run.page.select_row(actor);
        run.dock.amount = "4".into();
        assert_eq!(run.row_badge(actor), None, "no save words on another row");
        run.dock.step(Move::ClearAmount);

        run.undo();
        assert_eq!(badges(&run), expected);
        run.undo();
        assert_eq!(hp(&run), before, "Undo gives each row back its own HP");
        assert!(
            run.state().roll_results.is_empty(),
            "Undo takes the applied results with the step"
        );
        assert_eq!(
            run.dock.amount, "10",
            "the save's damage is in Amount again"
        );
        assert_eq!(
            badges(&run),
            expected,
            "the armed save previews its damage again"
        );

        // Choose a defence before adding a second target. It remains a row decision.
        set_defence(&mut run, saved, "resistances_text", "Fire");
        run.target(failed, None);
        let resist = |run: &Run| {
            run.row_menu_sections(saved)
                .into_iter()
                .flat_map(|(_, choices)| choices)
                .find(|(label, _)| label == "Use 2 for this target")
                .expect("offer the resistance")
                .1
        };
        run.row_choice(saved, resist(&run));
        run.row_choice(failed, RowChoice::Save(false));
        let defended = [
            Some("Saved · 2 damage (defence) · Resists fire: 2".into()),
            Some("Failed · 10 damage".into()),
        ];
        assert_eq!(badges(&run), defended, "adding a target keeps the defence");
        run.row_choice(saved, resist(&run));
        // A sync review interrupts both targets after the DM has chosen resistance.
        super::super::tests::linked(&mut run, actor, "11");
        run.syncs.insert(
            actor,
            crate::combat_sync::CombatSync::simulated_conflict(11, 10, 1),
        );
        assert_eq!(run.review_conflict(None), Some(actor), "review the caster");
        assert!(run.armed().is_none(), "review disarms the save");
        assert!(run.amount().is_empty(), "review clears the pending damage");
        run.resume_action();
        assert_eq!(badges(&run), defended, "Resume keeps each target’s defence");
        let log = run.log_len();
        run.enter();
        assert_eq!(
            hp(&run),
            [before[0] - 2, before[1] - 10],
            "apply the defence to one row"
        );
        let lines = run.state().log[log..].join("\n");
        assert!(
            lines.contains("2 damage applied;"),
            "log the resisted amount"
        );
        assert!(lines.contains("10 damage applied"), "log the other amount");
        run.undo();
        assert_eq!(
            (hp(&run), badges(&run)),
            (before, defended),
            "restore the defence"
        );
        run.edit_amount("14".into());
        assert_eq!(
            run.row_badge(saved).as_deref(),
            Some("Saved · 7 damage (half)"),
            "typed damage replaces the defence"
        );

        // A creature's listed spells that roll follow its own actions, in the panel, on the
        // action bar and by Ctrl+number, with its spell save DC. Druidcraft and Speak with
        // Animals roll nothing, and Longstrider has no save.
        run.disarm();
        let row = run.panel_row();
        let druid = "definitions/creatures/druid.md";
        let source = splat::content::definitions::source_file(druid).unwrap();
        let source = source.replacen(
            "1/Day Each: Animal Messenger",
            "1/Day Each: Thunderwave, Animal Messenger",
            1,
        );
        run.fixture_row(row).definition =
            std::sync::Arc::new(Entry::parse(druid, &source).unwrap());
        run.content = Some(std::sync::Arc::new(
            crate::lookup::ContentIndex::load(&[], None).unwrap(),
        ));
        let actions = run.chips(row);
        let labels: Vec<_> = actions.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Vine Staff +5",
                "Verdant Wisp +5",
                "Entangle DC 13",
                "Thunderwave DC 13",
                "Thunderwave DC 13",
                "Animal Messenger DC 13",
                "Moonbeam DC 13"
            ]
        );
        run.arm_by_number(4);
        assert_eq!(
            run.armed().map(|armed| &armed.link),
            Some(&RollLink::SaveDc {
                label: "Thunderwave".into(),
                ability: "Constitution".into(),
                dc: 13,
                success: OnSave::Half,
                damage: vec![DamagePart {
                    dice: "2d8".into(),
                    kind: Some("Thunder".into()),
                    when: None,
                }],
            })
        );

        let thunderwave = run.armed().unwrap().link.clone();
        let first = actions[3].spell_occurrence.unwrap();
        let last = actions[4].spell_occurrence.unwrap();
        assert_ne!(first, last);
        assert_eq!(run.armed().unwrap().occurrence, Some(first));
        run.arm_by_number(5);
        let second = run.armed().unwrap();
        assert_eq!(
            (&second.link, second.occurrence),
            (&thunderwave, Some(last))
        );
        let view = run.armed_view().unwrap();
        assert!(view.marks(&actions[4]) && !view.marks(&actions[3]));
        // A spell that needs concentration marks its caster, as a step with its own Undo;
        // Thunderwave needs none.
        let concentrating = |run: &Run| run.row(row).concentrates();
        assert!(!concentrating(&run), "Thunderwave needs no concentration");
        run.arm_by_number(7);
        assert!(!concentrating(&run), "arming Moonbeam does not cast it");
        run.row_choice(row, RowChoice::Save(true));
        assert!(concentrating(&run), "Moonbeam marks its caster");
        let name = run.row(row).name.clone();
        let on = |run: &Run| run.row(row).conc_spell().map(str::to_owned);
        assert_eq!(on(&run).as_deref(), Some("Moonbeam"));
        assert_eq!(
            run.undo_label(),
            format!("Undo: concentration on Moonbeam for {name}")
        );
        assert!(
            run.last_log().ends_with("Concentrating on Moonbeam."),
            "a Log line: {:?}",
            run.state().log.last()
        );
        // The same spell again is no step.
        let steps = run.step_count();
        run.arm_by_number(7);
        run.row_choice(row, RowChoice::Save(true));
        assert_eq!(run.step_count(), steps, "Moonbeam again is no step");
        // A hit owes a save; a second spell (a Cast) ends Moonbeam and its save, as one step.
        // Undo of an unrelated step after it leaves the second spell; Undo of the second
        // spell puts back Moonbeam with its save.
        let other = (0..run.participant_count()).find(|r| *r != row).unwrap();
        run.play(Command::Damage(row, 30));
        assert_eq!(run.row(row).conc_saves(), [15]);
        // Moonbeam is still armed: the Cast that ends it retires it in the same step.
        let moonbeam = run.armed().map(|armed| armed.occurrence);
        assert!(moonbeam.is_some(), "Moonbeam is armed");
        run.concentrate_on(row, "Hold Person");
        assert!(
            run.armed().is_none(),
            "the spell that ended is no longer armed"
        );
        assert_eq!(on(&run).as_deref(), Some("Hold Person"));
        assert!(
            run.row(row).conc_saves().is_empty(),
            "the first spell's save ends with it"
        );
        assert!(
            run.last_log()
                .ends_with("Concentration on Moonbeam ends. Concentrating on Hold Person."),
            "{:?}",
            run.state().log.last()
        );
        run.play(Command::Note(other, "Unrelated".into()));
        run.undo();
        assert!(run.row(other).notes.is_empty());
        run.undo();
        assert_eq!(
            on(&run).as_deref(),
            Some("Moonbeam"),
            "Undo puts back Moonbeam"
        );
        assert_eq!(
            run.armed().map(|armed| armed.occurrence),
            moonbeam,
            "Undo arms Moonbeam again"
        );
        assert_eq!(run.row(row).conc_saves(), [15]);
        run.play(Command::Concentration(row, false));
        // The end of concentration ends its spell: `Concentration::Off` has none.
        assert!(!concentrating(&run));
        run.row_choice(other, RowChoice::Save(true));
        assert!(
            !concentrating(&run),
            "a later target cannot restart a broken spell"
        );
        run.undo();
        run.undo();
        run.undo();
        assert!(!concentrating(&run));
        run.concentrate_on(row, "Hold Person");
        run.play(Command::Damage(row, 12));
        let before = run.state().log.clone();
        run.select(row);
        run.arm_by_number(7);
        run.disarm();
        assert_eq!(
            (&run.state().log, run.rows()[row].conc_saves()),
            (&before, &[10][..]),
            "Stop keeps the old spell and its save"
        );

        // The player rolls Vampiric Touch at the table. Keep the old spell and
        // its save until a hit, a miss or an applied amount commits the cast.
        let source = source.replace("Moonbeam", "Vampiric Touch");
        let caster = &mut run.fixture_state().participants[row];
        caster.definition = std::sync::Arc::new(Entry::parse(druid, &source).unwrap());
        caster.side = "party".into();
        let arm = |run: &mut Run| {
            run.select(row);
            run.arm_by_number(7);
            run.target(other, None);
        };
        arm(&mut run);
        run.edit_amount("9".into());
        run.disarm();
        assert_eq!(run.state().log, before, "typed damage and Stop do not cast");
        arm(&mut run);
        let old_hp = health(&run);
        let target = &mut run.fixture_state().participants[other];
        target.present = false;
        target.set_hp(None);
        run.edit_amount("9".into());
        run.enter();
        assert_eq!(run.state().log, before, "a refused hit does not cast");
        let target = &mut run.fixture_state().participants[other];
        target.present = true;
        target.set_hp(old_hp[other].0);
        run.enter();
        assert_eq!(
            on(&run).as_deref(),
            Some("Vampiric Touch"),
            "physical damage starts concentration"
        );
        assert_eq!(health(&run)[other], (Some(8), 0), "physical damage landed");
        run.undo();
        assert_eq!(
            (health(&run), run.rows()[row].conc_saves()),
            (old_hp, &[10][..]),
            "undo the whole physical hit"
        );
        for (words, badge) in [
            ("Record hit", "Hit · type the damage"),
            ("Record miss", "Miss"),
        ] {
            arm(&mut run);
            let choice = run
                .row_menu_sections(other)
                .remove(0)
                .1
                .into_iter()
                .find(|(label, _)| label == words)
                .expect("physical attack ruling")
                .1;
            run.row_choice(other, choice);
            assert_eq!(
                on(&run).as_deref(),
                Some("Vampiric Touch"),
                "{words} starts concentration"
            );
            assert_eq!(
                run.row_badge(other).as_deref(),
                Some(badge),
                "{words} shows the ruling"
            );
            run.undo();
            run.edit_amount("1".into());
            run.enter();
            assert_eq!(
                on(&run).as_deref(),
                Some("Hold Person"),
                "{words} respects Undo"
            );
            run.undo();
        }
    }

    fn fire_breath() -> RollLink {
        dex_save("Fire Breath", "4d6", "Fire")
    }

    #[track_caller]
    fn enter(run: &mut Run) {
        assert!(!run.dock.amount.is_empty(), "there is save damage to apply");
        run.use_amount(super::super::dock::Press::Enter);
        assert!(
            run.dock.amount.is_empty(),
            "Enter clears the applied amount: {:?}",
            run.error
        );
    }

    /// Each row's HP and temporary HP.
    fn health(run: &Run) -> Vec<(Option<i64>, i64)> {
        run.state()
            .participants
            .iter()
            .map(|p| (p.hp(), p.temporary_hp))
            .collect()
    }

    /// iter-20-R-FT1, and the transition table's save rows: arm, target, roll the damage,
    /// apply, Undo, apply again, next turn, and Undo of the turn.
    #[test]
    fn a_save_finishes_when_its_damage_applies_and_undo_arms_it_again() {
        let (mut run, actor, others) = live_with_targets();
        let (saved, failed) = (others[0], others[1]);
        run.roll_link(ask(fire_breath(), actor));
        run.target(saved, None);
        run.target(failed, None);
        run.set_save_total(saved, 15);
        run.set_save_total(failed, 9);
        let armed = run.armed().cloned().unwrap();
        run.half_made();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        let before = health(&run);
        let shown = [run.row_badge(saved), run.row_badge(failed)];
        assert_eq!(
            shown,
            [
                Some("Saved · 5 damage (half)".to_owned()),
                Some("Failed · 10 damage".to_owned())
            ]
        );
        assert!(run.armed_view().unwrap().status.starts_with("2 targets."));

        // Apply: one Undo step; the save is finished.
        let steps = run.step_count();
        enter(&mut run);
        let applied = health(&run);
        assert_eq!(run.step_count(), steps + 1);
        assert!(
            run.armed().is_none(),
            "iter-20-R-FT1: the save tile disarms"
        );
        assert_eq!(
            [run.save_on_row(saved), run.save_on_row(failed)],
            [None, None],
            "the rows show their AC again"
        );
        assert_eq!(
            [run.row_badge(saved), run.row_badge(failed)],
            shown,
            "each row keeps its result"
        );
        // Must stay true: the panel stays on the caster, and nothing waits on the dock.
        assert_eq!(run.panel_row(), actor);
        assert_eq!(run.targets(), vec![actor]);
        assert!(run.dock.amount.is_empty());

        // Undo: HP back, and the save is armed again as it stood, with its results.
        run.undo();
        assert_eq!(health(&run), before);
        assert!(run.state().roll_results.is_empty());
        let armed = run
            .armed()
            .expect("iter-20-R-FT1: Undo arms the save again");
        assert_eq!(armed.damage, Some(10));
        assert_eq!(run.dock.amount, "10");
        assert_eq!(run.save_on_row(saved), Some(("DEX".to_owned(), 15)));
        assert_eq!(run.save_on_row(failed), Some(("DEX".to_owned(), 9)));
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);
        let view = run.armed_view().unwrap();
        assert!(view.status.starts_with("2 targets."), "{}", view.status);
        assert!(
            view.actions
                .iter()
                .any(|(_, action)| *action == ArmedAction::RollDamage)
        );
        assert_eq!(run.panel_row(), actor);

        // Redo: the run is as the step left it, Amount and the targets too, so Enter after it
        // damages no one. Undo then arms the save again, as the first time.
        run.redo();
        assert_eq!(health(&run), applied);
        assert!(run.armed().is_none());
        assert_eq!(run.panel_row(), actor);
        assert_eq!(run.targets(), vec![actor]);
        assert!(
            run.dock.amount.is_empty(),
            "Redo spends the damage in Amount"
        );
        run.use_amount(super::super::dock::Press::Enter);
        assert_eq!(health(&run), applied, "Enter after Redo damages no one");
        run.undo();
        assert_eq!(health(&run), before);
        assert_eq!(run.dock.amount, "10");

        // Apply again: the same amounts, and the save finishes again.
        enter(&mut run);
        assert_eq!(health(&run), applied);
        assert!(run.armed().is_none());
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);

        // Next turn: the results go. Undo of the turn brings back the applied results, which
        // belong to the step, but not the armed save.
        run.play(Command::Next);
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], [None, None]);
        run.undo();
        assert_eq!([run.row_badge(saved), run.row_badge(failed)], shown);
        assert!(run.armed().is_none());
        // Undo of the damage step after that arms the save again, once.
        run.undo();
        assert!(run.armed().is_some());

        run.redo();
        let before = run.state().clone();
        run.reconcile_sync_history(&before, &[failed], &[]);
        assert!(
            run.casts.is_empty(),
            "a sheet update retires the dropped save"
        );
    }

    /// The transition table's attack rows: roll, apply, the next target, Stop, the next
    /// action, and next turn.
    #[test]
    fn an_attacks_results_end_with_the_next_action_or_turn_and_not_with_stop() {
        let (mut run, actor, others) = live_with_targets();
        // X4, review of PR 292: a recharge roll's result, before the attack.
        run.apply(Command::Condition(actor, "Fire Breath recharge 5-6".into()))
            .unwrap();
        let at = run.row(actor).conditions.len() - 1;
        run.play(Command::Recharge(actor, at));
        run.fixture_state().random = Random::controlled([3]);
        run.play(Command::Recharge(actor, at));
        assert!(
            run.recharge_result()
                .is_some_and(|recharged| recharged.words.ends_with("still spent."))
        );
        run.roll_link(ask(attack(), actor));
        run.fixture_state().random = Random::controlled([12, 3, 4]);
        run.target(others[0], None);
        let first = run.row_badge(others[0]).unwrap();
        assert!(first.ends_with(" damage"), "{first}");
        // The attack is the next act: the recharge's die and footer line go with it.
        assert!(
            run.recharge_result().is_none() && run.dock_roll().is_none(),
            "{:?}",
            run.dock_roll()
        );
        // Apply: Undo has the step; the attack stays armed for the next target.
        enter(&mut run);
        assert!(run.armed().is_some());
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // The next target: its own result, and the first keeps its own.
        run.fixture_state().random = Random::controlled([15, 5, 6]);
        run.target(others[1], None);
        let second = run.row_badge(others[1]).unwrap();
        assert!(second.ends_with(" damage") && second != first, "{second}");
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // Undo of the apply: HP back, and a roll is history, so the results stay.
        run.undo();
        assert!(run.armed().is_some());
        assert_eq!(run.row_badge(others[0]).as_deref(), Some(first.as_str()));
        // Stop: disarmed, and the results stay until the next action or turn.
        run.disarm();
        assert!(run.armed().is_none());
        assert_eq!(run.row_badge(others[1]).as_deref(), Some(second.as_str()));
        // The next action: the results of the last one go.
        run.roll_link(ask(attack(), actor));
        assert!(run.row_badge(others[1]).unwrap().ends_with("% to hit"));
        run.fixture_state().random = Random::controlled([12, 3, 4]);
        run.target(others[0], None);
        // Next turn: disarmed, and no row keeps a result.
        run.play(Command::Next);
        assert!(
            run.amount().is_empty(),
            "rolled damage cannot follow the new turn"
        );
        assert!(run.armed().is_none());
        assert!((0..3).all(|row| run.row_badge(row).is_none()));
    }

    fn frost_breath() -> RollLink {
        dex_save("Frost Breath", "2d6", "Cold")
    }

    /// Save A applied to both others, then Next turn. Returns the row that is not the new
    /// actor, A's result on it, and the new actor.
    fn save_applied_then_next_turn(run: &mut Run) -> (usize, String, usize) {
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        run.roll_link(ask(fire_breath(), actor));
        for row in &others {
            run.target(*row, None);
            run.set_save_total(*row, 1);
        }
        let armed = run.armed().cloned().unwrap();
        roll_damage(run, &armed, [1, 1, 1, 1]);
        enter(run);
        let results = run.state().roll_results.clone();
        run.play(Command::Next);
        let actor = run.current().unwrap();
        let row = *others.iter().find(|row| **row != actor).unwrap();
        let result = results.get(&row).cloned().unwrap();
        assert!(run.row_badge(row).is_none(), "Next turn clears the rows");
        (row, result, actor)
    }

    /// Review repair 2, on the live path: save A applied, Next turn, save B armed and its
    /// damage rolled, then Undo of the turn brings A's applied result back into the state.
    /// B's target shows what Enter gives it now, not A's result.
    #[test]
    fn undo_of_the_turn_never_shows_an_older_result_over_a_new_saves_words() {
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(frost_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [6, 6]);
        assert_eq!(run.dock.amount, "12");
        run.undo();
        assert_eq!(
            run.state().roll_results.get(&row),
            Some(&older),
            "Undo of the turn brings A's applied result back into the state"
        );
        assert_eq!(
            run.row_badge(row).as_deref(),
            Some("Failed · 12 damage"),
            "B's target shows the Amount words, not A's {older:?}"
        );
    }

    /// Review repair 2: B's damage, rolled after Undo brought A's result back, takes that
    /// result off B's target, so it does not show again when B stops.
    #[test]
    fn a_new_saves_damage_takes_an_older_result_off_its_target() {
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(frost_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        run.undo();
        assert_eq!(run.state().roll_results.get(&row), Some(&older));
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [6, 6]);
        assert_eq!(run.row_badge(row).as_deref(), Some("Failed · 12 damage"));
        assert_eq!(run.state().roll_results.get(&row), None);
        run.disarm();
        assert_eq!(run.row_badge(row), None, "A's {older:?} does not come back");

        // Re-check finding 3: a rolled attack's dice belong to its own badge. Two rows show an
        // attack each, with its dice. A later result on the first row with the very same words
        // (a save's applied result) shows no attack dice; the second row keeps its own.
        let others: Vec<usize> = (0..run.participant_count())
            .filter(|other| *other != actor)
            .collect();
        let (first, second) = (others[0], others[1]);
        for target in [first, second] {
            let outcome = crate::rolls::make(
                "Rival",
                &attack(),
                Mode::Normal,
                (1, 0),
                None,
                &mut Random::controlled([10, 3, 3, 3, 3, 3]),
            )
            .unwrap();
            run.show_attack(target, &outcome);
        }
        let words = run.row_badge(first).unwrap();
        assert!(run.row_badge_detail(first).is_some(), "the attack's dice");
        run.fixture_state()
            .roll_results
            .insert(first, words.clone());
        assert_eq!(run.row_badge(first), Some(words), "the same words");
        assert_eq!(
            run.row_badge_detail(first),
            None,
            "a later result with equal words shows no attack's dice"
        );
        assert!(
            run.row_badge_detail(second).is_some(),
            "another row's attack keeps its own"
        );

        // Re-check 3: a save applied on two targets, Next turn, an attack armed, Undo of the
        // turn (the save's results come back), then the attack rolled on one target. That row
        // shows the attack with its dice and Amount its damage; the other keeps its save.
        let mut run = live();
        let (row, older, actor) = save_applied_then_next_turn(&mut run);
        run.roll_link(ask(attack(), actor));
        run.undo();
        let saved = run.state().roll_results.clone();
        assert_eq!(saved.get(&row), Some(&older), "Undo brings the save back");
        assert!(run.armed().is_some(), "the attack stays armed");
        run.fixture_state().random = Random::controlled([12, 3, 4, 3, 4]);
        run.row_choice(row, RowChoice::Roll(Mode::Normal, false));
        let shown = run.row_badge(row).unwrap();
        assert_ne!(shown, older, "the fresh attack, not the save: {shown}");
        assert!(
            shown.ends_with(&format!("{} damage", run.dock.amount)),
            "{shown}"
        );
        assert!(run.row_badge_detail(row).is_some(), "with its dice");
        let other = saved.keys().find(|other| **other != row).copied().unwrap();
        assert_eq!(
            run.row_badge(other),
            saved.get(&other).cloned(),
            "the other target keeps its save"
        );

        // #1089: arming takes the run's older results away. They are not saved
        // (`State::roll_results`), so arm, a step, Undo and Redo leave the file and the run the
        // same.
        let dir = tempfile::tempdir().unwrap();
        let campaign = uuid::Uuid::new_v4();
        let mut run = live();
        let actor = run.current().unwrap();
        let row = (0..3).find(|row| *row != actor).unwrap();
        run.roll_link(ask(fire_breath(), actor));
        run.target(row, None);
        run.set_save_total(row, 1);
        let armed = run.armed().cloned().unwrap();
        run.fixture_state().random = Random::controlled([1, 1, 1, 1]);
        run.save_damage(&armed).unwrap();
        enter(&mut run);
        run.configure_storage(campaign, dir.path(), Default::default())
            .unwrap();
        run.save().unwrap();
        let path = run.path().unwrap().to_path_buf();
        assert!(!run.state().roll_results.is_empty(), "the save's results");
        run.roll_link(ask(attack(), actor));
        assert!(run.state().roll_results.is_empty(), "arming took them away");
        run.play(Command::Damage(row, 1));
        run.save().unwrap();
        let state = |run: &Run| serde_json::to_value(run.state()).unwrap();
        let on_disk = |path: &std::path::Path| state(&Run::open(path, campaign).unwrap());
        run.undo();
        assert_eq!(
            on_disk(&path),
            state(&run),
            "after Undo, disk and memory agree"
        );
        run.redo();
        assert_eq!(
            on_disk(&path),
            state(&run),
            "after Redo, disk and memory agree"
        );
    }

    /// Review repair 3: Undo of a save's damage step arms the save again as it stood. A
    /// later action's result and its kept reroll were not part of it, and go.
    #[test]
    fn undo_of_a_saves_damage_takes_a_later_actions_result_and_reroll_away() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        let others = other_rows(actor);
        let (target, player) = (others[0], others[1]);
        inspired_player(&mut run, player);
        run.roll_link(ask(fire_breath(), actor));
        run.target(target, None);
        run.set_save_total(target, 1);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        let save_words = run.row_badge(target);
        assert!(save_words.is_some());
        enter(&mut run);
        // A later action: the player's attack, rolled for them against the caster.
        run.roll_link(ask(attack(), player));
        run.fixture_state().random = Random::controlled([12, 3, 4]);
        run.row_choice(actor, RowChoice::Roll(Mode::Normal, false));
        assert!(run.row_badge(actor).unwrap().ends_with(" damage"));
        assert!(offers_reroll(&run, actor));
        run.undo();
        assert!(
            run.armed()
                .is_some_and(|armed| matches!(armed.link, RollLink::SaveDc { .. }))
        );
        assert_eq!(run.row_badge(actor), None, "the attack's result goes");
        assert!(!offers_reroll(&run, actor), "its reroll goes");
        // Must stay true: the save's own target shows its words again.
        assert_eq!(run.row_badge(target), save_words);
    }

    /// The transition table's last rows, and the carried row-index limit: a result belongs to
    /// a participant. Rows only join at the end of the roster, so a move keeps each result on
    /// its own participant, and a row that Undo takes away takes its result and target too.
    #[test]
    fn a_result_stays_with_its_participant_when_rows_move_or_go() {
        let (mut run, actor) = live_actor();
        run.apply(Command::AddGroup(
            super::super::tests::guard_group("Tied", 2),
            Some(15),
        ))
        .unwrap();
        assert_eq!(run.participant_count(), 5);
        let (old, new) = ((0..3).find(|row| *row != actor).unwrap(), 3);
        let names = [old, new].map(|row| run.row(row).name.clone());
        run.roll_link(ask(fire_breath(), actor));
        run.row_choice(old, RowChoice::Save(false));
        run.row_choice(new, RowChoice::Save(false));
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        enter(&mut run);
        let results = [old, new].map(|row| run.row_badge(row).unwrap());
        // A move changes the order, not the rows: each result stays with its participant.
        let order = run.state().order.clone();
        run.play(Command::MoveArrivalBefore(new, 1));
        assert_ne!(run.state().order, order, "the arrival moved");
        for (at, row) in [old, new].into_iter().enumerate() {
            assert_eq!(run.row(row).name, names[at]);
            assert_eq!(run.row_badge(row).as_deref(), Some(results[at].as_str()));
        }
        // Undo the move, then the save's step: the save is armed again on both rows.
        run.undo();
        run.undo();
        assert!(run.page.also.contains(&new) || run.page.selected == new);
        assert!(run.row_badge(new).is_some());
        // Undo of the arrival takes its rows away, with the save's target and result there.
        run.undo();
        assert_eq!(run.participant_count(), 3);
        assert!(
            run.page
                .also
                .iter()
                .chain(run.page.halved)
                .all(|row| *row < 3)
        );
        assert!(
            run.dock
                .saves
                .keys()
                .chain(run.dock.badges.keys())
                .all(|row| *row < 3)
        );
        assert!(run.page.selected < 3);
        assert_eq!(run.row(old).name, names[0]);
        assert!(
            run.row_badge(old).is_some(),
            "the other target keeps its result"
        );
        // Amount names only rows that are still here.
        let amount = run.dock.amount.parse().unwrap();
        assert!(
            run.apply(run.amount_command(amount, super::super::dock::Act::Damage))
                .is_ok()
        );
        // If the first target leaves instead, the remaining target gets the exact share
        // it had in the preview. The caster cannot take the removed row's place.
        run.apply(Command::AddGroup(
            super::super::tests::guard_group("More", 2),
            Some(15),
        ))
        .unwrap();
        run.roll_link(ask(fire_breath(), actor));
        run.target(new, None);
        run.target(old, None);
        run.set_save_total(old, 20);
        let armed = run.armed().cloned().unwrap();
        roll_damage(&mut run, &armed, [1, 2, 3, 5]);
        assert_eq!(run.dock.amount, "11");
        run.undo();
        assert_eq!(run.page.selected, old);
        assert_eq!(run.targets(), [old]);
        assert_eq!(run.dock.amount, "5");
        assert_eq!(
            run.row_badge(old).as_deref(),
            Some("Saved · 5 damage (half)")
        );
    }

    #[test]
    fn a_lone_target_that_saves_is_given_its_half_and_its_row_says_so() {
        let (mut run, actor) = live_actor();
        let save = fire_breath();
        run.roll_link(ask(save, actor));
        let target = (0..3).find(|row| *row != actor).unwrap();
        run.target(target, None);
        run.set_save_total(target, 16);
        let armed = run.armed().cloned().unwrap();
        assert_eq!(run.row_badge(target), None, "no result before the damage");
        roll_damage(&mut run, &armed, [1, 2, 3, 4]);
        assert_eq!(run.dock.amount, "5");
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .contains("Enter applies half damage")
        );
        assert_eq!(
            run.row_badge(target).as_deref(),
            Some("Saved · 5 damage (half)")
        );
        // A DM who types another amount sees what Enter gives.
        run.toggle_key_row_half();
        assert_eq!(run.dock.amount, "10");
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 10 damage"));
        run.toggle_key_row_half();
        assert_eq!(run.dock.amount, "5");
        run.edit_amount("7".into());
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .contains("Enter applies Amount")
        );
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 7 damage"));
        run.apply(run.amount_command(7, super::super::dock::Act::Damage))
            .unwrap();
        run.dock.step(Move::ClearAmount);
        assert_eq!(run.row_badge(target).as_deref(), Some("Saved · 7 damage"));
        // A row outside the save's targets says nothing.
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        assert_eq!(run.row_badge(other), None);
    }

    #[test]
    fn an_attack_armed_with_advantage_states_its_mode_once_in_the_hint() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let mut advantage = ask(attack(), actor);
        advantage.mode = Mode::Advantage;
        run.roll_link(advantage);
        let view = run.armed_view().unwrap();
        assert!(
            view.status.starts_with("With advantage. Click a target"),
            "iter-19-R-FT2: {}",
            view.status
        );
        assert!(run.row_badge(target).unwrap().ends_with("% to hit"));
        let mut disadvantage = ask(attack(), actor);
        disadvantage.mode = Mode::Disadvantage;
        run.roll_link(disadvantage);
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .starts_with("With disadvantage. ")
        );
        // A plain roll names no mode.
        run.roll_link(ask(attack(), actor));
        assert!(
            run.armed_view()
                .unwrap()
                .status
                .starts_with("Click a target")
        );
    }

    #[test]
    fn an_attack_shows_its_total_against_the_rows_ac_with_no_verdict() {
        let (mut run, actor) = live_actor();
        let target = (0..3).find(|row| *row != actor).unwrap();
        let armor = run.row(target).armor_class.unwrap();
        run.roll_link(ask(attack(), actor));
        // Below the AC, at it, and a natural 1: each the same plain comparison, for the DM to
        // rule on. At or above the AC Amount gets the damage; short of it Amount stays empty,
        // so Enter deals nothing, and the dock offers the damage instead.
        for (face, meets) in [(armor - 5, false), (armor - 4, true), (1, false)] {
            run.fixture_state().random = Random::controlled([face as u32, 1, 1]);
            run.target(target, None);
            let badge = run.row_badge(target).unwrap();
            let condition = if meets { "" } else { "if it hits, " };
            assert!(
                badge.ends_with(&format!("{} vs AC {armor} · {condition}4 damage", face + 4))
                    && !badge.contains("Hits")
                    && !badge.contains("Misses"),
                "iter-19-R-ST2: {face}: {badge}"
            );
            if meets {
                assert_eq!((run.dock.amount.as_str(), run.hit_offer()), ("4", None));
            } else {
                assert_eq!(run.dock.amount, "", "{face}");
                assert_eq!(run.hit_offer().map(|offer| offer.damage), Some(4));
            }
        }
        assert!(run.armed_view().unwrap().status.starts_with("Natural 1."));
        // One press puts the offer in Amount; the offer then ends.
        run.take_hit_offer();
        assert_eq!((run.dock.amount.as_str(), run.hit_offer()), ("4", None));
        // The offer is its attack's: another act of the DM ends it.
        run.dock.step(Move::ClearAmount);
        run.fixture_state().random = Random::controlled([1, 1, 1]);
        run.target(target, None);
        assert!(run.hit_offer().is_some());
        let other = (0..3).find(|row| *row != actor && *row != target).unwrap();
        run.play(Command::Note(other, "Unrelated".into()));
        assert_eq!(run.hit_offer(), None);
        // One attack's damage lands on one participant. Miss, disarm, add another target, take
        // it back: the offer ended with the disarm and stays ended.
        let miss = |run: &mut super::Run| {
            run.roll_link(ask(attack(), actor));
            run.fixture_state().random = Random::controlled([1, 1, 1]);
            run.target(target, None);
            assert!(run.hit_offer().is_some());
        };
        let hps = |run: &super::Run| (run.row(target).hp(), run.row(other).hp());
        let enter = |run: &mut super::Run| {
            run.take_hit_offer();
            run.use_amount(super::super::dock::Press::Enter);
        };
        let before = hps(&run);
        miss(&mut run);
        run.disarm();
        assert_eq!(run.hit_offer(), None, "a disarm ends it");
        run.toggle_target(other);
        enter(&mut run);
        assert_eq!(hps(&run), before, "I and Enter after a disarm deal nothing");
        run.clear_targets();
        miss(&mut run);
        run.toggle_target(other);
        assert_eq!(run.hit_offer(), None, "another target ends it");
        run.toggle_target(other);
        assert_eq!(run.hit_offer(), None, "and it does not come back");
        enter(&mut run);
        assert_eq!(hps(&run), before);
        // Typed words, then deleted: the edit ended it.
        miss(&mut run);
        run.edit_amount("7".into());
        run.edit_amount(String::new());
        assert_eq!(run.hit_offer(), None, "an edit of Amount ends it");

        // An improvised participant can have HP but no AC.
        run.fixture_row(target).armor_class = None;
        run.fixture_state().random = Random::controlled([12, 1, 1]);
        run.target(target, None);
        run.use_amount(super::super::dock::Press::Enter);
        assert!(
            hps(&run) == before
                && run.amount().is_empty()
                && run.hit_offer().map(|offer| offer.damage) == Some(4)
                && run.armed_view().unwrap().status.starts_with("AC unknown."),
            "an ordinary attack with no AC waits for a ruling"
        );
        run.fixture_state().random = Random::controlled([20, 1, 1, 1, 1]);
        run.target(target, None);
        assert_eq!(run.amount(), "6", "a natural 20 needs no AC");
    }

    #[test]
    fn a_saves_damage_follows_its_condition_or_asks_when_the_targets_differ() {
        let link = death_glare();
        let (mut run, actor, others) = live_with_targets();
        run.roll_link(ask(link, actor));
        let armed = run.armed().cloned().unwrap();
        // One target above the limit: the damage rolls.
        run.fixture_state().participants[others[0]].set_hp(Some(30));
        run.target(others[0], None);
        roll_damage(&mut run, &armed, [2, 3, 4]);
        assert_eq!(run.dock.amount, "9");
        // At the limit or under it: no damage rolls, and the row says so.
        run.fixture_state().participants[others[0]].set_hp(Some(20));
        let lines = run.log_len();
        run.save_damage(&armed).unwrap();
        assert_eq!(run.log_len(), lines);
        assert_eq!(
            run.dock.amount, "",
            "the 9 from before must not wait for Enter"
        );
        assert_eq!(
            run.dock
                .badges
                .get(&others[0])
                .map(|badge| badge.words.as_str()),
            Some("No damage · see the text")
        );
        // Two targets that differ: one roll cannot be both, so the DM says.
        run.fixture_state().participants[others[1]].set_hp(Some(30));
        run.target(others[1], None);
        run.save_damage(&armed).unwrap();
        let asking = run.asking().cloned().unwrap();
        assert_eq!(asking.question, "The target has more than 20 Hit Points:");
        assert_eq!(asking.choices[0].0, "Yes · 3d8 psychic");
        assert_eq!(asking.choices[1].0, "No · no dice");
        run.fixture_state().random = Random::controlled([1, 1, 1]);
        run.row_choice(asking.row, RowChoice::Damage(0));
        assert_eq!(run.dock.amount, "3");
        assert!(run.asking().is_none());
    }

    // The next three tests are the reviewer's own probes of the merge with main's save results.

    #[test]
    fn a_target_added_after_the_roll_shows_what_enter_gives_it_not_an_older_result() {
        let (mut run, actor) = live_actor();
        let (armed, others) = armed_save(&mut run, actor);
        for row in &others {
            run.set_save_total(*row, 1);
        }
        run.fixture_state().random = Random::controlled([1, 2, 3]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "6");
        enter(&mut run);
        let later = *others
            .iter()
            .find(|row| **row != run.page.selected)
            .unwrap();
        assert_eq!(run.row_badge(later).as_deref(), Some("Failed · 6 damage"));
        // iter-20-R-FT1: the applied save is finished. Armed again, it starts afresh: the
        // applied result goes, and a target added after the new roll shows what Enter gives.
        assert!(run.armed().is_none());
        run.roll_link(ask(armed.link.clone(), actor));
        assert_eq!(run.row_badge(later), None, "the applied result goes");
        let first = *others.iter().find(|row| **row != later).unwrap();
        run.target(first, None);
        run.set_save_total(first, 1);
        run.fixture_state().random = Random::controlled([4, 4, 4]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "12");
        assert_eq!(
            run.row_badge(run.page.selected).as_deref(),
            Some("Failed · 12 damage")
        );
        run.fixture_state().random = Random::controlled([1]);
        run.target(later, None);
        assert_eq!(run.dock.amount, "12");
        assert!(
            run.save_results(&run.amount_command(12, super::super::dock::Act::Damage))
                .contains(&(later, "Failed · 12 damage".into()))
        );
        assert_eq!(
            run.row_badge(later).as_deref(),
            Some("Failed · 12 damage"),
            "the added target must show what Enter will apply"
        );
    }

    #[test]
    fn no_damage_takes_the_place_of_a_result_applied_before() {
        let link = death_glare();
        let (mut run, actor) = live_actor();
        let (_, others) = armed_save(&mut run, actor);
        run.roll_link(ask(link.clone(), actor));
        let target = others[0];
        run.fixture_row(target).set_hp(Some(25));
        run.row_choice(target, RowChoice::Save(false));
        run.fixture_state().random = Random::controlled([2, 3, 4]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "9");
        enter(&mut run);
        assert!(run.row(target).hp().unwrap() <= 20);
        assert!(run.row_badge(target).unwrap().contains("9 damage"));
        // iter-20-R-FT1: the applied save is finished; the DM arms it again at the target.
        assert!(run.armed().is_none());
        run.roll_link(ask(link, actor));
        run.target(target, None);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.dock.amount, "");
        assert_eq!(run.armed().unwrap().damage, None);
        assert_eq!(
            run.dock
                .badges
                .get(&target)
                .map(|badge| badge.words.as_str()),
            Some("No damage · see the text")
        );
        assert_eq!(
            run.row_badge(target).as_deref(),
            Some("No damage · see the text"),
            "the row must show the condition's new result"
        );
    }

    #[test]
    fn a_second_roll_and_a_reroll_keep_the_current_damage_and_the_half_marks() {
        let mut run = live();
        run.inspiration = Some(Inspiration::Reroll);
        let actor = run.current().unwrap();
        inspired_player(&mut run, actor);
        let (_, others) = armed_save(&mut run, actor);
        run.set_save_total(others[0], 15);
        run.set_save_total(others[1], 1);
        run.half_made();
        run.fixture_state().random = Random::controlled([1, 2, 3, 4, 4, 4, 6]);
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.armed().unwrap().damage, Some(6));
        run.armed_action(ArmedAction::RollDamage);
        assert_eq!(run.armed().unwrap().damage, Some(12));
        let kept = run.dock.reroll.as_ref().unwrap();
        assert_eq!(
            kept.save.as_ref().unwrap().0.damage,
            Some(6),
            "snapshot has old damage, intentionally not identity"
        );
        assert!(run.reroll_stands(kept));
        let die = kept.outcome.dice()[0].1;
        run.row_choice(others[0], RowChoice::Reroll(die));
        assert_eq!(run.armed().unwrap().damage, Some(14));
        assert_eq!(run.dock.amount, "14");
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 7 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 14 damage")
        );
        assert!(!run.has_inspiration(actor));
        let before: Vec<_> = others
            .iter()
            .map(|row| run.state().participants[*row].hp())
            .collect();
        enter(&mut run);
        assert!(
            run.armed().is_none(),
            "iter-20-R-FT1: the applied save is finished"
        );
        run.undo();
        assert_eq!(
            others
                .iter()
                .map(|row| run.state().participants[*row].hp())
                .collect::<Vec<_>>(),
            before
        );
        // The applied results go with their step; the save is armed again with the damage
        // it had, the rerolled 14, and each row says again what Enter gives it.
        assert!(run.state().roll_results.is_empty());
        assert_eq!(run.armed().unwrap().damage, Some(14));
        assert_eq!(
            run.row_badge(others[0]).as_deref(),
            Some("Saved · 7 damage (half)")
        );
        assert_eq!(
            run.row_badge(others[1]).as_deref(),
            Some("Failed · 14 damage")
        );
        // The reroll was spent, and a step ends a kept roll for good.
        assert!(run.dock.reroll.is_none());
    }

    #[test]
    fn a_check_rolls_at_once_onto_the_actors_row_and_a_save_falls_back_to_the_modifier() {
        let (mut run, actor) = live_actor();
        run.fixture_state().random = Random::controlled([12]);
        run.roll_link(ask(RollLink::d20(D20::Check, 2, "Dexterity"), actor));
        assert_eq!(
            run.dock
                .badges
                .get(&actor)
                .map(|badge| badge.words.as_str()),
            Some("14 Dexterity check")
        );
        assert!(run.armed().is_none());
        let source =
            splat::content::definitions::source_file("definitions/creatures/aboleth.md").unwrap();
        let entry = Entry::parse("Aboleth.md", source).unwrap();
        assert!(save_bonus(&entry, "Dexterity").is_some());
    }
}
