//! What the run's dock reads (the GPUI dock is `gui::pages::run::dock`): the last roll beside
//! the dice field, and the words while several rows are targets.
use super::{Command, Run};
use crate::design::icons;

/// What the DM typed in Amount, read once (`Amount::read`). A leading sign is the verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amount {
    /// A number or a sum (`12`, `3+4`): the key or button pressed says the verb.
    Plain(i64),
    /// `+5`: heal 5.
    Heal(i64),
    /// `-7` or `−7`: deal 7 damage.
    Damage(i64),
    /// `=20`: set current HP to 20.
    SetHp(i64),
}

/// What the DM pressed to use Amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Enter: damage, or what the sign says.
    Enter,
    /// Shift+Enter: heal, or what the sign says.
    ShiftEnter,
    Damage,
    Heal,
    TempHp,
}

/// What the run does with an amount on each target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Damage,
    Heal,
    TempHp,
    SetHp,
}

/// What Amount reads as, said when it reads as nothing.
pub const AMOUNT_HELP: &str = "Try 7, 3+4, +5 to heal, or =20 to set HP.";

impl Amount {
    /// The one reader of Amount's words: a whole number, or whole numbers joined by `+`, after
    /// an optional `+`, `-` (or a true minus) or `=`. Spaces may stand around the parts, never
    /// inside a number. Anything else is refused with the reason, so no other number is used.
    pub fn read(text: &str) -> Result<Self, String> {
        let words = text.trim();
        if words.is_empty() {
            return Err("Type an amount first.".into());
        }
        let unread = || format!("Splat cannot read \u{201c}{words}\u{201d}. {AMOUNT_HELP}");
        let (make, rest): (fn(i64) -> Self, &str) = if let Some(rest) = words.strip_prefix('+') {
            (Self::Heal, rest)
        } else if let Some(rest) = words
            .strip_prefix('-')
            .or_else(|| words.strip_prefix('\u{2212}'))
        {
            (Self::Damage, rest)
        } else if let Some(rest) = words.strip_prefix('=') {
            // `=20` is one number, not a sum.
            if rest.contains('+') {
                return Err(unread());
            }
            (Self::SetHp, rest)
        } else {
            (Self::Plain, words)
        };
        let mut total: i64 = 0;
        for part in rest.split('+') {
            let part = part.trim();
            let digits = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
            total = match digits
                .then(|| part.parse::<i64>().ok())
                .flatten()
                .and_then(|value| total.checked_add(value))
            {
                Some(total) => total,
                None => return Err(unread()),
            };
        }
        Ok(make(total))
    }

    /// What a press does with this amount: a sign is the verb, and a press that says another
    /// verb is refused, so a heal is never damage.
    pub fn act(self, press: Press) -> Result<(Act, i64), String> {
        match (self, press) {
            (Self::Plain(n), Press::Enter | Press::Damage) => Ok((Act::Damage, n)),
            (Self::Plain(n), Press::ShiftEnter | Press::Heal) => Ok((Act::Heal, n)),
            (Self::Plain(n), Press::TempHp) => Ok((Act::TempHp, n)),
            (Self::Heal(n), Press::Enter | Press::ShiftEnter | Press::Heal) => Ok((Act::Heal, n)),
            (Self::Damage(n), Press::Enter | Press::Damage) => Ok((Act::Damage, n)),
            (Self::SetHp(n), Press::Enter | Press::ShiftEnter) => Ok((Act::SetHp, n)),
            (Self::Heal(n), _) => Err(format!(
                "+{n} heals. Press Enter or Heal, or type the amount without a sign."
            )),
            (Self::Damage(n), _) => Err(format!(
                "\u{2212}{n} deals damage. Press Enter or Damage, or type the amount without a sign."
            )),
            (Self::SetHp(n), _) => Err(format!(
                "={n} sets HP. Press Enter, or type the amount without =."
            )),
        }
    }

    /// The damage Enter deals with this amount, if Enter deals damage.
    pub fn damage(self) -> Option<i64> {
        match self.act(Press::Enter) {
            Ok((Act::Damage, n)) => Some(n),
            _ => None,
        }
    }
}

impl Act {
    /// This act by this amount on one row.
    pub fn command(self, run: &Run, index: usize, amount: i64) -> Command {
        match self {
            Self::Damage => Command::Damage(index, amount),
            Self::Heal => Command::Heal(index, amount),
            Self::TempHp => Command::TempHp(index, amount),
            Self::SetHp => {
                Command::Health(index, Some(amount), run.state.participants[index].max_hp)
            }
        }
    }
}

impl Run {
    /// Use Amount with this press, on the selected row and every other target, as one step;
    /// then Amount clears and the keyboard goes back to it. Words that do not read, or a
    /// press their sign refuses, stay in Amount with the reason under them. Empty Amount
    /// does nothing.
    pub fn use_amount(&mut self, press: Press) {
        if self.amount.trim().is_empty() {
            return;
        }
        match Amount::read(&self.amount).and_then(|amount| amount.act(press)) {
            Err(reason) => {
                self.amount_refused = Some((self.amount.clone(), reason));
                self.focus_amount = true;
            }
            Ok(_) if self.targets().is_empty() => {
                self.amount_refused = Some((self.amount.clone(), "Choose a target first.".into()));
                self.focus_amount = true;
            }
            Ok((act, amount)) => {
                self.amount_refused = None;
                let command = self.amount_command(amount, act);
                self.run_command(command);
                self.amount.clear();
                self.clear_targets();
                self.follow_with_keyboard();
            }
        }
    }

    /// Why the words in Amount were refused, while Amount still holds them.
    pub fn amount_refusal(&self) -> Option<&str> {
        self.amount_refused
            .as_ref()
            .filter(|(words, _)| *words == self.amount)
            .map(|(_, reason)| reason.as_str())
    }

    /// The dice field's last roll: its total and its Log line.
    /// The last roll beside the dice, as its total, its hover and its accessible name: a
    /// recharge's while its act is the newest (X4), named by its participant and effect; else
    /// the dice field's.
    pub fn dock_roll(&self) -> Option<(i64, String, String)> {
        match (self.recharge_result(), &self.dock_roll) {
            (Some(recharged), _) => Some((
                recharged.die,
                recharged.words.clone(),
                recharged.name.clone(),
            )),
            (None, rolled) => rolled.as_ref().map(|rolled| {
                (
                    rolled.total,
                    rolled.line(),
                    format!("Rolled {}", rolled.total),
                )
            }),
        }
    }
}

/// The dock's words while several rows are targets: the mark the rows paint, and what it does.
pub fn target_hint() -> String {
    format!(
        "Press a target’s {} to give it half, rounded down.",
        icons::OK
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;
    use super::{Act, Amount, Press};

    #[test]
    fn amount_reads_a_sign_as_its_verb_and_a_sum_as_its_total() {
        let read = |text: &str| Amount::read(text);
        assert_eq!(read("12"), Ok(Amount::Plain(12)));
        assert_eq!(read(" 3 + 4 "), Ok(Amount::Plain(7)));
        assert_eq!(read("12+5+3"), Ok(Amount::Plain(20)));
        assert_eq!(read("+5"), Ok(Amount::Heal(5)));
        assert_eq!(read("+2+3"), Ok(Amount::Heal(5)));
        assert_eq!(read("-7"), Ok(Amount::Damage(7)));
        assert_eq!(read("\u{2212}7"), Ok(Amount::Damage(7)));
        assert_eq!(read("=20"), Ok(Amount::SetHp(20)));
        assert_eq!(read("- 7"), Ok(Amount::Damage(7)), "spaces around a part");
        for unread in [
            // A point, a space inside a number, a digit of another script, a letter: each is
            // refused, never read as another number.
            "1.5",
            "1 2",
            "\u{ff11}2",
            "\u{ff0b}5",
            "7a",
            "5-",
            "3-4",
            "+",
            "-",
            "=",
            "=2+3",
            "3++4",
            "--3",
            "+-3",
            "99999999999999999999",
        ] {
            let reason = read(unread).unwrap_err();
            assert!(
                reason.starts_with("Splat cannot read"),
                "{unread}: {reason}"
            );
        }
        assert_eq!(read(" ").unwrap_err(), "Type an amount first.");
        // The sign decides; a press that says another verb is refused.
        assert_eq!(Amount::Plain(4).act(Press::Enter), Ok((Act::Damage, 4)));
        assert_eq!(Amount::Plain(4).act(Press::ShiftEnter), Ok((Act::Heal, 4)));
        assert_eq!(Amount::Plain(4).act(Press::TempHp), Ok((Act::TempHp, 4)));
        assert_eq!(Amount::Heal(4).act(Press::Enter), Ok((Act::Heal, 4)));
        assert_eq!(Amount::Damage(4).act(Press::Enter), Ok((Act::Damage, 4)));
        assert_eq!(Amount::SetHp(4).act(Press::Enter), Ok((Act::SetHp, 4)));
        assert!(Amount::Heal(4).act(Press::Damage).is_err());
        assert!(Amount::Damage(4).act(Press::ShiftEnter).is_err());
        assert!(Amount::Damage(4).act(Press::TempHp).is_err());
        assert!(Amount::SetHp(4).act(Press::Heal).is_err());
    }

    #[test]
    fn enter_on_amount_acts_on_every_target_or_keeps_the_words_with_a_reason() {
        let mut run = run();
        let hp = |run: &super::Run, i: usize| run.state.participants[i].hp();
        let start = hp(&run, 0).unwrap();
        run.state.participants[0].temporary_hp = 0;
        run.selected = 0;
        run.amount = "-5".into();
        run.use_amount(Press::Enter);
        assert_eq!(hp(&run, 0), Some(start - 5));
        assert_eq!(run.amount, "");
        // =8 sets HP on each target, as one step of Undo; the other row stays.
        run.also.insert(1);
        run.amount = "=8".into();
        run.use_amount(Press::Enter);
        assert_eq!((hp(&run, 0), hp(&run, 1)), (Some(8), Some(8)));
        assert_eq!(hp(&run, 2), Some(start));
        assert_eq!(run.undo_label(), "Undo: HP set to 8 on 2 participants");
        run.undo();
        assert_eq!((hp(&run, 0), hp(&run, 1)), (Some(start - 5), Some(start)));
        // A refused press changes nothing and keeps the words; the reason lasts while they do.
        let steps = run.history.len();
        run.amount = "+3".into();
        run.use_amount(Press::Damage);
        assert_eq!(run.history.len(), steps);
        assert_eq!(run.amount, "+3");
        assert!(
            run.amount_refusal()
                .is_some_and(|reason| reason.starts_with("+3 heals"))
        );
        run.amount = "+".into();
        assert_eq!(run.amount_refusal(), None);
    }
}
