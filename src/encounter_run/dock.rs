//! Amount: what the DM types, and what it does to the targets.
use super::{Command, FocusTarget, Panel, Run};
use std::collections::btree_map::Entry;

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
    /// `amount` is what the row takes: a half share is halved already.
    pub(super) fn command(self, run: &Run, index: usize, amount: i64) -> Command {
        match self {
            Self::Damage => Command::Damage(index, amount),
            Self::Heal => Command::Heal(index, amount),
            Self::TempHp => Command::TempHp(index, amount),
            Self::SetHp => Command::Health(index, Some(amount), run.rows()[index].max_hp),
        }
    }
}

fn amount_words(words: &str) -> String {
    match Amount::read(words).and_then(|amount| amount.act(None)) {
        Ok((Act::Damage, n)) => format!("{n} damage"),
        Ok((Act::Heal, n)) => format!("{n} healing"),
        Ok((_, n)) => format!("HP {n}"),
        Err(_) => format!("\u{201c}{words}\u{201d}"),
    }
}

/// Amount belongs to the targets that the panel names. Each path that names other ones goes
/// through `leave_amount`, so a number waits on its rows until the DM applies or drops it.
impl Run {
    /// What each target takes of the amount, as the words that wait on its row.
    pub(super) fn amount_shares(&self) -> Vec<(usize, String)> {
        let words = self.dock.amount.trim();
        let damage = Amount::read(words).ok().and_then(Amount::damage);
        let mut rows = self.targets();
        if rows.is_empty() && self.dock.typed {
            rows.push(self.page.selected);
        }
        rows.retain(|row| *row < self.rows().len());
        let share = |row: usize| match damage {
            Some(amount) => self.damage_share(row, amount).to_string(),
            None => words.to_owned(),
        };
        let shares = rows.into_iter().map(|row| (row, share(row)));
        shares
            .filter(|(_, words)| !words.is_empty() && words != "0")
            .collect()
    }

    pub fn leave_amount(&mut self) {
        for (row, words) in self.amount_shares() {
            let key = self.rows()[row].key.clone();
            self.unapplied.entry(key).or_default().push(words);
        }
        self.dock.clear_amount();
    }

    pub(super) fn waits_on(&self, row: usize) -> &[String] {
        let waits = self.unapplied.get(&self.rows()[row].key);
        waits.map_or(&[], Vec::as_slice)
    }

    pub fn unapplied(&self, row: usize) -> Option<String> {
        let waits = self.waits_on(row).iter();
        let words: Vec<_> = waits.map(|it| amount_words(it)).collect();
        let running = self.state.phase == super::Phase::Running;
        (running && !words.is_empty()).then(|| splat_campaign::and_list(&words))
    }

    pub fn unapplied_note(&self) -> Option<String> {
        let rows = (0..self.rows().len()).filter_map(|row| {
            let name = self.rows()[row].shown_name();
            Some(format!("{} for {name}", self.unapplied(row)?))
        });
        let rows: Vec<_> = rows.collect();
        let rows: Vec<_> = rows.iter().map(String::as_str).collect();
        let words = splat_campaign::encounter_run::some_names(&rows);
        (!rows.is_empty()).then(|| format!("Not applied: {words}."))
    }

    pub(super) fn take_unapplied(&mut self, row: usize, words: &str) -> bool {
        let key = self.rows()[row].key.clone();
        let Entry::Occupied(mut waits) = self.unapplied.entry(key) else {
            return false;
        };
        let at = waits.get().iter().rposition(|it| it == words);
        at.map(|at| waits.get_mut().remove(at));
        if waits.get().is_empty() {
            waits.remove();
        }
        at.is_some()
    }

    /// Another number takes the place of the roll `old`, which is in Amount or on its row.
    pub(super) fn replace_roll(&mut self, row: usize, old: i64) {
        if self.take_unapplied(row, &old.to_string()) || self.dock.typed {
            self.leave_amount();
        }
        self.dock.clear_amount();
    }

    /// One step applies all that waits on the row, or on every row.
    pub fn settle_unapplied(&mut self, row: Option<usize>, apply: bool) {
        let rows = row.map_or(0..self.rows().len(), |row| row..row + 1);
        if apply {
            let mut commands = Vec::new();
            for row in rows.clone() {
                for words in self.waits_on(row) {
                    match Amount::read(words).and_then(|amount| amount.act(None)) {
                        Ok((act, amount)) => commands.push(act.command(self, row, amount)),
                        Err(reason) => return self.error = Some(reason),
                    }
                }
            }
            // The action on screen goes on: this step is not its step.
            let dock = std::mem::take(&mut self.dock);
            let done = self.try_command(Command::Several(commands));
            self.dock = dock;
            self.dock.reroll = None;
            if !done {
                return;
            }
        }
        for row in rows {
            let key = &self.state.participants[row].key;
            self.unapplied.remove(key);
        }
        self.follow_with_keyboard();
    }

    /// A digit goes on after what the DM typed. A sign, or a digit after a roll, starts again.
    pub fn type_amount(&mut self, key: &str) {
        let digit = key.chars().all(|c| c.is_ascii_digit());
        let typed = digit && self.dock.typed;
        let before = if typed { self.amount() } else { "" };
        self.edit_amount(format!("{before}{key}"));
        self.dock.typed = true;
        self.page.focus = Some(FocusTarget::Amount);
    }

    pub fn amount_typed(&self) -> bool {
        self.dock.typed
    }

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
        self.dock.clear_amount();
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
    use super::super::tests::{run, started};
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

    #[test]
    fn a_number_that_is_left_waits_on_its_row() {
        type Leave = (&'static str, fn(&mut super::Run));
        let ways: [Leave; 8] = [
            ("another row", |run| run.select(2)),
            ("the next turn", super::Run::next_turn),
            ("Conditions of another row", |run| run.conditions_for(2)),
            ("Correct of another row", |run| {
                run.inspect_record(2, super::super::RowFocus::Changes);
            }),
            ("Escape", super::Run::leave_amount),
            ("End fight", super::Run::ask_end),
            ("Pause fight", |run| {
                run.request_close();
            }),
            ("a conflict", |run| run.put_action_aside()),
        ];
        for (way, leave) in ways {
            let mut run = started();
            run.fixture_row(1).temporary_hp = 0;
            run.run_command(super::Command::Concentration(1, true));
            run.select(1);
            let hp = run.row(1).hp().unwrap();
            run.edit_amount("12".into());
            leave(&mut run);
            let left = (run.amount(), run.unapplied(1));
            assert_eq!(left, ("", Some("12 damage".into())), "{way}");
            // A second hit stays a second hit, with its own save. One Undo takes both back.
            run.select(1);
            run.edit_amount("3".into());
            run.leave_amount();
            run.settle_unapplied(Some(1), true);
            let saves = run.state().conc_saves_after(1);
            let applied = (run.row(1).hp(), saves, run.unapplied_note());
            run.undo();
            let steps = (applied, run.row(1).hp());
            assert_eq!(steps, ((Some(hp - 15), 1, None), Some(hp)), "{way}: apply");
        }
    }
}
