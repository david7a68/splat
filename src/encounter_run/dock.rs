//! Amount: what the DM types, and what it does to the targets.
use super::rolling::{RowChoice, Share, ask_ruling};
use super::{Command, FocusTarget, Panel, Run};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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

pub(super) fn amount_words(words: &str) -> String {
    match Amount::read(words).and_then(|amount| amount.act(None)) {
        Ok((Act::Damage, n)) => format!("{n} damage"),
        Ok((Act::Heal, n)) => format!("{n} healing"),
        Ok((_, n)) => format!("HP {n}"),
        Err(_) => format!("\u{201c}{words}\u{201d}"),
    }
}

/// One number of the DM or of a roll, from its first digit until it is applied or dropped.
/// `Run::numbers` is its only owner: Amount, an action and a badge know it by its id. The one in
/// Amount is `Dock::held`; the others wait. Only `Run::end_number` and `Run::settle_numbers` end
/// one, and they name it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Number {
    /// The shares of one number, on several rows, have one id. A changed number is a new one.
    #[serde(skip)]
    pub(super) id: u64,
    /// The key of the row that takes it. None: the DM chose no target yet.
    #[serde(skip)]
    pub(super) row: Option<String>,
    /// What its row takes.
    pub(super) words: String,
    /// The number as Amount had it, before each row got its share.
    #[serde(skip)]
    whole: String,
    #[serde(skip)]
    typed: bool,
    /// The save of its row is open, so the DM still decides what the row takes of it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    open: Option<OpenSave>,
    /// The spell that starts with this hit: its caster's key and its name.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    spell: Option<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OpenSave {
    /// A made save can take half of it.
    pub half: bool,
}

/// Undo returns the original words to Amount or the individual shares to their rows.
#[derive(Clone, Default)]
pub(super) enum Applied {
    #[default]
    None,
    Field {
        number: Number,
        also: BTreeSet<usize>,
        shares: BTreeMap<usize, Share>,
    },
    Waiting(Vec<Number>),
}

impl Run {
    fn aimed(&self) -> Option<&String> {
        let row = Some(self.page.selected).filter(|row| self.is_target(*row))?;
        self.rows().get(row).map(|p| &p.key)
    }

    /// The number in Amount. When the panel names another row, the number is still that row's.
    pub(super) fn held(&self) -> Option<&Number> {
        let id = self.dock.held?;
        let number = self.numbers.iter().find(|it| it.id == id)?;
        (number.row.as_ref() == self.aimed()).then_some(number)
    }

    pub fn amount(&self) -> &str {
        self.held().map_or("", |number| &number.words)
    }

    pub fn amount_typed(&self) -> bool {
        self.held().is_some_and(|number| number.typed)
    }

    pub(super) fn begin_number(&mut self, whole: String, typed: bool) -> u64 {
        self.next_number += 1;
        let id = self.next_number;
        self.hold(Number {
            id,
            whole,
            typed,
            ..Number::default()
        });
        id
    }

    /// The whole number is in Amount, for the row that the panel names. The one that was there
    /// waits on its own row.
    fn hold(&mut self, number: Number) {
        self.leave_amount();
        self.end_number(Some(number.id));
        self.dock.held = Some(number.id);
        self.numbers.push(Number {
            row: self.aimed().cloned(),
            words: number.whole.clone(),
            open: None,
            spell: None,
            ..number
        });
    }

    /// A number that left Amount comes back, if each share still waits as it left.
    pub(super) fn take_back(&mut self, id: Option<u64>) {
        let own = self.numbers.iter().filter(|number| Some(number.id) == id);
        let left: Vec<_> = own.cloned().collect();
        let Some(share) = left.first() else {
            return;
        };
        self.hold(share.clone());
        if self.shares_to_leave() != left {
            self.end_number(id);
            self.dock.held = None;
            self.numbers.extend(left);
        }
    }

    /// The number was applied, dropped or replaced.
    pub(super) fn end_number(&mut self, id: Option<u64>) {
        self.numbers.retain(|number| Some(number.id) != id);
    }

    /// The DM changes the targets of the number in Amount.
    pub(super) fn retarget<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> T {
        let held = self.held().map(|number| number.id);
        let changed = change(self);
        let row = self.aimed().cloned();
        let mut numbers = self.numbers.iter_mut();
        if let Some(number) = numbers.find(|number| Some(number.id) == held) {
            number.row = row;
        }
        changed
    }

    /// What each target takes of the number in Amount.
    pub(super) fn amount_shares(&self, press: Option<Act>) -> Vec<Number> {
        let Some(number) = self.held() else {
            return Vec::new();
        };
        let act = Amount::read(&number.words).and_then(|amount| amount.act(press));
        let damage = act.ok().filter(|(act, _)| *act == Act::Damage);
        let share = |row: usize| {
            let key = Some(self.rows()[row].key.clone());
            let number = Number {
                row: key,
                ..number.clone()
            };
            match damage {
                Some((_, amount)) => Number {
                    words: self.damage_share(row, amount).to_string(),
                    open: self.open_save(row),
                    spell: self.pending_spell(Some(row)),
                    ..number
                },
                None => number,
            }
        };
        self.targets().into_iter().map(share).collect()
    }

    /// A typed number with no target waits for one.
    pub(super) fn shares_to_leave(&self) -> Vec<Number> {
        let free = self.held().filter(|it| it.row.is_none() && it.typed);
        let mut shares = free.map_or_else(|| self.amount_shares(None), |it| vec![it.clone()]);
        shares.retain(|number| number.words != "0");
        shares
    }

    /// The number waits on each of its rows.
    pub fn leave_amount(&mut self) {
        let shares = self.shares_to_leave();
        self.end_number(self.held().map(|number| number.id));
        self.numbers.extend(shares);
        self.dock.held = None;
    }

    pub(super) fn waits(&self) -> impl Iterator<Item = &Number> {
        let held = self.held().map(|number| number.id);
        let waits = move |number: &&Number| Some(number.id) != held;
        self.numbers.iter().filter(waits)
    }

    /// The numbers that wait for the row with this key, or for a target.
    pub(super) fn waits_for(&self, row: Option<&String>) -> Vec<&Number> {
        let own = |number: &&Number| number.row.as_ref() == row;
        self.waits().filter(own).collect()
    }

    fn unapplied_words(&self, row: Option<usize>, open: bool) -> Option<String> {
        let waits = self.waits_for(row.map(|row| &self.rows()[row].key));
        let waits = waits
            .into_iter()
            .filter(|number| number.open.is_some() == open);
        let words: Vec<_> = waits.map(|number| amount_words(&number.words)).collect();
        let running = self.state.phase == super::Phase::Running;
        (running && !words.is_empty()).then(|| splat_campaign::and_list(&words))
    }

    pub fn unapplied(&self, row: usize) -> Option<String> {
        self.unapplied_words(Some(row), false)
    }

    /// The numbers that wait for the DM's ruling on the row's save.
    pub fn unruled(&self, row: usize) -> Option<String> {
        self.unapplied_words(Some(row), true)
    }

    pub fn unapplied_note(&self) -> Option<String> {
        let rows = (0..self.rows().len()).flat_map(|row| {
            let name = self.rows()[row].shown_name();
            let ready = self.unapplied(row);
            let ready = ready.map(|words| format!("{words} for {name}"));
            let open = self.unruled(row);
            let open = open.map(|words| format!("{words} for {name} (save needed)"));
            [ready, open].into_iter().flatten()
        });
        let free = self.unapplied_words(None, false);
        let free = free.map(|words| format!("{words} with no target"));
        let rows: Vec<_> = free.into_iter().chain(rows).collect();
        let rows: Vec<_> = rows.iter().map(String::as_str).collect();
        let words = splat_campaign::encounter_run::some_names(&rows);
        (!rows.is_empty()).then(|| format!("Not applied: {words}."))
    }

    pub(super) fn untargeted(&self) -> Option<&Number> {
        self.waits_for(None).pop()
    }

    /// A number that has no target goes to Amount, for the row that the panel names.
    pub(super) fn take_untargeted(&mut self) {
        if let Some(number) = self.untargeted().cloned() {
            self.hold(number);
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    /// What the row's menu can do with the numbers that wait on it.
    pub(super) fn unapplied_choices(&self, row: usize) -> Vec<(String, Vec<(String, RowChoice)>)> {
        let mut sections = Vec::new();
        if let Some(words) = self.unapplied(row) {
            let choice = |act, apply| (format!("{act} {words}"), RowChoice::Unapplied(apply));
            let choices = vec![choice("Apply", true), choice("Drop", false)];
            sections.push(("Not applied".into(), choices));
        }
        for number in self.waits_for(Some(&self.rows()[row].key)) {
            let Some((open, amount)) = number.open.zip(Amount::read(&number.words).ok()) else {
                continue;
            };
            let rule = |act: &str, share: Share| {
                let words = format!("{act} {} damage", share.of(amount.n));
                (words, RowChoice::Rule(number.clone(), share))
            };
            let mut choices = vec![rule("Full: apply", Share::Full)];
            choices.extend(open.half.then(|| rule("Half: apply", Share::Half)));
            let words = amount_words(&number.words);
            let none = RowChoice::Rule(number.clone(), Share::Zero);
            choices.push((format!("Drop {words}"), none));
            sections.push((format!("Save needed for {words}"), choices));
        }
        sections
    }

    /// One step applies all that waits on the row, or on every row.
    pub fn settle_unapplied(&mut self, row: Option<usize>, apply: bool) {
        let rows = row.map_or(0..self.rows().len(), |row| row..row + 1);
        let rows = rows.map(|row| Some(&self.rows()[row].key));
        let free = (row.is_none() && !apply).then_some(None);
        let waits = rows.chain(free).flat_map(|row| self.waits_for(row));
        let mut waits: Vec<_> = waits.cloned().collect();
        if row.is_some() {
            waits.retain(|number| number.open.is_none());
        } else if apply && let Some(open) = waits.iter().find(|number| number.open.is_some()) {
            let name = self.row_of(open.row.as_deref().unwrap_or_default());
            let name = name.map(|row| self.rows()[row].shown_name());
            self.error = name.map(|name| ask_ruling(&name, "Save needed"));
            return;
        }
        self.settle_numbers(waits, if apply { Share::Full } else { Share::Zero });
    }

    /// One step applies this share of each number. With none of it, the numbers go.
    pub(super) fn settle_numbers(&mut self, mut numbers: Vec<Number>, share: Share) {
        numbers.retain(|number| self.numbers.contains(number));
        let applied = share != Share::Zero && !numbers.is_empty();
        if applied {
            // The action on screen goes on: this step is not its step.
            let (held, offer) = (self.dock.held.take(), self.dock.offer.take());
            let done = self.apply_numbers(&numbers, None, share);
            (self.dock.held, self.dock.offer) = (held, offer);
            if let Err(reason) = done {
                self.error = Some(reason);
                return;
            }
        }
        self.numbers.retain(|number| !numbers.contains(number));
        if applied && let Some(step) = self.steps.last_mut() {
            step.numbers = Applied::Waiting(numbers);
        }
        self.follow_with_keyboard();
    }

    /// The one way from a number to its row, as one step. The spell of a hit starts with it.
    fn apply_numbers(
        &mut self,
        numbers: &[Number],
        press: Option<Act>,
        share: Share,
    ) -> Result<(), String> {
        let spells = numbers.iter().filter_map(|number| number.spell.clone());
        let spells: BTreeSet<_> = spells.collect();
        let start = |(caster, spell): &(String, String)| {
            self.concentration_command(self.row_of(caster)?, spell)
        };
        let mut commands: Vec<_> = spells.iter().filter_map(start).collect();
        for number in numbers {
            let (act, amount) = Amount::read(&number.words)?.act(press)?;
            let row = number.row.as_deref().and_then(|key| self.row_of(key));
            commands.extend(row.map(|row| act.command(self, row, share.of(amount))));
        }
        let armed = self.pending_spell(None);
        self.apply(Command::Several(commands))?;
        if armed.is_some_and(|spell| spells.contains(&spell)) {
            self.mark_cast();
        }
        Ok(())
    }

    /// The numbers that a saved draft keeps for the row, or for no row.
    pub(super) fn recover_numbers(&mut self, row: Option<&String>, saved: Vec<Number>) {
        let known = !self.waits_for(row).is_empty();
        for number in saved.into_iter().filter(|_| !known) {
            self.next_number += 1;
            self.numbers.push(Number {
                id: self.next_number,
                row: row.cloned(),
                whole: number.words.clone(),
                typed: true,
                ..number
            });
        }
    }

    /// A digit goes on after what the DM typed. A sign, or a digit after a roll, starts again.
    pub fn type_amount(&mut self, key: &str) {
        let digit = key.chars().all(|c| c.is_ascii_digit());
        let typed = digit && self.amount_typed();
        let before = if typed { self.amount() } else { "" };
        self.edit_amount(format!("{before}{key}"));
        self.page.focus = Some(FocusTarget::TypeAmount);
    }

    /// The number that the DM changes is no more what a roll gave or a step applied.
    pub fn edit_amount(&mut self, words: String) {
        if self.amount() == words {
            return;
        }
        self.end_number(self.held().map(|number| number.id));
        self.dock.forget_defended();
        if !words.trim().is_empty() {
            self.begin_number(words, true);
        }
        (self.dock.refused, self.dock.offer) = (None, None);
    }

    pub fn use_amount(&mut self, press: Option<Act>) {
        let Some(number) = self.held().cloned() else {
            return;
        };
        if let Err(reason) = self.spend_amount(press) {
            self.dock.refused = Some((number.words, reason));
            self.page.focus = Some(FocusTarget::Amount);
            return;
        }
        self.dock.refused = None;
        self.end_number(Some(number.id));
        if let Some(step) = self.steps.last_mut() {
            step.numbers = Applied::Field {
                number,
                also: std::mem::take(&mut self.page.also),
                shares: std::mem::take(&mut self.dock.shares),
            };
        }
        self.clear_targets();
        self.follow_with_keyboard();
    }

    pub(super) fn travel_numbers(&mut self, step: &super::Step, forward: bool) {
        match &step.numbers {
            Applied::None => {}
            Applied::Waiting(numbers) if forward => {
                self.numbers.retain(|it| !numbers.contains(it));
            }
            Applied::Waiting(numbers) => self.numbers.extend(numbers.iter().cloned()),
            Applied::Field { number, .. } if forward => {
                if self.dock.held == Some(number.id) {
                    self.clear_targets();
                }
                self.end_number(Some(number.id));
            }
            // A save restores its own targets and shares in resume_cast.
            Applied::Field { number, .. } if step.cast.is_some() => {
                self.numbers.push(number.clone())
            }
            Applied::Field {
                number,
                also,
                shares,
            } => {
                let Some(row) = number.row.as_deref().and_then(|key| self.row_of(key)) else {
                    return;
                };
                if self.save_caster().is_some() {
                    self.put_action_aside();
                } else {
                    self.leave_amount();
                }
                self.select(row);
                self.page.also.clone_from(also);
                self.dock.shares.clone_from(shares);
                self.hold(number.clone());
            }
        }
    }

    fn spend_amount(&mut self, press: Option<Act>) -> Result<(), String> {
        let (act, _) = Amount::read(self.amount())?.act(press)?;
        if self.targets().is_empty() {
            return Err("Choose a target first.".into());
        }
        if let Some(reason) = self.pending_save().filter(|_| act == Act::Damage) {
            return Err(reason);
        }
        self.apply_numbers(&self.amount_shares(press), press, Share::Full)
    }

    pub fn amount_refusal(&self) -> Option<&str> {
        let (words, reason) = self.dock.refused.as_ref()?;
        (*words == self.amount()).then_some(reason)
    }

    pub fn target_hint(&self, panel: Panel) -> Option<String> {
        let armed = self.armed().is_some() && panel == Panel::Reference;
        let (row, words) = (self.page.selected, self.amount().trim_start());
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
        assert_eq!(run.amount_shares(None)[0].words, "4");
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

    /// A second hit stays a second hit, with its own save, and one step applies both.
    #[test]
    fn the_numbers_of_a_row_go_together() {
        let mut run = started();
        run.fixture_row(1).temporary_hp = 0;
        run.run_command(super::Command::Concentration(1, true));
        let hp = run.row(1).hp().unwrap();
        for number in ["12", "3"] {
            run.select(1);
            run.edit_amount(number.into());
            run.leave_amount();
        }
        let now = |run: &super::Run| (run.row(1).hp().unwrap(), run.unapplied(1));
        let waits = (hp, Some("12 damage and 3 damage".to_owned()));
        assert_eq!(now(&run), waits);
        run.settle_unapplied(Some(1), true);
        assert_eq!(run.state().conc_saves_after(1), 1, "two saves");
        run.undo();
        assert_eq!(now(&run), waits, "Undo");
        run.redo();
        assert_eq!(now(&run), (hp - 15, None), "Redo");

        // Undo from another row leaves its number there. Redo spends only the original hit.
        run.fixture_row(2).temporary_hp = 0;
        run.select(2);
        run.edit_amount("3+4".into());
        let before = run.row(2).hp().unwrap();
        run.use_amount(None);
        run.select(0);
        run.edit_amount("7".into());
        run.undo();
        assert_eq!((run.page.selected, run.amount()), (2, "3+4"));
        assert_eq!(run.unapplied(0).as_deref(), Some("7 damage"));
        run.select(0);
        run.redo();
        assert_eq!(run.row(2).hp(), Some(before - 7));
        assert_eq!(run.unapplied(2), None);
        assert_eq!(run.unapplied(0).as_deref(), Some("7 damage"));
    }
}
