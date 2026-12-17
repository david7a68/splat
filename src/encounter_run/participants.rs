//! The fight's roster, including HP and sheet changes that also reach Undo.
use super::*;
use crate::rolls::{self, Mode};
use splat::content::dice_text::When;

pub(in crate::encounter_run) struct SheetChanges {
    pub(in crate::encounter_run) changed: bool,
    pub(in crate::encounter_run) clear_notice: bool,
    pub(in crate::encounter_run) before: Option<State>,
    pub(in crate::encounter_run) sheet_indices: Vec<usize>,
    pub(in crate::encounter_run) choice_indices: Vec<usize>,
    pub(in crate::encounter_run) from_sheet: Vec<String>,
    pub(in crate::encounter_run) from_panel: Vec<String>,
}

impl Fight {
    pub(in crate::encounter_run) fn rows(&self) -> &[Participant] {
        &self.state.participants
    }

    pub(in crate::encounter_run) fn row_for_key(&self, key: &str) -> Option<usize> {
        self.rows().iter().position(|p| p.key == key)
    }

    pub(in crate::encounter_run) fn starting_hp(
        &mut self,
        rows: Vec<usize>,
        carry: Option<&Carry>,
    ) -> SheetValues {
        let mut sheets = Vec::new();
        for index in rows {
            let p = &mut self.state.participants[index];
            let sheet = (p.hp(), p.temporary_hp);
            if carry.is_some_and(|carry| p.carry_over(carry).is_some()) {
                sheets.push((index, sheet.0, sheet.1));
            }
            self.automatic_hp.push(SetupHp {
                index,
                sheet,
                assigned: SetupHp::values(p),
            });
        }
        sheets
    }

    pub(in crate::encounter_run) fn session_hp(
        &mut self,
        carry: Option<&Carry>,
    ) -> (Vec<Command>, SheetValues) {
        let mut commands = Vec::new();
        let mut sheets = Vec::new();
        self.automatic_hp.retain(|row| {
            let i = row.index;
            let p = &self.state.participants[i];
            SetupHp::values(p) == row.assigned && !self.syncs.contains_key(&i)
        });
        for row in &self.automatic_hp {
            let i = row.index;
            let mut next = self.state.participants[i].clone();
            next.set_hp(row.sheet.0);
            next.temporary_hp = row.sheet.1;
            if carry.is_some_and(|carry| next.carry_over(carry).is_some()) {
                sheets.push((i, row.sheet.0, row.sheet.1));
            }
            if SetupHp::values(&next) != row.assigned {
                commands.push(Command::Health(i, next.hp(), next.max_hp));
                commands.push(Command::TempHp(i, next.temporary_hp));
            }
        }
        (commands, sheets)
    }

    pub(in crate::encounter_run) fn remember_assigned_hp(&mut self) {
        for row in &mut self.automatic_hp {
            row.assigned = SetupHp::values(&self.state.participants[row.index]);
        }
    }

    pub(in crate::encounter_run) fn rest_saved_setup(&mut self) -> SheetValues {
        let mut saved = Vec::new();
        for (index, participant) in self.state.participants.iter_mut().enumerate() {
            if is_player(participant) && participant.max_hp.is_some() {
                saved.push((index, participant.hp(), participant.temporary_hp));
                participant.set_hp(participant.max_hp);
                participant.temporary_hp = 0;
            }
        }
        // FM1: Splat made this fill, not the DM, so it is no Undo step: `Use the saved HP` is
        // the one way back. The rest came after every kept step, so each kept state gets the
        // same full HP, and Undo of an older step never takes the rest away with it.
        for state in self.history.iter_mut().map(|step| &mut step.before) {
            for (index, _, _) in &saved {
                if let (Some(old), Some(now)) = (
                    state.participants.get_mut(*index),
                    self.state.participants.get(*index),
                ) && old.name == now.name
                    && old.max_hp.is_some()
                {
                    old.set_hp(old.max_hp);
                    old.temporary_hp = 0;
                }
            }
        }
        self.state.last_change = Some(REST_STEP.into());
        self.state.log.push(REST_LOG.into());
        saved
    }

    pub(in crate::encounter_run) fn name_hp_step(
        &mut self,
        start: usize,
        name: &str,
        summary: &str,
    ) {
        // One summary names the step before each hero's line. Undo takes the whole state back,
        // so the summary goes with it, like the long rest's own line.
        self.state.log.insert(start, summary.into());
        if let Some(step) = self.history.last_mut() {
            step.label = name.into();
            step.target = None;
        }
        self.state.last_change = Some(name.into());
    }

    /// Undo and Redo keep the last sheet confirmation in both the file and the roster.
    pub(in crate::encounter_run) fn with_confirmations(&self, snapshot: &State) -> State {
        let mut state = snapshot.clone();
        for (p, now) in state.participants.iter_mut().zip(self.rows()) {
            p.combat_values = now.combat_values.clone();
        }
        state
    }

    pub(in crate::encounter_run) fn sync_rows(
        &mut self,
        ctx: &StateContext,
        session: Option<crate::auth::Session>,
        linked: Option<&str>,
    ) -> SheetChanges {
        let ended = matches!(self.state.phase, Phase::Ended { .. });
        let mut changed_participants = Vec::new();
        let mut sheet_indices = Vec::new();
        let mut identities = std::collections::BTreeSet::new();
        let mut changed = false;
        let mut clear_notice = false;
        let mut from_sheet = Vec::new();
        let mut from_panel = Vec::new();
        let mut choice_indices = Vec::new();
        for (index, sync) in &mut self.syncs {
            if ended && sync.enabled && !sync.pending_work() {
                continue;
            }
            if sync.updated {
                clear_notice = true;
            }
            let p = &mut self.state.participants[*index];
            let Some((campaign, id)) = remote_identity(p) else {
                continue;
            };
            if linked != Some(campaign.as_str()) {
                sync.stop();
                sync.error = Some(
                    "Link this campaign to the character’s D&D Beyond campaign to sync.".into(),
                );
                continue;
            }
            if sync.enabled && !identities.insert(id.clone()) {
                sync.stop();
                sync.error = Some("Another participant is already syncing this character.".into());
                continue;
            }
            // Recorded while sync was stopped: these cannot go yet, and they count.
            if sync.stopped_after_read() {
                let values = sync.values().clone();
                let max = sync.max_hp();
                for group in groups_that_differ(p, &values, max) {
                    if let Some(local) = values
                        .get(group.key())
                        .and_then(|t| local_group(p, group, t, max))
                    {
                        sync.note_while_stopped(group.key(), local);
                    }
                }
            }
            let before = SheetShadow::of(p);
            if sync.ready()
                && let Some(shadow) = self.sync_shadows.get(index)
            {
                if let Some(mut hp) = sync.values().get(SheetGroup::Hp.key()).cloned() {
                    if before.hp != shadow.hp
                        && let (Some(current), Some(max)) = (before.hp, sync.max_hp())
                    {
                        hp["removedHitPoints"] = (max - current).max(0).into();
                    }
                    if before.temp != shadow.temp {
                        hp["temporaryHitPoints"] = before.temp.into();
                    }
                    sync.set_group(SheetGroup::Hp.key(), hp);
                }
                if before.successes != shadow.successes || before.failures != shadow.failures {
                    sync.set_group(SheetGroup::Death.key(),serde_json::json!({"successCount":before.successes,"failCount":before.failures}));
                }
                // Only what the sheet knows: an effect's words and a count stay in the run.
                let group = SheetGroup::Conditions;
                if shadow_differences(&before, shadow).contains(&group)
                    && let Some(conditions) = sync
                        .values()
                        .get(group.key())
                        .and_then(|t| local_group(p, group, t, sync.max_hp()))
                {
                    sync.set_group(group.key(), conditions);
                }
            }
            sync.tick(ctx, session.clone(), &campaign, &id);
            let first_read = sync.take_first_read();
            if first_read {
                hold_local_changes(p, sync);
            }
            if sync.ready() {
                let participant_before = p.clone();
                let maximum_before = p.max_hp;
                apply_sheet_values(p, sync.values(), sync.max_hp());
                let after = SheetShadow::of(p);
                // Anything that reached the run here took no step of its own. Undo would put
                // the older value back and send it, so the steps before it end here.
                let row_changed =
                    !shadow_differences(&before, &after).is_empty() || maximum_before != p.max_hp;
                if row_changed {
                    changed_participants.push((*index, participant_before));
                    let line =
                        change_line(&p.shown_name(), &before, &after, (maximum_before, p.max_hp));
                    if !sync.chose_remote && (sync.updated || first_read) {
                        sheet_indices.push(*index);
                        from_sheet.push(line);
                    } else {
                        from_panel.push(line);
                        choice_indices.push(*index);
                    }
                }
                // Only what D&D Beyond has confirmed. Saving unsent values here would make
                // them look matched after a close, and the next read would replace them.
                let confirmed = sync.confirmed().cloned().unwrap_or_default();
                if row_changed || p.combat_values != confirmed {
                    p.combat_values = confirmed;
                    changed = true;
                }
                self.sync_shadows.insert(*index, after);
                sync.updated = false;
                sync.chose_remote = false;
            } else {
                self.sync_shadows.remove(index);
            }
        }
        let before = (!changed_participants.is_empty()).then(|| {
            let mut before = self.state.clone();
            for (index, participant) in changed_participants {
                before.participants[index] = participant;
            }
            before
        });
        SheetChanges {
            changed,
            clear_notice,
            before,
            sheet_indices,
            choice_indices,
            from_sheet,
            from_panel,
        }
    }

    fn participant_edit(participant: &Participant) -> serde_json::Value {
        let mut value = serde_json::to_value(participant).expect("a saved participant");
        // Read confirmations are facts, not changes made by the history step.
        if let Some(fields) = value.as_object_mut() {
            fields.remove("combat_values");
            fields.remove("started");
        }
        value
    }

    /// Snapshots include the whole run. Drop a step only if it changed this character,
    /// then carry the new sheet values through the snapshots that remain.
    pub(in crate::encounter_run) fn reconcile_sync_history(
        &mut self,
        before: &State,
        indices: &[usize],
        choices: &[usize],
    ) -> (usize, Option<(State, Named)>) {
        // The sheet's values change the steps; Redo's states would put the old values back.
        self.redo = Redo::None;
        // No file's bytes from before hold the sheet's values.
        self.rebuild_all(Rebuilt::Changed);
        let mut dropped = Vec::new();
        // A multi-target step is atomic. If it also touched another participant, its
        // older steps cannot safely cross this boundary either. Say which steps were lost.
        let mut affected: BTreeSet<usize> = indices.iter().copied().collect();
        loop {
            let old = affected.len();
            for (at, previous) in self.history.iter().enumerate() {
                let previous = &previous.before;
                let next = self.history.get(at + 1).map_or(before, |next| &next.before);
                let changed: Vec<_> = (0..next.participants.len().max(previous.participants.len()))
                    .filter(|index| {
                        match (
                            previous.participants.get(*index),
                            next.participants.get(*index),
                        ) {
                            (Some(a), Some(b)) => {
                                Self::participant_edit(a) != Self::participant_edit(b)
                            }
                            // A row that joins (or leaves) is a change of who is in the
                            // fight, not an edit of that row: a late arrival's sheet does not
                            // reach steps from before it was here.
                            _ => false,
                        }
                    })
                    .collect();
                if changed.iter().any(|index| affected.contains(index)) {
                    affected.extend(changed);
                }
            }
            if old == affected.len() {
                break;
            }
        }
        let indices: Vec<_> = affected.into_iter().collect();
        let mut saved = self.saved_steps.min(self.history.len());
        let touched: Vec<bool> = (0..self.history.len())
            .map(|at| {
                let previous = &self.history[at].before;
                let next = self.history.get(at + 1).map_or(before, |next| &next.before);
                indices.iter().any(|index| {
                    match (
                        previous.participants.get(*index),
                        next.participants.get(*index),
                    ) {
                        (Some(a), Some(b)) => {
                            Self::participant_edit(a) != Self::participant_edit(b)
                        }
                        // Not in this snapshot, or joined in this step: a membership change.
                        _ => false,
                    }
                })
            })
            .collect();
        // A step a dropped step had put back goes with it; the rest keep theirs (`Rebuilt`).
        for (at, (mut step, touches)) in std::mem::take(&mut self.history)
            .into_iter()
            .zip(touched)
            .enumerate()
        {
            if touches {
                saved -= usize::from(at < self.saved_steps);
                self.step_results.owner_changed(&StepOwner {
                    run: self.results_scope,
                    step: step.id,
                });
                dropped.push(step.label);
                continue;
            }
            // The sheet's values go only to the snapshots that hold the row.
            for index in &indices {
                if let Some(row) = step.before.participants.get_mut(*index) {
                    *row = self.state.participants[*index].clone();
                }
            }
            self.history.push(step);
        }
        self.saved_steps = saved;
        if !dropped.is_empty() {
            let line = format!("Sheet update removed Undo steps: {}.", dropped.join("; "));
            self.state.log.push(line.clone());
            for step in &mut self.history {
                step.before.log.push(line.clone());
            }
        }
        let choice = (!choices.is_empty()).then(|| {
            let mut previous = before.clone();
            for index in &indices {
                previous.participants[*index] = self.state.participants[*index].clone();
            }
            let label = if let [index] = choices {
                let old = &before.participants[*index];
                let now = &self.state.participants[*index];
                let what = if old.conditions == now.conditions
                    && old.successes == now.successes
                    && old.failures == now.failures
                {
                    "HP"
                } else {
                    "values"
                };
                format!("{SHEET_SOURCE}{what} for {}", now.name)
            } else {
                format!(
                    "{SHEET_SOURCE}values for {}",
                    crate::design::count(choices.len(), "character", "characters")
                )
            };
            // One character's step names that row; a count of characters names none.
            let target = match choices {
                [index] => Some(self.state.participants[*index].name.clone()),
                _ => None,
            };
            self.state.last_change = Some(Fight::change_with_result(
                &self.state,
                &label,
                target.as_deref(),
            ));
            (previous, (label, target))
        });
        (dropped.len(), choice)
    }

    pub(in crate::encounter_run) fn record_sync_changes(
        &mut self,
        what: String,
        from_sheet: &[String],
    ) -> Option<String> {
        self.state.log.push(what.clone());
        for step in &mut self.history {
            step.before.log.push(what.clone());
        }
        let names: Vec<_> = self
            .state
            .participants
            .iter()
            .filter(|p| from_sheet.iter().any(|line| line.starts_with(&p.name)))
            .map(|p| format!("Undo for {} stops here", p.name))
            .collect();
        let notice = (!from_sheet.is_empty()).then(|| {
            if names.is_empty() {
                what
            } else {
                format!("{what} {}.", names.join(". "))
            }
        });
        self.undo_stopped = true;
        let names: Vec<_> = self
            .state
            .participants
            .iter()
            .filter(|p| from_sheet.iter().any(|line| line.starts_with(&p.name)))
            .map(|p| p.name.as_str())
            .collect();
        self.undo_boundary = Some(match names.as_slice() {
            [name] => format!("Nothing to undo since {name}’s sheet changed"),
            _ => "Nothing to undo since the sheets changed".to_owned(),
        });
        notice
    }

    pub(in crate::encounter_run) fn current(&self) -> Option<usize> {
        (self.state.phase == Phase::Running)
            .then(|| self.state.order[self.state.cursor])
            .filter(|&at| self.state.participants[at].present)
    }

    pub(in crate::encounter_run) fn next_up(&self) -> Option<usize> {
        if self.state.phase != Phase::Running {
            return None;
        }
        let count = self.state.order.len();
        (1..=count)
            .map(|step| self.state.order[(self.state.cursor + step) % count])
            .find(|index| self.state.participants[*index].present)
            .filter(|index| Some(*index) != self.current())
    }

    pub(in crate::encounter_run) fn side_names(&self, mut sides: Vec<String>) -> Vec<String> {
        for participant in &self.state.participants {
            if !sides.contains(&participant.side) {
                sides.push(participant.side.clone());
            }
        }
        sides
    }

    pub(in crate::encounter_run) fn arrivals_in_run(&self) -> BTreeMap<Uuid, (usize, Option<i64>)> {
        self.state
            .participants
            .iter()
            .enumerate()
            .filter_map(|(index, p)| {
                Some((p.added_from.as_ref()?.group_id?, (index, p.initiative)))
            })
            .collect()
    }

    pub(in crate::encounter_run) fn roll_choices(&self) -> Vec<Grouping> {
        let has_group = self
            .state
            .participants
            .iter()
            .any(|p| p.npc && p.initiative_group.is_some());
        Grouping::ALL
            .into_iter()
            .filter(|mode| *mode != Grouping::Explicit || has_group)
            .collect()
    }

    pub(in crate::encounter_run) fn linked_participants(&self) -> Vec<usize> {
        self.state
            .participants
            .iter()
            .enumerate()
            .filter(|(_, p)| remote_identity(p).is_some())
            .map(|(index, _)| index)
            .collect()
    }

    pub(in crate::encounter_run) fn party_now(&self) -> BTreeMap<Uuid, FightRow> {
        self.state
            .participants
            .iter()
            .filter(|p| is_player(p))
            .map(|p| (p.definition.id, FightRow::from(p)))
            .collect()
    }

    pub(in crate::encounter_run) fn unsent_players(
        &self,
    ) -> impl Iterator<Item = (usize, &Participant)> {
        self.state
            .participants
            .iter()
            .enumerate()
            .filter(|(_, p)| remote_identity(p).is_some())
            // As a first read would judge it. Before any match, a difference from the start
            // is the DM's.
            .filter(|(_, p)| match &p.started {
                Some(started) if p.combat_values.is_empty() => {
                    !shadow_differences(&SheetShadow::of(p), started).is_empty()
                }
                _ => {
                    !p.combat_values.is_empty()
                        && !groups_that_differ(p, &p.combat_values, p.max_hp).is_empty()
                }
            })
    }

    pub(in crate::encounter_run) fn joins_side(&self, side: &str) -> bool {
        self.initiative.grouping == Grouping::BySide
            && self
                .state
                .participants
                .iter()
                .any(|p| p.npc && p.side == side && p.initiative.is_some())
    }

    pub(in crate::encounter_run) fn group_joined(&self, group: &super::RunGroup) -> Option<u64> {
        self.state
            .participants
            .iter()
            .filter_map(|p| p.added_from.as_ref())
            .filter(|from| from.group_id == Some(group.id))
            .map(|from| from.round)
            .max()
    }

    pub(in crate::encounter_run) fn tied_rows(
        &self,
        rows: impl Iterator<Item = usize>,
    ) -> Vec<usize> {
        if self.initiative.roster_ties {
            return Vec::new();
        }
        let mut totals = std::collections::HashMap::<i64, usize>::new();
        let mut shared = std::collections::HashMap::<(i64, &str), usize>::new();
        for p in self.state.participants.iter().filter(|p| p.present) {
            if let Some(total) = p.initiative {
                *totals.entry(total).or_default() += 1;
                if let Some(roll) = &p.shared_roll {
                    *shared.entry((total, roll.as_str())).or_default() += 1;
                }
            }
        }
        rows.filter(|&index| {
            let p = &self.state.participants[index];
            p.present
                && p.initiative.is_some_and(|total| {
                    let same = p
                        .shared_roll
                        .as_deref()
                        .map_or(1, |roll| shared[&(total, roll)]);
                    totals[&total] > same
                })
        })
        .collect()
    }

    pub(in crate::encounter_run) fn setup_tie_directions_at(
        &self,
        index: usize,
        position: usize,
    ) -> Option<(usize, Option<usize>, Option<usize>)> {
        let p = &self.state.participants[index];
        if self.initiative.roster_ties || !p.present || p.initiative.is_none() {
            return None;
        }
        let row = |at: &usize| &self.state.participants[self.state.order[*at]];
        let present = |at: &usize| row(at).present;
        let tied = |at: &usize| row(at).initiative == p.initiative;
        let up = (0..position).rev().find(present).filter(tied);
        let down = (position + 1..self.state.order.len())
            .find(present)
            .filter(tied);
        (up.is_some() || down.is_some()).then_some((position, up, down))
    }

    pub(in crate::encounter_run) fn arrival_tie(&self, start: usize) -> Option<(usize, usize)> {
        self.state
            .participants
            .iter()
            .enumerate()
            .skip(start)
            .find_map(|(first, arrival)| {
                let total = arrival.initiative?;
                self.state
                    .order
                    .iter()
                    .copied()
                    .rev()
                    .find(|i| {
                        *i < start
                            && self.state.participants[*i].present
                            && self.state.participants[*i].initiative == Some(total)
                    })
                    .map(|before| (first, Fight::roll_block_first(&self.state, before)))
            })
    }

    pub(in crate::encounter_run) fn members_to_join(
        &self,
        party: &[Arc<RunCreature>],
    ) -> Vec<ad_hoc::MemberToJoin> {
        let mut rows = std::collections::BTreeMap::new();
        for (index, p) in self.state.participants.iter().enumerate() {
            let row = rows.entry(p.definition.id).or_insert(index);
            if p.present {
                *row = index;
            }
        }
        party
            .iter()
            .filter_map(|member| match rows.get(&member.entry.id) {
                Some(&index) if self.state.participants[index].present => None,
                row => Some(ad_hoc::MemberToJoin {
                    member: member.clone(),
                    absent: row.copied(),
                }),
            })
            .collect()
    }

    pub(in crate::encounter_run) fn changes(&self, actor: usize) -> (i64, i64) {
        self.state.participants[actor]
            .changes
            .as_ref()
            .map_or((0, 0), |changes| {
                (
                    changes.overrides.attack_bonus.unwrap_or(0),
                    changes.overrides.damage_bonus.unwrap_or(0),
                )
            })
    }

    pub(in crate::encounter_run) fn player(&self, row: usize) -> bool {
        let p = &self.state.participants[row];
        p.side == "party" || is_player(p)
    }

    pub(in crate::encounter_run) fn condition_holds(
        &self,
        when: &When,
        mode: Mode,
        actor: usize,
        row: usize,
    ) -> Option<bool> {
        if let Some(holds) = rolls::condition_by_mode(when, mode) {
            return Some(holds);
        }
        let words = when.text.to_lowercase();
        if words.ends_with("is bloodied") {
            let who = if words.contains("the target") {
                row
            } else {
                actor
            };
            let p = &self.state.participants[who];
            return match crate::design::hp_state(p.hp(), p.max_hp) {
                crate::design::HpState::Unknown => None,
                state => Some(matches!(
                    state,
                    crate::design::HpState::Bloodied | crate::design::HpState::Zero
                )),
            };
        }
        // `if the target has more than 20 Hit Points`, from a save's `Otherwise`.
        if let Some(limit) = words
            .strip_prefix("if the target has more than ")
            .and_then(|rest| rest.strip_suffix(" hit points"))
            .and_then(|number| number.parse::<i64>().ok())
        {
            return self.state.participants[row].hp().map(|hp| hp > limit);
        }
        None
    }

    pub(in crate::encounter_run) fn conc_save_bonus(&self, row: usize) -> Option<i64> {
        let p = self.state.participants.get(row)?;
        if self.player(row) {
            return None;
        }
        rolling::save_bonus(&p.definition, "Constitution")
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Fight {
    pub(in crate::encounter_run) fn simulate_untimed(&mut self) -> Vec<Vec<Condition>> {
        self.state
            .participants
            .iter_mut()
            .map(|p| {
                let untimed = p.conditions.iter().map(|c| c.name().into()).collect();
                std::mem::replace(&mut p.conditions, untimed)
            })
            .collect()
    }

    pub(in crate::encounter_run) fn simulate_conditions(
        &mut self,
        conditions: Vec<Vec<Condition>>,
    ) {
        for (p, conditions) in self.state.participants.iter_mut().zip(conditions) {
            p.conditions = conditions;
        }
    }

    pub(in crate::encounter_run) fn simulate_rename(&mut self, name: &str, to: &str) {
        let participant = self
            .state
            .participants
            .iter_mut()
            .find(|p| p.name == name)
            .expect("participant in this run");
        participant.name = to.to_owned();
        // A rename in play is a step, which counts in `revision`.
        self.count_step();
    }
}
