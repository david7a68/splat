//! Amount: what the DM types, and what it does to the targets.
use super::attack::Enter;
use super::rolling::{FirstUse, RowChoice, SAVE_NEEDED, Share, Usage};
use super::{Command, FocusTarget, KeyboardAt, NotesBeside, Panel, Run};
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
pub(super) const SAVE_FIRST: &str = "Save needed. Apply waits for all saves.";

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
/// `Run::numbers` is its only owner. The one in Amount is `Dock::held`; the others wait. An attack
/// or a save has one number, and the number names it: `Run::spend` ends both.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Number {
    /// The current amount. A correction can split one share into a new amount.
    #[serde(skip)]
    pub(super) id: u64,
    /// The original action (`Armed::id`), or the first amount for independent words. All its
    /// shares keep this id through correction and recovery. Older drafts had only row order.
    #[serde(default)]
    origin: u64,
    /// The key of the row that takes it. None: the DM chose no target yet.
    #[serde(skip)]
    pub(super) row: Option<String>,
    /// What its row takes.
    pub(super) words: String,
    /// The number as Amount had it, before each row got its share.
    #[serde(skip)]
    pub(super) whole: String,
    #[serde(skip)]
    pub(super) by: By,
    /// The save of its row is open, so the DM still decides what the row takes of it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    open: Option<OpenSave>,
    /// The spell that starts with this damage, if it did not start before: its caster's key and
    /// its name.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    spell: Option<(String, String)>,
    /// The remaining first-use decision follows the action to all its targets.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    usage: Option<Box<Usage>>,
    /// The actor and action, for the Log and for a save that still needs a ruling.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    from: Option<String>,
}

/// Who gave the number, and what a digit does to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum By {
    /// A digit takes its place.
    #[default]
    Roll,
    /// The DM is not done with it in Amount: a digit goes on after it.
    Typing,
    /// The same, and it began outside Amount. Beside Notes, a letter makes it the start of a line,
    /// until the DM goes to a target.
    Words,
    /// The DM typed it, and it left Amount since: applied, or put on its rows. When it comes back,
    /// a digit takes its place.
    Hand,
}

impl By {
    /// The number leaves Amount, so the DM is done with its digits.
    pub(super) fn left(self) -> Self {
        match self {
            Self::Typing | Self::Words => Self::Hand,
            other => other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Wait {
    Target,
    Correction,
    Save,
    Ready,
}

impl Number {
    /// The same action can leave a share on several rows.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn typed(&self) -> bool {
        self.by != By::Roll
    }

    pub(super) fn waiting_for(&self) -> Wait {
        if self.row.is_none() {
            Wait::Target
        } else if Amount::read(&self.words).is_err() {
            Wait::Correction
        } else if self.open.is_some() {
            Wait::Save
        } else {
            Wait::Ready
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OpenSave {
    /// A made save can take half of it.
    pub half: bool,
}

/// Undo returns the original words to Amount or the individual shares to their rows.
#[derive(Clone, Default, PartialEq)]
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

impl Applied {
    pub(super) fn all(&self) -> &[Number] {
        match self {
            Self::None => &[],
            Self::Field { number, .. } => std::slice::from_ref(number),
            Self::Waiting(numbers) => numbers,
        }
    }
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

    pub fn amount_action(&self) -> Option<Act> {
        Amount::read(self.amount())
            .ok()?
            .act(None)
            .ok()
            .map(|(act, _)| act)
    }

    /// What the number in Amount does: `14 damage`.
    pub fn pending_words(&self) -> Option<String> {
        self.held().map(|number| amount_words(&number.words))
    }

    pub fn amount_typed(&self) -> bool {
        self.held().is_some_and(Number::typed)
    }

    /// The DM still types the number in Amount. One that Undo or a button put back is whole.
    pub fn amount_goes_on(&self) -> bool {
        self.held()
            .is_some_and(|number| matches!(number.by, By::Typing | By::Words))
    }

    /// The number in Amount can be the start of a line for the note. An empty Amount can too, after
    /// the DM took such a number back.
    pub fn amount_is_words(&self) -> bool {
        let empty = self.page.keyboard.for_words;
        self.held().map_or(empty, |number| number.by == By::Words)
    }

    /// The DM goes to a target with the number, or presses into Amount, so it is no start of a line.
    pub fn amount_is_for_targets(&mut self) {
        self.page.keyboard.for_words = false;
        let held = self.dock.held;
        let mut numbers = self.numbers.iter_mut();
        let number = numbers.find(|number| Some(number.id) == held && number.by == By::Words);
        if let Some(number) = number {
            number.by = By::Typing;
        }
    }

    /// Beside Notes these letters start words, even if no note can receive them.
    pub fn letters_for_note(&self) -> bool {
        self.page.notes != NotesBeside::Closed
            && match self.page.keyboard.keys_at {
                KeyboardAt::Amount => self.amount_is_words(),
                KeyboardAt::Roster | KeyboardAt::Button => true,
                _ => false,
            }
    }

    pub fn letters_are_keys(&self) -> bool {
        let at = self.page.keyboard.keys_at;
        at.takes_commands() && at != KeyboardAt::Conditions && !self.letters_for_note()
    }

    /// The number in Amount as it leaves.
    fn leaving(&self) -> Option<Number> {
        let number = self.held()?.clone();
        let by = number.by.left();
        Some(Number { by, ..number })
    }

    /// A number begins in Amount. It is the armed action's when the action has none.
    pub(super) fn begin_number(&mut self, whole: String, by: By) {
        let armed = self.armed().filter(|armed| {
            armed.can_target(self.page.selected) && self.number_of(armed.id).is_none()
        });
        let usage = armed.and_then(|it| it.usage.clone());
        let own = armed.map(|it| (it.id, self.spell_of(it), Some(self.source_of(it))));
        let (id, spell, from) = own.unwrap_or_else(|| (self.next_id(), None, None));
        self.hold(Number {
            id,
            origin: id,
            whole,
            by,
            spell,
            usage,
            from,
            ..Number::default()
        });
    }

    pub(super) fn next_id(&mut self) -> u64 {
        self.next_number += 1;
        self.next_number
    }

    /// The number of this attack or save: in Amount, or its share on a row.
    pub(super) fn number_of(&self, id: u64) -> Option<&Number> {
        self.numbers.iter().find(|number| number.id == id)
    }

    /// The whole number is in Amount, for the row that the panel names. The one that was there
    /// waits on its own row.
    pub(super) fn hold(&mut self, number: Number) {
        self.leave_amount();
        self.end_number(number.id);
        self.dock.held = Some(number.id);
        self.numbers.push(Number {
            row: self.aimed().cloned(),
            words: number.whole.clone(),
            ..number
        });
    }

    /// A number that left Amount comes back, if each share still waits as it left.
    pub(super) fn take_back(&mut self, id: u64) {
        let own = self.numbers.iter().filter(|number| number.id == id);
        let left: Vec<_> = own.cloned().collect();
        let Some(share) = left.first() else {
            return;
        };
        // The resumed action owns all rulings again, including any still open.
        self.hold(Number {
            open: None,
            ..share.clone()
        });
        let shares = self.shares_to_leave();
        if shares.len() != left.len() || !left.iter().all(|share| shares.contains(share)) {
            self.end_number(id);
            self.dock.held = None;
            self.numbers.extend(left);
        }
    }

    /// The number was dropped, or another one takes its place.
    pub(super) fn end_number(&mut self, id: u64) {
        self.numbers.retain(|number| number.id != id);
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
        let Some(number) = self.leaving() else {
            return Vec::new();
        };
        let act = Amount::read(&number.words).and_then(|amount| amount.act(press));
        let share = |row: usize| {
            let key = Some(self.rows()[row].key.clone());
            let number = Number {
                row: key,
                ..number.clone()
            };
            let open = number.open.or_else(|| self.open_save(row, act.is_err()));
            match act {
                Ok((Act::Damage, amount)) => Number {
                    words: self.damage_share(row, amount).to_string(),
                    open,
                    ..number
                },
                Err(_) => Number { open, ..number },
                Ok(_) => Number {
                    open: None,
                    ..number
                },
            }
        };
        self.targets().into_iter().map(share).collect()
    }

    /// A typed number with no target waits for one.
    pub(super) fn shares_to_leave(&self) -> Vec<Number> {
        let free = self.leaving();
        let free = free.filter(|it| it.row.is_none() && it.typed());
        let mut shares = free.map_or_else(|| self.amount_shares(None), |it| vec![it]);
        shares.retain(|number| !number.words.trim().is_empty() && number.words != "0");
        shares
    }

    fn unchanged_return(&self) -> bool {
        self.returned.is_some() && self.returned == self.field_now()
    }

    /// The number waits on each of its rows. One that Undo gave back, and that the DM did not
    /// change, goes: Undo ended it.
    pub fn leave_amount(&mut self) {
        if self.unchanged_return() {
            self.let_go(&self.held().cloned().into_iter().collect::<Vec<_>>());
        }
        self.returned = None;
        let shares = self.shares_to_leave();
        if let Some(id) = self.held().map(|number| number.id) {
            self.end_number(id);
        }
        self.numbers.extend(shares);
        self.dock.held = None;
    }

    /// The number in Amount with its targets and shares.
    pub(super) fn field_now(&self) -> Option<Applied> {
        self.held().map(|number| Applied::Field {
            number: number.clone(),
            also: self.page.also.clone(),
            shares: self.dock.shares.clone(),
        })
    }

    pub(super) fn waits(&self) -> impl Iterator<Item = &Number> {
        let held = self.held().map(|number| number.id);
        let waits = move |number: &&Number| Some(number.id) != held;
        self.numbers.iter().filter(waits)
    }

    /// The numbers that wait for the row with this key, or for a target. Those of a creature that
    /// left come back with it.
    pub(super) fn waits_for(&self, row: Option<&String>) -> Vec<&Number> {
        let own = |number: &&Number| number.row.as_ref() == row && !self.left_with_its_row(number);
        self.waits().filter(own).collect()
    }

    pub(super) fn left_with_its_row(&self, number: &Number) -> bool {
        let key = number.row.as_ref();
        key.is_some_and(|key| self.row_of(key).is_none())
    }

    fn share_still_waits(&self, wanted: &Number) -> bool {
        !self.left_with_its_row(wanted) && self.waits().any(|number| number == wanted)
    }

    fn unapplied_words(&self, row: Option<usize>, kind: Wait) -> Option<String> {
        let waits = self.waits_for(row.map(|row| &self.rows()[row].key));
        let waits = waits
            .into_iter()
            .filter(|number| number.waiting_for() == kind);
        let words: Vec<_> = waits.map(|number| amount_words(&number.words)).collect();
        let running = self.state.phase == super::Phase::Running;
        (running && !words.is_empty()).then(|| splat_campaign::and_list(&words))
    }

    pub fn unapplied(&self, row: usize) -> Option<String> {
        self.unapplied_words(Some(row), Wait::Ready)
    }

    pub fn incomplete(&self, row: usize) -> Option<String> {
        self.unapplied_words(Some(row), Wait::Correction)
    }

    /// The numbers that wait for the DM's ruling on the row's save.
    pub fn unruled(&self, row: usize) -> Option<String> {
        self.unapplied_words(Some(row), Wait::Save)
    }

    fn waiting_saves(&self) -> impl Iterator<Item = (u64, usize)> {
        self.waits()
            .filter(|it| it.waiting_for() == Wait::Save)
            .filter_map(|it| Some((it.id, self.row_of(it.row.as_deref()?)?)))
    }

    pub(super) fn blocking_save(&self) -> Option<(u64, &super::Participant)> {
        let (id, row) = self
            .waiting_saves()
            .min_by_key(|(_, row)| *row != self.page.selected)?;
        Some((id, &self.rows()[row]))
    }

    pub(super) fn reviewed_save(&self) -> Option<(u64, &super::Participant)> {
        let share = self.reviewed_save?;
        let (id, row) = self.waiting_saves().find(|waiting| *waiting == share)?;
        Some((id, &self.rows()[row]))
    }

    fn waiting_for(&self, words: String, key: Option<&str>, open: bool) -> String {
        let Some(key) = key else {
            return format!("{words} with no target");
        };
        let name = self
            .name_even_if_gone(key)
            .unwrap_or_else(|| "a participant who left".into());
        let save = if open { " (save needed)" } else { "" };
        format!("{words} for {name}{save}")
    }

    pub fn unapplied_note(&self) -> Option<String> {
        let mut waiting = Vec::new();
        if let Some(words) = self.unapplied_words(None, Wait::Target) {
            waiting.push(self.waiting_for(words, None, false));
        }
        let mut corrections = Vec::new();
        let mut ready = Vec::new();
        for (row, p) in self.rows().iter().enumerate() {
            let name = p.shown_name();
            let amount = self.unapplied(row);
            if let Some(words) = self.incomplete(row) {
                // Name the owner just once when these entries share a single row.
                if let Some(hit) = &amount
                    && self
                        .waits()
                        .all(|n| n.row.as_ref() == Some(&p.key) && n.waiting_for() != Wait::Save)
                {
                    return Some(format!("{name} · Check {words}. {hit} ready."));
                }
                corrections.push(format!("{words} for {name}"));
            }
            if let Some(words) = self.unruled(row) {
                waiting.push(format!("{words} for {name} (save needed)"));
            }
            if let Some(words) = amount {
                ready.push(format!("{words} for {name}"));
            }
        }
        let mut notes = Vec::new();
        if !corrections.is_empty() {
            notes.push(format!(
                "Check {}.",
                splat_campaign::name_list(&corrections)
            ));
        }
        if !waiting.is_empty() {
            notes.push(format!(
                "Not applied: {}.",
                splat_campaign::name_list(&waiting)
            ));
        }
        if !ready.is_empty() {
            let label = if !waiting.is_empty() {
                "Ready on their rows"
            } else if !corrections.is_empty() {
                "Ready"
            } else {
                "Not applied"
            };
            notes.push(format!("{label}: {}.", splat_campaign::name_list(&ready)));
        }
        (!notes.is_empty()).then(|| notes.join(" "))
    }

    pub(super) fn untargeted(&self) -> Option<&Number> {
        self.waits_for(None).pop()
    }

    /// A number that has no target goes to Amount, for the row that the panel names.
    pub(super) fn take_untargeted(&mut self) {
        if let Some(number) = self.untargeted().cloned() {
            self.end_number(number.id);
            self.begin_number(number.whole, number.by);
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    /// Number saves on a row together, and corrections only among matching words.
    /// Use the same order for one Drop as for the whole menu, even after Undo.
    fn pending_sources(&self) -> impl Iterator<Item = (&Number, String)> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for number in self.waits() {
            let correction = match number.waiting_for() {
                Wait::Save => None,
                Wait::Correction => Some(number.words.as_str()),
                Wait::Target | Wait::Ready => continue,
            };
            let group = (number.row.as_deref(), correction);
            groups.entry(group).or_default().push(number);
        }
        groups.into_iter().flat_map(|((_, correction), mut group)| {
            group.sort_unstable_by_key(|number| number.origin);
            let count = group.len();
            group.into_iter().enumerate().map(move |(at, number)| {
                let mut source = String::new();
                if count > 1 {
                    source = format!(" · {} of {count}", at + 1);
                }
                if (count > 1 || correction.is_none())
                    && let Some(from) = &number.from
                {
                    source.push_str(&format!(" · {from}"));
                }
                (number, source)
            })
        })
    }

    /// What the row's menu can do with the numbers that wait on it.
    pub(super) fn unapplied_choices(&self, row: usize) -> Vec<(String, Vec<(String, RowChoice)>)> {
        let mut sections = Vec::new();
        if let Some(words) = self.unapplied(row) {
            let choice = |act, apply| (format!("{act} {words}"), RowChoice::Unapplied(apply));
            let choices = vec![choice("Apply", true), choice("Drop", false)];
            sections.push(("Not applied".into(), choices));
        }
        let key = &self.rows()[row].key;
        let (mut corrections, saves): (Vec<_>, Vec<_>) = self
            .pending_sources()
            .filter(|(number, _)| number.row.as_ref() == Some(key))
            .partition(|(number, _)| number.waiting_for() == Wait::Correction);
        corrections.sort_unstable_by_key(|(number, _)| number.origin);
        let mut choices = Vec::new();
        for (number, source) in corrections {
            let words = amount_words(&number.words);
            let edit = RowChoice::Correct(number.clone());
            let drop = RowChoice::Rule(number.clone(), Share::Zero);
            choices.push((format!("Correct {words}{source}"), edit));
            choices.push((format!("Drop {words}{source}"), drop));
        }
        if !choices.is_empty() {
            sections.push(("Check amount".into(), choices));
        }
        for (number, source) in saves {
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
            sections.push((format!("Save needed for {words}{source}"), choices));
        }
        sections
    }

    /// Move only this entry to Amount. Other targets can have shares with the same id.
    pub(super) fn correct_amount(&mut self, row: usize, mut number: Number) {
        if number.row.as_ref() != Some(&self.rows()[row].key)
            || number.waiting_for() != Wait::Correction
            || !self.share_still_waits(&number)
        {
            return;
        }
        // Correct the whole action when it still owns this number.
        if self
            .waiting
            .as_ref()
            .is_some_and(|cast| cast.is_of(number.id))
        {
            if self.armed().is_some() {
                self.error = Some("Finish the current action before resuming this one.".into());
                return;
            }
            self.resume_action();
        }
        if self.armed().is_some_and(|armed| armed.id == number.id) {
            if self.dock.held != Some(number.id) {
                self.take_back(number.id);
            }
            if self.held().is_some_and(|held| held.id == number.id) {
                self.page.focus = Some(FocusTarget::Amount);
            } else {
                self.error = Some("Stop the action before correcting this amount.".into());
            }
            return;
        }
        if self.armed().is_some() {
            self.put_action_aside();
        }
        self.select(row);
        self.let_go(std::slice::from_ref(&number));
        if self.number_of(number.id).is_some() {
            number.id = self.next_id();
        }
        self.hold(number);
    }

    /// Apply the ready amounts on this row or ask before dropping them. A batch drop
    /// also includes open saves and amounts without a target.
    pub fn request_unapplied(&mut self, row: Option<usize>, apply: bool) {
        if row.is_none() && apply && self.blocking_save().is_some() {
            self.reviewed_save = None;
            self.error = Some(SAVE_FIRST.into());
            return;
        }
        let rows = row.map_or(0..self.rows().len(), |row| row..row + 1);
        let rows = rows.map(|row| Some(&self.rows()[row].key));
        let free = (row.is_none() && !apply).then_some(None);
        let waits = free
            .into_iter()
            .chain(rows)
            .flat_map(|row| self.waits_for(row));
        let mut waits: Vec<_> = waits.cloned().collect();
        if row.is_some() || apply {
            waits.retain(|number| number.waiting_for() == Wait::Ready);
        }
        self.settle_numbers(waits, if apply { Share::Full } else { Share::Zero });
    }

    /// Applying is one step. Dropping cannot be undone, so keep the exact shares for review.
    pub(super) fn settle_numbers(&mut self, mut numbers: Vec<Number>, share: Share) {
        numbers.retain(|number| self.share_still_waits(number));
        if numbers.is_empty() {
            return;
        }
        if share == Share::Zero {
            return self.open_dialog(super::Dialog::DropAmounts(numbers));
        }
        if let Err(reason) = self.spend(Applied::Waiting(numbers.clone()), &numbers, None, share) {
            self.error = Some(reason);
            return;
        }
        self.follow_with_keyboard();
    }

    /// List every share, including the ones that have no room in the footer.
    pub fn dropping(&self) -> Option<(Vec<String>, Option<String>)> {
        let super::Dialog::DropAmounts(numbers) = &self.dialog else {
            return None;
        };
        let sources: BTreeMap<_, _> = self
            .pending_sources()
            .map(|(number, source)| ((number.row.as_deref(), number.id), source))
            .collect();
        let line = |number: &Number| {
            let words = amount_words(&number.words);
            let row = number.row.as_deref();
            let mut line = self.waiting_for(words, row, number.open.is_some());
            if let Some(source) = sources.get(&(row, number.id)) {
                line.push_str(source);
            }
            line
        };
        let ends = self.waiting.as_ref().filter(|cast| cast.owns_any(numbers));
        let action = ends.and_then(|cast| cast.dock.armed.as_ref());
        let warning =
            action.map(|it| format!("This also ends {}.", crate::rolls::link_label(&it.link)));
        Some((numbers.iter().map(line).collect(), warning))
    }

    pub fn confirm_drop(&mut self) {
        let super::Dialog::DropAmounts(numbers) = &mut self.dialog else {
            return;
        };
        let numbers = std::mem::take(numbers);
        self.dismiss_dialog();
        if self.state.phase != super::Phase::Running
            || !numbers.iter().all(|number| self.share_still_waits(number))
        {
            self.error = Some("The amounts changed. Review them again.".into());
            return;
        }
        self.let_go(&numbers);
        self.follow_with_keyboard();
    }

    /// Complete the whole user decision in tests that set up another step.
    #[cfg(any(test, feature = "test-support"))]
    pub fn settle_unapplied(&mut self, row: Option<usize>, apply: bool) {
        self.request_unapplied(row, apply);
        if !apply {
            self.confirm_drop();
        }
    }

    /// The one way from a number to its rows, as one step that keeps the numbers for Undo. The
    /// spell of an action starts with its damage, unless a step that stands cast it. The armed
    /// action that a number belongs to is done, and Undo gives it back too.
    fn spend(
        &mut self,
        from: Applied,
        shares: &[Number],
        press: Option<Act>,
        share: Share,
    ) -> Result<(), String> {
        let own = from.all().iter().any(|it| self.is_own(it, press));
        let cast = own.then(|| self.cast_now());
        let mut commands = Vec::new();
        let mut kept = None;
        let mut first = FirstUse::default();
        for number in shares {
            let (act, amount) = Amount::read(&number.words)?.act(press)?;
            let row = number.row.as_deref().and_then(|key| self.row_of(key));
            // Temporary HP does not add up: the higher value stays.
            let has = row.filter(|_| act == Act::TempHp);
            if let Some(row) = has.filter(|row| self.rows()[*row].temporary_hp > amount) {
                kept.get_or_insert((Vec::new(), amount)).0.push(row);
                continue;
            }
            commands.extend(row.map(|row| match (act, number.from.clone()) {
                (Act::Damage, Some(from)) => Command::Hit(row, share.of(amount), from),
                _ => act.command(self, row, share.of(amount)),
            }));
            if act == Act::Damage && row.is_some() {
                self.first_use(
                    &mut first,
                    number.origin,
                    number.usage.as_deref(),
                    number.spell.as_ref(),
                );
            }
        }
        commands.splice(..0, first.commands.drain(..));
        if commands.is_empty() && kept.is_some() {
            self.let_go(from.all());
            self.kept_temp = kept;
            return Ok(());
        }
        self.apply(Command::Several(commands))?;
        self.kept_temp = kept;
        self.let_go(from.all());
        if let Some(step) = self.steps.last_mut() {
            first.record(&mut self.state, step);
            (step.cast, step.numbers) = (cast, from);
        }
        if own {
            self.end_cast(true);
        }
        Ok(())
    }

    /// The number is the damage of the armed action.
    fn is_own(&self, number: &Number, press: Option<Act>) -> bool {
        let act = Amount::read(&number.words).and_then(|amount| amount.act(press));
        let own = self.armed().is_some_and(|armed| armed.id == number.id);
        own && matches!(act, Ok((Act::Damage, _)))
    }

    /// The numbers are applied or dropped, and an action aside that one belongs to is over.
    fn let_go(&mut self, numbers: &[Number]) {
        self.numbers.retain(|number| !numbers.contains(number));
        self.waiting.take_if(|cast| cast.owns_any(numbers));
        self.error.take_if(|why| why.as_str() == SAVE_FIRST);
    }

    /// Snapshot the field once for all its targets, without leaving the field or ending the action.
    pub(super) fn held_drafts(&self) -> Vec<Number> {
        if self.unchanged_return() {
            return Vec::new();
        }
        // Between deleting the last digit and typing its replacement the save still needs a ruling.
        if self.correcting_save() && self.amount().trim().is_empty() {
            return self.amount_shares(None);
        }
        self.shares_to_leave()
    }

    #[cfg(test)]
    pub(super) fn numbers_to_keep(&self, row: Option<&String>) -> Vec<Number> {
        self.amount_draft(row, &self.held_drafts())
    }

    /// What a draft keeps for the row, or for no row. A spell that is cast does not start again.
    pub(super) fn amount_draft(&self, row: Option<&String>, held: &[Number]) -> Vec<Number> {
        let mut waits = self.waits_for(row);
        if let Some(cast) = self
            .waiting
            .as_ref()
            .filter(|cast| self.as_undo_left_it(cast))
        {
            waits.retain(|number| !cast.is_of(number.id));
        }
        waits.extend(held.iter().filter(|number| number.row.as_ref() == row));
        // A correction or Undo can put an earlier action at the end of the list.
        waits.sort_by_key(|number| match number.waiting_for() {
            Wait::Correction | Wait::Save => Some(number.origin),
            Wait::Ready | Wait::Target => None,
        });
        let keep = |mut number: Number| {
            let cast = self.is_cast(number.origin);
            number.spell.take_if(|_| cast);
            number.usage.take_if(|usage| cast || self.has_used(usage));
            number
        };
        waits.into_iter().cloned().map(keep).collect()
    }

    /// The numbers that a saved draft keeps for the row, or for no row.
    pub(super) fn recover_numbers(&mut self, row: Option<&String>, saved: Vec<Number>) {
        let known = !self.waits_for(row).is_empty();
        for number in saved.into_iter().filter(|_| !known) {
            // Each row gets an independent amount, but a later action must not reuse the
            // original id of any recovered share.
            self.next_number = self.next_number.max(number.origin);
            let id = self.next_id();
            self.numbers.push(Number {
                id,
                origin: if number.origin == 0 {
                    id
                } else {
                    number.origin
                },
                row: row.cloned(),
                whole: number.words.clone(),
                by: By::Hand,
                ..number
            });
        }
    }

    /// A digit goes on after what the DM types. A sign, or a digit after a roll or after a number that
    /// came back, starts again.
    pub fn type_amount(&mut self, key: &str) {
        let digit = key.chars().all(|c| c.is_ascii_digit());
        let goes_on = digit && self.amount_goes_on();
        let before = if goes_on { self.amount() } else { "" };
        // Also when these are the words that are there: the DM types them now.
        self.type_words(format!("{before}{key}"));
        let held = self.dock.held.filter(|_| !goes_on);
        let mut numbers = self.numbers.iter_mut();
        if let Some(number) = numbers.find(|number| Some(number.id) == held) {
            number.by = By::Words;
        }
        self.page.focus = Some(FocusTarget::TypeAmount);
    }

    /// The DM changes how much it is. The number still belongs to its attack or save.
    pub fn edit_amount(&mut self, words: String) {
        if self.amount() != words {
            self.type_words(words);
        }
    }

    fn type_words(&mut self, words: String) {
        self.dock.forget_defended();
        // Only an exact amount replaces a ruling. A shared total changes no target's choice.
        if self.page.also.is_empty()
            && let Some(share @ Share::RuledZero) = self.dock.shares.get_mut(&self.page.selected)
        {
            *share = Share::Zero;
        }
        self.dock.refused = None;
        let held = self.held().map(|number| number.id);
        let mut numbers = self.numbers.iter_mut();
        let number = numbers.find(|number| Some(number.id) == held);
        match (number, words.trim().is_empty()) {
            (Some(number), true) if number.open.is_none() => {
                let id = number.id;
                self.page.keyboard.for_words = number.by == By::Words;
                self.end_number(id);
            }
            // Replacing the last digit of a correction must not detach its save.
            (Some(number), _) => {
                (number.whole, number.words) = (words.clone(), words);
                if number.by != By::Words {
                    number.by = By::Typing;
                }
            }
            (None, true) => {}
            (None, false) => {
                let by = match self.amount_is_words() {
                    true => By::Words,
                    false => By::Typing,
                };
                self.begin_number(words, by);
            }
        }
    }

    pub(super) fn correcting_save(&self) -> bool {
        self.held().is_some_and(|number| number.open.is_some())
    }

    /// A stopped or recovered save is ruled on its row, outside the live action.
    pub fn review_damage(&self) -> bool {
        self.correcting_save() && self.amount_action() == Some(Act::Damage)
    }

    pub fn use_amount(&mut self, press: Option<Act>) {
        if matches!(press, None | Some(Act::Damage)) && self.review_damage() {
            self.reviewed_save = self.dock.held.map(|id| (id, self.page.selected));
            self.leave_amount();
            self.dock.refused = None;
            self.error.take_if(|why| why.as_str() == SAVE_FIRST);
            return self.follow_with_keyboard();
        }
        let Some(number) = self.leaving() else {
            return;
        };
        if let Err(reason) = self.spend_amount(&number, press) {
            self.dock.refused = Some((number.words, reason));
            self.page.focus = Some(FocusTarget::Amount);
            return;
        }
        self.dock.refused = None;
        self.end_number(number.id);
        self.clear_targets();
        self.follow_with_keyboard();
    }

    /// Undo gives back the numbers that its step applied. `resume_cast` gives back the action of
    /// one that has an action. Redo deals them again: none of them waits after it, also when the
    /// DM changed one since. The shares that the step left on other rows stay.
    pub(super) fn travel_numbers(&mut self, step: &super::Step, forward: bool) {
        let numbers = step.numbers.all();
        if forward {
            if numbers.iter().any(|it| Some(it.id) == self.dock.held) {
                self.leave_amount();
                self.clear_targets();
            }
            let whole = matches!(step.numbers, Applied::Field { .. });
            let same =
                |it: &Number, spent: &Number| it.id == spent.id && (whole || it.row == spent.row);
            let stays = |it: &Number| !numbers.iter().any(|spent| same(it, spent));
            return self.numbers.retain(stays);
        }
        let Applied::Field {
            number,
            also,
            shares,
        } = &step.numbers
        else {
            return self.numbers.extend(numbers.iter().cloned());
        };
        if step.cast.is_some() {
            return self.numbers.push(number.clone());
        }
        let Some(row) = number.row.as_deref().and_then(|key| self.row_of(key)) else {
            return;
        };
        if self.save_caster().is_some() {
            self.put_action_aside();
        } else {
            self.leave_amount();
        }
        self.select(row);
        self.page.set_other_targets(also.clone());
        self.dock.shares.clone_from(shares);
        self.hold(number.clone());
    }

    fn spend_amount(&mut self, number: &Number, press: Option<Act>) -> Result<(), String> {
        let (act, amount) = Amount::read(&number.words)?.act(press)?;
        if self.targets().is_empty() {
            return Err("Choose a target first.".into());
        }
        if let Some(reason) = self.damage_waits(act) {
            return Err(reason);
        }
        let mut number = number.clone();
        if !self.is_own(&number, press) {
            // Healing is not the damage of the action, so the action can still have a number.
            (number.id, number.spell) = (self.next_id(), None);
            number.origin = number.id;
            number.usage = None;
            number.from = None;
            number.open = None;
        }
        // Enter does the act again after Undo. No sign gives temporary HP, so that number is over.
        if act == Act::Heal {
            number.whole = format!("+{amount}");
            number.words.clone_from(&number.whole);
        }
        let from = match act {
            Act::TempHp => Applied::None,
            _ => Applied::Field {
                number,
                also: self.page.also.clone(),
                // As the act applied them: Undo puts the save aside, and its marks count no more.
                shares: self
                    .dock
                    .shares
                    .keys()
                    .map(|&row| (row, self.share(row)))
                    .collect(),
            },
        };
        let shares = self.amount_shares(press);
        self.spend(from, &shares, press, Share::Full)
    }

    pub fn amount_refusal(&self) -> Option<String> {
        let refused = self.dock.refused.as_ref();
        let (_, reason) = refused.filter(|(words, _)| *words == self.amount())?;
        // It names first the row that F and H act on, also after an arrow key.
        let saves = reason.starts_with(SAVE_NEEDED);
        if saves && let Some(mut reason) = self.pending_save() {
            if let Some(keys) = self.save_keys() {
                reason.push(' ');
                reason.push_str(&keys);
            }
            return Some(reason);
        }
        Some(reason.clone())
    }

    pub fn damage_waits(&self, act: Act) -> Option<String> {
        if act != Act::Damage {
            return None;
        }
        self.save_caster()?;
        self.pending_save()
    }

    /// The action above the card, the compact strip and the other panels give the same next step.
    pub(super) fn save_amount_hint(&self, count: usize) -> Option<String> {
        if !self.has_save_amount() || count == 0 {
            return None;
        }
        let count = crate::design::count(count, "target", "targets");
        Some(match self.amount_action() {
            Some(Act::Heal) => format!("Enter heals {count}."),
            Some(Act::SetHp) => format!("Enter sets current HP on {count}."),
            Some(Act::Damage) => {
                let hint = self.save_keys().or_else(|| self.pending_save())?;
                format!("{count}. {hint}")
            }
            _ => format!("{count}. Check Amount."),
        })
    }

    pub fn target_hint(&self, panel: Panel) -> Option<String> {
        let armed = self.armed().is_some() && panel == Panel::Reference;
        if self.has_save_amount() {
            if armed {
                return None;
            }
            if let Some(hint) = self.save_amount_hint(self.targets().len()) {
                return Some(hint);
            }
        }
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
            let does = match self.enter_does() {
                Some(Enter::RollDamage) => "rolls the damage",
                _ => "deals damage",
            };
            let keys = self.save_keys().or_else(|| {
                let super::view::FightAction::Half(row) = self.ruling_key(true)? else {
                    return None;
                };
                let share = if self.takes_half(row) { "full" } else { "half" };
                Some(format!("H: {share} for {}.", self.rows()[row].shown_name()))
            });
            let keys = keys.map(|keys| format!(" {keys}")).unwrap_or_default();
            many.then(|| format!("{count} targets. Enter {does}.{keys}"))
        }
    }

    pub fn dock_roll(&self) -> Option<&crate::rolls::Rolled> {
        let (card, roll) = self.standalone.as_ref()?;
        card.is_none().then_some(roll)
    }

    /// The last roll, when its d20 shows a 20 or a 1, and if the verdict of an attack says it.
    pub fn natural(&self) -> Option<(crate::rolls::Natural, bool)> {
        self.natural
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
    fn a_higher_temporary_hp_stays_until_the_dm_says_so() {
        let mut run = started();
        let temps = |run: &super::Run| [0, 1].map(|row| run.row(row).temporary_hp);
        let kept = |run: &super::Run| {
            let mut notes = run.notes().into_iter();
            notes.find_map(|note| note.words.starts_with("Kept").then_some(note.words))
        };
        (
            run.fixture_row(0).temporary_hp,
            run.fixture_row(1).temporary_hp,
        ) = (9, 0);
        run.page.select_row(0);
        run.page.add_target(1);
        run.edit_amount("4".into());
        run.use_amount(Some(Act::TempHp));
        assert_eq!((temps(&run), run.amount()), ([9, 4], ""));
        let words = format!("Kept the higher temporary HP: 9 on {}.", run.row(0).name);
        assert_eq!(kept(&run), Some(words));
        run.fix(super::super::notes::Fix::LowerTempHp);
        assert_eq!((temps(&run), kept(&run)), ([4, 4], None));
        run.undo();
        assert_eq!(temps(&run), [9, 4]);
        // With no row that takes it there is no step.
        let steps = run.step_count();
        run.page.select_row(0);
        run.edit_amount("4".into());
        run.use_amount(Some(Act::TempHp));
        assert_eq!((run.step_count(), run.amount()), (steps, ""));
        assert!(kept(&run).is_some());
        run.play(super::Command::Damage(1, 1));
        assert_eq!(kept(&run), None, "it ends with the next act");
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
    }

    /// The number that Undo gives back can be changed or applied again. When the DM goes on
    /// without a change, nothing of it waits.
    #[test]
    fn undo_ends_a_number_that_the_dm_does_not_change() {
        type Change = fn(&mut super::Run);
        let cases: [(&str, Change, Option<&str>); 5] = [
            ("no change", |_| {}, None),
            (
                "another number",
                |run| run.edit_amount("6".into()),
                Some("6 damage"),
            ),
            (
                "half for one of two",
                |run| {
                    run.toggle_target(2);
                    run.toggle_half(1);
                },
                Some("4 damage"),
            ),
            (
                "a second target",
                |run| run.toggle_target(2),
                Some("8 damage"),
            ),
            (
                "the same number again",
                |run| {
                    run.edit_amount(String::new());
                    run.edit_amount("8".into());
                },
                Some("8 damage"),
            ),
        ];
        for (why, change, waits) in cases {
            let mut run = started();
            for (row, amount) in [(2, "5"), (1, "8")] {
                run.select(row);
                run.edit_amount(amount.into());
                run.use_amount(None);
            }
            let next = run.next_up();
            run.undo();
            assert_eq!((run.page.selected, run.amount()), (1, "8"), "{why}");
            change(&mut run);
            run.next_turn();
            assert_eq!(run.current(), next, "{why}");
            assert_eq!(run.unapplied(1).as_deref(), waits, "{why}");
        }
        // Several Undos leave nothing of the earlier ones, and Redo deals each number again.
        let mut run = started();
        let hps = |run: &super::Run| [1, 2].map(|row| run.row(row).hp().unwrap());
        let before = hps(&run);
        for (row, amount) in [(1, "3"), (2, "2")] {
            run.select(row);
            run.edit_amount(amount.into());
            run.use_amount(None);
        }
        let after = hps(&run);
        while run
            .last_step()
            .is_some_and(|words| words.contains("damage"))
        {
            run.undo();
        }
        assert_eq!((hps(&run), run.unapplied_note()), (before, None));
        while run.redo_label().is_some() {
            run.redo();
        }
        assert_eq!((hps(&run), run.unapplied_note()), (after, None));
        // A digit goes on only after what the DM types now.
        run.undo();
        assert_eq!((run.amount_goes_on(), run.amount()), (false, "2"));
        run.edit_amount("3".into());
        assert_eq!((run.amount_goes_on(), run.amount()), (true, "3"));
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

        // The row and the footer apply only the valid hit. Undo keeps the unfinished one.
        for row in [Some(1), None] {
            let mut run = started();
            run.fixture_row(1).temporary_hp = 0;
            for words in ["5-", "7"] {
                run.select(1);
                run.edit_amount(words.into());
                run.leave_amount();
            }
            assert_eq!(run.unapplied(1).as_deref(), Some("7 damage"));
            let ready = "Guard 2 · Check “5-”. 7 damage ready.";
            assert_eq!(run.unapplied_note().as_deref(), Some(ready));
            run.settle_unapplied(row, true);
            assert_eq!(run.row(1).hp(), Some(10));
            assert!(run.unapplied_note().unwrap().contains("“5-”"));
            run.undo();
            assert_eq!(run.row(1).hp(), Some(17));
            assert_eq!(run.unapplied_note().as_deref(), Some(ready));
            run.redo();
            assert_eq!(run.row(1).hp(), Some(10));
            assert!(run.unapplied_note().unwrap().contains("“5-”"));
        }
    }
}
