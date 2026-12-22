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
    AddGroup(Arc<RunGroup>, Option<i64>),
    AddCreature(Arc<RunGroup>, Option<i64>),
    MemberJoins(Arc<RunGroup>, Option<i64>, Option<Carry>),
    Several(Vec<Command>),
    FromSheets(Vec<Command>),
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

/// The step's Undo label and its Log line.
type Did = (String, String);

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
            C::AddCreature(group, _) => (Some(Arrival::Creature), Some(("creature", group))),
            C::AddGroup(group, _) => (Some(Arrival::Joined), Some(("group", group))),
            C::MemberJoins(group, ..) => (Some(Arrival::Joined), Some(("character", group))),
            C::MoveArrivalBefore(..) => (Some(Arrival::Moved), None),
            _ => (None, None),
        };
        let joins = joins.map(|(what, group)| format!("{what} {}", group.name));
        // Two edits of one total before the fight are one step.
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
        next.last_change = Some(change_words(&next, &label));

        let mut step = Step::new(before, label);
        step.file = edited
            .as_ref()
            .map_or_else(|| self.file_now(), |step| step.file.clone());
        step.arrival = arrival;
        self.unsaved = true;
        if let Some(what) = &joins {
            // An add names other files, so the run file has it before the page shows it.
            let name = self.name.clone();
            self.write_state(&next, None)
                .map_err(|why| format!("The {what} was not added to {name}. {why}"))?;
            self.unsaved = self.storage.is_none();
        }
        if edited.is_some() {
            self.steps.pop();
        }
        self.state = next;
        self.undone.clear();
        let ended = step.state.phase == Phase::Running && self.ended();
        let placed = live.map(|(index, total)| {
            placed(
                &step.state,
                &self.state,
                index,
                total,
                self.initiative.roster_ties,
            )
        });
        let cast_done = cast.is_some();
        step.cast = cast;
        self.push_step(step);
        self.last_initiative = edit;
        (self.dock.reroll, self.dock.offer) = (None, None);
        (self.notice, self.notice_summary, self.error) = (placed, None, None);
        if let Some(roll) = recharged {
            self.forget_copy();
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
        let name = |index: usize| match self.rows().get(index) {
            Some(p) => p.name.clone(),
            None => "a participant".to_owned(),
        };
        let effect = |index: usize, at: usize| {
            let p = self.rows().get(index)?;
            p.conditions.get(at)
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
                (format!("initiative by {by} for {}", name(index)), line)
            }
            C::HpBy(index, by) => {
                if let Some(reason) = self.hp_choice_refusal(index, by) {
                    return Err(reason);
                }
                let line = start::hp_by(next, index, by)?;
                (
                    format!("{} HP for {}", start::hp_word(by), name(index)),
                    line,
                )
            }
            C::Begin => ("start round 1".into(), next.begin(ties)?),
            C::Next => (NEXT_STEP.into(), next.next_turn(ties)?),
            C::End(outcome) => (END_STEP.into(), next.end(outcome)?),
            C::Continue => (CONTINUE_STEP.into(), next.continue_fight()?),
            C::MoveArrivalBefore(first, before) => move_arrival(next, first, before)?,
            C::Move(from, to) => {
                if ties {
                    return Err("This campaign resolves initiative ties in roster order.".into());
                }
                let (Some(&a), Some(&b), Phase::Setup) =
                    (next.order.get(from), next.order.get(to), &next.phase)
                else {
                    return Err("Set turn order before combat begins.".into());
                };
                if next.participants[a].initiative != next.participants[b].initiative {
                    return Err(
                        "Change initiative totals to move across different initiatives.".into(),
                    );
                }
                next.order.swap(from, to);
                let way = if to < from { "up" } else { "down" };
                (
                    format!("move {} {way}", name(a)),
                    "DM changed tied initiative order.".into(),
                )
            }
            C::AddGroup(group, total) => {
                let (added, initiative) =
                    join_group(next, &group, total, &self.initiative, |from, round| {
                        from.round = round;
                    })?;
                (
                    format!("add {}", group.name),
                    format!(
                        "Encounter group {} added: {added}. {initiative}.",
                        group.name
                    ),
                )
            }
            C::AddCreature(group, total) => {
                let (added, initiative) =
                    join_group(next, &group, total, &self.initiative, |from, _| {
                        from.group.clear();
                    })?;
                let count: u64 = group.members.iter().map(|member| member.count).sum();
                let count = if count > 1 {
                    format!("{count} × ")
                } else {
                    String::new()
                };
                (
                    format!("add {count}{}", group.name),
                    format!("Added by hand: {added}. {initiative}."),
                )
            }
            C::MemberJoins(group, total, carry) => {
                let first = next.participants.len();
                let rule = Initiative {
                    grouping: Grouping::Individual,
                    ..self.initiative.clone()
                };
                let (added, initiative) = join_group(next, &group, total, &rule, |from, round| {
                    from.group.clear();
                    from.round = round;
                })?;
                for (p, carry) in next.participants[first..]
                    .iter_mut()
                    .zip(carry.iter().cycle())
                {
                    p.carry_over(carry);
                }
                (
                    format!("add {}", group.name),
                    format!("Joins the fight: {added}. {initiative}."),
                )
            }
            C::FromSheets(commands) => {
                ("HP from the sheets".into(), several(next, commands, ties)?)
            }
            C::Several(commands) => {
                let label = several_words(&commands, name);
                (label, several(next, commands, ties)?)
            }
            C::TableRoll(roll) => {
                next.random = roll.random;
                (format!("roll {}", roll.dice), roll.line)
            }
            C::ConcSave(index, made) => {
                let word = if made { "made" } else { "failed" };
                (
                    format!("concentration save {word} for {}", name(index)),
                    next.record_conc_save(index, made)?,
                )
            }
            C::Recharge(index, at) => {
                let ready = effect(index, at).filter(|c| {
                    matches!(c.time(), Some(effect::Time::Recharge { spent: false, .. }))
                });
                let label = match ready {
                    Some(effect) => format!("{} spent", effect.name()),
                    None => format!("recharge roll for {}", name(index)),
                };
                let done = effect::press(next, index, at, effect::Move::Recharge)?;
                *recharged = done.roll;
                (label, done.line)
            }
            C::Refill(index, at) => {
                let what = effect(index, at).map_or("an effect", Condition::name);
                (
                    format!("refill {what} on {}", name(index)),
                    effect::press(next, index, at, effect::Move::Refill)?.line,
                )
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

/// The step's label, with the HP that its one target has left.
pub(super) fn change_words(state: &State, label: &str) -> String {
    let target = label.rsplit_once("damage to ").and_then(|(_, name)| {
        let mut rows = state.participants.iter();
        rows.find(|p| p.name == name)?.hp()
    });
    target.map_or_else(|| label.to_owned(), |hp| format!("{label} ({hp} HP left)"))
}

/// Where a new total in the fight puts a row, and when it acts.
fn placed(before: &State, state: &State, index: usize, total: i64, ties: bool) -> String {
    let p = &state.participants[index];
    let name = p.shown_name();
    let place = |state: &State| state.order.iter().position(|i| *i == index);
    let at = place(state);
    if at == Some(state.cursor) {
        if State::moves_after_turn(state).is_none() {
            return format!("{name} moved to\u{a0}{total}. The turn stays.");
        }
        let moves = format!("{name} moves to\u{a0}{total} when this turn ends.");
        if !p.present {
            return moves;
        }
        let mut after = state.clone();
        let later = State::end_turn(&mut after, ties).is_ok()
            && after.round == state.round
            && place(&after).is_some_and(|at| at >= after.cursor);
        let when = if later {
            "later this round"
        } else {
            "next round"
        };
        return format!("{moves} It acts {when}.");
    }
    let acted = place(before).is_some_and(|at| at < before.cursor);
    let when = if !p.present {
        ""
    } else if at.is_some_and(|at| at < state.cursor) {
        " It acts next round."
    } else if acted {
        " It acts again this round."
    } else {
        ""
    };
    let had = before.participants[index].initiative.is_some();
    let verb = if had { "moved to" } else { "joined at" };
    format!("{name} {verb}\u{a0}{total}.{when}")
}

fn several(next: &mut State, commands: Vec<Command>, ties: bool) -> Result<String, String> {
    let mut lines = Vec::new();
    for command in commands {
        lines.push(participant(next, command, ties)?.1);
    }
    let last = lines.pop().ok_or("Choose a target first.")?;
    next.log.append(&mut lines);
    Ok(last)
}

fn several_words(commands: &[Command], name: impl Fn(usize) -> String) -> String {
    use Command as C;
    match commands {
        [C::Concentrate(_, spell), C::Damage(row, amount)] => {
            return format!("{spell} and {amount} damage to {}", name(*row));
        }
        [C::Initiative(i, Some(total)), C::Presence(..)] => {
            return format!("mark {} present at {total}", name(*i));
        }
        _ => {}
    }
    let count = commands.len();
    let damage = |command: &C| match command {
        C::Damage(_, amount) => Some(*amount),
        _ => None,
    };
    let shares: Vec<i64> = commands.iter().filter_map(damage).collect();
    let most = shares.iter().copied().max().unwrap_or(0);
    let word = match commands.first() {
        Some(C::Health(_, hp, _)) => format!("HP set to {} on", display(*hp)),
        Some(C::Heal(_, amount)) => format!("{amount} healing to"),
        Some(C::TempHp(_, amount)) => format!("{amount} temporary HP on"),
        Some(C::Damage(..)) => format!("{most} damage to"),
        _ => "a change to".to_owned(),
    };
    if shares.iter().any(|&n| n > 0 && n != most && n != most / 2) {
        return format!("damage to {count} participants");
    }
    let half = shares.iter().filter(|&&n| n > 0 && n < most).count();
    let none = shares.iter().filter(|&&n| n == 0).count();
    let mut words = format!("{word} {count} participants");
    if half > 0 {
        words.push_str(&format!(", half for {half}"));
    }
    if none > 0 {
        words.push_str(&format!(", none for {none}"));
    }
    words
}

/// A command on one row.
fn participant(state: &mut State, command: Command, ties: bool) -> Result<Did, String> {
    use Command as C;
    let setup = state.phase == Phase::Setup;
    let running = state.phase == Phase::Running;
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
    | C::Spend(index, ..)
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
    if let C::Spend(_, at) = command {
        let row = state.participants.get(index);
        let row = row.ok_or("Participant is missing.")?;
        let effect = row.conditions.get(at).map_or("a use", Condition::name);
        let label = format!("spend {effect} on {}", row.name);
        let shown = row.shown_name();
        let line = effect::press(state, index, at, effect::Move::Spend)?.line;
        return Ok((label, format!("{shown}: {line}")));
    }
    let p = state.participants.get_mut(index);
    let p = p.ok_or("Participant is missing.")?;
    let (name, shown) = (p.name.clone(), p.shown_name());
    let kind = |c: &Condition| if c.is_effect() { "Effect" } else { "Condition" };
    let (label, line) = match command {
        C::Npc(_, value) => {
            if !setup {
                return Err("Set NPC control before combat.".into());
            }
            p.npc = value;
            (
                format!("NPC control on {name}"),
                format!("NPC control: {value}."),
            )
        }
        C::RollMode(_, value) => {
            if !setup || !(-1..=1).contains(&value) {
                return Err("Set initiative roll mode before combat.".into());
            }
            p.initiative_mode = value;
            (
                format!("roll mode on {name}"),
                format!("Initiative mode: {}.", mode_label(value)),
            )
        }
        C::Tag(_, typed) => {
            let tag = start::tag_words(&typed)?;
            if tag == p.tag {
                return Err("The row already has this tag.".into());
            }
            p.tag = tag;
            let line = match p.tag.as_str() {
                "" => "Tag removed.".into(),
                tag => format!("Tagged “{tag}”."),
            };
            (format!("tag on {name}"), line)
        }
        C::Health(_, hp, max) => {
            p.set_health(hp, max).map_err(|reason| match max {
                Some(limit) if limit > 0 => format!("{shown} needs 0 to {limit} HP."),
                _ => format!("{shown} · {reason}"),
            })?;
            (
                format!("HP correction on {name}"),
                format!("HP set to {}, maximum {}.", display(hp), display(max)),
            )
        }
        C::TempHp(_, amount) => {
            p.set_temporary_hp(amount)?;
            (
                format!("{amount} temporary HP on {name}"),
                format!("Temporary HP replaced with {amount}."),
            )
        }
        C::Damage(_, amount) => {
            let line = if amount == 0 {
                "0 damage applied.".into()
            } else {
                let refused = |reason| format!("{shown} · {reason}");
                let (absorbed, left) = p.damage(amount).map_err(refused)?;
                let absorbed = match absorbed {
                    0 => String::new(),
                    absorbed => format!(" ({absorbed} absorbed by temporary HP)"),
                };
                format!("{amount} damage applied{absorbed}; {left} HP remains.")
            };
            (format!("{amount} damage to {name}"), line)
        }
        C::Heal(_, amount) => {
            let left = p.heal(amount)?;
            (
                format!("{amount} healing to {name}"),
                format!("{amount} healing applied; {left} HP remains."),
            )
        }
        C::Initiative(_, total) => {
            if !setup && total.is_none() {
                return Err("Enter an initiative total.".into());
            }
            p.initiative = total;
            p.shared_roll = None;
            let at = state.order.iter().position(|i| *i == index);
            let elsewhere = at.filter(|at| running && *at != state.cursor);
            if elsewhere.is_some_and(|at| !State::in_place(state, at, ties, waiting)) {
                State::take_place_in_order(state, index, ties, waiting);
            }
            (
                format!("initiative for {name}"),
                format!("Initiative set to {}.", display(total)),
            )
        }
        C::Bonus(..) | C::RollInitiative(_) if !setup => {
            return Err("Initiative is fixed during combat.".into());
        }
        C::Bonus(_, bonus) => {
            p.initiative_bonus = bonus;
            (
                format!("initiative bonus on {name}"),
                format!("Initiative bonus set to {}.", display(bonus)),
            )
        }
        C::RollInitiative(_) => {
            let bonus = p.initiative_bonus;
            let bonus = bonus.ok_or("Set an initiative bonus or enter a total.")?;
            let (die, total) = roll_initiative(&mut state.random, bonus, p.initiative_mode)?;
            p.initiative = Some(total);
            p.shared_roll = None;
            (
                format!("initiative for {name}"),
                format!("Initiative: {die} + {bonus} = {total}."),
            )
        }
        C::Presence(_, present) => {
            p.present = present;
            let word = if present { "present" } else { "absent" };
            let line = if present && !setup && p.initiative.is_none() {
                "Marked present with no initiative: last in the order until you set it.".into()
            } else {
                format!("Marked {word}; retains initiative and state.")
            };
            (format!("mark {name} {word}"), line)
        }
        C::Condition(..) => {
            let condition = typed.filter(|condition| !condition.name().is_empty());
            let condition = condition.ok_or("Enter a condition name.")?;
            let new = condition.name().to_owned();
            let own = condition.is_effect()
                || (recognized_condition(&new).is_none() && !new.starts_with("Exhaustion"));
            let mut label = format!("add {}{new} on {name}", if own { "effect " } else { "" });
            let at = p.conditions.iter().position(|c| c.named(&new));
            let line = if let Some(at) = at {
                let old = p.conditions[at].clone();
                let level =
                    old.name() != new && old.name().to_lowercase().starts_with("exhaustion");
                let kept = if level {
                    new.clone()
                } else {
                    old.name().to_owned()
                };
                if condition.is_effect() {
                    p.conditions[at] = condition.renamed(kept);
                    format!("Effect changed: {}.", p.conditions[at].words())
                } else if level {
                    let from = view::exhaustion_level(old.name());
                    let to = view::exhaustion_level(&new);
                    label = format!("exhaustion {from} → {to} on {name}");
                    p.conditions[at] = old.clone().renamed(kept);
                    let now = p.conditions[at].words();
                    format!("Condition changed: {} → {now}.", old.words())
                } else {
                    return Err("That condition is already recorded.".into());
                }
            } else {
                let line = format!("{} added: {}.", kind(&condition), condition.words());
                p.conditions.push(condition);
                line
            };
            (label, line)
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
            (label, format!("{} removed: {}.", kind(&old), old.words()))
        }
        C::Concentration(_, on) => {
            p.concentrate(if on { ConcMove::Mark } else { ConcMove::End });
            let (act, word) = if on {
                ("start", "marked")
            } else {
                ("stop", "cleared")
            };
            (
                format!("{act} concentration for {name}"),
                format!("Concentration {word}."),
            )
        }
        C::Concentrate(_, spell) => {
            let line = match p.concentrate(ConcMove::Cast(&spell)) {
                Some(old) => format!("Concentration on {old} ends. Concentrating on {spell}."),
                None => format!("Concentrating on {spell}."),
            };
            (format!("concentration on {spell} for {name}"), line)
        }
        C::DeathSaves(_, successes, failures) => {
            if successes > 3 || failures > 3 {
                return Err("Death save counts must be from zero to three.".into());
            }
            let label = match (successes > p.successes, failures > p.failures) {
                (true, false) => "add death save success",
                (false, true) => "add death save failure",
                _ => "change death saves",
            };
            (p.successes, p.failures) = (successes, failures);
            let count = |n: u8, one, many| match n {
                0 => format!("0 {many}"),
                n => crate::design::count(n.into(), one, many),
            };
            (
                format!("{label} on {name}"),
                format!(
                    "Death saves: {}, {}.",
                    count(successes, "success", "successes"),
                    count(failures, "failure", "failures")
                ),
            )
        }
        C::Note(_, note) => {
            if note.trim().is_empty() {
                return Err("Enter a note.".into());
            }
            append_note(&mut p.notes, &note);
            (
                format!("note on {name}"),
                format!("DM note: {}", note.trim()),
            )
        }
        _ => return Err("Invalid participant command.".into()),
    };
    if setup {
        State::sort_initiative(state, ties);
    }
    Ok((label, format!("{shown}: {line}")))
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

/// One roll by the first row for all of them.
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

/// Rows with one key share one initiative roll.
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

/// The first row in turn order that shares this row's roll.
pub(super) fn roll_block_first(state: &State, index: usize) -> usize {
    let p = &state.participants[index];
    let mut order = state.order.iter().copied();
    order
        .find(|i| *i == index || same_roll(p, &state.participants[*i]))
        .unwrap_or(index)
}

pub(super) fn roll_block_name(state: &State, p: &Participant) -> String {
    if state
        .participants
        .iter()
        .filter(|other| same_roll(p, other))
        .count()
        < 2
    {
        return p.name.clone();
    }
    match (&p.added_from, &p.shared_roll) {
        (Some(origin), _) => origin.group.clone(),
        (_, Some(key)) if key.starts_with("side:") => crate::design::reader::human_label(&p.side),
        _ => p.definition.name.clone(),
    }
}

/// The name of an arrival beside the row `before`: its group, with the member where another
/// group has the same name.
pub(super) fn arrival_name(state: &State, first: usize, before: &str) -> String {
    let p = &state.participants[first];
    let Some(origin) = &p.added_from else {
        return roll_block_name(state, p);
    };
    let rows = || {
        let rows = state.participants.iter();
        rows.filter_map(|p| Some((p, p.added_from.as_ref()?)))
    };
    if origin.group.is_empty() {
        let same = |(other, from): &(&Participant, &AddedFrom)| {
            from.instance == origin.instance && other.initiative == p.initiative
        };
        let names: Vec<_> = rows().filter(same).map(|(p, _)| p.name.as_str()).collect();
        return match names.as_slice() {
            [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
            _ => p.name.clone(),
        };
    }
    let twin = |(_, from): (&Participant, &AddedFrom)| {
        from.group == origin.group && from.instance != origin.instance
    };
    if origin.group == before || rows().any(twin) {
        format!("{} ({})", origin.group, p.name)
    } else {
        origin.group.clone()
    }
}

fn move_arrival(next: &mut State, first: usize, before: usize) -> Result<Did, String> {
    let rows = &next.participants;
    let total = rows.get(first).map(|p| p.initiative);
    if before >= first || !rows[before].present || total != Some(rows[before].initiative) {
        return Err("Choose a present participant with the same initiative.".into());
    }
    let instance = rows[first]
        .added_from
        .as_ref()
        .map(|from| from.instance.clone());
    let instance = instance.ok_or("This arrival is no longer here.")?;
    let running = next.phase == Phase::Running;
    let label_target = roll_block_name(next, &rows[before]);
    let label = format!(
        "move {} before {label_target}",
        arrival_name(next, first, &label_target)
    );
    let before = roll_block_first(next, before);
    let target = roll_block_name(next, &next.participants[before]);
    let current = running.then(|| next.order[next.cursor]);
    let place = |next: &State, row| next.order.iter().position(|i| *i == row);
    let waits = running && place(next, before).is_some_and(|at| at <= next.cursor);
    let total = next.participants[before].initiative;
    let moves = |i: &usize| {
        let p = &next.participants[*i];
        let from = p.added_from.as_ref();
        p.initiative == total && from.is_some_and(|from| from.instance == instance)
    };
    let (members, mut order): (Vec<_>, Vec<_>) = next.order.iter().partition(|i| moves(i));
    let at = order.iter().position(|i| *i == before);
    let at = at.ok_or("This participant is no longer here.")?;
    order.splice(at..at, members);
    next.order = order;
    if let Some(at) = current.and_then(|current| place(next, current)) {
        next.cursor = at;
    }
    let line = format!(
        "{} moved before {} at\u{a0}{}.{}",
        arrival_name(next, first, &target),
        next.participants[before].shown_name(),
        display(total),
        if waits { " It acts next round." } else { "" }
    );
    Ok((label, line))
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

/// Add the group's members in their places in the order. Answers their names and how their
/// initiative was found.
fn join_group(
    state: &mut State,
    group: &RunGroup,
    total: Option<i64>,
    rule: &Initiative,
    origin: impl Fn(&mut AddedFrom, u64),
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
        Some((roll_block_name(state, row), total))
    });
    if let Some((name, total)) = tied {
        initiative.push_str(&format!(". Tied with {name} at\u{a0}{total}, placed after"));
    }
    let names: Vec<_> = added.iter().map(|p| p.name.clone()).collect();
    for p in &mut added {
        state.sides.admit(&p.side, &group.sides);
        if let Some(from) = &mut p.added_from {
            origin(from, state.round);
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

/// One row for each creature of a line, each with its own key.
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

/// Number the new rows on from the rows with the same name.
fn number_added(existing: &[Participant], added: &mut [Participant]) {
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
