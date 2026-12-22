//! Amount: what the DM types, and what it does to the targets.
use super::{Command, FocusTarget, Panel, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Damage,
    Heal,
    TempHp,
    SetHp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amount {
    sign: Option<Act>,
    n: i64,
}

pub const AMOUNT_HELP: &str = "Try 7, 3+4, +5 to heal, or =20 to set HP.";

impl Amount {
    pub fn read(text: &str) -> Result<Self, String> {
        let words = text.trim();
        if words.is_empty() {
            return Err("Type an amount first.".into());
        }
        let unread = || format!("Splat cannot read \u{201c}{words}\u{201d}. {AMOUNT_HELP}");
        let sign = match words.chars().next() {
            Some('+') => Some(Act::Heal),
            Some('-' | '\u{2212}') => Some(Act::Damage),
            Some('=') => Some(Act::SetHp),
            _ => None,
        };
        let first = words.chars().next().filter(|_| sign.is_some());
        let rest = &words[first.map_or(0, char::len_utf8)..];
        let mut total: i64 = 0;
        for part in rest.split('+').map(str::trim) {
            let digits = part.chars().all(|c| c.is_ascii_digit());
            let value = part.parse::<i64>().ok().filter(|_| digits);
            let sum = value.and_then(|value| total.checked_add(value));
            total = sum.ok_or_else(unread)?;
        }
        Ok(Self { sign, n: total })
    }

    pub fn act(self, press: Option<Act>) -> Result<(Act, i64), String> {
        let act = match (self.sign, press) {
            (Some(sign), Some(press)) if sign != press => {
                let does = match sign {
                    Act::Heal => "+ heals",
                    Act::SetHp => "= sets HP",
                    _ => "\u{2212} deals damage",
                };
                return Err(format!(
                    "{does}. Press Enter, or type the amount without a sign."
                ));
            }
            (sign, press) => sign.or(press).unwrap_or(Act::Damage),
        };
        Ok((act, self.n))
    }

    pub fn damage(self) -> Option<i64> {
        matches!(self.sign, None | Some(Act::Damage)).then_some(self.n)
    }
}

impl Act {
    pub(super) fn command(self, run: &Run, index: usize, amount: i64) -> Command {
        match self {
            Self::Damage => Command::Damage(index, run.damage_share(index, amount)),
            Self::Heal => Command::Heal(index, amount),
            Self::TempHp => Command::TempHp(index, amount),
            Self::SetHp => Command::Health(index, Some(amount), run.rows()[index].max_hp),
        }
    }
}

impl Run {
    pub fn use_amount(&mut self, press: Option<Act>) {
        if self.dock.amount.trim().is_empty() {
            return;
        }
        if let Err(reason) = self.spend_amount(press) {
            self.dock.refused = Some((self.dock.amount.clone(), reason));
            self.page.focus = Some(FocusTarget::Amount);
            return;
        }
        self.dock.refused = None;
        self.dock.amount.clear();
        self.clear_targets();
        self.follow_with_keyboard();
    }

    fn spend_amount(&mut self, press: Option<Act>) -> Result<(), String> {
        let (act, amount) = Amount::read(&self.dock.amount)?.act(press)?;
        if self.targets().is_empty() {
            return Err("Choose a target first.".into());
        }
        if let Some(reason) = self.pending_save().filter(|_| act == Act::Damage) {
            return Err(reason);
        }
        self.apply_amount(self.amount_command(amount, act))
    }

    pub fn amount_refusal(&self) -> Option<&str> {
        let (words, reason) = self.dock.refused.as_ref()?;
        (*words == self.dock.amount).then_some(reason)
    }

    pub fn target_hint(&self, panel: Panel) -> Option<String> {
        let armed = self.armed().is_some() && panel == Panel::Reference;
        let (row, words) = (self.page.selected, self.dock.amount.trim_start());
        let set = words.starts_with('=');
        let count = self.page.also.len() + 1;
        let many = count > 1 && !(armed && self.save_caster().is_some());
        let half = Amount::read(words).ok().and_then(Amount::damage);
        let half = half.filter(|_| count == 1 && !armed && self.takes_half(row));
        if set {
            let on = if many {
                format!(" on {count} targets")
            } else {
                String::new()
            };
            Some(format!("Enter sets current HP{on}."))
        } else if let Some(amount) = half {
            let (name, share) = (
                self.rows()[row].shown_name(),
                self.damage_share(row, amount),
            );
            Some(format!("Enter deals {share} damage to {name}."))
        } else if many && words.starts_with('+') {
            Some(format!("Enter heals {count} targets."))
        } else {
            many.then(|| format!("{count} targets. Enter deals damage. H halves one share."))
        }
    }

    pub fn dock_roll(&self) -> Option<&crate::rolls::Rolled> {
        let (card, roll) = self.standalone.as_ref()?;
        card.is_none().then_some(roll)
    }

    pub fn card_roll(&self) -> Option<&crate::rolls::Rolled> {
        let (card, roll) = self.standalone.as_ref()?;
        (self.rows().get(self.panel_row())?.key == *card.as_ref()?).then_some(roll)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;
    use super::{Act, Amount};

    #[test]
    fn amount_reads_a_sign_as_its_verb_and_a_sum_as_its_total() {
        for (text, sign, n) in [
            ("12", None, 12),
            (" 3 + 4 ", None, 7),
            ("+2+3", Some(Act::Heal), 5),
            ("- 7", Some(Act::Damage), 7),
            ("\u{2212}7", Some(Act::Damage), 7),
            ("=20", Some(Act::SetHp), 20),
        ] {
            let read = Amount::read(text).unwrap();
            assert_eq!(read, Amount { sign, n }, "{text}");
            assert_eq!(read.act(None), Ok((sign.unwrap_or(Act::Damage), n)));
            // A press that says another verb than the sign is refused.
            for press in [Act::Damage, Act::Heal, Act::TempHp] {
                let fits = sign.is_none_or(|sign| sign == press);
                assert_eq!(
                    read.act(Some(press)).ok(),
                    fits.then_some((press, n)),
                    "{text}"
                );
            }
        }
        for unread in [
            "1.5",
            "1 2",
            "\u{ff11}2",
            "7a",
            "5-",
            "3-4",
            "+",
            "=",
            "3++4",
            "+-5",
            "99999999999999999999",
        ] {
            let reason = Amount::read(unread).unwrap_err();
            assert!(
                reason.starts_with("Splat cannot read"),
                "{unread}: {reason}"
            );
        }
        assert_eq!(Amount::read(" ").unwrap_err(), "Type an amount first.");
    }

    #[test]
    fn enter_on_amount_acts_on_every_target_or_keeps_the_words_with_a_reason() {
        let mut run = run();
        let hps = |run: &super::Run| [0, 1, 2].map(|row| run.row(row).hp().unwrap());
        run.fixture_row(0).temporary_hp = 0;
        run.page.select_row(0);
        run.edit_amount("-5".into());
        run.use_amount(None);
        assert_eq!((hps(&run), run.amount()), ([12, 17, 17], ""));
        run.page.add_target(1);
        run.edit_amount("=8".into());
        assert_eq!(
            run.target_hint(run.page.panel).as_deref(),
            Some("Enter sets current HP on 2 targets.")
        );
        run.use_amount(None);
        assert_eq!(hps(&run), [8, 8, 17]);
        assert_eq!(run.undo_label(), "Undo: HP set for 2 participants");
        run.undo();
        assert_eq!(hps(&run), [12, 17, 17]);

        // A refusal keeps the words, the targets and the shares, and says which row refused.
        run.fixture_row(1).set_health(Some(8), Some(8)).unwrap();
        run.select(0);
        run.toggle_target(1);
        run.edit_amount("7".into());
        run.toggle_half(run.key_row());
        let (steps, targets) = (run.step_count(), run.targets());
        let blocked = format!("{} needs 0 to 8 HP.", run.row(1).shown_name());
        for (words, press, reason) in [
            ("+3", Some(Act::Damage), "+ heals."),
            ("=9", None, &*blocked),
        ] {
            run.edit_amount(words.into());
            run.use_amount(press);
            assert!(run.amount_refusal().unwrap().starts_with(reason), "{words}");
            assert_eq!(
                (run.amount(), run.step_count(), run.targets()),
                (words, steps, targets.clone())
            );
        }
        assert!(
            run.takes_half(0) && !run.can_toggle_half(0),
            "a value to set has no half"
        );
        run.toggle_target(1);
        assert_eq!((run.amount_refusal(), run.amount()), (None, "=9"));
        run.use_amount(None);
        assert_eq!(hps(&run), [9, 8, 17]);
        // Each row keeps its own share when the other one leaves and comes back.
        run.select(0);
        run.edit_amount("9".into());
        run.toggle_target(1);
        run.toggle_half(1);
        run.toggle_target(0);
        assert!(matches!(
            run.amount_command(9, Act::Damage),
            super::Command::Damage(1, 4)
        ));
        run.toggle_target(0);
        assert!(run.takes_half(1) && !run.takes_half(0) && run.amount() == "9");
        // An offer belongs to its own row.
        run.edit_amount(String::new());
        run.select(0);
        run.offer_for_test(6);
        run.take_hit_offer();
        assert_eq!(run.amount(), "6");
        run.select(2);
        assert_eq!(run.amount(), "");
    }
}
