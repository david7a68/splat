//! Amount: what the DM types, and what it does to the targets.
use super::{Command, FocusTarget, Panel, Recharged, Run};

#[derive(Clone, Debug)]
pub(super) enum StandaloneRoll {
    Dice(crate::rolls::Rolled),
    Card {
        key: String,
        roll: crate::rolls::Rolled,
    },
}

#[derive(Clone, Debug, Default)]
pub struct EffectField {
    pub words: String,
    pub error: Option<String>,
}

impl EffectField {
    pub fn edit(&mut self, words: &str) {
        self.words = words.to_owned();
        self.error = None;
    }
}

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
        let rest = sign.map_or(words, |_| {
            words.trim_start_matches(['+', '-', '\u{2212}', '='])
        });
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
        let words = self.dock.amount.trim_start();
        let set = words.starts_with('=');
        if self.page.also.is_empty() {
            let row = self.page.selected;
            let damage = Amount::read(words).ok().and_then(Amount::damage);
            if let Some(amount) = damage.filter(|_| self.takes_half(row))
                && (self.armed().is_none() || panel != Panel::Reference)
            {
                let (name, share) = (
                    self.rows()[row].shown_name(),
                    self.damage_share(row, amount),
                );
                return Some(format!("Enter deals {share} damage to {name}."));
            }
            return set.then(|| "Enter sets current HP.".to_owned());
        }
        let count = self.page.also.len() + 1;
        if panel == Panel::Reference && !set && self.save_caster().is_some() {
            return None;
        }
        let share = if self.page.lookup_open {
            "Click a mark for half or full damage."
        } else {
            "H halves one share."
        };
        Some(if set {
            format!("Enter sets current HP on {count} targets.")
        } else if words.starts_with('+') {
            format!("Enter heals {count} targets.")
        } else {
            format!("{count} targets. Enter deals damage. {share}")
        })
    }

    pub fn dock_roll(&self) -> Option<(i64, String, String)> {
        if let Some(Recharged {
            die, name, words, ..
        }) = self.recharge_result()
        {
            return Some((*die, words.clone(), name.clone()));
        }
        let Some(StandaloneRoll::Dice(rolled)) = &self.standalone else {
            return None;
        };
        Some((
            rolled.total,
            rolled.line(),
            format!("Rolled {}", rolled.total),
        ))
    }

    pub fn card_roll(&self) -> Option<&crate::rolls::Rolled> {
        let StandaloneRoll::Card { key, roll } = self.standalone.as_ref()? else {
            return None;
        };
        (self.rows().get(self.panel_row())?.key == *key).then_some(roll)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::run;
    use super::{Act, Amount, Press};

    #[test]
    fn amount_reads_a_sign_as_its_verb_and_a_sum_as_its_total() {
        let read = |text: &str| Amount::read(text);
        assert_eq!(read("12"), Ok(Amount { sign: None, n: 12 }));
        assert_eq!(read(" 3 + 4 "), Ok(Amount { sign: None, n: 7 }));
        assert_eq!(read("12+5+3"), Ok(Amount { sign: None, n: 20 }));
        assert_eq!(
            read("+5"),
            Ok(Amount {
                sign: Some(Act::Heal),
                n: 5
            })
        );
        assert_eq!(
            read("+2+3"),
            Ok(Amount {
                sign: Some(Act::Heal),
                n: 5
            })
        );
        assert_eq!(
            read("-7"),
            Ok(Amount {
                sign: Some(Act::Damage),
                n: 7
            })
        );
        assert_eq!(
            read("\u{2212}7"),
            Ok(Amount {
                sign: Some(Act::Damage),
                n: 7
            })
        );
        assert_eq!(
            read("=20"),
            Ok(Amount {
                sign: Some(Act::SetHp),
                n: 20
            })
        );
        assert_eq!(
            read("- 7"),
            Ok(Amount {
                sign: Some(Act::Damage),
                n: 7
            }),
            "spaces around a part"
        );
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
        assert_eq!(Amount { sign: None, n: 4 }.act(None), Ok((Act::Damage, 4)));
        assert_eq!(
            Amount { sign: None, n: 4 }.act(Some(Act::Heal)),
            Ok((Act::Heal, 4))
        );
        assert_eq!(
            Amount { sign: None, n: 4 }.act(Some(Act::TempHp)),
            Ok((Act::TempHp, 4))
        );
        assert_eq!(
            Amount {
                sign: Some(Act::Heal),
                n: 4
            }
            .act(None),
            Ok((Act::Heal, 4))
        );
        assert_eq!(
            Amount {
                sign: Some(Act::Damage),
                n: 4
            }
            .act(None),
            Ok((Act::Damage, 4))
        );
        assert_eq!(
            Amount {
                sign: Some(Act::SetHp),
                n: 4
            }
            .act(None),
            Ok((Act::SetHp, 4))
        );
        assert!(
            Amount {
                sign: Some(Act::Heal),
                n: 4
            }
            .act(Some(Act::Damage))
            .is_err()
        );
        assert!(
            Amount {
                sign: Some(Act::Damage),
                n: 4
            }
            .act(Some(Act::Heal))
            .is_err()
        );
        assert!(
            Amount {
                sign: Some(Act::Damage),
                n: 4
            }
            .act(Some(Act::TempHp))
            .is_err()
        );
        assert!(
            Amount {
                sign: Some(Act::SetHp),
                n: 4
            }
            .act(Some(Act::Heal))
            .is_err()
        );
    }

    #[test]
    fn enter_on_amount_acts_on_every_target_or_keeps_the_words_with_a_reason() {
        let mut run = run();
        let hp = |run: &super::Run, i: usize| run.row(i).hp();
        let start = hp(&run, 0).unwrap();
        run.fixture_row(0).temporary_hp = 0;
        run.page.select_row(0);
        run.dock.amount = "-5".into();
        run.use_amount(None);
        assert_eq!(hp(&run, 0), Some(start - 5));
        assert_eq!(run.dock.amount, "");
        // =8 sets HP on each target, as one step of Undo; the other row stays.
        run.page.add_target(1);
        run.dock.amount = "=8".into();
        run.use_amount(None);
        assert_eq!((hp(&run, 0), hp(&run, 1)), (Some(8), Some(8)));
        assert_eq!(hp(&run, 2), Some(start));
        assert_eq!(run.undo_label(), "Undo: HP set to 8 on 2 participants");
        run.undo();
        assert_eq!((hp(&run, 0), hp(&run, 1)), (Some(start - 5), Some(start)));
        // A refused press changes nothing and keeps the words; the reason lasts while they do.
        let steps = run.step_count();
        run.dock.amount = "+3".into();
        run.use_amount(Some(Act::Damage));
        assert_eq!(run.step_count(), steps);
        assert_eq!(run.dock.amount, "+3");
        assert!(
            run.amount_refusal()
                .is_some_and(|reason| reason.starts_with("+3 heals"))
        );
        run.dock.amount = "+".into();
        assert_eq!(run.amount_refusal(), None);

        // Select after typing, then include a target whose maximum refuses the edit.
        run.select(2);
        run.edit_amount("7".into());
        run.select(0);
        run.toggle_target(1);
        assert_eq!(run.dock.amount, "7");
        run.toggle_key_row_half();
        assert!(run.takes_half(0));
        run.edit_amount("+5".into());
        assert_eq!(
            run.target_hint(run.page.panel).as_deref(),
            Some("Enter heals 2 targets.")
        );
        assert!(!run.can_toggle_half(0));
        let blocked = run.row(1).shown_name();
        run.fixture_row(1).set_health(Some(8), Some(8)).unwrap();
        run.edit_amount("=9".into());
        assert_eq!(
            run.target_hint(run.page.panel).as_deref(),
            Some("Enter sets current HP on 2 targets.")
        );
        let targets = run.targets();
        assert_eq!(targets.len(), 2);
        run.use_amount(None);
        assert_eq!(run.dock.amount, "=9");
        assert_eq!(run.targets(), targets);
        assert!(run.page.halved.contains(&0));
        assert_eq!(run.step_count(), steps);
        assert_eq!(hp(&run, 0), Some(start - 5));
        assert_eq!(
            run.amount_refusal(),
            Some(format!("{blocked} needs 0 to 8 HP.").as_str())
        );
        run.toggle_target(1);
        assert_eq!(run.amount_refusal(), None);
        assert_eq!(run.dock.amount, "=9");
        run.use_amount(None);
        assert_eq!(hp(&run, 0), Some(9));
        assert!(run.dock.amount.is_empty());
        run.offer_for_test(6);
        run.take_hit_offer();
        run.select(2);
        assert!(
            run.dock.amount.is_empty(),
            "offered damage belonged to the first row"
        );
        // Switch the primary row, then add it back. Neither the side panel
        // nor which row was removed changes the other row’s share.
        for notes in [false, true] {
            run.page.beside(true, notes, true);
            run.select(0);
            run.edit_amount("9".into());
            run.toggle_target(1);
            let key = run.rows()[1].key.clone();
            run.toggle_half(&key);
            run.toggle_target(0);
            let lone = match run.amount_command(9, Act::Damage) {
                super::Command::Damage(row, amount) => Some((row, amount)),
                _ => None,
            };
            run.toggle_target(0);
            assert!(
                lone == Some((1, 4))
                    && run.amount() == "9"
                    && run.takes_half(1)
                    && !run.takes_half(0),
                "split beside a panel, notes={notes}: {lone:?}, {}",
                run.amount()
            );
        }
        run.edit_amount("5".into());
        run.page.beside(true, false, false);
        run.select(1);
        assert!(run.dock.amount.is_empty(), "a new number beside Lookup");
    }
}
