//! A hero at 0 HP: what a death save says, what a hit adds, and the marks of both.
use super::dock::{Act, Amount, Applied, Number};
use super::rolling::Share;
use super::{Command, Phase, Run};
use crate::design::ResultOrder;
use crate::rolls::Rolled;

/// The last death save, until a step of the fight comes after it. Undo of its mark brings it back.
pub(super) struct Roll {
    key: String,
    pub rolled: Rolled,
    /// The counts at the roll. A sheet that brings others can have this save in them.
    counts: (u8, u8),
    after: Option<ResultOrder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Success,
    Failure,
    TwoFailures,
    Rises,
}

impl Fate {
    fn of(rolled: &Rolled) -> Self {
        match rolled.natural {
            Some(20) => Self::Rises,
            Some(1) => Self::TwoFailures,
            _ if rolled.total >= 10 => Self::Success,
            _ => Self::Failure,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Success => "Success",
            Self::Failure => "Failure",
            Self::TwoFailures => "2 failures",
            Self::Rises => "Back at 1 HP",
        }
    }
}

impl Run {
    /// A death save gets its answer and its mark on the card of one hero.
    pub fn answers_death_saves(&self) -> bool {
        self.state.phase == Phase::Running && self.several().is_none() && self.armed().is_none()
    }

    pub(super) fn keep_death_save(&mut self, row: usize, rolled: &Rolled) {
        let p = &self.rows()[row];
        self.dying = Some(Roll {
            key: p.key.clone(),
            rolled: rolled.clone(),
            counts: (p.successes, p.failures),
            after: self.next_step(false).map(|step| step.id),
        });
    }

    /// The death save that waits for its mark, while the panel names its hero.
    pub fn death_save(&self) -> Option<(Fate, &Rolled)> {
        let roll = self.dying.as_ref()?;
        let p = self.rows().get(self.page.selected)?;
        let now = self.next_step(false).map(|step| step.id);
        let waits = self.answers_death_saves()
            && p.key == roll.key
            && (p.successes, p.failures) == roll.counts
            && p.hp() == Some(0)
            && now == roll.after;
        waits.then(|| (Fate::of(&roll.rolled), &roll.rolled))
    }

    /// One step marks what the die said.
    pub fn mark_death_save(&mut self) {
        let Some((fate, _)) = self.death_save() else {
            return;
        };
        let row = self.page.selected;
        let p = &self.rows()[row];
        self.run_command(match fate {
            Fate::Success => Command::DeathSaves(row, (p.successes + 1).min(3), p.failures),
            Fate::Failure => self.fails(row, 1),
            Fate::TwoFailures => self.fails(row, 2),
            Fate::Rises => Command::Heal(row, 1),
        });
    }

    /// A stable hero who fails is dying again.
    fn fails(&self, row: usize, more: u8) -> Command {
        let p = &self.rows()[row];
        let saved = Some(p.successes).filter(|saved| *saved < 3);
        Command::DeathSaves(row, saved.unwrap_or(0), (p.failures + more).min(3))
    }

    /// The last step was damage to a hero who had 0 HP before it, so a failed save is due.
    pub fn failure_due(&self, row: usize) -> bool {
        let p = &self.rows()[row];
        let Some(step) = self.next_step(false) else {
            return false;
        };
        let was = step.rows.get(&row).map_or(p.hp(), |[was, _]| {
            was.as_ref().and_then(super::Participant::hp)
        });
        self.state.phase == Phase::Running
            && p.of_party()
            && p.failures < 3
            && (was, p.hp()) == (Some(0), Some(0))
            && self.last_damage_to(step, row)
    }

    /// Damage from Amount or from a number that waited. Temporary HP is no damage.
    fn last_damage_to(&self, step: &super::RunStep, row: usize) -> bool {
        let hits = |number: &Number| {
            let act = Amount::read(&number.words).and_then(|amount| amount.act(None));
            act.is_ok_and(|(act, amount)| act == Act::Damage && amount > 0)
        };
        let own = |number: &Number| number.row.as_ref() == Some(&self.rows()[row].key);
        let more_temp = step.rows.get(&row).is_some_and(|[was, now]| {
            let temp = |p: &Option<super::Participant>| p.as_ref().map(|p| p.temporary_hp);
            temp(now) > temp(was)
        });
        !more_temp
            && match &step.numbers {
                Applied::None => false,
                Applied::Field {
                    number,
                    also,
                    shares,
                } => {
                    hits(number)
                        && (own(number) || also.contains(&row))
                        && shares.get(&row) != Some(&Share::Zero)
                }
                Applied::Waiting(numbers) => numbers.iter().any(|it| hits(it) && own(it)),
            }
    }

    pub fn mark_failure(&mut self, row: usize) {
        self.run_command(self.fails(row, 1));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::started;
    use super::*;
    use crate::encounter_run::attack::Enter;
    use crate::rolls::Mode;
    use splat::content::dice_text::{D20, RollLink};
    use splat::dice::Random;

    /// The first row is a hero at 0 HP with one saved and one failed.
    fn dying() -> Run {
        let mut run = started();
        let rule = run.initiative().clone();
        run.fixture_row(0).side = "party".into();
        run.fixture_row(0).follow_rule(&rule);
        run.fixture_row(0).set_hp(Some(0));
        run.play(Command::DeathSaves(0, 1, 1));
        run.select(0);
        run
    }

    fn roll(run: &mut Run, face: u32) {
        run.fixture_state().random = Random::controlled([face]);
        let save = RollLink::d20(D20::DeathSave, 0, "");
        run.roll_alone(0, &save, Mode::Normal, false).unwrap();
    }

    fn counts(run: &Run) -> (Option<i64>, u8, u8) {
        let p = run.row(0);
        (p.hp(), p.successes, p.failures)
    }

    fn hit(run: &mut Run, words: &str) {
        run.edit_amount(words.into());
        run.enter();
    }

    #[test]
    fn enter_marks_what_the_die_said_and_undo_asks_again() {
        for (face, fate, after) in [
            (20, Fate::Rises, (Some(1), 0, 0)),
            (10, Fate::Success, (Some(0), 2, 1)),
            (9, Fate::Failure, (Some(0), 1, 2)),
            (1, Fate::TwoFailures, (Some(0), 1, 3)),
        ] {
            let mut run = dying();
            roll(&mut run, face);
            assert_eq!(counts(&run), (Some(0), 1, 1), "the die marks nothing");
            assert_eq!(run.death_save().map(|(fate, _)| fate), Some(fate));
            assert_eq!(run.enter_does(), Some(Enter::MarkSave));
            run.enter();
            assert_eq!(counts(&run), after, "a natural {face}");
            assert!(run.death_save().is_none(), "it is marked once");
            run.undo();
            assert_eq!(counts(&run), (Some(0), 1, 1));
            assert_eq!(run.death_save().map(|(fate, _)| fate), Some(fate));
        }
    }

    /// It ends with the next step, and it is the hero's own.
    #[test]
    fn a_death_save_waits_only_until_the_fight_goes_on() {
        let mut run = dying();
        roll(&mut run, 12);
        run.select(1);
        assert!(run.death_save().is_none(), "another card");
        run.select(0);
        assert!(run.death_save().is_some());
        run.play(Command::Damage(1, 1));
        assert!(run.death_save().is_none(), "the fight went on");
        run.mark_death_save();
        assert_eq!(counts(&run), (Some(0), 1, 1));
    }

    #[test]
    fn a_hero_with_three_failures_has_no_turn_until_one_goes() {
        let mut run = dying();
        assert!(run.row(0).takes_turns());
        run.play(Command::DeathSaves(0, 1, 3));
        assert!(!run.row(0).takes_turns());
        run.play(Command::DeathSaves(0, 1, 2));
        assert!(run.row(0).takes_turns());
        run.play(Command::DeathSaves(0, 1, 3));
        run.play(Command::Heal(0, 1));
        assert!(run.row(0).takes_turns(), "back from the dead");
        run.play(Command::Damage(0, 1));
        assert!(run.row(0).takes_turns(), "and dying again");
        run.undo();
        run.undo();
        assert!(!run.row(0).takes_turns());
    }

    /// The sheet can bring the same save before the DM marks it.
    #[test]
    fn a_death_save_that_the_sheet_has_is_not_marked_again() {
        let mut run = dying();
        roll(&mut run, 12);
        run.fixture_row(0).set_death_saves(2, 1);
        assert!(run.death_save().is_none());
        run.mark_death_save();
        assert_eq!(counts(&run), (Some(0), 2, 1));
    }

    #[test]
    fn a_stable_hero_who_is_hit_is_dying_again() {
        let mut run = dying();
        run.play(Command::DeathSaves(0, 3, 1));
        hit(&mut run, "4");
        assert!(run.failure_due(0));
        run.mark_failure(0);
        assert_eq!(counts(&run), (Some(0), 0, 2));
        run.undo();
        assert_eq!(counts(&run), (Some(0), 3, 1));
        run.play(Command::DeathSaves(0, 3, 2));
        assert_eq!(counts(&run), (Some(0), 3, 2), "a count is the DM’s record");
    }

    /// Two targets have no card, so the die has no answer there.
    #[test]
    fn a_death_save_has_no_answer_beside_a_second_target() {
        let mut run = dying();
        run.page.also.insert(1);
        assert!(!run.answers_death_saves());
        roll(&mut run, 12);
        assert!(run.death_save().is_none());
        assert_ne!(run.enter_does(), Some(Enter::MarkSave));
    }

    #[test]
    fn a_hero_who_comes_in_dead_has_no_turn() {
        let mut run = dying();
        let rule = run.initiative().clone();
        let hero = run.fixture_row(0);
        hero.follow_rule(&rule);
        assert!(hero.takes_turns());
        hero.set_death_saves(0, 3);
        assert!(!hero.starts(&rule));
        hero.follow_rule(&rule);
        assert!(!hero.takes_turns());
    }

    /// Damage at 0 HP asks for a failed save. What brings the hero to 0 HP, and what is no
    /// damage, does not.
    #[test]
    fn damage_at_0_hp_offers_a_failed_save() {
        let mut run = dying();
        assert!(!run.failure_due(0));
        hit(&mut run, "4");
        assert!(run.failure_due(0) && !run.failure_due(1));
        run.mark_failure(0);
        assert_eq!(counts(&run), (Some(0), 1, 2));
        assert!(!run.failure_due(0), "it is marked once");
        run.undo();
        assert!(run.failure_due(0), "Undo asks again");
        run.play(Command::Damage(1, 1));
        assert!(!run.failure_due(0), "the fight went on");
        run.play(Command::Heal(0, 3));
        run.select(0);
        hit(&mut run, "3");
        assert_eq!(counts(&run), (Some(0), 0, 0));
        assert!(!run.failure_due(0), "this hit brought the hero to 0 HP");
        hit(&mut run, "=0");
        assert!(!run.failure_due(0), "HP set is no hit");
    }
}
