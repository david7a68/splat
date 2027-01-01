//! What the run page and its keys do and say.
use super::attack::Stage;
use super::command::{read_condition, same_roll};
use super::rolling::Share;
use super::{
    Command, Field, FocusTarget, Panel, Participant, PartySync, Phase, RowFocus, Run, State,
};
use crate::combat_sync::{CombatSync, SyncState};
use crate::design::{self, Status, colors, icons};
use crate::encounter_settings::Grouping;

pub const READ_ALOUD: &str = "Read-aloud and notes";
pub const CONDITIONS_HELP: &str = "Example: Bless 10 rounds. Splat counts it down.";
pub const CONDITIONS_HINT: &str = "No HP, AC or roll changes by itself. A time you type counts down at the end of that creature’s turn: Bless 10 rounds goes from 10 to 9. Add “, start of turn” or “, end of Mara’s turn” to count on another turn, or type “Lair action at 20” for a reminder at that count. Other effects stay local and do not sync.";

/// A command with its subject resolved. Only the keyboard can produce a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FightAction {
    Save(usize, bool),
    Half(usize),
    Concentration(usize),
    Conditions(usize),
    Effect(usize),
    Turns(usize),
    RuleHit(bool),
    Repeat,
    Refuse(&'static str),
}

impl FightAction {
    pub fn apply(self, run: &mut Run) {
        match self {
            Self::Save(row, made) => run.record_save_by_key(row, made),
            Self::Half(row) => {
                run.error = None;
                run.toggle_half(row);
            }
            Self::Concentration(row) => run.toggle_concentration(row),
            Self::Conditions(row) => run.conditions_for(row),
            Self::Effect(row) => run.effect_for(row),
            Self::Turns(row) => run.toggle_turns(row),
            Self::RuleHit(hit) => run.make_it(hit),
            Self::Repeat => run.attack_again(),
            Self::Refuse(reason) => run.error = Some(reason.into()),
        }
    }
}

pub fn condition_toggle<'a>(
    p: &'a Participant,
    index: usize,
    name: &str,
) -> (Option<&'a super::Condition>, Command) {
    match p.conditions.iter().enumerate().find(|(_, c)| c.named(name)) {
        Some((at, condition)) => (Some(condition), Command::RemoveCondition(index, at)),
        None => (None, Command::Condition(index, name.to_owned())),
    }
}

pub fn other_effects(
    p: &Participant,
    name_of: impl Fn(&str) -> Option<String>,
) -> Vec<(usize, String)> {
    p.conditions
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            super::recognized_condition(c.name()).is_none()
                || (c.is_effect() && c.count().is_none())
        })
        .map(|(at, c)| {
            let words = c.words_as(&p.counter_label(c));
            match c.clock_words(&name_of) {
                Some(clock) => (at, format!("{words} · {clock}")),
                None => (at, words),
            }
        })
        .collect()
}

pub const ONE_FIRST: &str = "Choose one creature first.";

/// One act on each of the rows, as one step.
pub fn on_each(mut commands: Vec<Command>) -> Command {
    match commands.len() {
        1 => commands.remove(0),
        _ => Command::Several(commands),
    }
}

fn other_effect_command(
    p: &Participant,
    index: usize,
    typed: &str,
    read: &super::Condition,
) -> Result<Command, String> {
    let as_typed = Command::Condition(index, typed.to_owned());
    if read.is_effect() {
        return Ok(as_typed);
    }
    let mut names = p.conditions.iter().map(super::Condition::name);
    let exhausted = names.any(|name| exhaustion(name).is_some());
    if exhausted && exhaustion_misses(typed) {
        return Err(format!(
            "“{typed}” has no level from 1 to 6. The level of exhaustion did not change."
        ));
    }
    let level = exhaustion(typed).filter(|_| exhausted);
    let level = level.or_else(|| exhaustion_alone(typed));
    Ok(level.map_or(as_typed, |level| set_exhaustion(index, level)))
}

pub fn pending_words(sync: &CombatSync) -> String {
    if sync.awaiting_action() {
        return "D&D Beyond has not confirmed this request. Check the sheet before trying again."
            .into();
    }
    let groups = sync.unsent_group_names().join(", ");
    let what = if groups.is_empty() {
        String::new()
    } else {
        format!(" ({groups})")
    };
    format!("Its changes{what} have not reached D&D Beyond yet. Splat tries again by itself.")
}

pub fn sync_status(state: SyncState) -> Status<'static> {
    let s = colors().sync;
    let (icon, word, color) = match state {
        SyncState::Off => (icons::SYNC_OFF, "Sync off", s.off),
        SyncState::FirstRead => (icons::BUSY, "Reading sheet…", s.first_read),
        SyncState::Matching => (icons::OK, "Matched at last read", s.matching),
        SyncState::Pending => (icons::REFRESH, "Sync pending", s.pending),
        SyncState::Conflict => (icons::WARN, "Conflict", s.conflict),
        SyncState::ReadOnly => (icons::READ_ONLY, "Sync read-only", s.read_only),
        SyncState::NotSent => (
            icons::WARN,
            crate::combat_sync::UNSENT_SHEET_CHANGES,
            colors().result.warning,
        ),
        SyncState::Stopped => (icons::SYNC_OFF, "Sync stopped", s.pending),
        SyncState::Error => (icons::ERROR, "Sync error", s.error),
    };
    Status { icon, word, color }
}

/// What the DM must hear at the start of a turn. One reminder can have a dot of its own.
pub struct Reminders {
    pub whole: String,
    pub first: String,
    /// How many there are after the first.
    pub more: usize,
    /// With the name of the creature on turn.
    pub full: String,
}

impl Run {
    pub fn step_exhaustion(&mut self, index: usize, up: bool) {
        let mut conditions = self.rows()[index].conditions.iter().enumerate();
        let level = |(at, c): (usize, &super::Condition)| Some((at, exhaustion(c.name())?));
        let Some((at, level)) = conditions.find_map(level) else {
            return;
        };
        let command = match up {
            true if level >= 6 => return,
            true => set_exhaustion(index, level + 1),
            false if level <= 1 => Command::RemoveCondition(index, at),
            false => set_exhaustion(index, level - 1),
        };
        self.run_command(command);
    }

    pub fn run_command(&mut self, command: Command) {
        self.try_command(command);
    }

    pub(super) fn try_command(&mut self, command: Command) -> bool {
        use Command as C;
        let keeps_keyboard = matches!(
            command,
            C::Initiative(..) | C::Health(..) | C::TempHp(..) | C::Bonus(..) | C::RollNpcs(_)
        );
        let noted = match &command {
            C::Note(index, _) => self.rows().get(*index).map(|p| p.key.clone()),
            _ => None,
        };
        if let Err(error) = self.apply(command) {
            self.error = Some(error);
            return false;
        }
        if let Some(key) = noted {
            self.take_typed(&key, Field::Note);
            self.page.focus = Some(FocusTarget::Row(key, RowFocus::Note));
            return true;
        }
        let starts_turn = self.steps.last().is_some_and(|step| step.starts_turn);
        if starts_turn || !keeps_keyboard {
            self.page.end_act(starts_turn);
        }
        true
    }

    pub(super) fn clear_targets(&mut self) {
        self.dock.shares.clear();
        self.page.clear_targets();
    }

    pub fn key_row(&self) -> usize {
        let key = self.page.keyboard_row.as_deref();
        key.and_then(|key| self.row_of(key))
            .unwrap_or(self.page.selected)
    }

    pub fn keyboard_mark(&self) -> Option<usize> {
        Some(self.key_row()).filter(|row| *row != self.page.selected)
    }

    pub(super) fn set_key_row(&mut self, row: usize) {
        self.page.keyboard_row = self.rows().get(row).map(|p| p.key.clone());
    }

    pub fn step_key_row(&mut self, delta: isize) {
        self.amount_is_for_targets();
        if let Some(row) = self.beside_in_order(self.key_row(), delta) {
            self.set_key_row(row);
            self.page.scroll = true;
        }
    }

    /// Where the keyboard goes when a row leaves in `next`: its row, else the next one of the
    /// list that stays, else the one before. None: no row leaves.
    pub(super) fn keyboard_in(&self, next: &State) -> Option<usize> {
        let order = self.state.listed();
        order.iter().find(|row| !next.has(**row))?;
        let at = order.iter().position(|row| *row == self.key_row());
        let (before, after) = order.split_at(at.unwrap_or_default());
        let mut near = after.iter().chain(before.iter().rev());
        near.find(|row| next.has(**row)).copied()
    }

    fn beside_in_order(&self, row: usize, delta: isize) -> Option<usize> {
        let order = self.state.listed();
        let at = order.iter().position(|i| *i == row)?;
        Some(order[at.saturating_add_signed(delta).min(order.len() - 1)])
    }

    pub fn toggle_key_row_target(&mut self) {
        let row = self.key_row();
        if self.save_caster().is_some() {
            self.target(row, None);
            return;
        }
        self.toggle_target(row);
        self.set_key_row(row);
    }

    pub fn can_toggle_half(&self, row: usize) -> bool {
        self.half_refused(row).is_none()
    }

    /// Why no half share is possible for the row now.
    fn half_refused(&self, row: usize) -> Option<&'static str> {
        if self.amount().trim_start().starts_with(['=', '+']) {
            return Some("Half is for damage only.");
        }
        if self.targets().is_empty() {
            return Some("Choose a target first.");
        }
        if !self.is_target(row) {
            return Some("Half is for a target. Choose this creature first.");
        }
        let shares = !self.page.also.is_empty() || self.takes_half(row) || self.has_save_amount();
        (!shares || self.typed_for_one()).then_some("For one target, type the damage it takes.")
    }

    /// For one target the DM types its exact loss, unless they then rule out damage.
    pub(super) fn typed_for_one(&self) -> bool {
        self.amount_typed() && self.save_caster().is_some() && self.page.also.is_empty()
    }

    pub(super) fn share(&self, row: usize) -> Share {
        match self.dock.shares.get(&row).copied() {
            Some(Share::RuledZero) => Share::Zero,
            Some(share) if !self.typed_for_one() => share,
            _ => Share::Full,
        }
    }

    pub fn takes_half(&self, row: usize) -> bool {
        self.share(row) == Share::Half
    }

    pub fn invalid_total(text: &str) -> bool {
        !text.trim().is_empty() && crate::design::parse_signed(text).is_none()
    }

    pub fn open_initiative(&mut self, index: usize) {
        if index < self.rows().len() {
            // Edit has a field for the same total: one of the two is open.
            if self.page.corrects(index) {
                return self.focus_row(index, RowFocus::CorrectTotal);
            }
            self.page.live_initiative = Some(index);
            self.focus_row(index, RowFocus::InlineTotal);
        }
    }

    pub fn total_text(&self, index: usize) -> String {
        let p = &self.rows()[index];
        match self.typed(&p.key, Field::Total) {
            Some(typed) => typed.to_owned(),
            None => p.initiative.map_or_else(String::new, |n| n.to_string()),
        }
    }

    pub fn edit_total(&mut self, index: usize, words: &str) {
        let p = &self.rows()[index];
        let (key, new) = (p.key.clone(), design::parse_signed(words) != p.initiative);
        self.type_in(&key, Field::Total, words);
        if self.state.phase == Phase::Setup && new && !Self::invalid_total(words) {
            let total = design::parse_signed(words);
            self.run_command(Command::Initiative(index, total));
        }
    }

    pub fn submit_total(&mut self, index: usize) {
        let words = self.total_text(index);
        if Self::invalid_total(&words) {
            return;
        }
        let total = design::parse_signed(&words);
        if total.is_some()
            && total != self.rows()[index].initiative
            && !self.try_command(Command::Initiative(index, total))
        {
            return;
        }
        let closes = self.page.inline_total(index);
        self.cancel_total(index);
        if closes {
            self.page.give_keyboard_back();
        } else {
            self.page.end_act(false);
        }
    }

    pub fn leave_total(&mut self, index: usize) {
        if self.page.live_initiative == Some(index) && !Self::invalid_total(&self.total_text(index))
        {
            self.cancel_total(index);
        }
    }

    pub fn cancel_total(&mut self, index: usize) {
        let key = self.rows()[index].key.clone();
        self.take_typed(&key, Field::Total);
        self.page.live_initiative = None;
    }

    /// The rows with one total that no shared roll explains, in their order.
    pub fn ties(&self) -> Option<String> {
        let order = self.state.order.iter().map(|row| &self.rows()[*row]);
        let order: Vec<_> = order.filter(|p| p.present).collect();
        let tied = order.chunk_by(|a, b| a.initiative.is_some() && a.initiative == b.initiative);
        let tied = tied.filter_map(|rows| {
            let rolls = rows.chunk_by(|a, b| same_roll(a, b));
            let names: Vec<_> = rolls.map(|rows| rows[0].shown_name()).collect();
            (names.len() > 1).then(|| names.join(" before "))
        });
        let tied: Vec<_> = tied.collect();
        let words = splat_campaign::name_list(&tied);
        (!tied.is_empty()).then(|| format!("Same total: {words}"))
    }

    pub fn roll_npcs(&mut self, mode: Grouping) {
        if !self.try_command(Command::RollNpcs(mode)) {
            return;
        }
        self.focus_missing(0..self.rows().len());
    }

    pub fn initiative_entered(&mut self, index: usize) {
        let count = self.rows().len();
        self.focus_missing((1..count).map(|step| (index + step) % count));
    }

    fn focus_missing(&mut self, mut rows: impl Iterator<Item = usize>) {
        let missing = rows.find(|i| {
            let p = &self.rows()[*i];
            p.present && (p.initiative.is_none() || Self::invalid_total(&self.total_text(*i)))
        });
        if let Some(index) = missing {
            self.focus_row(index, RowFocus::SetupTotal);
        } else if self.setup_blocked().is_none() {
            self.page.focus = Some(FocusTarget::Begin);
        } else {
            self.page.give_keyboard_back();
        }
    }

    pub fn toggle_target(&mut self, index: usize) {
        // A correction of a stopped save belongs only to its original target.
        if self.correcting_save() {
            self.leave_amount();
        }
        self.choose_targets(|run| run.put_or_take_target(index));
    }

    fn put_or_take_target(&mut self, index: usize) {
        self.amount_is_for_targets();
        if self.is_target(index) {
            if !self.retarget(|run| run.page.remove_target(index)) {
                return;
            }
            self.dock.shares.remove(&index);
            if self.strike().is_some_and(|strike| strike.row == index) {
                self.set_stage(Stage::Aim);
            }
        } else {
            self.page.add_target(index);
        }
        self.dock.refused = None;
        self.page.focus = Some(FocusTarget::Amount);
    }

    pub fn row_click(&mut self, index: usize, mode: Option<crate::rolls::Mode>) {
        if let Some(open) = self.page.live_initiative.filter(|open| *open != index) {
            self.leave_total(open);
        }
        let ctrl = mode == Some(crate::rolls::Mode::Disadvantage);
        // A press beside the mark throws no ruling away. Ctrl+click and Space take the target out.
        if self.ruled_by_dm(index) && !ctrl {
            return;
        }
        if self.target(index, mode) {
            return;
        }
        if ctrl {
            self.toggle_target(index);
        } else {
            self.select(index);
        }
    }

    pub fn on_condition(
        &mut self,
        row: usize,
        shown: &super::Condition,
        command: impl FnOnce(usize, usize) -> Command,
    ) {
        let conditions = &self.rows()[row].conditions;
        if let Some(at) = conditions.iter().position(|c| c == shown) {
            self.run_command(command(row, at));
        }
    }

    /// What Alt+A and the row menu do about the turns of the row: words, a hint and the act.
    pub fn turns_action(&self, row: usize) -> (&'static str, &'static str, Command) {
        let p = &self.rows()[row];
        match (
            p.present,
            p.can_choose_turns(&self.state.phase),
            p.out_at_zero,
        ) {
            (false, ..) => (
                "Mark present",
                "Give this participant turns again",
                Command::Presence(row, true),
            ),
            (true, false, _) => (
                "Mark absent",
                "Skip this participant’s turns until marked present",
                Command::Presence(row, false),
            ),
            (true, true, true) => (
                "Keep its turns",
                "It acts at 0 HP",
                Command::Turns(row, true),
            ),
            (true, true, false) => (
                "Skip its turns",
                "It leaves the turn order while it is at 0 HP",
                Command::Turns(row, false),
            ),
        }
    }

    pub fn toggle_turns(&mut self, row: usize) {
        let (.., command) = self.turns_action(row);
        // Only the row offered in Add to fight owns that member’s pending total.
        if matches!(command, Command::Presence(_, true))
            && let Some(join) = self
                .members_to_join()
                .into_iter()
                .find(|join| join.absent == Some(row))
        {
            return self.mark_present(row, &join);
        }
        self.run_command(command);
    }

    pub fn remove_row(&mut self, row: usize) {
        self.run_command(Command::Remove(row));
    }

    /// From the menu of a row. The ring of the keyboard stays on its row. When that row goes, the
    /// keyboard goes where the panel is, not to the next row.
    pub fn remove_by_menu(&mut self, row: usize) {
        let leaves = &self.rows()[row].key;
        let ring = self.page.keyboard_row.clone();
        let ring = ring.filter(|ring| ring != leaves);
        self.remove_row(row);
        if self.error.is_none() {
            self.page.keyboard_row = ring;
        }
    }

    pub fn toggle_concentration(&mut self, index: usize) {
        self.run_command(Command::Concentration(
            index,
            !self.rows()[index].concentrates(),
        ));
    }

    /// The dock and Alt+C both require one participant. The row menu names one explicitly.
    pub fn concentration_action(&self, row: usize) -> FightAction {
        match self.several() {
            Some(_) => FightAction::Refuse(ONE_FIRST),
            None => FightAction::Concentration(row),
        }
    }

    /// F and H answer the next open save. Only H can fall back to a share.
    pub fn ruling_key(&self, made: bool) -> Option<FightAction> {
        if !self.letters_are_keys() {
            return None;
        }
        if let Some(row) = self.next_save() {
            return Some(FightAction::Save(row, made));
        }
        if !made {
            return None;
        }
        let row = self.key_row();
        Some(match self.half_refused(row) {
            Some(reason) => FightAction::Refuse(reason),
            None => FightAction::Half(row),
        })
    }

    pub fn toggle_half(&mut self, index: usize) {
        if !self.can_toggle_half(index) {
            return;
        }
        let half = self.takes_half(index);
        let share = if half { Share::Full } else { Share::Half };
        self.choose_targets(|run| run.set_share(index, share));
        self.page.focus = Some(FocusTarget::Amount);
    }

    pub fn is_target(&self, row: usize) -> bool {
        (row == self.page.selected || self.page.also.contains(&row))
            && (Some(row) != self.save_caster() || self.has_save(row))
    }

    pub fn targets(&self) -> Vec<usize> {
        let rows = self.state.listed().into_iter();
        rows.filter(|index| self.is_target(*index)).collect()
    }

    /// The targets as the panel names them. The row that F and H act on is always the first.
    pub fn named_targets(&self) -> Vec<usize> {
        let (mut rows, next) = (self.targets(), self.next_save());
        if let Some(at) = rows.iter().position(|row| Some(*row) == next) {
            rows[..=at].rotate_right(1);
        }
        rows
    }

    /// The rows that Conditions and Effect change: each target, else the row that the panel names.
    pub fn subjects(&self) -> Vec<usize> {
        match self.several() {
            Some(_) => self.targets(),
            None => vec![self.page.selected],
        }
    }

    /// How many creatures the panel is about, if more than one.
    pub fn several(&self) -> Option<usize> {
        Some(self.targets().len()).filter(|count| *count > 1)
    }

    pub(super) fn damage_share(&self, row: usize, amount: i64) -> i64 {
        self.share(row).of(amount)
    }

    pub fn select(&mut self, index: usize) {
        self.page.reveal_card();
        if self.targets() != [index] || self.save_caster().is_some() {
            self.leave_targets();
        }
        self.clear_targets();
        if self.page.selected != index {
            self.page.scroll = true;
        }
        self.page.select_row(index);
        self.leave_strike(index);
        self.page.focus = Some(FocusTarget::Amount);
    }

    /// What the last step did to the hit points of the row, until the next step.
    pub fn hp_change(&self, row: usize) -> Option<i64> {
        let step = self.next_step(false);
        let step = step.filter(|_| self.state.phase == Phase::Running)?;
        let life = |p: &Option<Participant>| {
            let p = p.as_ref()?;
            Some(p.hp()? + p.temporary_hp)
        };
        let [was, now] = step.rows.get(&row)?;
        Some(life(now)? - life(was)?).filter(|change| *change != 0)
    }

    /// The last step put the row in the fight. It is so until the next step.
    pub fn just_joined(&self, row: usize) -> bool {
        let step = self.next_step(false);
        let step = step.filter(|_| self.state.phase == Phase::Running);
        step.and_then(|step| step.rows.get(&row))
            .is_some_and(|[was, now]| was.is_none() && now.is_some())
    }

    /// Makes the panel name `row`. One of several targets comes first and leaves none out.
    pub(super) fn bring(&mut self, row: usize) {
        if self.page.also.contains(&row) {
            self.retarget(|run| {
                run.page.also.remove(&row);
                run.page.also.insert(run.page.selected);
                run.page.select_row(row);
            });
        } else if self.page.selected != row {
            if self.save_caster().is_some() {
                self.put_action_aside();
            }
            self.select(row);
        }
        self.page.keyboard_row = None;
    }

    pub fn follow_with_keyboard(&mut self) {
        self.page.follow_with_keyboard();
    }

    pub fn step_selection(&mut self, delta: isize) {
        // Selecting the same row again would give Enter to Amount at either end.
        if let Some(row) = self.beside_in_order(self.page.selected, delta)
            && row != self.page.selected
        {
            self.select(row);
        }
    }

    pub(super) fn sync_word(&self, index: usize) -> Option<SyncState> {
        self.syncs.get(&index).map(|sync| sync.state())
    }

    pub fn party_sync_off(&self) -> bool {
        let linked = self.linked_participants();
        let on = |index: &usize| self.syncs.get(index).is_some_and(|sync| sync.enabled);
        !linked.is_empty() && !self.keep_party_synced && !linked.iter().any(on)
    }

    pub fn row_sync_word(&self, index: usize) -> Option<SyncState> {
        self.sync_word(index).filter(|state| {
            *state != SyncState::Stopped && !(*state == SyncState::Off && self.party_sync_off())
        })
    }

    pub fn conc_save_dc(&self, index: usize) -> Option<u32> {
        self.state.conc_check(index)
    }

    pub fn inspect_record(&mut self, row: usize, field: RowFocus) {
        self.bring(row);
        self.page.show(Panel::Record);
        self.page.make_room();
        self.focus_row(row, field);
    }

    pub fn conditions_for(&mut self, row: usize) {
        self.bring(row);
        self.page.panel = Panel::Conditions;
        self.page.wants_side_closed = true;
        self.focus_row(row, RowFocus::Conditions);
    }

    /// Of several targets, one that has the condition keeps it, with its time.
    fn effect_command(&self, typed: &str) -> Result<Command, String> {
        let read = read_condition(&self.state, typed)?;
        let name = read.name();
        let mut rows = self.subjects();
        if rows.len() > 1 {
            rows.retain(|row| !self.rows()[*row].conditions.iter().any(|c| c.named(name)));
        }
        if rows.is_empty() {
            return Err(format!(
                "Each target has {name}. Choose one creature to change it."
            ));
        }
        let command = |row: usize| other_effect_command(&self.rows()[row], row, typed, &read);
        let commands = rows.into_iter().map(command).collect::<Result<_, _>>()?;
        Ok(on_each(commands))
    }

    /// A step or sheet update can remove the reason without changing the draft or selection.
    /// Check the same request again, but never submit it.
    pub(super) fn recheck_effect_refusal(&mut self) {
        let Some((key, why)) = &self.page.effect_refused else {
            return;
        };
        let draft = self.typed(key, Field::Effect);
        let now = draft.and_then(|words| self.effect_command(words.trim()).err());
        if now.as_ref() != Some(why) {
            self.page.effect_refused = None;
        }
    }

    pub fn effect_refusal(&self, key: &str) -> Option<&str> {
        let (owner, why) = self.page.effect_refused.as_ref()?;
        (owner == key).then_some(why)
    }

    pub fn submit_effect(&mut self, key: &str) {
        let Some(index) = self.row_of(key) else {
            return;
        };
        let typed = self.typed(key, Field::Effect).unwrap_or_default().trim();
        let typed = typed.to_owned();
        if !typed.is_empty()
            && let Err(why) = self
                .effect_command(&typed)
                .and_then(|command| self.apply(command))
        {
            self.page.effect_refused = Some((key.to_owned(), why));
            return;
        }
        self.take_typed(key, Field::Effect);
        let inline = self.page.effect_open.as_deref() == Some(key);
        if !typed.is_empty() && !inline {
            // Conditions stays open, so a second effect can follow there.
            self.focus_row(index, RowFocus::OtherEffect);
        } else if self.state.phase == Phase::Running {
            self.page.effect_open = None;
            self.follow_with_keyboard();
        }
    }

    pub fn leave_effect(&mut self, key: &str) {
        if self.typed(key, Field::Effect).is_none_or(str::is_empty) {
            self.page.effect_open.take_if(|open| open == key);
        }
    }

    pub fn effect_for(&mut self, row: usize) {
        if self.state.phase != Phase::Running {
            return;
        }
        self.bring(row);
        let key = self.rows()[row].key.clone();
        self.focus_row(row, RowFocus::InlineEffect);
        self.page.effect_open = Some(key);
    }

    pub fn sync_needs_sign_in(&self) -> bool {
        !self.connected && !self.simulate_connection && !self.linked_participants().is_empty()
    }

    /// Its sheets sync, and only an account is missing.
    pub fn sync_waits_for_account(&self) -> bool {
        self.sync_needs_sign_in() && !self.party_sync_off()
    }

    pub fn save_state(&self) -> design::Save<'static> {
        design::Save {
            changed: self.unsaved,
            conflict: self.has_disk_conflict(),
            failed: self.fault.is_some(),
            saved: true,
            ..Default::default()
        }
    }

    pub fn request_close(&mut self) -> bool {
        self.leave_amount();
        let closed = self.closes_without_asking() && self.close_run().is_ok();
        if !closed {
            self.ask_close();
        }
        closed
    }

    pub fn closes_without_asking(&self) -> bool {
        self.fault.is_none()
            && self.unsent_names().is_empty()
            && self.sync_names(CombatSync::unsent_only_here).is_empty()
            && self.close_block().is_none()
    }

    pub fn close_run(&mut self) -> Result<(), String> {
        if let Some(reason) = self.close_block() {
            self.error = Some(reason.to_owned());
            return Err(reason.to_owned());
        }
        self.mark_closed();
        if let Err(error) = self.save() {
            if self.storage.is_none() {
                self.error = Some(error.clone());
            }
            return Err(error);
        }
        self.dialog = super::Dialog::None;
        Ok(())
    }

    pub fn toggle_party_sync(&mut self) {
        let plan = self.party_sync_plan();
        if let PartySync::Stop(_) = plan {
            let syncs = self.syncs.iter();
            let named = syncs
                .filter_map(|(index, sync)| Some((self.rows().get(*index)?.shown_name(), sync)));
            let mut review = crate::combat_sync::unfinished(named);
            for (index, player) in self.unsent_players() {
                let sync = self.syncs.get(&index);
                if sync.is_none_or(|sync| !sync.ready() && !sync.pending_changes()) {
                    let review = review.get_or_insert_default();
                    review.push(crate::combat_sync::unsent(&player.shown_name()));
                }
            }
            if let Some(review) = review {
                return self.open_dialog(super::Dialog::Stop(review));
            }
        }
        self.set_party_sync(plan);
    }

    pub fn answer_stop(&mut self, stop: bool) {
        if self.stopping().is_none() {
            return;
        }
        self.dismiss_dialog();
        if stop {
            self.set_party_sync(PartySync::Stop(self.syncs.keys().copied().collect()));
        }
    }

    fn set_party_sync(&mut self, plan: PartySync) {
        self.keep_party_synced = matches!(plan, PartySync::Start(_));
        self.changed();
        self.apply_party_sync(plan);
    }

    pub fn setup_heal(&self, key: &str) -> Result<(usize, i64), String> {
        let index = self
            .row_of(key)
            .ok_or("This participant is no longer here.")?;
        let p = &self.rows()[index];
        if p.hp().is_some() && p.hp() == p.max_hp {
            return Err("Already at full HP.".to_owned());
        }
        let words = self.typed(key, Field::Heal).unwrap_or_default();
        match super::dock::Amount::read(words)?.act(Some(super::dock::Act::Heal))? {
            (_, 0) => Err("Type a whole number above 0 to heal.".to_owned()),
            (_, amount) => Ok((index, amount)),
        }
    }

    pub fn heal_in_setup(&mut self, key: &str) {
        match self.setup_heal(key) {
            Ok((index, amount)) => {
                if self.try_command(Command::Heal(index, amount)) {
                    self.take_typed(key, Field::Heal);
                }
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    pub fn add_note(&mut self, key: &str) {
        if let Some(index) = self.row_of(key).filter(|_| !self.ended())
            && let Some(words) = self.typed(key, Field::Note)
            && !words.trim().is_empty()
        {
            self.run_command(Command::Note(index, words.to_owned()));
        }
    }

    pub fn set_tag(&mut self, key: &str) {
        if let Some(index) = self.row_of(key)
            && let Some(words) = self.typed(key, Field::Tag)
            && self.try_command(Command::Tag(index, words.to_owned()))
        {
            self.take_typed(key, Field::Tag);
        }
    }

    pub fn turn_reminders(&self) -> Option<Reminders> {
        if self.state.phase != Phase::Running {
            return None;
        }
        let p = &self.rows()[self.current()?];
        let mut reminders: Vec<String> = p
            .conditions
            .iter()
            .filter_map(super::Condition::reminder)
            .collect();
        for (_, other) in self.state.here().filter(|(_, o)| o.key != p.key) {
            let on_turn = |c: &&super::Condition| {
                c.clock().and_then(|clock| clock.by.as_deref()) == Some(&p.key)
            };
            let theirs = other.conditions.iter().filter(on_turn);
            let theirs = theirs.filter_map(super::Condition::reminder);
            reminders.extend(theirs.map(|words| format!("{}: {words}", other.shown_name())));
        }
        reminders.splice(0..0, self.state.said.iter().cloned());
        let whole = reminders.join(" · ");
        Some(Reminders {
            first: reminders.first()?.clone(),
            more: reminders.len() - 1,
            full: format!("Reminders for {}: {whole}", p.shown_name()),
            whole,
        })
    }

    /// Each enemy that is here has 0 HP, and somebody can still take a turn.
    pub fn enemies_are_down(&self) -> bool {
        let enemies = || {
            self.state
                .here()
                .filter(|(_, p)| p.present && p.side == "enemies")
        };
        self.state.phase == Phase::Running
            && self.state.no_turns().is_none()
            && enemies().next().is_some()
            && enemies().all(|(_, p)| p.hp() == Some(0))
    }

    /// The row of a creature in the fight. One that left has none, so nothing can act for it.
    pub fn row_of(&self, key: &str) -> Option<usize> {
        let row = self.rows().iter().position(|p| p.key == key);
        self.existing(row)
    }

    /// The name of a creature, also of one that left: its effect on another row still names it.
    pub fn name_even_if_gone(&self, key: &str) -> Option<String> {
        let mut rows = self.rows().iter();
        rows.find(|p| p.key == key).map(Participant::shown_name)
    }

    pub fn setup_tie_directions_at(
        &self,
        index: usize,
        position: usize,
    ) -> Option<(usize, Option<usize>, Option<usize>)> {
        let p = &self.rows()[index];
        if self.initiative.roster_ties || !p.present || p.initiative.is_none() {
            return None;
        }
        let row = |at: &usize| &self.rows()[self.state.order[*at]];
        let present = |at: &usize| row(at).present;
        let tied = |at: &usize| row(at).initiative == p.initiative;
        let up = (0..position).rev().find(present).filter(tied);
        let mut after = position + 1..self.state.order.len();
        let down = after.find(present).filter(tied);
        (up.is_some() || down.is_some()).then_some((position, up, down))
    }
}

pub use splat_content::combat::exhaustion;
use splat_content::combat::{exhaustion_alone, exhaustion_misses};

fn set_exhaustion(index: usize, level: u8) -> Command {
    Command::Condition(index, format!("Exhaustion ({level})"))
}

pub fn change_origin(p: &Participant, rows: &[splat::content::overrides::Row]) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(added) = &p.added_from
        && (rows.is_empty() || added.group.is_empty())
    {
        parts.push(if added.group.is_empty() {
            "Added by hand".into()
        } else {
            format!("Arrived with {}", added.group)
        });
    }
    if p.named_stat_block() && !rows.iter().any(|row| row.label == "Name") {
        parts.push(format!("as {}", p.definition.name));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub const CONFLICT_ADVICE: &str = "Choose which values to keep, or close and choose next time.";

pub fn concentration_mark() -> (String, crate::design::Color) {
    (
        format!("{} Concentrating", icons::CONCENTRATING),
        colors().participant.concentrating,
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::{linked, run};
    use super::super::{arrivals, notes};
    use super::*;
    use splat::content::Entry;
    use splat::content::overrides::Row;
    use std::sync::Arc;

    #[test]
    fn a_stat_block_that_changed_since_the_fight_began_says_so() {
        let wolf = "definitions/creatures/wolf.md";
        let source = splat::content::definitions::source_file(wolf).unwrap();
        let read = |source: &str| Entry::parse("Wolf.md", source).unwrap();
        let now = read(source);
        let mut copy = now.clone();
        copy.fields.insert("splat_schema".into(), 2.into());
        copy.fields
            .insert("splat_run_source_owner".into(), "Ashen Marches".into());
        let mut spaced = now.clone();
        spaced.body = format!("{}\n\n", spaced.body).into();
        let mut attack = now.clone();
        attack.body = format!("{}A new attack.\n", attack.body).into();
        let hp = read(&source.replace("| Hit Points | 11", "| Hit Points | 12"));
        let words = "This stat block uses the copy from the start of the fight. Wolf.md";
        for (current, unreadable, ending) in [
            (Some(&now), false, None),
            (Some(&spaced), false, None),
            (Some(&attack), false, Some("has changed.")),
            (Some(&hp), false, Some("has changed.")),
            (None, true, Some("cannot be read now.")),
            (None, false, Some("is not available in this campaign now.")),
        ] {
            let expected = ending.map(|ending| format!("{words} {ending}"));
            assert_eq!(notes::snapshot_words(&copy, current, unreadable), expected);
        }
        copy.fields.insert("splat_external".into(), true.into());
        let sheet = notes::snapshot_words(&copy, None, false).unwrap();
        assert!(sheet.starts_with("This sheet uses the copy"));
    }

    #[test]
    fn exhaustion_moves_one_level_a_step_from_one_to_six() {
        let mut run = run();
        run.step_exhaustion(0, true);
        assert_eq!(run.step_count(), 0, "a row with none has no stepper");
        run.play(Command::Condition(0, "Exhaustion".into()));
        let level = |run: &Run| {
            let mut names = run
                .row(0)
                .conditions
                .iter()
                .map(super::super::Condition::name);
            names.find_map(exhaustion)
        };
        let before = run.step_count();
        for expected in [2, 3, 4, 5, 6, 6] {
            run.step_exhaustion(0, true);
            assert_eq!(level(&run), Some(expected));
        }
        assert_eq!(run.step_count(), before + 5);
        run.step_exhaustion(0, false);
        let label = run.undo_label();
        assert!(label.starts_with("Undo: exhaustion 6 → 5 on "), "{label}");
        run.undo();
        assert_eq!(level(&run), Some(6));
        (0..6).for_each(|_| run.step_exhaustion(0, false));
        assert_eq!(level(&run), None);
        for (name, level, more) in [
            ("Exhaustion 3", 3, false),
            ("Exhaustion (2) from the march", 2, true),
            ("exhaustion level 2", 2, false),
            ("Exhaustion (Level 4)", 4, false),
            ("Exhaustion: 2", 2, false),
            ("Exhaustion 10 minutes", 1, true),
            ("Exhaustion 5 Minutes", 1, true),
            ("Exhaustion 1 hour", 1, true),
            ("Exhaustion (5 minutes)", 1, true),
            ("Exhaustion level 5 from the march", 5, true),
            ("Exhaustion 3 from the march", 3, true),
            ("Exhaustion 2 levels", 2, true),
            ("Exhaustion 7", 1, false),
            ("Exhaustion (0)", 1, false),
            ("Exhaustion", 1, false),
        ] {
            assert_eq!(exhaustion(name), Some(level), "{name}");
            let says_more = splat_content::combat::exhaustion_says_more(name);
            assert_eq!(says_more, more, "{name}");
        }
        for (name, sent) in [
            ("Exhaustion 3", Some(3)),
            ("Exhaustion (2) from the march", None),
            ("Exhaustion (9)", None),
        ] {
            let sent = sent.map(|level: u8| (4, level.into()));
            assert_eq!(super::super::recognized_condition(name), sent, "{name}");
        }
        // A level alone is written as D&D Beyond reads it. A number that is no level stays as typed.
        let key = run.row(0).key.clone();
        for (typed, kept, sent) in [
            ("Exhaustion 7", "Exhaustion 7", false),
            ("Exhaustion: 2", "Exhaustion (2)", true),
        ] {
            run.type_in(&key, Field::Effect, typed);
            run.submit_effect(&key);
            let kept = run.row(0).conditions.iter().position(|c| c.named(kept));
            let row = kept.expect(typed);
            let name = run.row(0).conditions[row].name();
            assert_eq!(super::super::recognized_condition(name).is_some(), sent);
            run.play(Command::RemoveCondition(0, row));
        }
        // On a sheet with a level, the typed level goes to D&D Beyond, and not level 1.
        linked(&mut run, 0, "7");
        run.play(Command::Condition(0, "Exhaustion (3)".into()));
        for (typed, refused) in [
            ("Exhaustion 4 until a long rest", false),
            ("Exhaustion 7", true),
            ("Exhaustion 2 days", true),
        ] {
            run.type_in(&key, Field::Effect, typed);
            run.submit_effect(&key);
            let why = run.page.effect_refused.take();
            assert_eq!(why.is_some(), refused, "{typed}: {why:?}");
            let conditions = run.row(0).conditions.iter();
            let mut sent = conditions.filter_map(|c| super::super::recognized_condition(c.name()));
            let level = sent.find(|(id, _)| *id == 4);
            assert_eq!(level, Some((4, 4.into())), "{typed}");
        }
    }

    #[test]
    fn rows_with_one_total_can_change_places_and_an_empty_table_cannot_begin() {
        let mut run = run();
        for row in 0..3 {
            run.fixture_row(row).initiative = Some(17);
        }
        assert_eq!(
            run.setup_tie_directions_at(1, 1),
            Some((1, Some(0), Some(2)))
        );
        let tied = "Same total: Guard 1 before Guard 2 before Guard 3";
        assert_eq!(run.ties().as_deref(), Some(tied));
        for (shared, tied) in [(2, Some("Same total: Guard 1 before Guard 3")), (3, None)] {
            for row in 0..shared {
                run.fixture_row(row).shared_roll = Some("one roll".into());
            }
            assert_eq!(run.ties().as_deref(), tied, "one roll is no tie");
        }
        run.fixture_row(1).present = false;
        assert_eq!(run.setup_tie_directions_at(0, 0), Some((0, None, Some(2))));
        assert_eq!(run.setup_tie_directions_at(1, 1), None);
        run.initiative.roster_ties = true;
        assert_eq!(run.setup_tie_directions_at(0, 0), None);
        run.fixture_row(0).present = false;
        run.fixture_row(2).present = false;
        let blocked = run.setup_blocked().unwrap();
        assert_eq!(blocked, "Mark at least one participant present.");
        assert_eq!(run.apply(Command::Begin).unwrap_err(), blocked);
    }

    #[test]
    fn a_row_says_its_sync_state_when_the_header_does_not() {
        let mut run = run();
        for row in 0..3 {
            linked(&mut run, row, &row.to_string());
        }
        assert!(run.party_sync_off());
        run.keep_party_synced = true;
        assert!(!run.party_sync_off(), "it waits for the connection");
        run.keep_party_synced = false;
        for row in 0..3 {
            run.syncs.insert(row, CombatSync::default());
            assert_eq!(run.row_sync_word(row), None, "the header says it once");
        }
        run.syncs
            .insert(0, CombatSync::simulated_conflict(1, 10, 1));
        assert_eq!(run.row_sync_word(0), Some(SyncState::Conflict));
        assert_eq!(run.row_sync_word(1), Some(SyncState::Off));
        // Sync that a lost connection stopped starts again by itself.
        let sync = run.syncs.get_mut(&1).unwrap();
        sync.start();
        sync.session_ended();
        assert_eq!(run.row_sync_word(1), None);
        let mut pending = CombatSync::simulated_state(SyncState::Pending, 7, 62, 8);
        let mut hp = pending.values()["hp"].clone();
        hp["temporaryHitPoints"] = 5.into();
        pending.set_group("hp", hp);
        let words = pending_words(&pending);
        assert!(
            words.starts_with("Its changes") && words.contains("have not reached D&D Beyond yet"),
            "{words}"
        );
    }

    #[test]
    fn a_player_makes_death_saves_and_a_recorded_one_shows() {
        for (side, sheet, successes, failures, shown) in [
            ("party", false, 0, 0, true),
            ("enemies", false, 0, 0, false),
            ("enemies", false, 1, 0, true),
            ("other", false, 0, 1, true),
            ("heroes", true, 0, 0, true),
        ] {
            let mut run = run();
            let p = run.fixture_row(0);
            if sheet {
                let fields = &mut Arc::make_mut(&mut p.definition).fields;
                fields.insert("splat_external".into(), "dndbeyond:1".into());
            }
            p.side = side.into();
            p.set_hp(Some(0));
            (p.successes, p.failures) = (successes, failures);
            assert_eq!(
                p.shows_death_saves(),
                shown,
                "{side} {successes} {failures}"
            );
        }
    }

    #[test]
    fn numbers_and_changes_read_as_the_dm_types_them() {
        let total = |text: &str| arrivals::BlankInitiative::Roll.total(text);
        for (text, read) in [
            ("", None),
            ("  ", None),
            ("-1", Some(-1)),
            ("\u{2212}2", Some(-2)),
            ("13", Some(13)),
        ] {
            assert_eq!(total(text), Ok(read), "{text}");
        }
        assert!(total("1.5").is_err() && total("3\u{2212}5").is_err());
        for (label, base, changed, by_hand, in_rolls, words) in [
            (
                "Note",
                "None",
                "Half-orc in room 1204",
                false,
                false,
                "None → Half-orc in room 1204",
            ),
            (
                "Speed",
                "30 ft.",
                "40 ft",
                true,
                false,
                "30 ft → 40 ft · add by hand",
            ),
            (
                "Damage bonus",
                "As printed",
                "+1 on each hit",
                false,
                true,
                "As printed → +1 on each hit · in Splat’s rolls",
            ),
            (
                "Maximum HP",
                "1000000",
                "-28",
                false,
                false,
                "1,000,000 → −28",
            ),
            ("AC", "21", "21", false, false, "Fixed at 21"),
        ] {
            let (base, changed) = (base.into(), changed.into());
            assert_eq!(
                splat_content_ui::roster::change_preview(&Row {
                    label,
                    base,
                    changed,
                    by_hand,
                    in_rolls
                }),
                words
            );
        }
        for (place, words) in [(1, "1st"), (12, "12th"), (21, "21st"), (113, "113th")] {
            assert_eq!(crate::design::ordinal(place), words);
        }
    }
}
