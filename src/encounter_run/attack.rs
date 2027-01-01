//! One attack: its target, its roll, whether it hits, and what Enter does next.
use super::dock::By;
use super::rolling::{Answers, damage_of};
use super::{FocusTarget, Run};
use crate::rolls::{self, ArmedAction, Mode, Natural, Outcome};

/// One press of an action makes one attack. A save stays at `Aim` until its damage is applied.
#[derive(Clone, Debug, Default)]
pub(super) enum Stage {
    /// A click on a row makes it the target.
    #[default]
    Aim,
    Rolled(Strike),
    /// Its damage is applied, or it has none. The panel keeps the card and the target.
    Done(usize),
}

/// The attack on one row, from its roll until its damage is applied.
#[derive(Clone, Debug, Default)]
pub struct Strike {
    pub(super) row: usize,
    /// How the DM clicked the row, for a player's attack that Splat rolls later.
    pub(super) mode: Option<Mode>,
    /// None: Splat does not know the armor class, or the player rolls.
    pub hit: Option<bool>,
    /// What the verdict comes from. None: the player rolls.
    pub total: Option<String>,
    /// The face of its die, when it is a natural 20 or a natural 1.
    pub natural: Option<i64>,
    /// How each number came to be.
    pub detail: Vec<String>,
    /// What it deals when it hits, and who gave that number.
    pub(super) damage: Option<(String, By)>,
    /// The answers that a hit asks for before its damage rolls.
    pub(super) asks: Answers,
}

impl Strike {
    /// The verdict, then the total that it comes from.
    pub fn words(&self) -> Vec<&str> {
        let verdict = self.hit.map(|hit| if hit { "Hit" } else { "Miss" });
        verdict.into_iter().chain(self.total.as_deref()).collect()
    }

    /// The DM types its damage: Splat did not roll it.
    pub fn typed(&self) -> bool {
        self.total.is_none() && self.hit != Some(false)
    }

    fn waits_for_answer(&self) -> bool {
        self.hit != Some(false) && self.damage.is_none() && !self.asks.is_empty()
    }
}

/// What Enter does. The button that does the same shows the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    Apply,
    Target(usize),
    RollDamage,
    /// The attack deals nothing.
    Pass,
    /// Marks the death save that the die gave.
    MarkSave,
}

impl Run {
    pub fn strike(&self) -> Option<&Strike> {
        match &self.armed()?.stage {
            Stage::Rolled(strike) => Some(strike),
            _ => None,
        }
    }

    fn strike_mut(&mut self) -> Option<&mut Strike> {
        match &mut self.dock.armed.as_mut()?.stage {
            Stage::Rolled(strike) => Some(strike),
            _ => None,
        }
    }

    /// The chance to reroll a die goes with the roll that was on screen.
    pub(super) fn set_stage(&mut self, stage: Stage) {
        if let Some(armed) = &mut self.dock.armed {
            (armed.stage, self.dock.reroll) = (stage, None);
        }
    }

    /// Another row ends an attack that is rolled or done.
    pub(super) fn leave_strike(&mut self, row: usize) {
        self.dock.armed.take_if(|armed| match &armed.stage {
            Stage::Aim => false,
            Stage::Rolled(strike) => strike.row != row,
            Stage::Done(_) => true,
        });
    }

    /// Whether a click on the row makes it a target of the armed action.
    pub fn aims(&self, row: usize) -> bool {
        self.armed()
            .is_some_and(|armed| armed.aims() && armed.can_target(row))
    }

    pub(super) fn show_attack(&mut self, row: usize, outcome: &Outcome, asks: Answers) {
        self.aim(row);
        self.natural = Natural::of(outcome.first.as_ref()).map(|natural| (natural, true));
        let armor = self.rows()[row].armor_class;
        let first = outcome.first.as_ref();
        // A natural 20 or 1 decides alone, whatever the total is.
        let total = first.map(|first| match (first.natural_words(), armor) {
            (Some(natural), _) => natural.to_owned(),
            (None, Some(armor)) => format!("{} vs AC {armor}", first.total),
            (None, None) => format!("{} to hit", first.total),
        });
        let hit = first.and_then(|first| match first.natural {
            Some(20) => Some(true),
            Some(1) => Some(false),
            _ => armor.map(|armor| first.total >= armor),
        });
        self.set_stage(Stage::Rolled(Strike {
            row,
            hit,
            total,
            natural: first.and_then(rolls::Rolled::natural_face),
            asks,
            ..Strike::default()
        }));
        self.deal_strike(outcome);
        self.ask_damage();
    }

    /// The damage of the attack rolled. A miss keeps it for the DM's ruling.
    pub(super) fn deal_strike(&mut self, outcome: &Outcome) {
        self.keep_kinds(outcome);
        let parts = rolls::plain::outcome_parts(outcome);
        let damage = outcome.damage.as_ref();
        let dealt = damage.map(|damage| (damage.total.max(0).to_string(), By::Roll));
        let Some(strike) = self.strike_mut() else {
            return;
        };
        strike.detail.extend(parts);
        strike.damage.clone_from(&dealt);
        if let Some((damage, by)) = dealt.filter(|_| strike.hit != Some(false)) {
            self.deal(damage, by);
        }
    }

    /// `Which applies?`, for a hit that has no damage before the answer.
    pub(super) fn ask_damage(&mut self) {
        let strike = self.strike().filter(|strike| strike.waits_for_answer());
        if let Some((row, asks)) = strike.map(|strike| (strike.row, strike.asks.clone())) {
            self.ask(row, asks);
        }
    }

    /// The DM answered. An answer with no dice leaves the hit without damage.
    pub(super) fn end_question_of_strike(&mut self) {
        if let Some(strike) = self.strike_mut() {
            strike.asks.clear();
        }
    }

    /// The armed action deals this number, in place of the one before.
    pub(super) fn deal(&mut self, damage: String, by: By) {
        self.end_own_number();
        self.begin_number(damage, by);
        self.dock.refused = None;
    }

    pub fn make_it(&mut self, hit: bool) {
        if let Some(strike) = self.strike() {
            self.rule_attack(strike.row, hit);
        }
    }

    /// The DM says if the attack on `row` hits. Its number goes with a miss and comes back with a
    /// hit, and its spell starts.
    pub(super) fn rule_attack(&mut self, row: usize, hit: bool) {
        if self.strike().is_none() {
            if self.page.selected != row {
                self.aim(row);
            }
            self.set_stage(Stage::Rolled(Strike {
                row,
                ..Strike::default()
            }));
        }
        self.cast_armed_spell();
        let number = self.own_number();
        let number = number.map(|it| (it.whole.clone(), it.by.left()));
        let Some(strike) = self.strike_mut().filter(|strike| strike.hit != Some(hit)) else {
            return;
        };
        strike.hit = Some(hit);
        if !hit {
            strike.damage = number.or(strike.damage.take());
            self.end_own_number();
        } else if number.is_none() {
            match strike.damage.clone() {
                Some((damage, by)) => self.deal(damage, by),
                None => self.ask_damage(),
            }
        }
        self.page.focus = Some(FocusTarget::Amount);
    }

    pub fn enter_does(&self) -> Option<Enter> {
        if !self.amount().is_empty() {
            return Some(Enter::Apply);
        }
        if self.death_save().is_some() {
            return Some(Enter::MarkSave);
        }
        let armed = self.armed()?;
        if let Some(strike) = self.strike() {
            let next = match strike.waits_for_answer() {
                true => Enter::RollDamage,
                false => Enter::Pass,
            };
            return (!strike.typed()).then_some(next);
        }
        if armed.saves() && !self.targets().is_empty() {
            let rolls = !damage_of(&armed.link).is_empty() && self.own_number().is_none();
            return rolls.then_some(Enter::RollDamage);
        }
        let row = self.key_row();
        (row != armed.actor).then_some(Enter::Target(row))
    }

    pub fn enter(&mut self) {
        match self.enter_does() {
            Some(Enter::Apply) => self.use_amount(None),
            Some(Enter::Target(row)) => {
                self.target(row, None);
            }
            Some(Enter::RollDamage) => self.armed_action(ArmedAction::RollDamage),
            Some(Enter::Pass) => self.end_cast(true),
            Some(Enter::MarkSave) => self.mark_death_save(),
            None => {}
        }
    }

    /// What happens to the creatures that the panel names, with the AC of the one that is attacked:
    /// `AC 13 · Bite by Cinder Wolf 1`.
    pub fn acted_on(&self) -> Option<String> {
        let actor = self.card_apart()?;
        let armed = self.dock.armed.as_ref()?;
        let action = rolls::link_label(&armed.link);
        let words = format!("{action} by {}", self.rows()[actor].shown_name());
        let one = !armed.saves() && self.several().is_none();
        let armor = self.rows()[self.page.selected].armor_class.filter(|_| one);
        Some(match armor {
            Some(armor) => format!("AC {armor} · {words}"),
            None => words,
        })
    }

    /// A repeat is for the last attack's single target. Never substitute the keyboard
    /// row or take the place of a number the DM is about to apply.
    fn repeatable(&self) -> Option<(&super::rolling::Armed, usize)> {
        let armed = self.dock.armed.as_ref()?;
        let Stage::Done(row) = armed.stage else {
            return None;
        };
        let ready = self.state.phase == super::Phase::Running
            && self.state.has(armed.actor)
            && self.state.has(row)
            && armed.can_target(row)
            && self.page.selected == row
            && self.page.also.is_empty()
            && self.amount().is_empty()
            && self.death_save().is_none();
        ready.then_some((armed, row))
    }

    pub fn again(&self) -> Option<(String, String)> {
        let (armed, row) = self.repeatable()?;
        let words = format!("{} again", rolls::link_label(&armed.link));
        Some((words, self.rows()[row].shown_name()))
    }

    pub(super) fn repeat(&mut self) -> Option<usize> {
        let (armed, row) = self.repeatable()?;
        self.arm(
            armed.actor,
            armed.link.clone(),
            armed.occurrence(),
            Mode::Normal,
            false,
        );
        Some(row)
    }

    pub fn attack_again(&mut self) {
        if let Some(row) = self.repeat() {
            self.target(row, None);
        }
    }
}
