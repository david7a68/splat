//! Commands, the steps they keep and the conditional run file write.
use super::*;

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
            initiative: Initiative::default(),
            storage: None,
            disk_conflict: false,
            dirty: true,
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
    /// The step joins the Undo steps (`keep_step`, and Redo's own put-back).
    pub(super) fn push_step(
        &mut self,
        before: State,
        (label, target): Named,
        from_sheet: bool,
    ) -> u64 {
        // The file holds the run from before the step only while no change waits to be saved.
        let file = match self.storage.as_ref().and_then(Storage::baseline) {
            Some(bytes) if !self.dirty => Before::Exact(bytes.clone()),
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
    pub(super) fn restore_displaced(&mut self, displaced: Displaced) {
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
    pub(super) fn record_step(&mut self) -> u64 {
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
    pub(super) fn end_step_result(&mut self, step: u64) {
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
                            .entry(Run::roll_key(p, Grouping::Identical))
                            .or_default()
                            .push(i);
                        continue;
                    }
                    let key = Run::roll_key(p, grouping);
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
                let before = Run::roll_block_first(&next, before);
                let target = Run::roll_block_name(&next, &next.participants[before]);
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
                    Run::arrival_name(&next, first, &target),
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
                    Run::join_group(&mut next, &group, total, &self.initiative)?;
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
                    Run::join_group(&mut next, &group, total, &self.initiative)?;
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
                let (added, initiative) = Run::join_group(&mut next, &group, total, &own)?;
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
                    .map(|command| Run::participant_command(&mut next, command, roster_ties))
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
            other => Run::participant_command(&mut next, other, roster_ties)?,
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
        next.last_change = Some(Run::change_with_result(
            &next,
            &undo_label,
            target.as_deref(),
        ));
        Ok(Staged {
            next,
            named: (undo_label, target),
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
        self.dirty = true;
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
                let target = Run::roll_block_name(&self.state, &self.state.participants[*before]);
                format!(
                    "move {} before {target}",
                    Run::arrival_name(&self.state, *first, &target)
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
                let half = halves.iter().filter(|amount| **amount < most).count();
                let saved = if half > 0 {
                    format!("{HALF_FOR}{half}")
                } else {
                    String::new()
                };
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
    /// The one write of the run file, whole, through the one conditional write
    /// (`file_batch::write`): only while the file holds the bytes the run last wrote or read (its
    /// baseline; no file while it has none). `Ok(Some(words))`: on disk, but the system did not
    /// confirm the folder. A changed file, or one that could not go back, marks the conflict.
    /// The caller moves the baseline.
    pub(super) fn write_run_file(&mut self, bytes: &[u8]) -> Result<Option<String>, WriteFault> {
        // The one conditional write: it checks the very file it replaces (`file_batch`).
        use splat_campaign::file_batch::{Refusal, Written, write};
        let storage = self
            .storage
            .as_ref()
            .ok_or_else(|| WriteFault::Failed("This run has no save location.".into()))?;
        let parent = storage
            .path
            .parent()
            .ok_or_else(|| WriteFault::Failed("Invalid run location".into()))?;
        if !storage.root.is_dir() {
            return Err(WriteFault::FolderGone);
        }
        fs::create_dir_all(parent).map_err(|e| {
            WriteFault::Failed(splat_content::file_fault::on_make_folder(parent)(e))
        })?;
        let path = &storage.path;
        let written = match write(path, storage.baseline().map(|bytes| &**bytes), bytes) {
            Written::Done(()) => Ok(None),
            // On disk: the caller moves the baseline, then shows the folder's fault.
            outcome @ Written::Unsynced(..) => Ok(outcome.words(path)),
            Written::Refused(Refusal::Changed | Refusal::Exists) => Err(WriteFault::Changed),
            Written::Refused(refusal @ (Refusal::Unreadable(_) | Refusal::Io(_))) => {
                Err(WriteFault::Failed(refusal.words(path)))
            }
            // Another file is kept beside; the run meets the file as it is now.
            outcome @ Written::NotRestored { .. } => Err(WriteFault::NotRestored(
                outcome.words(path).unwrap_or_default(),
            )),
        };
        if matches!(
            written,
            Err(WriteFault::Changed | WriteFault::NotRestored(_))
        ) {
            self.disk_conflict = true;
        }
        written
    }
}
