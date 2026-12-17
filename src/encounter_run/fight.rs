//! Commands, the steps they keep and the conditional run file write.
use super::*;

#[path = "participants.rs"]
mod participants;
#[path = "save.rs"]
pub(super) mod save;

pub(super) struct Fight {
    automatic_hp: Vec<SetupHp>,
    initiative: Initiative,
    storage: Option<Storage>,
    saving: Saving,
    #[cfg(test)]
    writes: std::collections::VecDeque<Option<splat_campaign::file_batch::Written<()>>>,
    state: State,
    /// The Undo steps, oldest first, each whole (`UndoStep`). A step joins or leaves only by
    /// `push_step`, `take_back` (with the step its push dropped), a sheet's update and the open.
    history: Vec<UndoStep>,
    /// The next step's number.
    next_step: u64,
    /// The steps Undo took back, for Redo (`Redo`, `Run::travel`). Never saved.
    redo: Redo,
    /// The answer to the DM's last refused Undo of a run step: the run
    /// file changed on disk, or could not be written, so nothing was undone. It belongs to that
    /// attempt: Dismiss, the next Undo, the next step and the DM's choice of how to keep the
    /// run (`keep_this_run`, `save_as_new_run`) end it. Never saved.
    undo_refused: Option<crate::design::results::Refusal>,
    /// The footer results of the steps, one per step, each owned by its step of this run. Ends:
    /// the step's Undo or its drop from the Undo stack (`owner_changed`), the run's close (the
    /// run goes). Only the newest step's result shows.
    step_results: crate::design::Results<StepOwner, StepResult>,
    /// The scope of `step_results`: made when this run opens, and kept when its saved file
    /// gets a new id (Save as a new run), so its results stay with the run on screen.
    results_scope: Uuid,
    /// How many of the oldest steps came from the run file. Undo of an ending among them makes
    /// the fight live again by `continue_blocked`, as Continue fight does. Never saved.
    saved_steps: usize,
    /// How many steps the DM has taken or taken back since this opened. A sheet's change is
    /// not one, and neither is opening a run to read it. Never saved.
    dm_steps: usize,
    /// Counts every kept step and every Undo, so a result can name the step it belongs to.
    /// Its revision keys Arrivals' kept lines (`arrival_lines`). Never saved.
    revision: crate::design::memo::Revised<u64>,
    syncs: BTreeMap<usize, crate::combat_sync::CombatSync>,
    /// Participants, by key, whose inspiration the run spent and whose sheet does not show it
    /// yet. Saved with the run.
    spent_inspiration: inspiration::Spent,
    sync_shadows: BTreeMap<usize, SheetShadow>,
    /// A value reached the run with no step of its own, so Undo stops there.
    undo_stopped: bool,
    undo_boundary: Option<String>,
    /// The participant whose initiative the last step set, to merge keystrokes.
    last_initiative: Option<usize>,
    /// The step that joined a planned group from the DM screen's encounter tile, with the
    /// group's name: its footer result shows in that tile while the step is the newest
    /// (`plan_join_result`). Ends with its step: an Undo, a later step, the run's close.
    /// Never saved.
    plan_join: Option<PlanJoin>,
    /// Why a run opened from a save has no Undo steps from before, when its file gave none.
    no_saved_undo: Option<&'static str>,
    /// The file's Undo steps could not be read. The run says so until the DM dismisses it.
    undo_unread: bool,
    /// The Undo steps that were arrivals, by step: a step that leaves the stack leaves here
    /// (`end_step_result`). Arrivals' footer reads the newest step's (`arrival_now`).
    arrival_steps: BTreeMap<u64, Arrival>,
    /// The Undo steps that added a planned group, by step: they changed another file too, so
    /// their Undo leaves nothing to redo. What the step is, apart from its ticket
    /// (`plan_join`), which a later save ends; a step that leaves the stack leaves here
    /// (`end_step_result`).
    plan_steps: BTreeSet<u64>,
}

impl Fight {
    pub(super) fn prepare(mut participants: Vec<Participant>) -> Result<State, String> {
        if participants.is_empty() {
            return Err("Add at least one participant before running the encounter.".into());
        }
        let mut counts = BTreeMap::new();
        for p in &participants {
            *counts.entry(p.name.clone()).or_insert(0) += 1;
        }
        // A name that is already unique stays. A number never lands on one, because a field's
        // id comes from a name, and an override can name a creature `Goblin 2`.
        let mut used: std::collections::BTreeSet<String> = counts
            .iter()
            .filter(|(_, count)| **count == 1)
            .map(|(name, _)| name.clone())
            .collect();
        let mut seen = BTreeMap::new();
        for p in &mut participants {
            if counts[&p.name] > 1 {
                let count = seen.entry(p.name.clone()).or_insert(0);
                let mut name;
                loop {
                    *count += 1;
                    name = format!("{} {}", p.name, count);
                    if !used.contains(&name) {
                        break;
                    }
                }
                used.insert(name.clone());
                p.name = name;
            }
        }
        let (seed, _) = crate::hermetic::new_uuid().as_u64_pair();
        let seed = seed.swap_bytes();
        let mut state = State {
            sides: Default::default(),
            order: (0..participants.len()).collect(),
            participants,
            cursor: 0,
            round: 0,
            phase: Phase::Setup,
            log: vec!["Fight prepared from the saved encounter.".into()],
            last_change: None,
            loot: BTreeMap::new(),
            roll_results: BTreeMap::new(),
            random: Random::seeded(seed),
        };
        state.keep_sides();
        Ok(state)
    }

    pub(super) fn new(state: State) -> Self {
        Self {
            automatic_hp: Vec::new(),
            initiative: Initiative::default(),
            storage: None,
            saving: Saving::new(),
            #[cfg(test)]
            writes: Default::default(),
            state,
            history: Vec::new(),
            redo: Redo::None,
            next_step: 0,
            step_results: crate::design::Results::new(),
            results_scope: Uuid::new_v4(),
            saved_steps: 0,
            dm_steps: 0,
            revision: crate::design::memo::Revised::new(0),
            syncs: BTreeMap::new(),
            spent_inspiration: Default::default(),
            sync_shadows: BTreeMap::new(),
            undo_refused: None,
            undo_stopped: false,
            undo_boundary: None,
            last_initiative: None,
            plan_join: None,
            no_saved_undo: None,
            undo_unread: false,
            arrival_steps: BTreeMap::new(),
            plan_steps: BTreeSet::new(),
        }
    }
}

impl Fight {
    /// The step joins the Undo steps (`keep_own_step`, and Redo's own put-back).
    fn push_step(&mut self, before: State, (label, target): Named, from_sheet: bool) -> u64 {
        // The file holds the run from before the step only while no change waits to be saved.
        let file = match self.storage.as_ref().and_then(Storage::baseline) {
            Some(bytes) if !self.saving.pending() => Before::Exact(bytes.clone()),
            _ => Before::Rebuilt(Rebuilt::NotOnDisk),
        };
        let displaced = (self.history.len() == undo::LIMIT).then(|| self.displace_oldest());
        let id = self.record_step();
        self.history.push(UndoStep {
            before,
            label,
            from_sheet,
            target,
            id,
            file: StepFile {
                before: file,
                displaced,
            },
        });
        self.bound_files(UNDO_MEMORY_BYTES);
        self.count_step();
        id
    }
    /// The oldest step leaves the history whole, for the step that pushes it out at the limit
    /// (`push_step`) to put back on its Undo. A step it had pushed out goes for good, so its
    /// own bytes stop being exact (`Rebuilt::Memory`).
    fn displace_oldest(&mut self) -> Box<Displaced> {
        let mut step = self.history.remove(0);
        let saved = self.saved_steps > 0;
        self.saved_steps = self.saved_steps.saturating_sub(1);
        let arrival = self.arrival_steps.get(&step.id).copied();
        let plan = self.plan_steps.contains(&step.id);
        self.end_step_result(step.id);
        if step.file.displaced.take().is_some() {
            step.file.before.rebuild(Rebuilt::Memory);
        }
        Box::new(Displaced {
            step,
            arrival,
            plan,
            saved,
        })
    }
    /// A step that a push dropped comes back as the oldest, when that push is undone
    /// (`take_back`).
    fn restore_displaced(&mut self, displaced: Displaced) {
        let Displaced {
            step,
            arrival,
            plan,
            saved,
        } = displaced;
        if let Some(arrival) = arrival {
            self.arrival_steps.insert(step.id, arrival);
        }
        if plan {
            self.plan_steps.insert(step.id);
        }
        self.history.insert(0, step);
        self.saved_steps += usize::from(saved);
    }
    /// Every kept file's bytes stop being exact for this reason (a change that is not a step,
    /// a sheet's update): the history's, the steps they put back, and Redo's.
    pub(super) fn rebuild_all(&mut self, why: Rebuilt) {
        for file in self.history.iter_mut().map(|step| &mut step.file) {
            file.before.rebuild(why);
            if let Some(displaced) = file.displaced.as_mut() {
                displaced.step.file.before.rebuild(why);
            }
        }
        if let Redo::Ready { steps, .. } = &mut self.redo {
            for step in steps {
                step.file.rebuild(why);
            }
        }
    }
}

impl Fight {
    /// Number a new step and keep its footer result: the store issues its order now. The
    /// step's number, for the step that joins the history.
    fn record_step(&mut self) -> u64 {
        self.undo_refused = None;
        let step = self.next_step;
        self.next_step += 1;
        self.step_results.record(StepResult {
            owner: StepOwner {
                run: self.results_scope,
                step,
            },
        });
        step
    }
    /// A step left the Undo stack (undone, dropped as the oldest, or taken out by a sheet's
    /// update): its result ends.
    fn end_step_result(&mut self, step: u64) {
        self.arrival_steps.remove(&step);
        self.plan_steps.remove(&step);
        self.step_results.owner_changed(&StepOwner {
            run: self.results_scope,
            step,
        });
    }
}

impl Fight {
    pub(super) fn stage(
        &self,
        command: Command,
        roll_results: Vec<(usize, String)>,
    ) -> Result<Staged, String> {
        if matches!(self.state.phase, Phase::Ended { .. })
            && !matches!(command, Command::Loot(_) | Command::Continue)
        {
            return Err("This encounter has ended. Continue the fight to change it.".into());
        }
        let (undo_label, target) = self.describe_named(&command);
        let damage: BTreeMap<usize, i64> = rolling::damage_shares(&command).into_iter().collect();
        // Work on a copy so failed commands cannot partly change the run or dice stream.
        let began = matches!(command, Command::Begin);
        let arrival = match &command {
            Command::AddCreature(..) => Some(Arrival::Creature),
            Command::AddGroup(..) | Command::MemberJoins(..) => Some(Arrival::Joined),
            Command::MoveArrivalBefore(..) => Some(Arrival::Moved),
            _ => None,
        };
        let follow_turn = command.starts_turn();
        let roster_ties = self.initiative.roster_ties;
        // Who it was, and whether its turn this round had come, before the change.
        let live_initiative = match &command {
            Command::Initiative(index, Some(total)) if self.state.phase == Phase::Running => {
                let had = self
                    .state
                    .participants
                    .get(*index)
                    .is_some_and(|p| p.initiative.is_some());
                let acted = self
                    .state
                    .order
                    .iter()
                    .position(|i| i == index)
                    .is_some_and(|at| at < self.state.cursor);
                Some((*index, *total, had, acted))
            }
            _ => None,
        };
        let mut next = self.state.clone();
        let mut recharged = None;
        let label = match command {
            Command::RollNpcs(grouping) => {
                if next.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                let mut group_order = Vec::new();
                // A creature group on its score takes the score, never a roll.
                let mut scored: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                for (i, p) in next.participants.iter().enumerate().filter(|(_, p)| p.npc) {
                    if p.initiative_by == start::InitiativeBy::Score {
                        scored
                            .entry(Self::roll_key(p, Grouping::Identical))
                            .or_default()
                            .push(i);
                        continue;
                    }
                    let key = Self::roll_key(p, grouping);
                    if !groups.contains_key(&key) {
                        group_order.push(key.clone());
                    }
                    groups.entry(key).or_default().push(i);
                }
                if groups.is_empty() && scored.is_empty() {
                    return Err("No NPCs are marked for initiative.".into());
                }
                let mut results = Vec::new();
                for rows in scored.values() {
                    results.push(start::take_scores(&mut next, rows)?);
                }
                for group in group_order {
                    let members = &groups[&group];
                    let leader = &next.participants[members[0]];
                    let bonus = leader
                        .initiative_bonus
                        .ok_or_else(|| format!("Set an initiative bonus for {}.", leader.name))?;
                    let (die, total) =
                        roll_initiative(&mut next.random, bonus, leader.initiative_mode)?;
                    let names: Vec<_> = members
                        .iter()
                        .map(|i| next.participants[*i].shown_name())
                        .collect();
                    results.push(format!(
                        "{}: {die} {} = {total}",
                        names.join(", "),
                        crate::design::signed(bonus)
                    ));
                    let roll_key = next.participants[members[0]].key.clone();
                    for i in members {
                        next.participants[*i].shared_roll = Some(roll_key.clone());
                        next.participants[*i].initiative = Some(total);
                    }
                }
                State::sort_initiative(&mut next, roster_ties);
                format!(
                    "NPC initiative — {}. {}",
                    grouping.label(),
                    results.join("; ")
                )
            }
            Command::InitiativeBy(index, by) => {
                let line = start::initiative_by(&mut next, index, by)?;
                State::sort_initiative(&mut next, roster_ties);
                line
            }
            Command::HpBy(index, by) => {
                if let Some(reason) = self.hp_choice_refusal(index, by) {
                    return Err(reason);
                }
                start::hp_by(&mut next, index, by)?
            }
            Command::Begin => next.begin(roster_ties)?,
            Command::Next => next.next_turn(roster_ties)?,
            Command::MoveArrivalBefore(first, before) => {
                if first >= next.participants.len()
                    || before >= first
                    || !next.participants[before].present
                    || next.participants[first].initiative != next.participants[before].initiative
                {
                    return Err("Choose a present participant with the same initiative.".into());
                }
                let before = Self::roll_block_first(&next, before);
                let target = Self::roll_block_name(&next, &next.participants[before]);
                let current = (next.phase == Phase::Running).then(|| next.order[next.cursor]);
                let waits = next.phase == Phase::Running
                    && next
                        .order
                        .iter()
                        .position(|i| *i == before)
                        .is_some_and(|at| at <= next.cursor);
                let instance = next
                    .participants
                    .get(first)
                    .and_then(|p| p.added_from.as_ref())
                    .map(|a| a.instance.clone())
                    .ok_or("This arrival is no longer here.")?;
                let members: Vec<_> = next
                    .order
                    .iter()
                    .copied()
                    .filter(|i| {
                        next.participants[*i]
                            .added_from
                            .as_ref()
                            .is_some_and(|a| a.instance == instance)
                            && next.participants[*i].initiative
                                == next.participants[before].initiative
                    })
                    .collect();
                next.order.retain(|i| !members.contains(i));
                let at = next
                    .order
                    .iter()
                    .position(|i| *i == before)
                    .ok_or("This participant is no longer here.")?;
                next.order.splice(at..at, members);
                if let Some(current) = current {
                    next.cursor = next
                        .order
                        .iter()
                        .position(|i| *i == current)
                        .unwrap_or(next.cursor);
                }
                // FH6: the arrival as its `joined at` result names it. FI4: the row it passed
                // by its own name (never its group's, which can be the arrival's too), in
                // sentences.
                format!(
                    "{} moved before {} at\u{a0}{}.{}",
                    Self::arrival_name(&next, first, &target),
                    next.participants[before].shown_name(),
                    display(next.participants[before].initiative),
                    if waits { " It acts next round." } else { "" }
                )
            }
            Command::Move(from, to) => {
                if self.initiative.roster_ties {
                    return Err("This campaign resolves initiative ties in roster order.".into());
                }
                if next.phase != Phase::Setup || from >= next.order.len() || to >= next.order.len()
                {
                    return Err("Set turn order before combat begins.".into());
                }
                let a = next.order[from];
                let b = next.order[to];
                if next.participants[a].initiative != next.participants[b].initiative {
                    return Err(
                        "Change initiative totals to move across different initiatives.".into(),
                    );
                }
                next.order.swap(from, to);
                "DM changed tied initiative order.".into()
            }
            Command::End(outcome) => next.end(outcome)?,
            Command::Continue => next.continue_fight()?,
            Command::AddGroup(group, total) => {
                let first = next.participants.len();
                let (added, initiative) =
                    Self::join_group(&mut next, &group, total, &self.initiative)?;
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.round = next.round;
                    }
                }
                format!("{GROUP_ADDED}{} added: {added}. {initiative}.", group.name)
            }
            Command::AddCreature(group, total) => {
                let first = next.participants.len();
                let (added, initiative) =
                    Self::join_group(&mut next, &group, total, &self.initiative)?;
                // There is no group to have arrived with.
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.group.clear();
                    }
                }
                format!("{ONE_ADDED}{added}. {initiative}.")
            }
            Command::MemberJoins(group, total, carry) => {
                let first = next.participants.len();
                // A player rolls their own initiative: a blank total is never a side's or a
                // group's shared total.
                let own = Initiative {
                    grouping: Grouping::Individual,
                    ..self.initiative.clone()
                };
                let (added, initiative) = Self::join_group(&mut next, &group, total, &own)?;
                for p in &mut next.participants[first..] {
                    if let Some(from) = &mut p.added_from {
                        from.group.clear();
                        from.round = next.round;
                    }
                    if let Some(carry) = &carry {
                        p.carry_over(carry);
                    }
                }
                format!("{MEMBER_JOINED}{added}. {initiative}.")
            }
            Command::Several(commands) | Command::FromSheets(commands) => {
                let mut lines = commands
                    .into_iter()
                    .map(|command| Self::participant_command(&mut next, command, roster_ties))
                    .collect::<Result<Vec<_>, _>>()?;
                let last = lines.pop().ok_or("Choose a target first.")?;
                next.log.append(&mut lines);
                last
            }
            Command::TableRoll(roll) => {
                next.random = roll.random;
                roll.line
            }
            Command::ConcSave(row, made) => next.record_conc_save(row, made)?,
            Command::Recharge(index, at) => {
                let done = effect::press(&mut next, index, at, effect::Move::Recharge)?;
                recharged = done.roll;
                done.line
            }
            Command::Refill(index, at) => {
                effect::press(&mut next, index, at, effect::Move::Refill)?.line
            }
            Command::Loot(rolls) => {
                let mut lines = loot::roll(&mut next, rolls)?;
                let last = lines.pop().ok_or("Choose a loot roll first.")?;
                next.log.append(&mut lines);
                last
            }
            other => Self::participant_command(&mut next, other, roster_ties)?,
        };
        // The sheet decides the maximum while sync reads it, and sync cannot write one. A step
        // of any kind whose maximum could not stay is refused here, with the reason, not
        // replaced at the next tick (`sheet_max_refusal`).
        if let Some(reason) = self.sheet_max_refusal(&next) {
            return Err(reason);
        }
        // The one rule for a fight's state (`State::unfit_for_combat`): a step that would leave
        // someone here without valid HP is refused, so the loader can always read what the fight
        // allowed.
        if next.phase != Phase::Setup
            && let Some(reason) = next.unfit_for_combat()
        {
            return Err(format!("{reason} {SET_HP_FIRST}"));
        }
        next.log.push(label);
        // A new turn ends the results of the last one; a save's damage step records its own.
        if follow_turn {
            next.roll_results.clear();
        }
        next.roll_results.extend(roll_results);
        next.take_damage(damage);
        next.last_change = Some(Self::change_with_result(
            &next,
            &undo_label,
            target.as_deref(),
        ));
        Ok(Staged {
            next,
            named: (undo_label, target),
            cast: None,
            recharged,
            began,
            follow_turn,
            roster_ties,
            live_initiative,
            initiative_edit: None,
            arrival,
            merged: None,
        })
    }

    pub(super) fn commit(&mut self, staged: Staged) -> u64 {
        let before = std::mem::replace(&mut self.state, staged.next);
        self.redo = Redo::None;
        let id = self.push_step(before, staged.named, false);
        if let (Some(merged), Some(step)) = (staged.merged, self.history.last_mut()) {
            step.file.before = merged;
        }
        if let Some(arrival) = staged.arrival {
            self.arrival_steps.insert(id, arrival);
        }
        self.last_initiative = staged.initiative_edit;
        self.dm_steps += 1;
        self.save_step(SaveMove::Edit);
        id
    }
}

impl Fight {
    /// Why this step's state cannot stand: a row whose linked sheet decides its maximum HP
    /// (sync reads it) would get another maximum. The one check for every command that
    /// changes a maximum.
    fn sheet_max_refusal(&self, next: &State) -> Option<String> {
        self.syncs
            .iter()
            .filter(|(_, sync)| sync.ready())
            .any(|(index, sync)| {
                let now = self.state.participants.get(*index).and_then(|p| p.max_hp);
                let then = next.participants.get(*index).and_then(|p| p.max_hp);
                then != now && then != sync.max_hp()
            })
            .then(|| MAX_FROM_SHEET.to_owned())
    }
    /// Why the rows of the creature of the row at `index` cannot take their HP this way: a
    /// row's own reason (`start::creature_hp_refusal`), or a linked sheet that decides a row's
    /// maximum and would not keep the new one. The menu shows it, and the step refuses with it
    /// before it changes any row.
    pub(super) fn hp_choice_refusal(&self, index: usize, by: start::HpBy) -> Option<String> {
        start::creature_hp_refusal(&self.state, index, by).or_else(|| {
            start::creature_rows(&self.state, index)
                .into_iter()
                .any(|i| {
                    self.syncs.get(&i).is_some_and(|sync| {
                        sync.ready()
                            && (by == start::HpBy::Rolled
                                || sync.max_hp() != start::average_hp(&self.state.participants[i]))
                    })
                })
                .then(|| MAX_FROM_SHEET.to_owned())
        })
    }
}

impl Fight {
    /// The run file bytes kept for Undo and Redo (`UndoStep::file`, `Undone::file`) stay within
    /// `cap`, each copy counted once: the newest steps keep theirs (and the step each put
    /// back), then the steps Redo holds. Past the cap the older ones become
    /// `Rebuilt::Memory`, and their move writes the run serialized.
    pub(super) fn bound_files(&mut self, cap: usize) {
        let mut seen = Vec::new();
        let mut total = 0usize;
        let mut bound = |before: &mut Before| {
            if let Before::Exact(bytes) = before {
                if !seen.contains(&bytes.id()) {
                    seen.push(bytes.id());
                    total = total.saturating_add(bytes.len());
                }
                if total > cap {
                    before.rebuild(Rebuilt::Memory);
                }
            }
        };
        for file in self.history.iter_mut().rev().map(|step| &mut step.file) {
            bound(&mut file.before);
            if let Some(displaced) = file.displaced.as_mut() {
                bound(&mut displaced.step.file.before);
            }
        }
        if let Redo::Ready { steps, .. } = &mut self.redo {
            for step in steps.iter_mut().rev() {
                bound(&mut step.file);
            }
        }
    }
}

impl Fight {
    /// The words a named Undo uses for this command, and the words in them that name what it
    /// acted on: the row that `name` gave at the label's start or end, or the one loot table.
    pub(super) fn describe_named(&self, command: &Command) -> Named {
        let named = std::cell::RefCell::new(None);
        let label = self.describe_with(command, &|index| {
            let name = self
                .state
                .participants
                .get(*index)
                .map_or("a participant", |p| p.name.as_str());
            *named.borrow_mut() = Some(name.to_owned());
            name
        });
        let target = match command {
            Command::Loot(rolls) if rolls.len() == 1 => Some(rolls[0].roll.key.clone()),
            _ => named.into_inner(),
        }
        // Review of PR 338: a name between the act's words (`mark Ember Cultist absent`,
        // `move Oren Thistlewick up`) is a target too, shortened in its place.
        .filter(|name| {
            label.ends_with(name.as_str())
                || label.starts_with(name.as_str())
                || label.contains(&format!(" {name} "))
        });
        (label, target)
    }
    fn describe_with<'a>(&'a self, command: &Command, name: &dyn Fn(&usize) -> &'a str) -> String {
        let condition = |index: &usize, at: &usize| {
            self.state
                .participants
                .get(*index)
                .and_then(|p| p.conditions.get(*at))
        };
        match command {
            Command::RollNpcs(_) => "NPC initiative roll".into(),
            Command::Npc(i, _) => format!("NPC control on {}", name(i)),
            Command::RollMode(i, _) => format!("roll mode on {}", name(i)),
            Command::InitiativeBy(i, by) => {
                format!(
                    "initiative by {} for {}",
                    start::initiative_word(*by),
                    name(i)
                )
            }
            Command::HpBy(i, by) => format!("{} HP for {}", start::hp_word(*by), name(i)),
            Command::Tag(i, _) => format!("tag on {}", name(i)),
            Command::Begin => "start round 1".into(),
            Command::Next => NEXT_STEP.into(),
            // FJ5: the row and its direction, as Undo names every other step's act.
            Command::Move(from, to) => {
                let row = self.state.order.get(*from).copied().unwrap_or_default();
                format!(
                    "move {} {}",
                    name(&row),
                    if to < from { "up" } else { "down" }
                )
            }
            Command::MoveArrivalBefore(first, before) => {
                let target = Self::roll_block_name(&self.state, &self.state.participants[*before]);
                format!(
                    "move {} before {target}",
                    Self::arrival_name(&self.state, *first, &target)
                )
            }
            Command::End(_) => END_STEP.into(),
            Command::Continue => CONTINUE_STEP.into(),
            Command::Health(i, ..) => format!("HP correction on {}", name(i)),
            Command::TempHp(i, amount) => format!("{amount} temporary HP on {}", name(i)),
            Command::Damage(i, amount) => format!("{amount} damage to {}", name(i)),
            Command::Heal(i, amount) => format!("{amount} healing to {}", name(i)),
            Command::Initiative(i, _) | Command::RollInitiative(i) => {
                format!("initiative for {}", name(i))
            }
            Command::Bonus(i, _) => format!("initiative bonus on {}", name(i)),
            // FK6: the act first, then the row.
            Command::Presence(i, present) => format!(
                "mark {} {}",
                name(i),
                if *present { "present" } else { "absent" }
            ),
            Command::Condition(i, typed) => {
                let read = Condition::read(typed);
                let old = self
                    .state
                    .participants
                    .get(*i)
                    .and_then(|p| p.conditions.iter().find(|c| c.named(read.name())));
                match (read, old) {
                    (Condition::Label(words), Some(old))
                        if old.name() != words && words.starts_with("Exhaustion") =>
                    {
                        format!(
                            "exhaustion {} → {} on {}",
                            view::exhaustion_level(old.name()),
                            view::exhaustion_level(&words),
                            name(i)
                        )
                    }
                    (Condition::Effect(effect), _) => {
                        format!("add effect {} on {}", effect.name, name(i))
                    }
                    // FK11 (iter-29 G22, `docs/design-system.md:1576`): words that are not an
                    // official condition are an effect of the OTHER EFFECTS list, timed or
                    // not, so their Undo has the one form `add effect <words>`.
                    (Condition::Label(words), _)
                        if recognized_condition(&words).is_none()
                            && !words.starts_with("Exhaustion") =>
                    {
                        format!("add effect {words} on {}", name(i))
                    }
                    (Condition::Label(words), _) => format!("add {words} on {}", name(i)),
                }
            }
            Command::RemoveCondition(i, at) => match condition(i, at) {
                Some(old) if old.name().starts_with("Exhaustion") => format!(
                    "exhaustion {} → 0 on {}",
                    view::exhaustion_level(old.name()),
                    name(i)
                ),
                Some(old) if old.is_effect() => format!("remove {} from {}", old.name(), name(i)),
                old => format!(
                    "remove {} from {}",
                    old.map_or("an effect", Condition::name),
                    name(i)
                ),
            },
            Command::Spend(i, at) => format!(
                "spend {} on {}",
                condition(i, at).map_or("a use", Condition::name),
                name(i)
            ),
            Command::Refill(i, at) => format!(
                "refill {} on {}",
                condition(i, at).map_or("an effect", Condition::name),
                name(i)
            ),
            Command::Recharge(i, at) => match condition(i, at).and_then(Condition::time) {
                Some(effect::Time::Recharge { spent: false, .. }) => format!(
                    "{} spent",
                    condition(i, at).map_or("an effect", Condition::name)
                ),
                _ => format!("recharge roll for {}", name(i)),
            },
            Command::Concentration(i, value) => format!(
                "{} concentration for {}",
                if *value { "start" } else { "stop" },
                name(i)
            ),
            Command::Concentrate(i, spell) => format!("concentration on {spell} for {}", name(i)),
            Command::ConcSave(i, made) => format!(
                "concentration save {} for {}",
                if *made { "made" } else { "failed" },
                name(i)
            ),
            // FJ5: which save the step added, success or failure.
            Command::DeathSaves(i, successes, failures) => {
                let before = self.state.participants.get(*i);
                let (had_s, had_f) = before.map_or((0, 0), |p| (p.successes, p.failures));
                match (*successes > had_s, *failures > had_f) {
                    (true, false) => format!("add death save success on {}", name(i)),
                    (false, true) => format!("add death save failure on {}", name(i)),
                    _ => format!("change death saves on {}", name(i)),
                }
            }
            Command::Note(i, _) => format!("note on {}", name(i)),
            Command::AddGroup(group, _) | Command::MemberJoins(group, ..) => {
                format!("add {}", group.name)
            }
            // Every row it adds is named: `add 2 × Wolf`, as its button said.
            Command::AddCreature(group, _) => {
                let count: u64 = group.members.iter().map(|member| member.count).sum();
                if count > 1 {
                    format!("add {count} × {}", group.name)
                } else {
                    format!("add {}", group.name)
                }
            }
            Command::FromSheets(_) => "HP from the sheets".to_owned(),
            Command::Several(commands) => {
                if let [Command::Concentrate(_, spell), Command::Damage(row, amount)] =
                    commands.as_slice()
                {
                    return format!("{spell} and {amount} damage to {}", name(row));
                }
                if let [
                    Command::Initiative(i, Some(total)),
                    Command::Presence(row, true),
                ] = commands.as_slice()
                    && i == row
                {
                    return format!("mark {} present at {total}", name(i));
                }
                let word = match commands.first() {
                    Some(Command::Health(_, hp, _)) => format!("HP set to {} on", display(*hp)),
                    Some(Command::RemoveCondition(i, at)) => {
                        let old = self
                            .state
                            .participants
                            .get(*i)
                            .and_then(|p| p.conditions.get(*at));
                        if let Some(old) = old.filter(|old| old.name().starts_with("Exhaustion")) {
                            let old = view::exhaustion_level(old.name());
                            let new = commands
                                .iter()
                                .find_map(|command| match command {
                                    Command::Condition(target, condition)
                                        if target == i && condition.starts_with("Exhaustion") =>
                                    {
                                        Some(view::exhaustion_level(condition))
                                    }
                                    _ => None,
                                })
                                .unwrap_or(0);
                            return format!("exhaustion {old} → {new} on {}", name(i));
                        }
                        "a change to".to_owned()
                    }
                    Some(Command::Heal(_, amount)) => format!("{amount} healing to"),
                    Some(Command::TempHp(_, amount)) => format!("{amount} temporary HP on"),
                    Some(Command::Damage(_, amount)) => {
                        // The largest amount, so a half does not misname the step.
                        let most = commands
                            .iter()
                            .filter_map(|command| match command {
                                Command::Damage(_, amount) => Some(*amount),
                                _ => None,
                            })
                            .max()
                            .unwrap_or(*amount);
                        format!("{most} damage to")
                    }
                    _ => "a change to".to_owned(),
                };
                let halves = commands
                    .iter()
                    .filter_map(|command| match command {
                        Command::Damage(_, amount) => Some(*amount),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                let most = halves.iter().copied().max().unwrap_or(0);
                if halves.iter().any(|&n| n > 0 && n != most && n != most / 2) {
                    return format!("damage to {}{SEVERAL_TARGETS}", commands.len());
                }
                let half = halves.iter().filter(|&&n| n > 0 && n < most).count();
                let none = halves.iter().filter(|&&n| n == 0).count();
                let mut saved = String::new();
                if half > 0 {
                    saved = format!("{HALF_FOR}{half}");
                }
                if none > 0 {
                    saved.push_str(&format!(", none for {none}"));
                }
                format!("{word} {}{SEVERAL_TARGETS}{saved}", commands.len())
            }
            Command::TableRoll(roll) => format!("roll {}", roll.dice),
            // Short, because the ended view's header holds it beside the title.
            Command::Loot(rolls) => loot::describe(rolls),
        }
    }
}

impl Fight {
    pub(super) fn count_step(&mut self) {
        self.revision.revise(|steps| {
            *steps += 1;
            crate::design::memo::Changed::Yes
        });
    }
}

impl Fight {
    /// NPCs with the same key share one `Roll NPCs` roll in this mode.
    pub(super) fn roll_key(p: &Participant, grouping: Grouping) -> String {
        match grouping {
            // An encounter group that arrived together stays one roll. It joins
            // neither its like outside the group, nor another addition of itself.
            Grouping::Identical => match &p.added_from {
                Some(added) => added.instance.clone(),
                None => format!(
                    "{}:{}:{}:{}",
                    p.definition.id,
                    p.initiative_bonus.map_or(String::new(), |v| v.to_string()),
                    p.initiative_mode,
                    p.changes
                        .as_ref()
                        .map_or_else(String::new, |c| c.overrides.mechanics())
                ),
            },
            Grouping::Individual => p.key.clone(),
            Grouping::BySide => p.side.clone(),
            Grouping::Explicit => p.initiative_group.clone().unwrap_or_else(|| p.key.clone()),
        }
    }
    /// A shared roll is one block, including its first member.
    pub(super) fn roll_block_first(state: &State, index: usize) -> usize {
        let p = &state.participants[index];
        state
            .order
            .iter()
            .copied()
            .find(|i| {
                let other = &state.participants[*i];
                *i == index
                    || (p.shared_roll.is_some()
                        && other.shared_roll == p.shared_roll
                        && other.initiative == p.initiative)
            })
            .unwrap_or(index)
    }

    pub(super) fn roll_block_name(state: &State, p: &Participant) -> String {
        if p.shared_roll.is_some()
            && state
                .participants
                .iter()
                .filter(|other| {
                    other.shared_roll == p.shared_roll && other.initiative == p.initiative
                })
                .count()
                > 1
        {
            if let Some(origin) = &p.added_from {
                return origin.group.clone();
            }
            if p.shared_roll
                .as_deref()
                .is_some_and(|key| key.starts_with("side:"))
            {
                return crate::design::reader::human_label(&p.side);
            }
            return p.definition.name.clone();
        }
        p.name.clone()
    }

    /// What the tie line, Move button, result and Undo call an arrival: the name its `joined
    /// at` message uses. That is the group, or the creatures added by hand. When the roster
    /// has another group of that name, the first member tells them apart:
    /// `Rival Team (Rival Captain 2)`.
    fn arrival_name(state: &State, first: usize, before: &str) -> String {
        Self::arrival_parts(state, first, before).whole()
    }

    /// [`Self::arrival_name`] as its parts, so a shorter form gives up the member by data, never
    /// by reading parentheses back out of the words (#512: `Patrol (Goblin (East) 2)`).
    pub(super) fn arrival_parts(state: &State, first: usize, before: &str) -> ArrivalName {
        let p = &state.participants[first];
        let alone = |group: String| ArrivalName {
            group,
            member: None,
        };
        let Some(origin) = &p.added_from else {
            return alone(Self::roll_block_name(state, p));
        };
        if origin.group.is_empty() {
            let names: Vec<_> = state
                .participants
                .iter()
                .filter(|other| {
                    other
                        .added_from
                        .as_ref()
                        .is_some_and(|a| a.instance == origin.instance)
                        && other.initiative == p.initiative
                })
                .map(|other| other.name.as_str())
                .collect();
            return alone(match names.as_slice() {
                [first @ .., last] if !first.is_empty() => {
                    format!("{} and {last}", first.join(", "))
                }
                _ => p.name.clone(),
            });
        }
        let twin = origin.group == before
            || state.participants.iter().any(|other| {
                other
                    .added_from
                    .as_ref()
                    .is_some_and(|a| a.group == origin.group && a.instance != origin.instance)
            });
        ArrivalName {
            group: origin.group.clone(),
            member: twin.then(|| p.name.clone()),
        }
    }

    /// The initiative of each new participant, and the words the log uses for it. They are
    /// new, so none of them is in `state` yet.
    fn group_initiative(
        state: &mut State,
        added: &mut [Participant],
        total: Option<i64>,
        grouping: Grouping,
    ) -> Result<String, String> {
        if let Some(total) = total {
            let shared = added[0].key.clone();
            added.iter_mut().for_each(|p| {
                p.initiative = Some(total);
                p.shared_roll = Some(shared.clone());
            });
            return Ok(format!("Initiative {total}, entered by the DM"));
        }
        fn roll(random: &mut Random, p: &Participant) -> Result<(i64, i64, i64), String> {
            let bonus = p.initiative_bonus.ok_or_else(|| {
                format!("{} has no initiative bonus. Type a total instead.", p.name)
            })?;
            let (die, total) = roll_initiative(random, bonus, p.initiative_mode)?;
            Ok((die, bonus, total))
        }
        let mut words = Vec::new();
        match grouping {
            Grouping::Identical | Grouping::Explicit => {
                let (die, bonus, total) = roll(&mut state.random, &added[0])?;
                let key = added[0].key.clone();
                added.iter_mut().for_each(|p| {
                    p.initiative = Some(total);
                    p.shared_roll = Some(key.clone());
                });
                words.push(format!(
                    "Shared roll {die} {} {} = {total}",
                    if bonus < 0 { "−" } else { "+" },
                    bonus.unsigned_abs()
                ));
            }
            Grouping::Individual => {
                for p in added.iter_mut() {
                    let (die, bonus, total) = roll(&mut state.random, p)?;
                    p.initiative = Some(total);
                    p.shared_roll = None;
                    words.push(format!(
                        "{}: {die} {} = {total}",
                        p.name,
                        crate::design::signed(bonus)
                    ));
                }
            }
            Grouping::BySide => {
                let mut sides: BTreeMap<String, i64> = BTreeMap::new();
                for p in added.iter_mut() {
                    if !sides.contains_key(&p.side) {
                        let held = state
                            .participants
                            .iter()
                            .filter(|other| other.npc && other.side == p.side)
                            .find_map(|other| other.initiative);
                        let total = match held {
                            Some(total) => {
                                words.push(format!("Joins {} at\u{a0}{total}", p.side));
                                total
                            }
                            None => {
                                let (die, bonus, total) = roll(&mut state.random, p)?;
                                words.push(format!(
                                    "{} rolled {die} {} = {total}",
                                    p.side,
                                    crate::design::signed(bonus)
                                ));
                                total
                            }
                        };
                        sides.insert(p.side.clone(), total);
                    }
                    p.initiative = sides.get(&p.side).copied();
                    p.shared_roll = Some(format!("side:{}", p.side));
                }
            }
        }
        Ok(words.join("; "))
    }
    fn join_group(
        state: &mut State,
        group: &RunGroup,
        total: Option<i64>,
        rule: &Initiative,
    ) -> Result<(String, String), String> {
        let grouping = rule.grouping;
        let waiting = State::moves_after_turn(state);
        if let Some(problem) = &group.problem {
            return Err(format!("{}: {problem}", group.name));
        }
        let instance = format!("group_{}", crate::hermetic::new_uuid().simple());
        let mut rows = Vec::new();
        for (at, member) in group.members.iter().enumerate() {
            let one = group_member(format!("{instance}_{}", at + 1), group, member, &instance)?;
            rows.push((one, member.count));
        }
        let mut added = keyed(&state.participants, rows);
        if added.is_empty() {
            return Err(format!("{} has no members.", group.name));
        }
        if state.participants.len() + added.len() > MAX_PARTICIPANTS {
            return Err(format!(
                "A run can hold {MAX_PARTICIPANTS} participants, and {} would pass that.",
                group.name
            ));
        }
        number_added(&state.participants, &mut added);
        let mut initiative = Self::group_initiative(state, &mut added, total, grouping)?;
        if let Some((p, total)) = added.iter().find_map(|new| {
            let total = new.initiative?;
            state
                .order
                .iter()
                .map(|i| &state.participants[*i])
                .rev()
                .find(|p| p.present && p.initiative == Some(total))
                .map(|p| (p, total))
        }) {
            initiative.push_str(&format!(
                ". Tied with {} at\u{a0}{total}, placed after",
                Self::roll_block_name(state, p)
            ));
        }
        let names: Vec<_> = added.iter().map(|p| p.name.clone()).collect();
        let first = state.participants.len();
        for p in &added {
            state.sides.admit(&p.side, &group.sides);
        }
        state.participants.extend(added);
        for index in first..state.participants.len() {
            state.order.push(index);
            if state.phase == Phase::Running {
                State::take_place_in_order(state, index, rule.roster_ties, waiting);
            }
        }
        if state.phase == Phase::Setup {
            State::sort_initiative(state, rule.roster_ties);
        }
        Ok((names.join(", "), initiative))
    }

    pub(super) fn append_note(notes: &mut String, words: &str) {
        if !notes.is_empty() {
            notes.push('\n');
        }
        notes.push_str(words.trim());
    }

    fn participant_command(
        state: &mut State,
        command: Command,
        roster_ties: bool,
    ) -> Result<String, String> {
        // Found before the change, which can make a neighbour of the current row look out of
        // place.
        let waiting = State::moves_after_turn(state);
        // The Log's word for an entry: an effect has a time, uses or a recharge.
        let kind = |c: &Condition| if c.is_effect() { "Effect" } else { "Condition" };
        let index = match &command {
            Command::Npc(i, ..)
            | Command::RollMode(i, ..)
            | Command::Health(i, ..)
            | Command::TempHp(i, ..)
            | Command::Damage(i, ..)
            | Command::Heal(i, ..)
            | Command::Initiative(i, ..)
            | Command::RollInitiative(i)
            | Command::Bonus(i, ..)
            | Command::Presence(i, ..)
            | Command::Condition(i, ..)
            | Command::RemoveCondition(i, ..)
            | Command::Spend(i, ..)
            | Command::Concentration(i, ..)
            | Command::Concentrate(i, ..)
            | Command::DeathSaves(i, ..)
            | Command::Note(i, ..)
            | Command::Tag(i, ..) => *i,
            _ => return Err("Invalid participant command.".into()),
        };
        // A use spent, through the effect's one move function (`effect::Move::Spend`).
        if let Command::Spend(_, at) = command {
            let line = effect::press(state, index, at, effect::Move::Spend)?.line;
            return Ok(format!(
                "{}: {line}",
                state.participants[index].shown_name()
            ));
        }
        // Typed words name a participant by name; the effect keeps that participant's key.
        let typed = match &command {
            Command::Condition(_, typed) => Some(Condition::read_for(typed, |name| {
                state
                    .participants
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .map(|p| p.key.clone())
            })?),
            _ => None,
        };
        let p = state
            .participants
            .get_mut(index)
            .ok_or("Participant is missing.")?;
        let change = match command {
            Command::Npc(_, value) => {
                if state.phase != Phase::Setup {
                    return Err("Set NPC control before combat.".into());
                }
                p.npc = value;
                format!("NPC control: {value}.")
            }
            Command::RollMode(_, value) => {
                if state.phase != Phase::Setup || !(-1..=1).contains(&value) {
                    return Err("Set initiative roll mode before combat.".into());
                }
                p.initiative_mode = value;
                format!("Initiative mode: {}.", mode_label(value))
            }
            Command::Tag(_, typed) => {
                let tag = start::tag_words(&typed)?;
                if tag == p.tag {
                    return Err("The row already has this tag.".into());
                }
                p.tag = tag;
                if p.tag.is_empty() {
                    "Tag removed.".into()
                } else {
                    format!("Tagged “{}”.", p.tag)
                }
            }
            Command::Health(_, hp, max) => {
                p.set_health(hp, max).map_err(|reason| {
                    let name = p.shown_name();
                    match max {
                        Some(limit) if limit > 0 => format!("{name} needs 0 to {limit} HP."),
                        _ => format!("{name} · {reason}"),
                    }
                })?;
                format!("HP set to {}, maximum {}.", display(hp), display(max))
            }
            Command::TempHp(_, amount) => {
                p.set_temporary_hp(amount)?;
                format!("Temporary HP replaced with {amount}.")
            }
            Command::Damage(_, 0) => "0 damage applied.".into(),
            Command::Damage(_, amount) => {
                let (absorbed, remaining) = p
                    .damage(amount)
                    .map_err(|reason| format!("{} · {reason}", p.shown_name()))?;
                let taken_by_temp = if absorbed > 0 {
                    format!(" ({absorbed} absorbed by temporary HP)")
                } else {
                    String::new()
                };
                format!("{amount} damage applied{taken_by_temp}; {remaining} HP remains.")
            }
            Command::Heal(_, amount) => {
                let remaining = p.heal(amount)?;
                format!("{amount} healing applied; {remaining} HP remains.")
            }
            Command::Initiative(_, total) => {
                // In combat, a total can be set or corrected, and never taken away.
                if state.phase != Phase::Setup && total.is_none() {
                    return Err("Enter an initiative total.".into());
                }
                p.initiative = total;
                p.shared_roll = None;
                let change = format!("Initiative set to {}.", display(total));
                if state.phase == Phase::Running {
                    let label = format!("{}: {change}", p.shown_name());
                    let at = state.order.iter().position(|i| *i == index);
                    // The current row keeps its place until its turn ends. Another row moves
                    // only when its total puts it somewhere else, so a tie keeps its order.
                    if at.is_some_and(|at| {
                        at != state.cursor && !State::in_place(state, at, roster_ties, waiting)
                    }) {
                        State::take_place_in_order(state, index, roster_ties, waiting);
                    }
                    return Ok(label);
                }
                change
            }
            Command::Bonus(_, bonus) => {
                if state.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                p.initiative_bonus = bonus;
                format!("Initiative bonus set to {}.", display(bonus))
            }
            Command::RollInitiative(_) => {
                if state.phase != Phase::Setup {
                    return Err("Initiative is fixed during combat.".into());
                }
                let bonus = p
                    .initiative_bonus
                    .ok_or("Set an initiative bonus or enter a total.")?;
                let (die, total) = roll_initiative(&mut state.random, bonus, p.initiative_mode)?;
                p.initiative = Some(total);
                p.shared_roll = None;
                format!("Initiative: {die} + {bonus} = {total}.")
            }
            Command::Presence(_, present) => {
                p.present = present;
                // An absent row may have begun with neither. Its HP comes first, in Correct
                // (the fight's rule refuses an arrival without it); a missing roll waits.
                let running = state.phase != Phase::Setup;
                if present && running && p.initiative.is_none() {
                    "Marked present with no initiative: last in the order until you set it.".into()
                } else if present {
                    "Marked present; retains initiative and state.".into()
                } else {
                    "Marked absent; retains initiative and state.".into()
                }
            }
            Command::Condition(..) => {
                let condition = typed.ok_or("Enter a condition name.")?;
                if condition.name().is_empty() {
                    return Err("Enter a condition name.".into());
                }
                // Only an entry that is its name is found by name: a counter the stat block
                // made stays beside a timer the DM types with its name (`Identity`).
                match p.conditions.iter().position(|c| c.named(condition.name())) {
                    // Words already on the row change their time and add nothing. Exhaustion
                    // at another level is the same entry: its level changes, and its time
                    // stays unless the words give one.
                    Some(at) => {
                        let old = p.conditions[at].clone();
                        let level = old.name() != condition.name()
                            && old.name().to_lowercase().starts_with("exhaustion");
                        let name = if level { condition.name() } else { old.name() }.to_owned();
                        let timed = condition.is_effect();
                        let changed = if timed {
                            condition.renamed(name)
                        } else if level {
                            old.clone().renamed(name)
                        } else {
                            return Err("That condition is already recorded.".into());
                        };
                        let line = if timed {
                            format!("Effect changed: {}.", changed.words())
                        } else {
                            format!("Condition changed: {} → {}.", old.words(), changed.words())
                        };
                        p.conditions[at] = changed;
                        line
                    }
                    None => {
                        let line = format!("{} added: {}.", kind(&condition), condition.words());
                        p.conditions.push(condition);
                        line
                    }
                }
            }
            Command::RemoveCondition(_, i) => {
                if i >= p.conditions.len() {
                    return Err("Condition is missing.".into());
                }
                let removed = p.conditions.remove(i);
                format!("{} removed: {}.", kind(&removed), removed.words())
            }
            Command::Concentration(_, value) => {
                p.concentrate(if value { ConcMove::Mark } else { ConcMove::End });
                format!(
                    "Concentration {}.",
                    if value { "marked" } else { "cleared" }
                )
            }
            // A new spell ends the one before, and the saves owed for it.
            Command::Concentrate(_, spell) => match p.concentrate(ConcMove::Cast(&spell)) {
                Some(old) => format!("Concentration on {old} ends. Concentrating on {spell}."),
                None => format!("Concentrating on {spell}."),
            },
            Command::DeathSaves(_, successes, failures) => {
                if successes > 3 || failures > 3 {
                    return Err("Death save counts must be from zero to three.".into());
                }
                p.successes = successes;
                p.failures = failures;
                {
                    let count = |n, single, plural| {
                        if n == 0 {
                            format!("0 {plural}")
                        } else {
                            crate::design::count(n, single, plural)
                        }
                    };
                    format!(
                        "Death saves: {}, {}.",
                        count(usize::from(successes), "success", "successes"),
                        count(usize::from(failures), "failure", "failures")
                    )
                }
            }
            Command::Note(_, note) => {
                if note.trim().is_empty() {
                    return Err("Enter a note.".into());
                }
                Self::append_note(&mut p.notes, &note);
                format!("DM note: {}", note.trim())
            }
            _ => return Err("Invalid participant command.".into()),
        };
        let label = format!("{}: {change}", p.shown_name());
        if state.phase == Phase::Setup {
            State::sort_initiative(state, roster_ties);
        }
        Ok(label)
    }

    pub(super) fn change_with_result(state: &State, label: &str, target: Option<&str>) -> String {
        target
            .filter(|name| label.ends_with(&format!("damage to {name}")))
            .and_then(|name| state.participants.iter().find(|p| p.name == name))
            .and_then(|p| p.hp())
            .map_or_else(|| label.to_owned(), |hp| format!("{label} ({hp} HP left)"))
    }
}

impl Fight {
    pub(super) fn set_undo_refusal(&mut self, refusal: Option<crate::design::results::Refusal>) {
        self.undo_refused = refusal;
    }

    pub(super) fn dismiss_unread(&mut self) {
        self.undo_unread = false;
    }

    pub(super) fn clear_roll_results(&mut self) {
        self.state.roll_results.clear();
    }

    pub(super) fn forget_roll_results(&mut self, rows: impl IntoIterator<Item = usize>) {
        for row in rows {
            self.state.roll_results.remove(&row);
        }
    }

    /// A roll is no step. Every Undo snapshot keeps its lines and advances its dice.
    pub(super) fn record_roll(&mut self, random: Random, lines: Vec<String>) {
        for state in self
            .history
            .iter_mut()
            .map(|step| &mut step.before)
            .chain([&mut self.state])
        {
            state.log.extend(lines.iter().cloned());
            state.random = random.clone();
        }
        self.dm_steps += 1;
    }
}

pub(super) enum InspirationMove {
    Open(BTreeSet<String>),
    Spend(usize),
    Confirmed(usize),
}

impl Fight {
    pub(super) fn inspiration_step(&mut self, change: InspirationMove) -> bool {
        self.spent_inspiration.step(&self.state, change)
    }

    /// Send what the run spent to each synced sheet that can take it now. The run remembers
    /// a spend, and saves it with the run, until D&D Beyond confirms that the sheet shows
    /// none: a value that waits to be sent, or cannot be sent, is not a confirmation.
    pub(super) fn settle_spent_inspiration(&mut self) -> bool {
        if self.spent_inspiration.keys().is_empty() {
            return false;
        }
        let mut changed = false;
        for (&row, sync) in &mut self.syncs {
            let Some(p) = self.state.participants.get(row) else {
                continue;
            };
            if !self.spent_inspiration.keys().contains(&p.key) {
                continue;
            }
            let has = |groups: &BTreeMap<String, serde_json::Value>| {
                groups
                    .get("inspiration")
                    .map(|group| group["inspiration"] == true)
            };
            // What waits to be sent first: a grant the DM made here and that D&D Beyond has
            // not confirmed is spent too, or it would be there to spend again.
            if sync.ready() && !sync.read_only() && has(sync.values()) == Some(true) {
                sync.set_group("inspiration", serde_json::json!({"inspiration": false}));
            }
            if sync.confirmed().and_then(has) == Some(false) && has(sync.values()) != Some(true) {
                changed |= self
                    .spent_inspiration
                    .step(&self.state, InspirationMove::Confirmed(row));
            }
        }
        changed
    }

    pub(super) fn apply_party_sync(&mut self, plan: PartySync, simulated: bool) {
        match plan {
            PartySync::Stop(indexes) => {
                for index in indexes {
                    self.syncs.entry(index).or_default().stop();
                }
            }
            PartySync::Start(indexes) => {
                for index in indexes {
                    let sync = self.syncs.entry(index).or_default();
                    sync.start();
                    if simulated {
                        sync.keep_without_connection();
                    }
                }
            }
        }
    }

    /// A linked player with no sync starts one, and one the lost connection stopped starts
    /// again. Each first read asks before it replaces a value the DM changed.
    pub(super) fn start_party_sync(&mut self, rows: Vec<usize>, linked: Option<&str>) {
        for index in rows {
            let in_campaign = remote_identity(&self.state.participants[index])
                .is_some_and(|(campaign, _)| linked == Some(campaign.as_str()));
            if in_campaign && self.syncs.get(&index).is_none_or(|s| s.session_lost()) {
                self.syncs.entry(index).or_default().start();
            }
        }
    }
}

mod inspiration {
    use super::*;
    #[derive(Default)]
    pub(super) struct Spent(BTreeSet<String>);
    impl Spent {
        pub(super) fn keys(&self) -> &BTreeSet<String> {
            &self.0
        }
        /// Borrow only the set and roster so a sync can confirm a spend during its pass.
        /// A sheet read and a sync reply clear the same key. Opening is not an edit.
        pub(super) fn step(&mut self, state: &State, change: InspirationMove) -> bool {
            match change {
                InspirationMove::Open(saved) => {
                    self.0 = saved;
                    false
                }
                InspirationMove::Spend(row) => self.0.insert(state.participants[row].key.clone()),
                InspirationMove::Confirmed(row) => self.0.remove(&state.participants[row].key),
            }
        }
    }
}

/// Page work for a step the fight has already taken back or put back.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Travelled {
    Undo {
        step: u64,
        unended: bool,
    },
    Redo {
        previous: u64,
        step: u64,
        follow_turn: bool,
    },
}
impl Fight {
    pub(super) fn live_steps(&self) -> BTreeSet<u64> {
        let mut live = BTreeSet::new();
        for step in &self.history {
            live.insert(step.id);
            if let Some(old) = &step.file.displaced {
                live.insert(old.step.id);
            }
        }
        if let Redo::Ready { steps, .. } = &self.redo {
            live.extend(steps.iter().map(|step| step.id));
        }
        live
    }
    /// Keep the state before the step, its name and whether a sheet made it.
    pub(super) fn keep_own_step(&mut self, before: State, named: Named, from_sheet: bool) {
        // A new step ends what Redo held: its steps came before this one.
        self.redo = Redo::None;
        self.push_step(before, named, from_sheet);
        self.dm_steps += 1;
    }
    pub(super) fn keep_plan_join(
        &mut self,
        name: String,
        path: Option<PathBuf>,
        saved: Option<FileBytes>,
    ) {
        let newest = self.history.last().map(|step| step.id);
        self.plan_steps.extend(newest);
        let (Some(step), Some(path)) = (newest, path) else {
            return;
        };
        self.plan_join = Some(PlanJoin {
            step,
            name,
            path,
            saved,
        });
    }
    pub(super) fn last_step(&self) -> Option<&str> {
        self.history.last().map(|step| step.label.as_str())
    }
    pub(super) fn redo_step(&self) -> Option<&Undone> {
        match &self.redo {
            Redo::Ready { steps, at } if *at == self.travel_mark() => steps.last(),
            _ => None,
        }
    }
    /// The run as a move leaves it: its step count and its Log's length (`Redo::Ready`).
    fn travel_mark(&self) -> (u64, usize) {
        (*self.revision, self.state.log.len())
    }
    /// The one move of the Undo steps and Redo together, once the run file holds it.
    pub(super) fn travelled(&mut self, to: Travel) -> Option<Travelled> {
        let mark = self.travel_mark();
        let mut steps = match std::mem::take(&mut self.redo) {
            Redo::Ready { steps, at } if at == mark => steps,
            _ => Vec::new(),
        };
        let effect = match to {
            Travel::Undo => {
                let newest = self.history.last()?;
                // An ending and a planned group's add also changed another file: no Redo, also
                // after a save ended the add's ticket.
                let other_file = newest.label == END_STEP || self.plan_steps.contains(&newest.id);
                let undone = Undone {
                    after: self.state.clone(),
                    label: newest.label.clone(),
                    target: newest.target.clone(),
                    from_sheet: newest.from_sheet,
                    id: newest.id,
                    // The baseline still names the file before the move. It holds the
                    // whole run while no change waits to be saved.
                    file: match self.storage.as_ref().and_then(Storage::baseline) {
                        Some(bytes) if !self.saving.pending() => Before::Exact(bytes.clone()),
                        _ => Before::Rebuilt(Rebuilt::NotOnDisk),
                    },
                };
                let (effect, _) = self.take_back()?;
                if other_file {
                    steps.clear();
                } else {
                    steps.push(undone);
                }
                effect
            }
            Travel::Redo => {
                let step = steps.pop()?;
                let before = self.state.clone();
                let after = self.with_confirmations(&step.after);
                let entering = before.phase != Phase::Running && after.phase == Phase::Running;
                self.state = after;
                let id = self.push_step(before, (step.label, step.target), step.from_sheet);
                self.dm_steps += 1;
                self.finish_travel();
                Travelled::Redo {
                    previous: step.id,
                    step: id,
                    follow_turn: entering || self.last_step() == Some(NEXT_STEP),
                }
            }
        };
        if !steps.is_empty() {
            self.redo = Redo::Ready {
                steps,
                at: self.travel_mark(),
            };
        }
        self.bound_files(UNDO_MEMORY_BYTES);
        Some(effect)
    }
    /// The newest step leaves the run in memory, with no look at the run file, and the step
    /// its push dropped at the limit comes back. Only the one Undo (`travelled`) and the merge
    /// of typed initiative digits into one step call it. It gives the step's bytes from
    /// before it, which a merged step keeps.
    fn take_back(&mut self) -> Option<(Travelled, Before)> {
        let state = self.with_confirmations(&self.history.last()?.before);
        let step = self.history.pop()?;

        self.count_step();
        self.saved_steps = self.saved_steps.min(self.history.len());
        self.dm_steps += 1;
        self.end_step_result(step.id);
        let unended =
            matches!(self.state.phase, Phase::Ended { .. }) && state.phase == Phase::Running;
        self.state = state;
        self.finish_travel();
        if let Some(displaced) = step.file.displaced {
            self.restore_displaced(*displaced);
        }
        Some((
            Travelled::Undo {
                step: step.id,
                unended,
            },
            step.file.before,
        ))
    }

    fn finish_travel(&mut self) {
        let count = self.rows().len();
        self.syncs.retain(|index, _| *index < count);
        self.sync_shadows.retain(|index, _| *index < count);
        self.save_step(SaveMove::Edit);
        self.last_initiative = None;
    }
    pub(super) fn open_history(&mut self, saved_undo: Option<Box<serde_json::value::RawValue>>) {
        match saved_undo.map(|saved| undo::read(&saved, &self.state, UNDO_MEMORY_BYTES)) {
            Some(Some(steps)) => {
                for step in steps {
                    let id = self.record_step();
                    self.history.push(UndoStep {
                        before: step.before,
                        label: step.label,
                        from_sheet: step.from_sheet,
                        target: step.target,
                        id,
                        file: StepFile {
                            before: Before::Rebuilt(Rebuilt::Reopened),
                            displaced: None,
                        },
                    });
                }
                self.saved_steps = self.history.len();
            }
            None => self.no_saved_undo = Some(UNDO_NOT_KEPT),
            // The run is whole without them. It says so, and the next save leaves them out.
            Some(None) => {
                self.no_saved_undo = Some(UNDO_UNREAD_REASON);
                self.undo_unread = true;
                self.state.log.push(UNDO_UNREAD.into());
                self.save_step(SaveMove::Edit);
            }
        }
    }
    pub(super) fn hold_file(&mut self, _: crate::encounters::InWindow) {
        if let Some(storage) = self.storage.as_mut()
            && storage.hold.is_none()
        {
            storage.hold = Some(splat_campaign::changes::Live::hold(
                storage.path.clone(),
                storage.baseline().map(|bytes| &**bytes),
            ));
        }
    }
    pub(super) fn guard_campaign(&mut self, root: &Path) {
        if let Some(storage) = &mut self.storage {
            storage.root = root.to_owned();
        }
    }
    pub(super) fn session_ended(&mut self) {
        self.syncs
            .values_mut()
            .for_each(crate::combat_sync::CombatSync::session_ended);
    }
    pub(super) fn keep_pending_syncs(&mut self) {
        self.syncs
            .retain(|_, sync| !sync.enabled || sync.pending_work() || sync.failed_action());
    }

    pub(super) fn set_sides(&mut self, sides: splat::content::sides::Sides) {
        self.state.sides = sides;
    }
    pub(super) fn note_carry(&mut self, line: String, last: String) {
        self.state.log.push(line);
        self.state.last_change = Some(last);
    }
    pub(super) fn set_initiative(&mut self, initiative: Initiative) {
        self.initiative = initiative;
    }
    pub(super) fn has_automatic_hp(&self) -> bool {
        !self.automatic_hp.is_empty()
    }
    pub(super) fn sync_editor(
        &mut self,
        index: usize,
    ) -> Option<&mut crate::combat_sync::CombatSync> {
        self.syncs.get_mut(&index)
    }
    pub(super) fn spent_inspiration(&self) -> &BTreeSet<String> {
        self.spent_inspiration.keys()
    }
    pub(super) fn initiative(&self) -> &Initiative {
        &self.initiative
    }
    pub(super) fn storage(&self) -> Option<&Storage> {
        self.storage.as_ref()
    }
    pub(super) fn saving(&self) -> &Saving {
        &self.saving
    }
    pub(super) fn state(&self) -> &State {
        &self.state
    }
    pub(super) fn history(&self) -> &[UndoStep] {
        &self.history
    }
    #[cfg(test)]
    pub(super) fn redo(&self) -> &Redo {
        &self.redo
    }
    pub(super) fn undo_refused(&self) -> Option<&crate::design::results::Refusal> {
        self.undo_refused.as_ref()
    }
    pub(super) fn step_results(&self) -> &crate::design::Results<StepOwner, StepResult> {
        &self.step_results
    }
    pub(super) fn results_scope(&self) -> Uuid {
        self.results_scope
    }
    pub(super) fn saved_steps(&self) -> usize {
        self.saved_steps
    }
    pub(super) fn dm_steps(&self) -> usize {
        self.dm_steps
    }
    pub(super) fn revision(&self) -> &crate::design::memo::Revised<u64> {
        &self.revision
    }
    pub(super) fn syncs(&self) -> &BTreeMap<usize, crate::combat_sync::CombatSync> {
        &self.syncs
    }
    pub(super) fn undo_stopped(&self) -> bool {
        self.undo_stopped
    }
    pub(super) fn undo_boundary(&self) -> Option<&str> {
        self.undo_boundary.as_deref()
    }
    pub(super) fn merge_initiative(&mut self, row: Option<usize>) -> Option<(Travelled, Before)> {
        if row.is_some() && row == self.last_initiative {
            self.take_back()
        } else {
            None
        }
    }
    pub(super) fn plan_join(&self) -> Option<&PlanJoin> {
        self.plan_join.as_ref()
    }
    pub(super) fn no_saved_undo(&self) -> Option<&'static str> {
        self.no_saved_undo
    }
    pub(super) fn undo_unread(&self) -> bool {
        self.undo_unread
    }
    pub(super) fn arrival_steps(&self) -> &BTreeMap<u64, Arrival> {
        &self.arrival_steps
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Fight {
    pub(super) fn fixture_state(&mut self) -> &mut State {
        &mut self.state
    }
    pub(super) fn fixture_syncs(&mut self) -> &mut BTreeMap<usize, crate::combat_sync::CombatSync> {
        &mut self.syncs
    }
    pub(super) fn simulate_no_steps(&mut self) {
        for step in std::mem::take(&mut self.history) {
            self.end_step_result(step.id);
        }
    }
    pub(super) fn simulate_fresh_history(&mut self) {
        self.no_saved_undo = None;
        self.undo_stopped = false;
    }
    pub(super) fn forget_initiative(&mut self) {
        self.last_initiative = None;
    }
}
#[cfg(test)]
impl Fight {
    pub(super) fn fixture_initiative(&mut self) -> &mut Initiative {
        &mut self.initiative
    }
    pub(super) fn fixture_writes(
        &mut self,
    ) -> &mut std::collections::VecDeque<Option<splat_campaign::file_batch::Written<()>>> {
        &mut self.writes
    }
    pub(super) fn fixture_states(&mut self) -> impl Iterator<Item = &mut State> {
        self.history
            .iter_mut()
            .map(|step| &mut step.before)
            .chain([&mut self.state])
    }
    pub(super) fn fixture_history(&mut self) -> &mut Vec<UndoStep> {
        &mut self.history
    }
    pub(super) fn fixture_undo_stopped(&mut self) -> &mut bool {
        &mut self.undo_stopped
    }
}
