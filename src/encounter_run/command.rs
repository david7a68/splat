//! What the DM and Splat do in a fight. Each command makes a new state, its Undo label and its
//! Log line.
use super::*;
use splat_campaign::encounter_run::{ConcMove, roll_initiative};
use std::collections::HashSet;

#[derive(Clone)]
pub enum Command {
    RollNpcs(Grouping),
    Npc(usize, bool),
    RollMode(usize, i8),
    InitiativeBy(usize, start::InitiativeBy),
    HpBy(usize, start::HpBy),
    Tag(usize, String),
    Begin,
    Next,
    Move(usize, usize),
    MoveArrivalBefore(usize, usize),
    End(String),
    Continue,
    Health(usize, Option<i64>, Option<i64>),
    TempHp(usize, i64),
    Damage(usize, i64),
    Heal(usize, i64),
    Initiative(usize, Option<i64>),
    RollInitiative(usize),
    Bonus(usize, Option<i64>),
    Presence(usize, bool),
    Condition(usize, String),
    RemoveCondition(usize, usize),
    Spend(usize, usize),
    Recharge(usize, usize),
    Refill(usize, usize),
    Concentration(usize, bool),
    Concentrate(usize, String),
    DeathSaves(usize, u8, u8),
    Note(usize, String),
    Join(Arc<RunGroup>, Option<i64>, Joins),
    Several(Vec<Command>),
    PartyHp(&'static str, &'static str, Vec<Command>),
    ConcSave(usize, bool),
    TableRoll(TableStep),
    Loot(Vec<loot::LootRoll>),
}

#[derive(Clone)]
pub struct TableStep {
    pub dice: String,
    pub random: Random,
    pub line: String,
}

#[derive(Clone)]
pub enum Joins {
    Group,
    Creature,
    Member(Option<Carry>),
}

type Did = (String, String);

fn said(label: String, detail: &str) -> Did {
    let mut letters = label.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    let mut line = format!("{}{}{detail}", first.unwrap_or_default(), letters.as_str());
    if !line.ends_with(['.', '!', '?']) {
        line.push('.');
    }
    (label, line)
}

impl Run {
    pub fn apply(&mut self, command: Command) -> Result<(), String> {
        use Command as C;
        let setup = self.state.phase == Phase::Setup;
        let began = matches!(command, C::Begin);
        let turn = began || matches!(command, C::Next | C::Continue);
        if began {
            self.roster_stamp = None;
            self.refresh_roster_faults();
            if let Some(reason) = self.setup_blocked() {
                return Err(reason);
            }
        }
        if self.ended() && !matches!(command, C::Loot(_) | C::Continue) {
            return Err("This encounter has ended. Continue the fight to change it.".into());
        }
        let edit = match &command {
            C::Initiative(index, _) if setup => Some(*index),
            _ => None,
        };
        let live = match &command {
            C::Initiative(index, Some(total)) if !setup => Some((*index, *total)),
            _ => None,
        };
        let (arrival, joins) = match &command {
            C::Join(group, _, Joins::Creature) => (Some(Arrival::Creature), Some(&group.name)),
            C::Join(group, ..) => (Some(Arrival::Joined), Some(&group.name)),
            C::MoveArrivalBefore(..) => (Some(Arrival::Moved), None),
            _ => (None, None),
        };
        let joins = joins.cloned();
        let edited = edit.filter(|_| edit == self.last_initiative);
        let edited = edited.and_then(|_| self.steps.last().cloned());
        let before = match &edited {
            Some(step) => self.with_confirmations(&step.state),
            None => self.state.clone(),
        };
        let results = self.save_results(&command);
        let cast = self.cast_for_step(&command, &results);
        let damage: BTreeMap<_, _> = rolling::damage_shares(&command).into_iter().collect();
        let mut recharged = None;
        let mut next = before.clone();
        let (label, line) = self.stage(&mut next, command, &mut recharged)?;
        next.last_change = Some(line.clone());
        let max = |rows: &[Participant], at: usize| rows.get(at).and_then(|p| p.max_hp);
        for (&at, sync) in self.syncs.iter().filter(|(_, sync)| sync.ready()) {
            let max = (max(self.rows(), at), max(&next.participants, at));
            if max.0 != max.1 && max.1 != sync.max_hp() {
                return Err(MAX_FROM_SHEET.into());
            }
        }
        if next.phase != Phase::Setup
            && let Some(reason) = next.unfit_for_combat()
        {
            return Err(format!("{reason} {SET_HP_FIRST}"));
        }
        next.log.push(line);
        if turn {
            next.roll_results.clear();
        }
        next.roll_results.extend(results);
        next.take_damage(damage);

        let mut step = Step::new(before, label);
        step.file = edited
            .as_ref()
            .map_or_else(|| self.file_now(), |step| step.file.clone());
        step.arrival = arrival;
        if let Some(what) = &joins {
            let name = self.name.clone();
            self.write_state(&next, None)
                .map_err(|why| format!("{what} was not added to {name}. {why}"))?;
        }
        self.unsaved = joins.is_none() || self.storage.is_none();
        if edited.is_some() {
            self.steps.pop();
        }
        self.state = next;
        self.undone.clear();
        let ended = step.state.phase == Phase::Running && self.ended();
        let placed = live.map(|(index, total)| placed(&step.state, &self.state, index, total));
        let cast_done = cast.is_some();
        step.cast = cast;
        self.push_step(step);
        self.last_initiative = edit;
        (self.dock.reroll, self.dock.offer) = (None, None);
        (self.notice, self.notice_summary, self.error) = (placed, None, None);
        if let Some(roll) = recharged {
            self.standalone = None;
            self.recharged = Some(Recharged {
                die: i64::from(roll.die),
                name: roll.name,
                words: roll.words,
                step: self.dm_steps,
            });
        }
        if cast_done {
            self.end_cast();
        }
        if ended {
            self.page.show(Panel::Log);
        }
        if began {
            self.page.show(Panel::Reference);
        }
        if turn {
            self.follow_turn();
        }
        Ok(())
    }

    fn stage(
        &self,
        next: &mut State,
        command: Command,
        recharged: &mut Option<effect::RechargeRoll>,
    ) -> Result<Did, String> {
        use Command as C;
        let ties = self.initiative.roster_ties;
        let name = |index: usize| {
            let row = self.rows().get(index);
            row.map_or_else(|| "a participant".to_owned(), Participant::shown_name)
        };
        let effect = |index: usize, at: usize| {
            let conditions = &self.rows().get(index)?.conditions;
            conditions.get(at).map(Condition::name)
        };
        Ok(match command {
            C::RollNpcs(grouping) => {
                let line = roll_npcs(next, grouping)?;
                State::sort_initiative(next, ties);
                ("NPC initiative roll".into(), line)
            }
            C::InitiativeBy(index, by) => {
                let line = start::initiative_by(next, index, by)?;
                State::sort_initiative(next, ties);
                let by = start::initiative_word(by);
                said(
                    format!("initiative by {by} for {}", name(index)),
                    &format!(". {line}"),
                )
            }
            C::HpBy(index, by) => {
                if let Some(reason) = self.hp_choice_refusal(index, by) {
                    return Err(reason);
                }
                let line = start::hp_by(next, index, by)?;
                let word = start::hp_word(by);
                said(
                    format!("{word} HP for {}", name(index)),
                    &format!(": {line}"),
                )
            }
            C::Begin => ("start round 1".into(), next.begin(ties)?),
            C::Next => (NEXT_STEP.into(), next.next_turn(ties)?),
            C::End(outcome) => (END_STEP.into(), next.end(outcome)?),
            C::Continue => (CONTINUE_STEP.into(), next.continue_fight()?),
            C::MoveArrivalBefore(first, before) => move_arrival(next, first, before)?,
            C::Move(from, to) => {
                let rows = (next.order.get(from).copied(), next.order.get(to).copied());
                let (Some(a), Some(b), Phase::Setup, false) = (rows.0, rows.1, &next.phase, ties)
                else {
                    return Err("The turn order cannot change here.".into());
                };
                if next.participants[a].initiative != next.participants[b].initiative {
                    return Err("Only rows with the same initiative can change places.".into());
                }
                next.order.swap(from, to);
                let way = if to < from { "up" } else { "down" };
                said(format!("move {} {way}", name(a)), "")
            }
            C::Join(group, total, how) => {
                let first = next.participants.len();
                let by_hand = !matches!(how, Joins::Group);
                let mut rule = self.initiative.clone();
                if matches!(how, Joins::Member(_)) {
                    rule.grouping = Grouping::Individual;
                }
                let (added, initiative) = join_group(next, &group, total, &rule, by_hand)?;
                if let Joins::Member(Some(carry)) = &how {
                    for p in &mut next.participants[first..] {
                        p.carry_over(carry);
                    }
                }
                let count = next.participants.len() - first;
                let times = if by_hand && count > 1 {
                    format!("{count} × ")
                } else {
                    String::new()
                };
                let label = format!("add {times}{}", group.name);
                let who = if by_hand { "" } else { "Encounter group " };
                let line = format!("{who}{} joined: {added}. {initiative}.", group.name);
                (label, line)
            }
            C::PartyHp(label, line, commands) => {
                several(next, commands, ties)?;
                (label.into(), line.into())
            }
            C::Several(commands) => several(next, commands, ties)?,
            C::TableRoll(roll) => {
                next.random = roll.random;
                (format!("roll {}", roll.dice), roll.line)
            }
            C::ConcSave(index, made) => {
                let word = if made { "made" } else { "failed" };
                let label = format!("concentration save {word} for {}", name(index));
                (label, next.record_conc_save(index, made)?)
            }
            C::Recharge(index, at) => {
                let done = effect::press(next, index, at, effect::Move::Recharge)?;
                let label = match (&done.roll, effect(index, at)) {
                    (None, Some(effect)) => format!("{effect} spent"),
                    _ => format!("recharge roll for {}", name(index)),
                };
                *recharged = done.roll;
                (label, done.line)
            }
            C::Refill(index, at) => {
                let what = effect(index, at).unwrap_or("an effect");
                let label = format!("refill {what} on {}", name(index));
                (
                    label,
                    effect::press(next, index, at, effect::Move::Refill)?.line,
                )
            }
            C::Spend(index, at) => {
                let what = effect(index, at).unwrap_or("a use");
                let label = format!("spend {what} on {}", name(index));
                let line = effect::press(next, index, at, effect::Move::Spend)?.line;
                (label, format!("{}: {line}", name(index)))
            }
            C::Loot(rolls) => {
                let label = loot::describe(&rolls);
                let mut lines = loot::roll(next, rolls)?;
                let last = lines.pop().ok_or("Choose a loot roll first.")?;
                next.log.append(&mut lines);
                (label, last)
            }
            other => participant(next, other, ties)?,
        })
    }

    pub fn hp_choice_refusal(&self, index: usize, by: start::HpBy) -> Option<String> {
        let from_sheet = |i: usize| {
            self.syncs.get(&i).is_some_and(|sync| {
                let average = start::average_hp(&self.rows()[i]);
                sync.ready() && (by == start::HpBy::Rolled || sync.max_hp() != average)
            })
        };
        start::creature_hp_refusal(&self.state, index, by).or_else(|| {
            let rows = start::creature_rows(&self.state, index);
            let locked = rows.into_iter().any(from_sheet);
            locked.then(|| MAX_FROM_SHEET.to_owned())
        })
    }
}

fn placed(before: &State, state: &State, index: usize, total: i64) -> String {
    let p = &state.participants[index];
    let place = |state: &State| state.order.iter().position(|i| *i == index);
    let at = place(state).unwrap_or_default();
    let acted = place(before).is_some_and(|at| at < before.cursor);
    let when = if at == state.cursor && State::moves_after_turn(state).is_some() {
        " It moves when this turn ends."
    } else if at == state.cursor {
        " The turn stays."
    } else if !p.present {
        ""
    } else if at < state.cursor {
        " It acts next round."
    } else if acted {
        " It acts again this round."
    } else {
        ""
    };
    format!("{} is at\u{a0}{total}.{when}", p.shown_name())
}

pub(super) fn several(next: &mut State, commands: Vec<Command>, ties: bool) -> Result<Did, String> {
    let same = |two: &[Command]| std::mem::discriminant(&two[0]) == std::mem::discriminant(&two[1]);
    let alike = commands.len() > 1 && commands.windows(2).all(same);
    let mut labels: Vec<String> = Vec::new();
    let mut most = (0, 0);
    for (at, command) in commands.into_iter().enumerate() {
        if let Command::Damage(_, amount) = command {
            most = most.max((amount, at));
        }
        let (label, line) = participant(next, command, ties)?;
        labels.push(label);
        next.log.push(line);
    }
    let last = next.log.pop().filter(|_| !labels.is_empty());
    let last = last.ok_or("Choose a target first.")?;
    let label = if alike {
        let one = &labels[most.1];
        let what = one.split_once(" to ").or_else(|| one.split_once(" on "));
        let what = what.map_or(one.as_str(), |(what, _)| what);
        format!("{what} for {} participants", labels.len())
    } else {
        labels.join(" and ")
    };
    Ok((label, last))
}

fn participant(state: &mut State, command: Command, ties: bool) -> Result<Did, String> {
    use Command as C;
    let setup = state.phase == Phase::Setup;
    let waiting = State::moves_after_turn(state);
    let (C::Npc(index, ..)
    | C::RollMode(index, ..)
    | C::Health(index, ..)
    | C::TempHp(index, ..)
    | C::Damage(index, ..)
    | C::Heal(index, ..)
    | C::Initiative(index, ..)
    | C::RollInitiative(index)
    | C::Bonus(index, ..)
    | C::Presence(index, ..)
    | C::Condition(index, ..)
    | C::RemoveCondition(index, ..)
    | C::Concentration(index, ..)
    | C::Concentrate(index, ..)
    | C::DeathSaves(index, ..)
    | C::Note(index, ..)
    | C::Tag(index, ..)) = command
    else {
        return Err("Invalid participant command.".into());
    };
    let find = |name: &str| {
        let mut rows = state.participants.iter();
        let row = rows.find(|p| p.name.eq_ignore_ascii_case(name))?;
        Some(row.key.clone())
    };
    let typed = match &command {
        C::Condition(_, typed) => Some(Condition::read_for(typed, find)?),
        _ => None,
    };
    if !setup
        && matches!(
            command,
            C::Npc(..) | C::RollMode(..) | C::Bonus(..) | C::RollInitiative(_)
        )
    {
        return Err("Initiative is fixed during combat.".into());
    }
    let p = state.participants.get_mut(index);
    let p = p.ok_or("Participant is missing.")?;
    let name = p.shown_name();
    let (label, detail) = match command {
        C::Npc(_, value) => {
            p.npc = value;
            (format!("NPC control on {name}"), format!(": {value}"))
        }
        C::RollMode(_, value) => {
            p.initiative_mode = value;
            let mode = mode_label(value);
            (format!("roll mode on {name}"), format!(": {mode}"))
        }
        C::Tag(_, typed) => {
            let tag = start::tag_words(&typed)?;
            if tag == p.tag {
                return Err("The row already has this tag.".into());
            }
            p.tag = tag;
            let tag = match p.tag.as_str() {
                "" => " removed".into(),
                tag => format!(": “{tag}”"),
            };
            (format!("tag on {}", p.name), tag)
        }
        C::Health(_, hp, max) => {
            p.set_health(hp, max).map_err(|reason| match max {
                Some(limit) if limit > 0 => format!("{name} needs 0 to {limit} HP."),
                _ => format!("{name} · {reason}"),
            })?;
            let hp = crate::design::fraction(display(hp), display(max));
            (format!("HP set to {hp} on {name}"), String::new())
        }
        C::TempHp(_, amount) => {
            p.set_temporary_hp(amount)?;
            (format!("{amount} temporary HP on {name}"), String::new())
        }
        C::Damage(_, amount) => {
            let (absorbed, left) = p.damage(amount).map_err(|why| format!("{name} · {why}"))?;
            let absorbed = match absorbed {
                0 => String::new(),
                absorbed => format!(", {absorbed} from temporary HP"),
            };
            let detail = format!("{absorbed}; {left} HP left");
            (format!("{amount} damage to {name}"), detail)
        }
        C::Heal(_, amount) => {
            let left = p.heal(amount)?;
            (
                format!("{amount} healing to {name}"),
                format!("; {left} HP now"),
            )
        }
        C::Initiative(_, total) => {
            if !setup && total.is_none() {
                return Err("Enter an initiative total.".into());
            }
            p.initiative = total;
            p.shared_roll = None;
            let at = state.order.iter().position(|i| *i == index);
            let elsewhere = at.filter(|at| !setup && *at != state.cursor);
            if elsewhere.is_some_and(|at| !State::in_place(state, at, ties, waiting)) {
                State::take_place_in_order(state, index, ties, waiting);
            }
            (
                format!("initiative for {name}"),
                format!(": {}", display(total)),
            )
        }
        C::Bonus(_, bonus) => {
            p.initiative_bonus = bonus;
            let label = format!("initiative bonus on {name}");
            (label, format!(": {}", display(bonus)))
        }
        C::RollInitiative(_) => {
            let bonus = p.initiative_bonus;
            let bonus = bonus.ok_or("Set an initiative bonus or enter a total.")?;
            let (die, total) = roll_initiative(&mut state.random, bonus, p.initiative_mode)?;
            p.initiative = Some(total);
            p.shared_roll = None;
            let label = format!("initiative for {name}");
            (label, format!(": {die} + {bonus} = {total}"))
        }
        C::Presence(_, present) => {
            p.present = present;
            let word = if present { "present" } else { "absent" };
            let last = present && !setup && p.initiative.is_none();
            let last = last.then_some(" with no initiative: last in the order until you set it");
            (
                format!("mark {name} {word}"),
                last.unwrap_or_default().into(),
            )
        }
        C::Condition(..) => {
            let condition = typed.filter(|condition| !condition.name().is_empty());
            let condition = condition.ok_or("Enter a condition name.")?;
            let new = condition.name().to_owned();
            let own = condition.is_effect()
                || (recognized_condition(&new).is_none() && !new.starts_with("Exhaustion"));
            let words = format!(": {}", condition.words());
            let Some(at) = p.conditions.iter().position(|c| c.named(&new)) else {
                p.conditions.push(condition);
                let kind = if own { "effect " } else { "" };
                return Ok(said(format!("add {kind}{new} on {name}"), &words));
            };
            let old = p.conditions[at].clone();
            let level = old.name() != new && old.name().to_lowercase().starts_with("exhaustion");
            if condition.is_effect() {
                let kept = if level { &new } else { old.name() };
                p.conditions[at] = condition.renamed(kept.to_owned());
                (format!("change {kept} on {name}"), words)
            } else if level {
                let level = view::exhaustion_level;
                let (from, to) = (level(old.name()), level(&new));
                p.conditions[at] = old.renamed(new);
                (format!("exhaustion {from} → {to} on {name}"), String::new())
            } else {
                return Err("That condition is already recorded.".into());
            }
        }
        C::RemoveCondition(_, at) => {
            if at >= p.conditions.len() {
                return Err("Condition is missing.".into());
            }
            let old = p.conditions.remove(at);
            let label = if old.name().starts_with("Exhaustion") {
                let level = view::exhaustion_level(old.name());
                format!("exhaustion {level} → 0 on {name}")
            } else {
                format!("remove {} from {name}", old.name())
            };
            (label, String::new())
        }
        C::Concentration(_, on) => {
            p.concentrate(if on { ConcMove::Mark } else { ConcMove::End });
            let act = if on { "start" } else { "stop" };
            (format!("{act} concentration for {name}"), String::new())
        }
        C::Concentrate(_, spell) => {
            let old = p.concentrate(ConcMove::Cast(&spell));
            let ends = old.map(|old| format!("; concentration on {old} ends"));
            let label = format!("concentration on {spell} for {name}");
            (label, ends.unwrap_or_default())
        }
        C::DeathSaves(_, successes, failures) => {
            if successes > 3 || failures > 3 {
                return Err("Death save counts must be from zero to three.".into());
            }
            (p.successes, p.failures) = (successes, failures);
            let words = view::death_save_words(successes, failures);
            (format!("death saves of {name}"), format!(": {words}"))
        }
        C::Note(_, note) => {
            if note.trim().is_empty() {
                return Err("Enter a note.".into());
            }
            append_note(&mut p.notes, &note);
            (format!("note on {name}"), format!(": {}", note.trim()))
        }
        _ => return Err("Invalid participant command.".into()),
    };
    if setup {
        State::sort_initiative(state, ties);
    }
    Ok(said(label, &detail))
}

pub(super) fn append_note(notes: &mut String, words: &str) {
    if !notes.is_empty() {
        notes.push('\n');
    }
    notes.push_str(words.trim());
}

fn roll_npcs(next: &mut State, grouping: Grouping) -> Result<String, String> {
    if next.phase != Phase::Setup {
        return Err("Initiative is fixed during combat.".into());
    }
    let mut rolled: Vec<(String, Vec<usize>)> = Vec::new();
    let mut scored: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, p) in next.participants.iter().enumerate().filter(|(_, p)| p.npc) {
        if p.initiative_by == start::InitiativeBy::Score {
            let key = roll_key(p, Grouping::Identical);
            scored.entry(key).or_default().push(i);
            continue;
        }
        let key = roll_key(p, grouping);
        match rolled.iter_mut().find(|(other, _)| *other == key) {
            Some((_, rows)) => rows.push(i),
            None => rolled.push((key, vec![i])),
        }
    }
    if rolled.is_empty() && scored.is_empty() {
        return Err("No NPCs are marked for initiative.".into());
    }
    let mut results = Vec::new();
    for rows in scored.values() {
        results.push(start::take_scores(next, rows)?);
    }
    for (_, rows) in rolled {
        results.push(roll_block(next, &rows, |p| p.shown_name())?);
    }
    Ok(format!(
        "NPC initiative — {}. {}",
        grouping.label(),
        results.join("; ")
    ))
}

pub(super) fn roll_block(
    state: &mut State,
    rows: &[usize],
    name: impl Fn(&Participant) -> String,
) -> Result<String, String> {
    let leader = &state.participants[rows[0]];
    let bonus = leader.initiative_bonus;
    let bonus = bonus.ok_or_else(|| format!("Set an initiative bonus for {}.", leader.name))?;
    let (mode, key) = (leader.initiative_mode, leader.key.clone());
    let (die, total) = roll_initiative(&mut state.random, bonus, mode)?;
    let mut names = Vec::new();
    for &row in rows {
        let p = &mut state.participants[row];
        p.initiative = Some(total);
        p.shared_roll = Some(key.clone());
        names.push(name(p));
    }
    let bonus = crate::design::signed(bonus);
    Ok(format!("{}: {die} {bonus} = {total}", names.join(", ")))
}

pub(super) fn roll_key(p: &Participant, grouping: Grouping) -> String {
    match (grouping, &p.added_from) {
        (Grouping::Identical, Some(added)) => added.instance.clone(),
        (Grouping::Identical, None) => format!(
            "{}:{}:{}:{}",
            p.definition.id,
            p.initiative_bonus.map_or(String::new(), |v| v.to_string()),
            p.initiative_mode,
            p.changes
                .as_ref()
                .map_or_else(String::new, |c| c.overrides.mechanics())
        ),
        (Grouping::Individual, _) => p.key.clone(),
        (Grouping::BySide, _) => p.side.clone(),
        (Grouping::Explicit, _) => p.initiative_group.clone().unwrap_or_else(|| p.key.clone()),
    }
}

fn same_roll(a: &Participant, b: &Participant) -> bool {
    a.shared_roll.is_some() && a.shared_roll == b.shared_roll && a.initiative == b.initiative
}

pub(super) fn roll_block_first(state: &State, index: usize) -> usize {
    let p = &state.participants[index];
    let mut order = state.order.iter().copied();
    order
        .find(|i| *i == index || same_roll(p, &state.participants[*i]))
        .unwrap_or(index)
}

pub(super) fn arrival_name(p: &Participant) -> String {
    match &p.added_from {
        Some(from) if !from.group.is_empty() => format!("{} ({})", from.group, p.name),
        _ => p.name.clone(),
    }
}

fn move_arrival(next: &mut State, first: usize, before: usize) -> Result<Did, String> {
    let rows = &next.participants;
    let total = rows.get(first).map(|p| p.initiative);
    if before >= first || !rows[before].present || total != Some(rows[before].initiative) {
        return Err("Choose a present participant with the same initiative.".into());
    }
    let instance = rows[first].added_from.clone().map(|from| from.instance);
    let instance = instance.ok_or("This arrival is no longer here.")?;
    let before = roll_block_first(next, before);
    let current = (next.phase == Phase::Running).then(|| next.order[next.cursor]);
    let place = |next: &State, row| next.order.iter().position(|i| *i == row);
    let waits = current.is_some() && place(next, before).is_some_and(|at| at <= next.cursor);
    let moves = |i: &usize| {
        let p = &next.participants[*i];
        let from = p.added_from.as_ref();
        Some(p.initiative) == total && from.is_some_and(|from| from.instance == instance)
    };
    let (members, mut order): (Vec<_>, Vec<_>) = next.order.iter().partition(|i| moves(i));
    let at = order.iter().position(|i| *i == before);
    let at = at.ok_or("This participant is no longer here.")?;
    order.splice(at..at, members);
    next.order = order;
    if let Some(at) = current.and_then(|current| place(next, current)) {
        next.cursor = at;
    }
    let rows = &next.participants;
    let label = format!(
        "move {} before {}",
        arrival_name(&rows[first]),
        rows[before].shown_name()
    );
    Ok(said(label, if waits { ". It acts next round" } else { "" }))
}

fn group_member(
    key: String,
    group: &RunGroup,
    member: &GroupMember,
    instance: &str,
) -> Result<Participant, String> {
    let (entry, changes) = (&member.entry, &member.overrides);
    let resolved = changes.resolve_for(entry, &group.side);
    resolved.map_err(|error| format!("{} ({}): {error}", group.name, entry.name))?;
    let side = group.side.clone();
    let mut p =
        Participant::with_overrides(key, side, (**entry).clone(), &Mapping::new(), changes, true)?;
    let max = p.max_hp.ok_or_else(|| {
        let name = changes.name.as_deref().unwrap_or(&entry.name);
        let cause = crate::encounters::NO_MAX_HP_CAUSE;
        crate::encounters::member_fault(name, Some(&entry.name), None, cause)
    })?;
    if !is_player(&p) || p.hp().is_none() {
        p.set_hp(Some(max));
        p.started.hp = Some(max);
    }
    p.initiative_group = Some(instance.to_owned());
    p.added_from = Some(AddedFrom {
        group: group.name.clone(),
        instance: instance.to_owned(),
        round: 0,
        group_id: group.id,
    });
    Ok(p)
}

fn group_initiative(
    state: &mut State,
    added: &mut [Participant],
    total: Option<i64>,
    grouping: Grouping,
) -> Result<String, String> {
    let shared = added[0].key.clone();
    let share = |added: &mut [Participant], total| {
        for p in added {
            p.initiative = Some(total);
            p.shared_roll = Some(shared.clone());
        }
    };
    if let Some(total) = total {
        share(added, total);
        return Ok(format!("Initiative {total}, entered by the DM"));
    }
    let roll = |random: &mut Random, p: &Participant| -> Result<(String, i64), String> {
        let bonus = p
            .initiative_bonus
            .ok_or_else(|| format!("{} has no initiative bonus. Type a total instead.", p.name))?;
        let (die, total) = roll_initiative(random, bonus, p.initiative_mode)?;
        Ok((
            format!("{die} {} = {total}", crate::design::signed(bonus)),
            total,
        ))
    };
    let mut words = Vec::new();
    match grouping {
        Grouping::Identical | Grouping::Explicit => {
            let (rolled, total) = roll(&mut state.random, &added[0])?;
            share(added, total);
            words.push(format!("Shared roll {rolled}"));
        }
        Grouping::Individual => {
            for p in added {
                let (rolled, total) = roll(&mut state.random, p)?;
                p.initiative = Some(total);
                p.shared_roll = None;
                words.push(format!("{}: {rolled}", p.name));
            }
        }
        Grouping::BySide => {
            let mut sides: BTreeMap<String, i64> = BTreeMap::new();
            for p in added {
                if !sides.contains_key(&p.side) {
                    let same = |other: &&Participant| other.npc && other.side == p.side;
                    let mut held = state.participants.iter().filter(same);
                    let total = if let Some(total) = held.find_map(|other| other.initiative) {
                        words.push(format!("Joins {} at\u{a0}{total}", p.side));
                        total
                    } else {
                        let (rolled, total) = roll(&mut state.random, p)?;
                        words.push(format!("{} rolled {rolled}", p.side));
                        total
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
    by_hand: bool,
) -> Result<(String, String), String> {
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
    let first = state.participants.len();
    if first + added.len() > MAX_PARTICIPANTS {
        return Err(format!(
            "A run can hold {MAX_PARTICIPANTS} participants, and {} would pass that.",
            group.name
        ));
    }
    number_added(&state.participants, &mut added);
    let mut initiative = group_initiative(state, &mut added, total, rule.grouping)?;
    let tied = added.iter().find_map(|new| {
        let total = new.initiative?;
        let mut rows = state.order.iter().rev().map(|i| &state.participants[*i]);
        let row = rows.find(|p| p.present && p.initiative == Some(total))?;
        let first = roll_block_first(
            state,
            state.participants.iter().position(|p| p.key == row.key)?,
        );
        Some((state.participants[first].shown_name(), total))
    });
    if let Some((name, total)) = tied {
        initiative.push_str(&format!(". Tied with {name} at\u{a0}{total}, placed after"));
    }
    let names: Vec<_> = added.iter().map(|p| p.name.clone()).collect();
    for p in &mut added {
        state.sides.admit(&p.side, &group.sides);
        if let Some(from) = &mut p.added_from {
            from.round = state.round;
            if by_hand {
                from.group.clear();
            }
        }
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

pub(crate) fn keyed(existing: &[Participant], rows: Vec<(Participant, u64)>) -> Vec<Participant> {
    let given = rows.iter().map(|(one, _)| one.key.clone());
    let mut taken: HashSet<String> = existing
        .iter()
        .map(|p| p.key.clone())
        .chain(given)
        .collect();
    let mut made = Vec::new();
    for (one, count) in rows {
        if count <= 1 {
            made.push(one);
            continue;
        }
        for n in 1..=count {
            let first = format!("{}_{n}", one.key);
            let mut keys = std::iter::once(first.clone())
                .chain((2..).map(|again: u64| format!("{first}_{again}")));
            let key = keys.find(|key| taken.insert(key.clone()));
            let mut copy = one.clone();
            copy.slot = Some(one.key.clone());
            copy.key = key.unwrap_or(first);
            made.push(copy);
        }
    }
    made
}

pub(super) fn number_added(existing: &[Participant], added: &mut [Participant]) {
    let number = |name: &str, base: &str| -> Option<u64> {
        if name == base {
            return Some(1);
        }
        let number = name.strip_prefix(base)?.strip_prefix(' ')?;
        number.parse::<u32>().ok().map(u64::from)
    };
    let mut used: HashSet<String> = existing.iter().map(|p| p.name.clone()).collect();
    let bases: Vec<_> = added.iter().map(|p| p.name.clone()).collect();
    for (at, p) in added.iter_mut().enumerate() {
        let base = &bases[at];
        let taken = existing
            .iter()
            .filter_map(|other| number(&other.name, base))
            .max();
        let given = bases[..=at].iter().filter(|name| *name == base).count() as u64;
        let alone = taken.is_none() && bases.iter().filter(|name| *name == base).count() == 1;
        let mut names = alone
            .then(|| base.clone())
            .into_iter()
            .chain((taken.unwrap_or(0) + given..).map(|n| format!("{base} {n}")));
        if let Some(name) = names.find(|name| used.insert(name.clone())) {
            p.name = name;
        }
    }
}

pub fn mode_label(mode: i8) -> &'static str {
    match mode {
        -1 => "Disadvantage / surprised",
        1 => "Advantage",
        _ => "Normal roll",
    }
}
