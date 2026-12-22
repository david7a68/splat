//! What the run's page asks and does: the words of a row, the targets, the keyboard's row and the
//! typed fields.
use super::{Command, Fight, FocusTarget, Panel, Participant, PartySync, Phase, RowFocus, Run};
use crate::combat_sync::SyncState;
use crate::design::{self, Status, colors, icons};
use crate::encounter_settings::Grouping;
pub const READ_ALOUD: &str = "Read-aloud and notes";
pub const CONDITIONS_HELP: &str = "Bless 10 rounds counts down by itself.";
pub const CONDITIONS_HINT: &str = "No HP, AC or roll changes by itself. A time you type counts down at the end of that creature’s turn: Bless 10 rounds goes from 10 to 9. Add “, start of turn” or “, end of Mara’s turn” to count on another turn, or type “Lair action at 20” for a reminder at that count. Other effects stay local and do not sync.";

pub fn condition_toggle<'a>(
    p: &'a Participant,
    index: usize,
    name: &str,
) -> (Option<&'a super::Condition>, Command) {
    match p.conditions.iter().enumerate().find(|(_, c)| {
        c.named(name) || (name == "Exhaustion" && c.name().starts_with("Exhaustion"))
    }) {
        Some((at, condition)) => (Some(condition), Command::RemoveCondition(index, at)),
        None => (None, Command::Condition(index, name.to_owned())),
    }
}

/// The effects and unofficial conditions that have no toggle, by their place.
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
        .map(|(at, c)| match c.clock_words(&name_of) {
            Some(clock) => (at, format!("{} · {clock}", c.words())),
            None => (at, c.words()),
        })
        .collect()
}

/// A typed Exhaustion level replaces the one that the row has.
fn other_effect_command(p: &Participant, index: usize, typed: String) -> Command {
    let exhausted = p
        .conditions
        .iter()
        .any(|c| c.name().starts_with("Exhaustion"));
    let level = typed.starts_with("Exhaustion") && !super::Condition::read(&typed).is_effect();
    if exhausted && level {
        set_exhaustion(index, exhaustion_level(&typed))
    } else {
        Command::Condition(index, typed)
    }
}

/// What Splat would send and D&D Beyond does not have yet.
pub fn pending_words(sync: &crate::combat_sync::CombatSync) -> String {
    if sync.awaiting_action() {
        return "D&D Beyond has not confirmed this request. Check the sheet before trying again."
            .into();
    }
    let max = sync.max_hp().unwrap_or(0);
    let mut changed: Vec<String> = Vec::new();
    let mut add = |words: String| {
        if !changed.contains(&words) {
            changed.push(words);
        }
    };
    for (key, value) in sync.values() {
        let sheet = sync.confirmed().and_then(|sheet| sheet.get(key));
        if sheet == Some(value) {
            continue;
        }
        if key == "hp" {
            let field = |value: Option<&serde_json::Value>, name: &str| {
                value.and_then(|value| value[name].as_i64())
            };
            let removed = field(Some(value), "removedHitPoints");
            if removed != field(sheet, "removedHitPoints") {
                add(format!(
                    "{} HP",
                    crate::combat_sync::fraction((max - removed.unwrap_or(0)).max(0), max)
                ));
            }
            let temporary = field(Some(value), "temporaryHitPoints");
            if temporary != field(sheet, "temporaryHitPoints") {
                add(format!("{} temporary HP", temporary.unwrap_or(0)));
            }
            continue;
        }
        let words = match key.as_str() {
            "death" => "death saves".to_owned(),
            "conditions" => "conditions".to_owned(),
            "slots" => "spell slots".to_owned(),
            "pact" => "pact slots".to_owned(),
            "inspiration" => "Heroic Inspiration".to_owned(),
            "hp_bonus" => "the maximum HP modifier".to_owned(),
            "currency" => "currency".to_owned(),
            key if key.starts_with("item/") => "an item".to_owned(),
            key if key.starts_with("creature/") => "companion HP".to_owned(),
            _ => "a limited-use resource".to_owned(),
        };
        add(words);
    }
    let tail = "D&D Beyond yet. Splat tries again by itself.";
    match changed.as_slice() {
        [] => format!("Its changes have not reached {tail}"),
        [one] => format!("Its change to {one} has not reached {tail}"),
        [first @ .., last] => format!(
            "Its changes to {} and {last} have not reached {tail}",
            first.join(", ")
        ),
    }
}

pub fn sync_status(state: SyncState) -> Status<'static> {
    let s = colors().sync;
    match state {
        SyncState::Off => Status {
            icon: icons::SYNC_OFF,
            word: "Sync off",
            color: s.off,
        },
        SyncState::FirstRead => Status {
            icon: icons::BUSY,
            word: "Reading sheet…",
            color: s.first_read,
        },
        SyncState::Matching => Status {
            icon: icons::OK,
            word: "Matched at last read",
            color: s.matching,
        },
        SyncState::Pending => Status {
            icon: icons::REFRESH,
            word: "Sync pending",
            color: s.pending,
        },
        SyncState::Conflict => Status {
            icon: icons::WARN,
            word: "Conflict",
            color: s.conflict,
        },
        SyncState::ReadOnly => Status {
            icon: icons::READ_ONLY,
            word: "Sync read-only",
            color: s.read_only,
        },
        SyncState::NotSent => Status {
            icon: icons::WARN,
            word: crate::combat_sync::UNSENT_SHEET_CHANGES,
            color: colors().result.warning,
        },
        SyncState::Stopped => Status {
            icon: icons::SYNC_OFF,
            word: "Sync stopped",
            color: colors().sync.pending,
        },
        SyncState::Error => Status {
            icon: icons::ERROR,
            word: "Sync error",
            color: s.error,
        },
    }
}

/// The key held on a click of a live row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowClick {
    Plain,
    Shift,
    Ctrl,
}

impl Run {
    /// Raise or lower the Exhaustion of a row that has one.
    pub fn step_exhaustion(&mut self, index: usize, up: bool) {
        let conditions = &self.fight.rows()[index].conditions;
        let at = conditions
            .iter()
            .position(|c| c.name().starts_with("Exhaustion"));
        let Some(at) = at else {
            return;
        };
        let level = exhaustion_level(conditions[at].name());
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

    /// Returns true when the command committed, so its caller can finish the field.
    pub(super) fn try_command(&mut self, command: Command) -> bool {
        let follow = command.starts_turn();
        // A field that reports each key keeps the keyboard, or the next digit lands in the
        // note. The roll goes on to the first empty field.
        let keeps_keyboard = matches!(
            command,
            Command::Initiative(..)
                | Command::Health(..)
                | Command::Bonus(..)
                | Command::RollNpcs(_)
        );
        // An added note ends its own row's words, and nothing else does.
        let noted = match &command {
            Command::Note(index, _) => self.fight.rows().get(*index).map(|p| p.key.clone()),
            _ => None,
        };
        let replace_setup = match &command {
            Command::RollInitiative(index) => vec![*index],
            Command::InitiativeBy(index, _) => {
                super::start::creature_rows(self.fight.state(), *index)
            }
            Command::RollNpcs(_) => self
                .fight
                .rows()
                .iter()
                .enumerate()
                .filter_map(|(index, p)| p.npc.then_some(index))
                .collect(),
            _ => Vec::new(),
        };
        match self.apply(command) {
            Err(error) => {
                // A refused arrival can also be the file's own problem. The save
                // footer already shows it and owns its dismissal.
                self.error = (self.save_problem().as_ref() != Some(&error)).then_some(error);
                false
            }
            Ok(()) => {
                for index in replace_setup {
                    self.setup_inputs.remove(&index);
                }
                // Enter in a DM note starts the next note for the same participant.
                if let Some(key) = noted {
                    self.note_fields.remove(&key);
                    self.page.focus = Some(FocusTarget::Row(key, RowFocus::Note));
                } else if follow || (self.page.lookup_open && !keeps_keyboard) {
                    self.follow_with_keyboard();
                }
                true
            }
        }
    }

    pub(super) fn clear_targets(&mut self) {
        self.dock.step(super::rolling::Move::Withdraw);
        self.page.clear_targets();
    }

    /// The row the keyboard acts on: the one Ctrl+Up or Ctrl+Down reached, else the selected
    /// row.
    pub fn key_row(&self) -> usize {
        self.page
            .keyboard_row
            .as_deref()
            .and_then(|key| self.fight.row_for_key(key))
            .unwrap_or(self.page.selected)
    }

    /// The row Ctrl+Up or Ctrl+Down moved the keyboard to, when it is not the selected row:
    /// the roster marks it.
    pub fn keyboard_mark(&self) -> Option<usize> {
        Some(self.key_row()).filter(|row| *row != self.page.selected)
    }

    fn set_key_row(&mut self, row: usize) {
        self.page.keyboard_row = self.fight.rows().get(row).map(|p| p.key.clone());
    }

    /// Ctrl+Up and Ctrl+Down: move the keyboard's row in turn order, selecting nothing, so the
    /// targets stay.
    pub fn step_key_row(&mut self, delta: isize) {
        let order = &self.fight.state().order;
        let Some(position) = order.iter().position(|i| *i == self.key_row()) else {
            return;
        };
        let next = position
            .saturating_add_signed(delta)
            .min(order.len().saturating_sub(1));
        self.set_key_row(order[next]);
        self.page.scroll = true;
    }

    /// Space: the keyboard's row joins the targets of one amount, or leaves them.
    pub fn toggle_key_row_target(&mut self) {
        let row = self.key_row();
        if self.save_caster().is_some() {
            // Just like a click, the first target replaces the caster and rolls its save.
            self.target(row, None);
            return;
        }
        self.toggle_target(row);
        self.set_key_row(row);
    }

    /// H: the keyboard's row takes half or full damage again.
    pub fn toggle_key_row_half(&mut self) {
        let row = self.key_row();
        if self.can_toggle_half(row) {
            let key = self.fight.rows()[row].key.clone();
            self.toggle_half(&key);
        }
    }

    /// Keep a surviving half mark available to switch back to full damage.
    pub fn can_toggle_half(&self, row: usize) -> bool {
        !self.dock.amount.trim_start().starts_with(['=', '+'])
            && (!self.page.also.is_empty() || self.takes_half(row) || self.has_save_amount())
            && self.is_target(row)
    }

    pub fn takes_half(&self, row: usize) -> bool {
        self.page.halved.contains(&row)
    }

    /// Plain Enter follows Amount's sign. With an action armed and Amount empty, the armed
    /// action goes at the keyboard's row instead, once (a row that shows this action's result
    /// already takes nothing more from Enter).
    pub fn enter(&mut self) {
        if self.dock.amount.trim().is_empty() && self.armed().is_some() {
            let row = self.key_row();
            if self.save_caster().is_some() || !self.dock.badges.contains_key(&row) {
                self.target(row, None);
            }
            return;
        }
        self.use_amount(super::dock::Press::Enter);
    }

    pub fn invalid_total(text: &str) -> bool {
        !text.trim().is_empty() && crate::design::parse_signed(text).is_none()
    }

    pub fn open_initiative(&mut self, index: usize) {
        if index < self.fight.rows().len() {
            self.page.live_initiative = Some(index);
            self.focus_row(index, RowFocus::InlineTotal);
        }
    }

    fn total_pending(words: &str, committed: Option<i64>) -> bool {
        Self::invalid_total(words) || design::parse_signed(words) != committed
    }

    /// A total typed on the roster or in Correct, which is not the row's own yet.
    pub fn total_draft(&self, index: usize) -> Option<&str> {
        let key = &self.fight.rows().get(index)?.key;
        self.totals.get(key).map(String::as_str)
    }

    pub fn total_text(&self, index: usize) -> String {
        let kept = || self.fight.rows()[index].initiative.map(|n| n.to_string());
        let draft = self.total_draft(index).map(str::to_owned);
        draft.or_else(kept).unwrap_or_default()
    }

    pub fn edit_total(&mut self, index: usize, words: &str) {
        let p = &self.fight.rows()[index];
        if Self::total_pending(words, p.initiative) {
            self.totals.insert(p.key.clone(), words.to_owned());
        } else {
            self.totals.remove(&p.key);
        }
    }

    pub fn submit_total(&mut self, index: usize) {
        let words = self.total_text(index);
        if Self::invalid_total(&words) {
            return;
        }
        let total = design::parse_signed(&words);
        if total.is_some()
            && total != self.fight.rows()[index].initiative
            && !self.try_command(Command::Initiative(index, total))
        {
            return;
        }
        self.totals.remove(&self.fight.rows()[index].key);
        self.page.live_initiative = None;
        self.page.return_to_side();
    }

    /// The field on row `index` lost the keyboard. A total that is no number stays in view.
    pub fn leave_total(&mut self, index: usize) {
        if self.page.live_initiative == Some(index) && !Self::invalid_total(&self.total_text(index))
        {
            self.page.live_initiative = None;
        }
    }

    pub fn cancel_total(&mut self, index: usize) {
        self.totals.remove(&self.fight.rows()[index].key);
        self.page.live_initiative = None;
    }

    /// Roll NPC initiative this way (Roll NPCs, or Ctrl+R for the campaign's way); the
    /// keyboard goes on to the first row still without a total.
    pub fn roll_npcs(&mut self, mode: Grouping) {
        if !self.try_command(Command::RollNpcs(mode)) {
            return;
        }
        self.focus_missing(0..self.fight.rows().len());
    }

    /// Enter advances to the next missing total, wrapping around the roster.
    pub fn initiative_entered(&mut self, index: usize) {
        let count = self.fight.rows().len();
        self.focus_missing((1..count).map(|step| (index + step) % count));
    }

    fn focus_missing(&mut self, mut rows: impl Iterator<Item = usize>) {
        let missing = rows.find(|i| {
            let p = &self.fight.rows()[*i];
            p.present
                && (p.initiative.is_none()
                    || self
                        .setup_inputs
                        .get(i)
                        .is_some_and(|v| Self::invalid_total(v)))
        });
        if let Some(index) = missing {
            self.focus_row(index, RowFocus::SetupTotal);
        } else if self.setup_blocked().is_none() {
            self.page.focus = Some(FocusTarget::Begin);
        } else {
            self.page.return_to_side();
        }
    }

    /// Add or take back one row, for one amount on several targets.
    pub fn toggle_target(&mut self, index: usize) {
        if self.is_target(index) {
            if !self.page.remove_target(index) {
                return;
            }
        } else {
            self.page.add_target(index);
        }
        self.dock.step(super::rolling::Move::Withdraw);
        self.dock
            .step(super::rolling::Move::TargetsChanged { fresh: false });
        self.page.focus = Some(FocusTarget::Amount);
    }

    /// A click on a live row, by the key held. With an action armed every click rolls against
    /// the row (Shift with advantage, Ctrl with disadvantage) and adds no target; with none,
    /// Ctrl+click adds or takes back a target and another click selects. One meaning per
    /// state, so a Ctrl+click never does both.
    pub fn row_click(&mut self, index: usize, click: RowClick) {
        // A click on another row can leave focus in the field.
        if let Some(open) = self.page.live_initiative.filter(|open| *open != index) {
            self.leave_total(open);
        }
        let mode = match click {
            RowClick::Plain => None,
            RowClick::Shift => Some(crate::rolls::Mode::Advantage),
            RowClick::Ctrl => Some(crate::rolls::Mode::Disadvantage),
        };
        if self.target(index, mode) {
            return;
        }
        match click {
            RowClick::Ctrl => self.toggle_target(index),
            RowClick::Plain | RowClick::Shift => self.select(index),
        }
    }

    /// What a click on this live row does now, for its hover (`row_click`).
    pub fn row_click_words(&self, index: usize) -> &'static str {
        match &self.armed() {
            Some(armed) if self.save_caster().is_some() => {
                if self.is_target(index) {
                    "Click to remove this target. Right-click or Shift+F10 to change the save."
                } else if let splat::content::dice_text::RollLink::SaveDc { ability, .. } =
                    &armed.link
                    && self.save_modifier(index, ability).is_some()
                {
                    "Click to add and roll its save. Shift: advantage. Ctrl: disadvantage."
                } else {
                    "Click to add. Right-click or Shift+F10 to record the save."
                }
            }
            Some(armed) if armed.actor == index => "This row is acting. Click another row.",
            Some(armed) if self.player(armed.actor) => {
                "Click and type the player’s damage. Shift or Ctrl sets advantage or disadvantage for Roll for them."
            }
            Some(_) => {
                "Click to roll against it. Shift+click: advantage. Ctrl+click: disadvantage."
            }
            None => "Ctrl+click adds it to the targets, or takes it back.",
        }
    }

    /// Give a target half or full damage again (its ½ mark, or H on its row).
    pub fn toggle_half(&mut self, key: &str) {
        let Some(index) = self.fight.row_for_key(key) else {
            return;
        };
        if !self.can_toggle_half(index) {
            return;
        }
        self.dock.step(super::rolling::Move::Withdraw);
        let half = !self.takes_half(index);
        if self.save_caster().is_some() {
            self.set_share(index, half, super::rolling::Share::Full);
        } else {
            self.page.mark_half(index, half);
        }
        self.page.focus = Some(FocusTarget::Amount);
    }

    /// Before the first target is chosen the caster holds the card, but takes no damage.
    pub fn is_target(&self, row: usize) -> bool {
        (row == self.page.selected || self.page.also.contains(&row))
            && (Some(row) != self.save_caster() || self.dock.saves.contains_key(&row))
    }

    /// The participants the preview, the roll and Amount all act on, in turn order.
    pub fn targets(&self) -> Vec<usize> {
        self.fight
            .state()
            .order
            .iter()
            .copied()
            .filter(|index| self.is_target(*index))
            .collect()
    }

    /// Only a lone save rolled here already has its share in Amount.
    /// A typed total keeps its marks even when another target leaves.
    pub(super) fn damage_share(&self, row: usize, amount: i64) -> i64 {
        if let Some(fixed) = self.fixed_damage(row) {
            return fixed;
        }
        let exact = self.save_caster().is_some()
            && self.page.also.is_empty()
            && self.dock.amount_source == super::rolling::AmountSource::Action;
        if self.takes_half(row) && !exact {
            amount / 2
        } else {
            amount
        }
    }

    pub(super) fn amount_command(&self, amount: i64, act: super::dock::Act) -> Command {
        let targets = self.targets();
        let command = |row| act.command(self, row, amount);
        if let [row] = targets.as_slice() {
            return command(*row);
        }
        Command::Several(targets.into_iter().map(command).collect())
    }

    pub fn select(&mut self, index: usize) {
        self.page.reveal_card();
        self.selection_left_save();
        if self.page.selected != index || !self.page.also.is_empty() || self.page.lookup_open {
            self.dock.step(super::rolling::Move::TargetsChanged {
                fresh: self.page.lookup_open,
            });
        }
        self.clear_targets();
        if self.page.selected != index {
            self.page.scroll = true;
        }
        self.page.select_row(index);
        self.page.focus = Some(FocusTarget::Amount);
    }

    /// After a step, the keyboard goes to Amount, for the next number. Beside a panel, the
    /// DM may be typing there, and a digit and Enter must never become damage. Only a click
    /// on a row or on Amount itself takes the keyboard from a panel, for one number.
    pub fn follow_with_keyboard(&mut self) {
        if self.page.lookup_open {
            self.page.focus = Some(FocusTarget::Side);
        } else {
            self.page.focus = Some(FocusTarget::Amount);
        }
    }

    /// A footer's second step waits for an answer, and Escape belongs to it.
    pub fn footer_step_open(&self) -> bool {
        self.closing() || self.ending()
    }

    pub fn step_selection(&mut self, delta: isize) {
        let order = &self.fight.state().order;
        let Some(position) = order.iter().position(|i| *i == self.page.selected) else {
            return;
        };
        let next = position
            .saturating_add_signed(delta)
            .min(order.len().saturating_sub(1));
        self.select(order[next]);
    }

    pub fn empty_undo_reason(&self) -> &str {
        if self.fight.undo_stopped() {
            self.fight
                .undo_boundary()
                .unwrap_or("Nothing to undo since the sheets changed")
        } else if self.reopened {
            super::UNDO_NOT_KEPT
        } else {
            "Nothing to undo"
        }
    }

    /// The sync state a row shows, if this participant has one.
    pub(super) fn sync_word(&self, index: usize) -> Option<SyncState> {
        self.fight
            .syncs()
            .get(&index)
            .map(crate::combat_sync::CombatSync::state)
    }

    pub fn party_sync_off(&self) -> bool {
        let mut linked = self
            .fight
            .rows()
            .iter()
            .enumerate()
            .filter(|(_, p)| super::remote_identity(p).is_some())
            .peekable();
        linked.peek().is_some()
            && !self.keep_party_synced
            && linked.all(|(index, _)| {
                self.fight
                    .syncs()
                    .get(&index)
                    .is_none_or(|sync| !sync.enabled)
            })
    }

    pub fn row_sync_word(&self, index: usize) -> Option<SyncState> {
        // A lost connection stops sync, and it starts again by itself: not the DM's Sync off.
        self.sync_word(index).filter(|state| {
            *state != SyncState::Stopped && !(*state == SyncState::Off && self.party_sync_off())
        })
    }

    /// A row marked Conc with a concentration save due: its DC (`State::conc_check`). It
    /// lasts until that save is recorded, its concentration ends or new damage gives a new
    /// DC; the run file gains no field, and after a restart the row has no DC. Splat does
    /// not roll it.
    pub fn conc_save_dc(&self, index: usize) -> Option<u32> {
        self.fight.state().conc_check(index)
    }

    /// What a long roster's line under it says (both views): how many rows are out of view
    /// above and below, and what needs attention there. None when every row is in view.
    pub fn overflow_words(&self, above: &[usize], below: &[usize]) -> Option<String> {
        if above.is_empty() && below.is_empty() {
            return None;
        }
        let side = |word: &str, rows: &[usize]| -> Option<String> {
            if rows.is_empty() {
                return None;
            }
            let count = |test: &dyn Fn(usize) -> bool| rows.iter().filter(|i| test(**i)).count();
            let state =
                |i: usize| design::hp_state(self.fight.rows()[i].hp(), self.fight.rows()[i].max_hp);
            let syncs_in = |wanted: SyncState| {
                count(&|i| {
                    self.fight
                        .syncs()
                        .get(&i)
                        .is_some_and(|sync| sync.state() == wanted)
                })
            };
            let mut text = format!("{} {word}", rows.len());
            for (n, label) in [
                (syncs_in(SyncState::Conflict), "Conflict"),
                (
                    syncs_in(SyncState::NotSent),
                    sync_status(SyncState::NotSent).word,
                ),
                (syncs_in(SyncState::Error), "Sync error"),
                (count(&|i| state(i) == design::HpState::Zero), "0 HP"),
                (
                    count(&|i| state(i) == design::HpState::Bloodied),
                    "Bloodied",
                ),
            ] {
                if n > 0 {
                    text.push_str(&format!(", {n} {label}"));
                }
            }
            if self.fight.state().phase == Phase::Setup {
                text.push_str(&self.setup_hidden_attention(rows));
            }
            Some(text)
        };
        Some(
            [side("above", above), side("below", below)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
        )
    }

    pub fn inspect_record(&mut self, row: usize, field: RowFocus) {
        self.page.inspect_record(row);
        self.focus_row(row, field);
    }

    pub fn open_conditions_tab(&mut self) {
        self.conditions_for(self.page.selected);
    }

    /// Condition controls act on the indicated participant. The HP targets
    /// remain independent, including a pending save.
    pub fn conditions_for(&mut self, row: usize) {
        self.set_key_row(row);
        self.page.panel = Panel::Conditions;
        self.page.wants_side_closed = true;
        self.focus_row(row, RowFocus::Conditions);
    }

    /// Both effect fields edit the same participant's draft.
    pub fn submit_effect(&mut self, key: &str, inline: bool) {
        let Some(index) = self.fight.row_for_key(key) else {
            return;
        };
        let Some(field) = self.effect_fields.get(key) else {
            return;
        };
        let typed = field.words.trim().to_owned();
        if !typed.is_empty()
            && let Err(reason) = self.apply(other_effect_command(
                &self.fight.rows()[index],
                index,
                typed,
            ))
        {
            let field = self.effect_fields.entry(key.to_owned()).or_default();
            field.error = Some(reason);
            self.focus_row(
                index,
                if inline {
                    RowFocus::InlineEffect
                } else {
                    RowFocus::OtherEffect
                },
            );
            return;
        }
        self.effect_fields.remove(key);
        if self.page.effect_open.as_deref() == Some(key) {
            self.page.effect_open = None;
        }
        if self.fight.state().phase == Phase::Running {
            self.follow_with_keyboard();
        }
    }

    pub fn open_effect_field(&mut self) {
        self.effect_for(self.page.selected);
    }

    pub fn effect_for(&mut self, row: usize) {
        if self.fight.state().phase != Phase::Running {
            return;
        }
        self.set_key_row(row);
        let key = self.fight.rows()[row].key.clone();
        self.effect_fields.entry(key.clone()).or_default();
        self.focus_row(row, RowFocus::InlineEffect);
        self.page.effect_open = Some(key);
    }

    pub fn sync_needs_sign_in(&self) -> bool {
        !self.connected && !self.simulate_connection && !self.linked_participants().is_empty()
    }

    pub fn save_status_value(&self) -> Status<'static> {
        use crate::design::save_row::SaveWord;
        if self.strip().not_saved {
            SaveWord::NotSaved.status()
        } else if !self.needs_save() {
            SaveWord::Saved.status()
        } else {
            SaveWord::Unsaved.status()
        }
    }

    /// The second step of closing. Returns true when the run has closed. The words follow
    /// the save state: a run that cannot save must not say that it stays saved.
    /// Why a close waits, as one exact sentence: `Settle 2 conflicts and 1 pending change
    /// first.` The ended view and the close dialog both say it, so one block has one form.
    pub fn close_reason(&self) -> Option<String> {
        self.close_block().map(|general| {
            let conflicts = self.conflict_count();
            let pending = self
                .fight
                .syncs()
                .values()
                .filter(|sync| sync.blocks_close() && sync.state() != SyncState::Conflict)
                .count();
            let mut parts = Vec::new();
            if conflicts > 0 {
                parts.push(design::count(conflicts, "conflict", "conflicts"));
            }
            if pending > 0 {
                parts.push(design::count(pending, "pending change", "pending changes"));
            }
            if parts.is_empty() {
                general.to_owned()
            } else {
                format!("Settle {} first.", parts.join(" and "))
            }
        })
    }

    pub fn unsaved_summary(&self) -> Vec<String> {
        let saved_lines = self
            .fight
            .storage()
            .and_then(|s| s.baseline())
            .map_or(0, super::FileBytes::log_len);
        let changes: Vec<_> = self
            .fight
            .history()
            .iter()
            .filter(|step| step.before.log.len() >= saved_lines)
            .map(|step| {
                Fight::change_with_result(self.fight.state(), &step.label, step.target.as_deref())
            })
            .collect();
        if changes.is_empty() {
            vec!["Everything since the last save.".to_owned()]
        } else {
            changes
        }
    }

    pub fn request_close(&mut self) -> bool {
        if self.closes_without_asking() {
            self.close_run()
        } else {
            self.ask_close();
            false
        }
    }

    /// Whether Close fight closes it at once, with nothing to ask the DM first: it is saved, and
    /// no change waits to reach D&D Beyond.
    pub fn closes_without_asking(&self) -> bool {
        !self.strip().not_saved
            && self.stranded_names().is_empty()
            && self.unsent_only_here_names().is_empty()
            && self.close_block().is_none()
    }

    pub fn close_run(&mut self) -> bool {
        self.try_close_run().is_ok()
    }

    /// A caller opening another fight needs this attempt's answer even while the
    /// run still has a command error of its own.
    pub(crate) fn try_close_run(&mut self) -> Result<(), String> {
        if let Some(reason) = self.close_block() {
            self.error = Some(reason.to_owned());
            return Err(reason.to_owned());
        }
        self.mark_closed();
        if let Err(error) = self.save() {
            if self.fight.storage().is_none() {
                self.error = Some(error.clone());
            }
            return Err(error);
        }
        if self.closing() {
            self.dismiss_dialog();
        }
        Ok(())
    }

    pub fn toggle_party_sync(&mut self) {
        let plan = self.party_sync_plan();
        if let PartySync::Stop(_) = plan {
            let mut review =
                crate::combat_sync::StopSync::review(self.fight.syncs().iter().filter_map(
                    |(index, sync)| Some((self.fight.rows().get(*index)?.shown_name(), sync)),
                ));
            // Before a first read, HP and conditions may exist only on the
            // participant. Use the same comparison as a saved run.
            for (index, player) in self.unsent_players() {
                if self
                    .fight
                    .syncs()
                    .get(&index)
                    .is_none_or(|sync| !sync.ready() && !sync.pending_changes())
                {
                    review
                        .get_or_insert_default()
                        .changes
                        .push(player.shown_name());
                }
            }
            if let Some(review) = review {
                self.move_dialog(super::DialogMove::Stop(review));
                return;
            }
            self.move_dialog(super::DialogMove::Answer);
        }
        self.apply_party_sync(plan);
    }

    pub fn answer_stop(&mut self, stop: bool) {
        if !matches!(self.dialog, super::Dialog::Stop(_)) {
            return;
        }
        self.move_dialog(super::DialogMove::Answer);
        if stop {
            self.apply_party_sync(PartySync::Stop(
                self.fight.syncs().keys().copied().collect(),
            ));
        }
    }

    fn apply_party_sync(&mut self, plan: PartySync) {
        self.keep_party_synced = matches!(plan, PartySync::Start(_));
        self.changed();
        self.fight.apply_party_sync(plan, self.simulate_connection);
    }

    /// The heal that Setup's field asks for, or why there is none.
    pub fn setup_heal(&self, key: &str) -> Result<(usize, i64), String> {
        let index = self
            .fight
            .row_for_key(key)
            .ok_or("This participant is no longer here.")?;
        let p = &self.fight.rows()[index];
        if p.hp().is_some() && p.hp() == p.max_hp {
            return Err("Already at full HP.".to_owned());
        }
        let words = self.heal_fields.get(key).map_or("", String::as_str);
        match super::dock::Amount::read(words)?.act(super::dock::Press::Heal)? {
            (super::dock::Act::Heal, amount) if amount > 0 => Ok((index, amount)),
            _ => Err("Type a whole number above 0 to heal.".to_owned()),
        }
    }

    pub fn heal_in_setup(&mut self, key: &str) {
        match self.setup_heal(key) {
            Ok((index, amount)) => {
                if self.try_command(Command::Heal(index, amount)) {
                    self.heal_fields.remove(key);
                }
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    pub fn set_tag(&mut self, key: &str) {
        if let Some(index) = self.fight.row_for_key(key)
            && let Some(words) = self.tag_fields.get(key).cloned()
            && self.try_command(Command::Tag(index, words))
        {
            self.tag_fields.remove(key);
        }
    }

    /// The current turn's reminders, from the effects with a time: all of them whole, their
    /// count, and the whole words for the hover and the accessible name.
    pub fn turn_reminders(&self) -> Option<(String, String, String)> {
        if self.fight.state().phase != Phase::Running {
            return None;
        }
        let p = self.fight.rows().get(self.current()?)?;
        let mut reminders: Vec<String> = p
            .conditions
            .iter()
            .filter_map(super::Condition::reminder)
            .collect();
        // A count that this turn moves on another participant, such as the caster's spell on
        // its target: `Ogre: Hold Person 3`.
        for other in self.fight.rows().iter().filter(|o| o.key != p.key) {
            reminders.extend(
                other
                    .conditions
                    .iter()
                    .filter(|c| c.clock().and_then(|clock| clock.by.as_deref()) == Some(&p.key))
                    .filter_map(super::Condition::reminder)
                    .map(|words| format!("{}: {words}", other.shown_name())),
            );
        }
        if reminders.is_empty() {
            return None;
        }
        let whole = reminders.join(" · ");
        let full = format!("Reminders for {}: {whole}", p.shown_name());
        Some((whole, reminders.len().to_string(), full))
    }

    pub fn row_of(&self, key: &str) -> Option<usize> {
        self.fight.row_for_key(key)
    }

    pub fn tied_rows(&self) -> Vec<usize> {
        self.fight.tied_rows(self.state().order.iter().copied())
    }

    pub(super) fn setup_hidden_attention(&self, rows: &[usize]) -> String {
        let missing = rows
            .iter()
            .filter(|&&i| self.fight.rows()[i].present && self.fight.rows()[i].initiative.is_none())
            .count();
        let tied = self.fight.tied_rows(rows.iter().copied()).len();
        let mut words = String::new();
        if missing > 0 {
            words.push_str(&format!(
                ", {missing} {} initiative",
                if missing == 1 { "needs" } else { "need" }
            ));
        }
        if tied > 0 {
            words.push_str(&format!(", {}", design::count(tied, "tied", "tied")));
        }
        words
    }

    /// The places before and after the tied rows of one present row.
    pub fn setup_tie_directions_at(
        &self,
        index: usize,
        position: usize,
    ) -> Option<(usize, Option<usize>, Option<usize>)> {
        self.fight.setup_tie_directions_at(index, position)
    }
}

/// The level in `Exhaustion (2)`. Plain `Exhaustion` is the first.
pub fn exhaustion_level(condition: &str) -> u8 {
    condition
        .trim()
        .strip_prefix("Exhaustion (")
        .and_then(|rest| rest.strip_suffix(')'))
        .and_then(|level| level.trim().parse().ok())
        .unwrap_or(1)
}

fn set_exhaustion(index: usize, level: u8) -> Command {
    Command::Condition(index, format!("Exhaustion ({level})"))
}

pub fn change_origin(p: &Participant) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(added) = &p.added_from
        && (!p.stat_changes() || added.group.is_empty())
    {
        parts.push(if added.group.is_empty() {
            "Added by hand".into()
        } else {
            format!("Arrived with {}", added.group)
        });
    }
    let has_name_row = p.changes.as_ref().is_some_and(|changes| {
        changes
            .overrides
            .rows(&changes.base)
            .iter()
            .any(|row| row.label == "Name")
    });
    if p.named_stat_block() && (p.npc_identity() || !has_name_row) {
        parts.push(format!("as {}", p.definition.name));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub use splat_content_ui::roster::change_preview;

pub fn ordinal(place: usize) -> String {
    let suffix = if (11..=13).contains(&(place % 100)) {
        "th"
    } else {
        match place % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        }
    };
    format!("{place}{suffix}")
}

/// An error with these words is repaired in Campaign → Packages.
pub(crate) const STAT_BLOCK_UNREAD: &str = "stat block could not be read";

impl Run {
    /// Only saved values can wait for the next sync. HP is one possible conflict.
    pub fn conflict_advice(&self, blocked: bool) -> Option<&'static str> {
        let hp_only = self
            .fight
            .syncs()
            .values()
            .all(|sync| sync.hp_conflicts_only());
        conflict_close_words(blocked, hp_only)
    }
}

fn conflict_close_words(blocked: bool, hp_only: bool) -> Option<&'static str> {
    (!blocked).then_some(if hp_only {
        "Choose which HP to keep, or close and choose next time."
    } else {
        "Choose which values to keep, or close and choose next time."
    })
}

pub fn presence_action(present: bool) -> (&'static str, &'static str) {
    if present {
        (
            "Mark absent",
            "Skip this participant’s turns until marked present",
        )
    } else {
        ("Mark present", "Give this participant turns again")
    }
}

pub fn death_save_words(successes: u8, failures: u8) -> String {
    format!(
        "{successes} {} · {failures} {}",
        if successes == 1 {
            "success"
        } else {
            "successes"
        },
        if failures == 1 { "failure" } else { "failures" }
    )
}

/// A run row and History mark concentration alike.
pub fn concentration_mark() -> (String, crate::design::Color) {
    (
        format!("{} Conc", icons::CONCENTRATING),
        colors().participant.concentrating,
    )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]

    use super::*;
    use serde_yaml_ng::Mapping;
    use splat::content::{Entry, overrides::Overrides};

    #[test]
    fn snapshot_notice_distinguishes_source_changes() {
        let source =
            splat::content::definitions::source_file("definitions/creatures/wolf.md").unwrap();
        let current = Entry::parse("Wolf.md", source).unwrap();
        let mut snapshot = current.clone();
        snapshot.fields.insert("splat_schema".into(), 2.into());
        snapshot
            .fields
            .insert("splat_run_source_owner".into(), "Ashen Marches".into());
        fn notice(copy: &Entry, current: Option<&Entry>, unreadable: bool) -> Option<String> {
            snapshot_notice(copy, current, unreadable).map(|sentence| sentence.as_str().to_owned())
        }
        assert_eq!(notice(&current, Some(&current), false), None);
        assert_eq!(notice(&snapshot, Some(&current), false), None);

        let mut changed = current.clone();
        changed.body = format!("{}\n\n", changed.body).into();
        assert_eq!(notice(&snapshot, Some(&changed), false), None);
        changed.body = format!("{}A new attack.\n", changed.body).into();
        let changed_hp = Entry::parse(
            "Wolf.md",
            &source.replace("| Hit Points | 11", "| Hit Points | 12"),
        )
        .unwrap();
        let mut model_only = current.clone();
        model_only.fields["splat_stats"]["max_hp"]["value"] = 12.into();
        for entry in [&changed, &changed_hp, &model_only] {
            assert_eq!(
                notice(&snapshot, Some(entry), false).as_deref(),
                Some(
                    "This stat block uses the copy from the start of the fight. Wolf.md has changed."
                )
            );
        }
        for (unreadable, ending) in [
            (true, "cannot be read now"),
            (false, "is not available in this campaign now"),
        ] {
            assert_eq!(
                notice(&snapshot, None, unreadable),
                Some(format!(
                    "This stat block uses the copy from the start of the fight. Wolf.md {ending}."
                ))
            );
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Wolf.md");
        std::fs::write(&path, source).unwrap();
        snapshot.fields.insert(
            "splat_run_source_path".into(),
            path.to_str().unwrap().into(),
        );
        assert_eq!(
            notice(&snapshot, None, false).as_deref(),
            Some(
                "This stat block uses the copy from the start of the fight. Ashen Marches is not used in this campaign now."
            )
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            notice(&snapshot, None, false).as_deref(),
            Some("This stat block uses the copy from the start of the fight. Wolf.md was deleted.")
        );
    }

    #[test]
    fn card_origin_does_not_repeat_a_name_change_and_joins_group_and_npc() {
        let text = crate::library::note_text("Guard", "creature", None);
        let mut p = Participant::with_overrides(
            "guard".into(),
            "Enemies".into(),
            Entry::parse("Guard.md", &text).unwrap(),
            &Mapping::new(),
            &Overrides {
                name: Some("Captain".into()),
                ..Default::default()
            },
            true,
        )
        .unwrap();
        assert_eq!(change_origin(&p), None);
        p.added_from = Some(super::super::AddedFrom {
            group: "Rival Team".into(),
            instance: "arrival".into(),
            round: 1,
            group_id: Uuid::new_v4(),
        });
        assert_eq!(change_origin(&p).as_deref(), None);
        let changed = p.changes.take();
        assert_eq!(
            change_origin(&p).as_deref(),
            Some("Arrived with Rival Team")
        );
        p.changes = changed;
        Arc::make_mut(&mut p.definition)
            .fields
            .insert("splat_run_npc_name".into(), "Captain".into());
        assert_eq!(
            change_origin(&p).as_deref(),
            Some("Arrived with Rival Team · as Guard")
        );
        p.added_from = None;
        assert_eq!(change_origin(&p).as_deref(), Some("as Guard"));
    }

    #[test]
    fn the_snapshot_notice_calls_a_linked_copy_a_sheet() {
        let mut sheet = Entry::parse(
            "Cinder Wolf.md",
            &crate::library::note_text("Cinder Wolf", "creature", None),
        )
        .unwrap();
        let mut current = sheet.clone();
        current.body = format!("{}The pack howls.", current.body).into();
        sheet
            .fields
            .insert("splat_external".into(), serde_yaml_ng::Value::Bool(true));
        let notice = snapshot_notice(&sheet, Some(&current), false).unwrap();
        assert!(
            notice
                .as_str()
                .starts_with("This sheet uses the copy from the start of the fight.")
        );
    }

    #[test]
    fn a_replaced_creature_keeps_its_stat_block_name_in_run_rows() {
        let text = crate::library::note_text("Guard", "creature", None)
            .replace("max_hp: {}", "max_hp: {value: 11}");
        let entry = Entry::parse("Guard.md", &text).unwrap();
        let p = Participant::with_overrides(
            "wolf".into(),
            "Enemies".into(),
            entry,
            &Mapping::new(),
            &Overrides {
                name: Some("Cinder Wolf".into()),
                ..Default::default()
            },
            true,
        )
        .unwrap();
        assert!(p.named_stat_block());
        // Its row says `as Guard` (`roster::parts`).
        assert_eq!(p.definition.name, "Guard");
    }

    #[test]
    fn the_exhaustion_stepper_moves_one_level_a_step_and_stops_at_six() {
        let mut run = super::super::tests::run();
        let level = |run: &Run| {
            run.row(0)
                .conditions
                .iter()
                .find(|c| c.name().starts_with("Exhaustion"))
                .map(|c| exhaustion_level(c.name()))
        };
        // A row with no Exhaustion has no stepper: a press changes nothing.
        run.step_exhaustion(0, ExhaustionStep::Raise);
        assert_eq!((level(&run), run.step_count()), (None, 0));
        run.run_command(Command::Condition(0, "Exhaustion".into()));
        for _ in 0..5 {
            run.step_exhaustion(0, ExhaustionStep::Raise);
        }
        assert_eq!(level(&run), Some(6));
        let at_six = run.step_count();
        run.step_exhaustion(0, ExhaustionStep::Raise);
        assert_eq!(level(&run), Some(6), "a press at 6 changes nothing");
        assert_eq!(run.step_count(), at_six);
        assert_eq!(run.error.as_deref(), Some("Exhaustion stops at 6."));
        run.step_exhaustion(0, ExhaustionStep::Lower);
        assert_eq!(level(&run), Some(5));
        assert_eq!(run.step_count(), at_six + 1, "one step a press");
        run.undo();
        assert_eq!(level(&run), Some(6), "Undo takes back one level");
        // Lower at level 1 takes Exhaustion away.
        for _ in 0..6 {
            run.step_exhaustion(0, ExhaustionStep::Lower);
        }
        assert_eq!(level(&run), None);
    }

    #[test]
    fn hidden_shared_roll_of_three_has_no_tie_warning() {
        let mut run = super::super::tests::run();
        for p in &mut run.fight.fixture_state().participants[..3] {
            p.initiative = Some(17);
            p.shared_roll = Some("goblins".into());
        }
        assert_eq!(run.tied_count(), 0);
        assert_eq!(run.setup_hidden_attention(&[0, 1, 2]), "");
        assert!(run.setup_tie_directions(1).is_some());
        // The third keeps the total with a roll of its own: it ties with the other two. The
        // one pass (`tied_count`) says what each row's own check (`setup_tied`) says.
        run.fixture_row(2).shared_roll = None;
        let each = (0..run.participant_count())
            .filter(|&index| run.setup_tied(index))
            .count();
        assert_eq!(each, 3);
        assert_eq!(run.tied_count(), each);
        run.fixture_row(2).present = false;
        assert_eq!(run.tied_count(), 0);
        assert_eq!(run.setup_hidden_attention(&[0, 1, 2]), "");
        run.fixture_row(2).present = true;
        run.fixture_row(1).present = false;
        assert_eq!(run.setup_tie_directions(0), Some((0, None, Some(2))));
        assert!(run.setup_tie_directions(1).is_none());
        run.fixture_row(0).present = false;
        run.fixture_row(2).present = false;
        assert_eq!(
            run.setup_blocked().as_deref(),
            Some("Mark at least one participant present.")
        );
        assert_eq!(
            run.apply(Command::Begin).unwrap_err(),
            run.setup_blocked().unwrap()
        );
    }

    #[test]
    fn hidden_independent_equal_rolls_say_two_tied() {
        let mut run = super::super::tests::run();
        run.fixture_row(0).initiative = Some(17);
        run.fixture_row(1).initiative = Some(17);
        run.fixture_row(2).initiative = Some(12);
        assert_eq!(run.tied_count(), 2);
        assert_eq!(run.setup_hidden_attention(&[0, 1]), ", 2 tied");
        run.fight.fixture_initiative().roster_ties = true;
        assert_eq!(run.setup_hidden_attention(&[0, 1]), "");
    }

    #[test]
    fn saving_wait_and_save_failure_have_distinct_statuses() {
        let mut run = super::super::tests::run();
        run.changed();
        let status = run.save_status_value();
        assert_eq!(status.icon, icons::DRAFT);
        assert_eq!(status.color, colors().document.unsaved);
        run.run_command(Command::Tag(
            0,
            "x".repeat(super::super::start::TAG_LIMIT + 1),
        ));
        assert!(
            run.error.is_some() && !run.strip().not_saved,
            "a refused tag is not a save failure"
        );
        run.fixture_disk_conflict(true);
        let status = run.save_status_value();
        assert_eq!(status.word, "Not saved");
        assert_eq!(status.icon, icons::ERROR);
        assert_eq!(status.color, colors().document.invalid);
    }

    #[test]
    fn closing_lists_changes_with_their_targets() {
        let mut run = super::super::tests::run();
        run.fixture_row(0).set_hp(Some(11));
        run.fixture_row(0).temporary_hp = 0;
        let name = run.row(0).name.clone();
        run.play(Command::Damage(0, 3));
        assert_eq!(
            run.unsaved_summary(),
            vec![format!("3 damage to {name} (8 HP left)")]
        );
        run.play(Command::Condition(0, "Prone".into()));
        assert_eq!(run.unsaved_summary().len(), 2);
        assert_eq!(run.unsaved_summary()[1], format!("add Prone on {name}"));
        run.undo();
        assert_eq!(run.unsaved_summary().len(), 1);
    }

    #[test]
    fn iter_2_b_undo_keeps_actions_directions_amounts_and_copy_numbers() {
        let entry = Entry::parse("wolf.md", &splat::content::formats::fixture("Fixture.md", &format!("splat_id: {}\nsplat_kind: creature\nsplat_name: Cinder Wolf 3\nsplat_creature: {{type: beast}}\nsplat_stats: {{max_hp: {{value: 33}}}}\n", Uuid::new_v4()), "").expect("schema-2 fixture")).unwrap();
        let p = Participant::new(
            "wolf".into(),
            "enemies".into(),
            entry,
            &Mapping::new(),
            true,
        )
        .unwrap();
        let rows = std::slice::from_ref(&p);
        for (before, after) in [
            ("7 damage to ", ""),
            ("add Frightened on ", ""),
            ("remove Frightened from ", ""),
            ("", " present"),
            ("", " absent"),
            // Review of PR 338: the name between the act's words keeps its place, cut to its
            // first word and copy number.
            ("mark ", " absent"),
            ("mark ", " present"),
            ("move ", " up"),
            ("move ", " down"),
            ("initiative for ", ""),
            ("start concentration for ", ""),
            ("stop concentration for ", ""),
            ("exhaustion 2 → 3 on ", ""),
            ("exhaustion 3 → 1 on ", ""),
        ] {
            let full = format!("Undo: {before}{}{after}", p.name);
            let forms = undo_forms(&full, Some(&p.name), false, rows).target;
            // iter10-B-FT2: the word Undo stays; the target is shortened to its first word and
            // its copy number.
            assert!(
                forms
                    .iter()
                    .all(|form| form.starts_with(&format!("Undo: {before}"))
                        && form.ends_with(after)),
                "{forms:?}"
            );
            assert!(
                forms.contains(&format!("Undo: {before}Cinder… 3{after}")),
                "{forms:?}"
            );
        }
        for direction in ["on", "off"] {
            let full = format!(
                "Undo: Wreathed in the cinders of the old shrine {direction} {}",
                p.name
            );
            // X6: one form, `Undo: <words>`, never `Undo add:` or `Undo remove:`.
            let forms = undo_forms(&full, Some(&p.name), false, rows).target;
            let expected = format!("Undo: Wreathed in… {direction} Cinder… 3");
            assert!(forms.contains(&expected), "{forms:?}");
        }
        // X6: an added effect's Undo has one form, `Undo: add effect <words>`: four words, then
        // two, then the target by whole words with its copy number, then no target. Never a
        // name cut to `…` and its number.
        let effect = format!(
            "Undo: add effect Wis save DC 15 (Hold Person) on {}",
            p.name
        );
        let forms = undo_forms(&effect, Some(&p.name), false, rows);
        assert_eq!(
            forms.target,
            [
                "Undo: add effect Wis save DC 15… on Cinder Wolf 3",
                "Undo: add effect Wis save… on Cinder Wolf 3",
                "Undo: add effect Wis save… on Cinder… 3",
            ]
        );
        assert_eq!(
            forms.bare,
            [
                "Undo: add effect Wis save DC 15…",
                "Undo: add effect Wis save…"
            ]
        );
        // A form that another row's name also gives does not tell the row apart.
        let mut plain = p.clone();
        plain.name = "Cinder Wolf".into();
        let both = [p.clone(), plain];
        assert_eq!(target_forms("Cinder Wolf", &both), ["Cinder Wolf"]);
        assert_eq!(target_forms(&p.name, &both), ["Cinder Wolf 3", "Cinder… 3"]);
        // SJ1, SH1: when no target fits, Undo keeps the step's words without the row. A step
        // that names no row in that place has no short form, so it shows `Undo` alone.
        // The row is the step's own target (`describe_named`), never found in the words.
        let compact = |label: &str| {
            undo_forms(label, Some(&p.name), false, std::slice::from_ref(&p))
                .bare
                .first()
                .cloned()
        };
        for (label, short) in [
            // FI4: the count follows `×`, so `2` is not read as Cinder Wolf 2.
            (
                "Undo: 3 damage to 2 participants, half for 1",
                Some("Undo: 3 damage × 2"),
            ),
            (
                "Undo: 8 damage to 3 participants",
                Some("Undo: 8 damage × 3"),
            ),
            (
                "Undo: a change to 3 participants",
                Some("Undo: a change × 3"),
            ),
            (
                "Undo: exhaustion 2 → 3 on Cinder Wolf 3",
                Some("Undo: exhaustion 2 → 3"),
            ),
            (
                "Undo: initiative for Cinder Wolf 3",
                Some("Undo: initiative"),
            ),
            ("Undo: 7 damage to Cinder Wolf 3", Some("Undo: 7 damage")),
            (
                "Undo: D&D Beyond HP for Cinder Wolf 3",
                Some("Undo: D&D Beyond HP"),
            ),
            // Lookalikes: the name first, a row not in the run, or no row at all.
            ("Undo: Cinder Wolf 3 absent", None),
            ("Undo: initiative for Cinder Wolf 4", None),
            ("Undo: next turn", None),
            ("Undo: add 2 × Wolf", None),
        ] {
            assert_eq!(compact(label).as_deref(), short, "{label}");
        }
        // Review round 1 of PR 286: the row is the step's own target, never found in its
        // words. A row named `2` is not the `2` of `DC 12`, so the effect keeps two words and
        // the row.
        let mut run = super::super::tests::run();
        run.fixture_row(0).name = "2".into();
        let (label, target) = run.fight.describe_named(&Command::Condition(
            0,
            "Wis save DC 12 Against the Ancient Archmage on its turn".into(),
        ));
        assert_eq!(
            (label.as_str(), target.as_deref()),
            (
                "add effect Wis save DC 12 Against the Ancient Archmage on 2",
                Some("2")
            )
        );
        let forms = undo_forms(
            &format!("Undo: {label}"),
            target.as_deref(),
            false,
            &run.state().participants,
        );
        assert!(
            forms
                .target
                .contains(&"Undo: add effect Wis save… on 2".to_owned()),
            "{:?}",
            forms.target
        );
    }

    #[test]
    fn iter4_b_party_sync_off_is_once_in_header_and_mixed_rows_keep_their_state() {
        let mut run = super::super::tests::run();
        while run.participant_count() < 6 {
            let first = run.row(0).clone();
            run.fight.fixture_state().participants.push(first);
        }
        for index in 0..5 {
            super::super::tests::linked(&mut run, index, &index.to_string());
        }
        assert!(
            run.party_sync_off(),
            "An encounter with sync disabled keeps its shared header notice"
        );
        run.keep_party_synced = true;
        assert!(
            !run.party_sync_off(),
            "Waiting for the connection is not a disabled party"
        );
        run.keep_party_synced = false;
        for index in 0..5 {
            assert_eq!(
                run.sync_word(index),
                None,
                "Untouched linked rows have no sync word"
            );
        }
        // Only workers the DM stopped supply Off. When all are stopped, the header
        // carries their shared state once, as before.
        for index in 0..5 {
            run.fight
                .fixture_syncs()
                .insert(index, crate::combat_sync::CombatSync::default());
        }
        assert!(run.party_sync_off());
        for index in 0..5 {
            assert_eq!(run.sync_word(index), Some(SyncState::Off));
            assert_eq!(run.row_sync_word(index), None);
        }
        assert_eq!(run.row_sync_word(5), None);
        run.fight.fixture_syncs().insert(
            0,
            crate::combat_sync::CombatSync::simulated_conflict(1, 10, 1),
        );
        assert_eq!(run.row_sync_word(0), Some(SyncState::Conflict));
        assert_eq!(run.row_sync_word(1), Some(SyncState::Off));
        let mut stopped = crate::combat_sync::CombatSync::default();
        stopped.start();
        stopped.session_ended();
        run.fight.fixture_syncs().insert(1, stopped);
        // A lost connection stopped it; sync starts again by itself, so the row is not Sync off.
        assert_eq!(run.row_sync_word(1), None);
        // Rows that wait for the connection, or a party kept in sync, are not Sync off either.
        run.fight.fixture_syncs().clear();
        run.keep_party_synced();
        assert_eq!(run.row_sync_word(2), None);
        assert_eq!(run.row_sync_word(3), None);
    }

    #[test]
    fn iter10_b_undo_falls_back_to_its_word_when_a_name_is_lost() {
        for (words, keeps) in [
            ("Undo: move Rival… 2 before Rival Team", true),
            ("Undo: D&D Beyond HP for Brannoch…", true),
            ("Undo: 7 damage to Cinder… 3", true),
            ("Undo: next turn", true),
            ("Undo: move … 2 before Rival Team", false),
            ("Undo: … 3", false),
            ("Undo add: effect Wis… on … 2", false),
            ("… 2", false),
        ] {
            assert_eq!(keeps_names(words), keeps, "iter10-B-FT2-lost-name: {words}");
        }
    }

    /// Points 2 and 3 of the round 29 reviews (R1): an Arrivals heading reserves the smallest
    /// complete `Fight after: …` before its title; the title shortens, never below its first
    /// word; where even that and the answer do not fit, the answer takes its own line under the
    /// heading at the whole width. At no width is the answer's room less than that answer.
    /// FB12 and AM8 (M-R0): the split has no status and no current answer among its inputs or
    /// its result, so no heading can give its room to a status, and the current answer (fourth
    /// review) cannot move the answer's place or the title: only the widest answer does.
    #[test]
    fn iter_29_r1_the_heading_reserves_fight_after_before_the_title() {
        let (title, floor, shortest) = (250.0, 60.0, 100.0);
        for whole in 1..=600 {
            let whole = whole as f32;
            let split = heading_split(whole, title, floor, shortest);
            assert!(
                split.room >= shortest - 0.01 || (split.below && split.room == whole),
                "{whole}: {split:?}"
            );
            if split.below {
                assert!(whole < floor + design::L + shortest, "{whole}: {split:?}");
            } else {
                assert!(split.title >= floor, "{whole}: {split:?}");
                assert!(split.title <= title);
                // The line has all the room the title leaves.
                assert!(
                    (split.title + design::L + split.room - whole).abs() < 0.01,
                    "{whole}: {split:?}"
                );
            }
        }
        // The boundary: exactly the first word, its gap and the answer.
        let edge = heading_split(floor + design::L + shortest, title, floor, shortest);
        assert_eq!(
            (edge.below, edge.title, edge.room),
            (false, floor, shortest)
        );
        let under = heading_split(floor + design::L + shortest - 1.0, title, floor, shortest);
        assert!(under.below);
    }

    /// FL4, AL2, FL2, SL3 (iter-29 G178): the pending line names the change that waits, in the
    /// HP form of the conflict's buttons; with nothing to compare, the general words.
    #[test]
    fn iter_29_r1_g178_the_pending_line_names_what_waits() {
        use crate::combat_sync::CombatSync;
        let pending = CombatSync::simulated_state(SyncState::Pending, 7, 62, 8);
        assert_eq!(
            pending_words(&pending),
            "Its change to 53/62 HP has not reached D&D Beyond yet. Splat tries again by itself."
        );
        let same = CombatSync::simulated_state(SyncState::Error, 7, 62, 8);
        assert_eq!(pending_words(&same), PENDING_WORDS);
        // Astra, PR 371: HP holds two values; only those that wait are named. Temporary HP
        // alone, then with HP.
        let changed = |removed: i64, temporary: i64| {
            let mut sync = CombatSync::simulated_state(SyncState::Pending, 7, 62, 8);
            let mut hp = sync.values()["hp"].clone();
            hp["removedHitPoints"] = removed.into();
            hp["temporaryHitPoints"] = temporary.into();
            sync.set_group("hp", hp);
            sync
        };
        assert_eq!(
            pending_words(&changed(8, 5)),
            "Its change to 5 temporary HP has not reached D&D Beyond yet. Splat tries again by itself."
        );
        assert_eq!(
            pending_words(&changed(9, 5)),
            "Its changes to 53/62 HP and 5 temporary HP have not reached D&D Beyond yet. Splat tries again by itself."
        );
    }

    #[test]
    fn iter_1_b_arrival_total_accepts_blank_and_signed_whole_numbers() {
        for text in ["", "  "] {
            assert_eq!(arrival_total(text), Ok(None));
        }
        for number in [i64::MIN, -1, 0, 13, i64::MAX] {
            assert_eq!(arrival_total(&number.to_string()), Ok(Some(number)));
        }
        // M-P0.21 (review of #709): a total typed as the app writes it, with a true minus.
        assert_eq!(arrival_total(&design::signed(-2)), Ok(Some(-2)));
        assert!(arrival_total("1.5").is_err());
        assert!(arrival_total("3\u{2212}5").is_err());
    }

    /// iter7-B-FT1, iter-29-R1-G130: death saves (the panel's block and the compact line's
    /// `Death saves`) show for a party row at 0 HP, for any row with a save recorded, and for a
    /// linked sheet on any side; not for an enemy at 0 HP with none.
    #[test]
    fn death_saves_follow_party_and_recorded_counts() {
        for (side, linked, successes, failures, shown) in [
            ("party", false, 0, 0, true),
            ("enemies", false, 0, 0, false),
            ("enemies", false, 1, 0, true),
            ("other", false, 0, 1, true),
            // A linked player sheet on a side the DM named makes death saves too.
            ("heroes", true, 0, 0, true),
        ] {
            let mut run = super::super::tests::run();
            let p = &mut run.fight.fixture_state().participants[0];
            if linked {
                let mut definition = (*p.definition).clone();
                definition
                    .fields
                    .insert("splat_external".into(), "dndbeyond:1".into());
                p.definition = std::sync::Arc::new(definition);
            }
            p.side = side.into();
            p.set_hp(Some(0));
            p.successes = successes;
            p.failures = failures;
            assert_eq!(
                p.shows_death_saves(),
                shown,
                "{side}, {successes} successes, {failures} failures"
            );
        }
    }

    #[test]
    fn change_previews_keep_units_and_ordinals_their_suffix() {
        assert_eq!(
            change_preview(&Row {
                label: "Speed",
                base: "30 ft.".into(),
                changed: "40 ft".into(),
                by_hand: true,
                in_rolls: false,
            }),
            "30 ft → 40 ft · add by hand"
        );
        assert_eq!(
            change_preview(&Row {
                label: "Attack bonus",
                base: "As printed".into(),
                changed: "+1 on each attack".into(),
                by_hand: false,
                in_rolls: true,
            }),
            "As printed → +1 on each attack · in Splat’s rolls"
        );
        assert_eq!(
            change_preview(&Row {
                label: "Maximum HP",
                base: "1000000".into(),
                changed: "-28".into(),
                by_hand: false,
                in_rolls: false,
            }),
            "1,000,000 → −28"
        );
        assert_eq!(ordinal(12), "12th");
        assert_eq!(ordinal(21), "21st");
    }
}
