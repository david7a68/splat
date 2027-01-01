//! What the DM and Splat do in a fight. Each command makes a new state, its Undo label and its
//! Log line.
use super::*;
use splat_combat::encounter_run::roll_initiative;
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
    /// Damage of an attack or a save that the Log names.
    Hit(usize, i64, String),
    Heal(usize, i64),
    Initiative(usize, Option<i64>),
    RollInitiative(usize),
    Bonus(usize, Option<i64>),
    Presence(usize, bool),
    /// Whether the row keeps its turns at 0 HP.
    Turns(usize, bool),
    Remove(usize),
    Condition(usize, String),
    RemoveCondition(usize, usize),
    Counter(usize, usize, effect::Move<'static>),
    Concentration(usize, bool),
    Concentrate(usize, String),
    DeathSaves(usize, u8, u8),
    Note(usize, String),
    Join(Arc<RunGroup>, Option<i64>, Joins),
    JoinParty(Vec<(Arc<RunGroup>, Option<i64>)>, Box<Carry>),
    Several(Vec<Command>),
    PartyHp(String, String, Vec<(usize, Participant)>),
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
    Member(Box<Carry>),
}

impl Command {
    /// The row that a command about one participant changes.
    fn row(&self) -> Option<usize> {
        use Command as C;
        match self {
            C::Npc(row, ..)
            | C::RollMode(row, ..)
            | C::Health(row, ..)
            | C::TempHp(row, ..)
            | C::Damage(row, ..)
            | C::Hit(row, ..)
            | C::Heal(row, ..)
            | C::Initiative(row, ..)
            | C::RollInitiative(row)
            | C::Bonus(row, ..)
            | C::Presence(row, ..)
            | C::Turns(row, ..)
            | C::Condition(row, ..)
            | C::RemoveCondition(row, ..)
            | C::Concentration(row, ..)
            | C::Concentrate(row, ..)
            | C::DeathSaves(row, ..)
            | C::Note(row, ..)
            | C::Counter(row, ..)
            | C::Tag(row, ..) => Some(*row),
            _ => None,
        }
    }
}

type Did = (StepWords, String);

/// What a step did. Its act and its creature stand apart too: in a narrow place the act is cut,
/// and the creature (` to Guard 2`) stays.
#[derive(Clone, Default)]
pub(super) struct StepWords {
    pub whole: String,
    pub short: [String; 2],
}

impl StepWords {
    pub fn on(act: impl Into<String>, who: String) -> Self {
        let act = act.into();
        Self {
            whole: format!("{act}{who}"),
            short: [act, who],
        }
    }
}

impl<T: Into<String>> From<T> for StepWords {
    fn from(act: T) -> Self {
        Self::on(act, String::new())
    }
}

pub(super) const ENDED: &str = "This encounter has ended. Continue the fight to change it.";
const FOCUS_ENDS: &str = ", concentration ends";

fn said(label: impl Into<StepWords>, detail: &str) -> Did {
    let label = label.into();
    let mut line = splat::content::stat_blocks::capital(&label.whole) + detail;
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
        let pressed = matches!(command, C::Next);
        if began {
            self.roster_stamp = None;
            self.refresh_roster_faults();
            if let Some(reason) = self.setup_blocked() {
                return Err(reason);
            }
        }
        if self.ended() && !matches!(command, C::Loot(_) | C::Continue) {
            return Err(ENDED.into());
        }
        // Each key in a setup total is one more command: together they are one step.
        let typed = match &command {
            C::Initiative(index, _) if setup => Some(*index),
            _ => None,
        };
        let joins = match &command {
            C::Join(group, _, Joins::Group) => {
                self.refresh_group_choices();
                Some(self.arrival_offer.label(group))
            }
            C::Join(group, ..) => Some(group.name.clone()),
            C::JoinParty(..) => Some("The party".to_owned()),
            _ => None,
        };
        let arrival = joins.is_some() || matches!(command, C::MoveArrivalBefore(..));
        let edited = self
            .steps
            .last()
            .filter(|step| step.applied() && step.typed == typed);
        let edited = edited.filter(|_| typed.is_some()).cloned();
        let mut before = self.state.clone();
        if let Some(step) = &edited {
            step.travel(&mut before, false);
        }
        let cast = self.replaced_cast(&command);
        let damage = rolling::damage_shares(&command);
        let mut next = before.clone();
        let ((label, mut line), rolled) = self.stage(&mut next, command)?;
        let ties = self.initiative.roster_ties;
        if let Some(turn) = next.pass_turn_on(ties)? {
            line = format!("{line} {turn}");
        }
        if let Some(why) = self.still_waits(&next) {
            return Err(why);
        }
        let moved = next.phase == Phase::Running && step::turn(&before) != step::turn(&next);
        let starts_turn = pressed || moved;
        if starts_turn {
            self.committed.restore_turn(&mut next);
        }
        let turns = (!starts_turn).then(|| turn_words(&before, &next, ties));
        let turns = turns.unwrap_or_default();
        line.push_str(&turns);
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
            return Err(format!(
                "{reason} Set current and maximum HP in Edit first."
            ));
        }
        next.log.push(line.clone());
        next.take_damage(damage);

        let file = match &edited {
            Some(step) => step.file.clone(),
            None => self.file_now(),
        };
        if let Some(what) = &joins {
            let name = self.name.clone();
            self.write_state(&next, None)
                .map_err(|why| format!("{what} was not added to {name}. {why}"))?;
        }
        if let Some(step) = &edited {
            self.steps.pop();
            if let Some(file) = &mut self.storage {
                file.logged = file.logged.min(step.log.0);
            }
        }
        // Continue can leave an End that never reached the fight file.
        let keep_outcome = self.unsaved;
        self.unsaved = joins.is_none() || self.storage.is_none();
        let started = before.phase == Phase::Running;
        let replaced = cast.is_some();
        let keyboard = self.keyboard_in(&next);
        let step = Step::between(before, next.clone());
        self.install(next, keep_outcome);
        self.push_step(
            label,
            Step {
                typed,
                cast,
                file,
                starts_turn,
                ..step
            },
        );
        self.dock.reroll = None;
        self.error = None;
        self.kept_temp = None;
        self.notice = (rolled || !(turns.is_empty() || arrival)).then_some(line);
        if replaced {
            self.end_cast(false);
        }
        if started && self.ended() {
            self.page.show(Panel::Log);
        }
        if began {
            self.page.show(Panel::Reference);
        }
        self.follow_step(starts_turn, keyboard);
        Ok(())
    }

    /// The step and whether to announce a manual recharge roll.
    fn stage(&self, next: &mut State, command: Command) -> Result<(Did, bool), String> {
        use Command as C;
        let ties = self.initiative.roster_ties;
        let name = |index: usize| {
            let row = self.rows().get(index);
            row.map_or_else(|| "a participant".to_owned(), Participant::shown_name)
        };
        let did = match command {
            C::RollNpcs(grouping) => {
                let line = roll_npcs(next, grouping)?;
                next.sort_initiative(ties);
                ("NPC initiative roll".into(), line)
            }
            C::InitiativeBy(index, by) => {
                let (who, line) = start::initiative_by(next, index, by)?;
                next.sort_initiative(ties);
                let by = start::initiative_word(by);
                let label = StepWords::on(format!("initiative by {by}"), who);
                said(label, &format!(": {line}"))
            }
            C::HpBy(index, by) => {
                let (who, line) = start::hp_by(next, index, by)?;
                let word = start::hp_word(by);
                let label = StepWords::on(format!("{word} HP"), who);
                said(label, &format!(": {line}"))
            }
            C::Begin => ("start round 1".into(), next.begin(&self.initiative)?),
            C::Next => (NEXT_STEP.into(), next.next_turn(ties)?),
            C::End(outcome) => (END_STEP.into(), next.end(outcome)?),
            C::Continue => (CONTINUE_STEP.into(), next.continue_fight()?),
            C::MoveArrivalBefore(first, before) => move_arrival(next, first, before)?,
            C::Remove(index) => {
                let turn = next.remove(index, ties)?;
                let (label, line) = said(format!("remove {} from the fight", name(index)), "");
                let lines = [line].into_iter().chain(turn).collect::<Vec<_>>();
                (label, lines.join(" "))
            }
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
            C::JoinParty(members, carry) => {
                let how = Joins::Member(carry);
                let mut names = Vec::new();
                let mut lines = Vec::new();
                for (group, total) in members {
                    let at = next.participants.len();
                    join_group(next, &group, total, &self.initiative, &how, "")?;
                    let row = &next.participants[at];
                    let name = row.shown_name();
                    let line = match row.initiative {
                        Some(total) => format!("{name} joins at {total}."),
                        None => format!("{name} joins without an initiative total."),
                    };
                    names.push(name);
                    lines.push(line);
                }
                let who = splat_campaign::name_list(&names);
                (format!("add {who}").into(), lines.join(" "))
            }
            C::Join(group, total, how) => {
                self.check_people(&group)?;
                let first = next.participants.len();
                let by_hand = !matches!(how, Joins::Group);
                // Keep the same file clue in the Log, the tie and the saved rows.
                let source = (!by_hand).then(|| self.arrival_offer.label(&group));
                let initiative = join_group(
                    next,
                    &group,
                    total,
                    &self.initiative,
                    &how,
                    source.as_deref().unwrap_or_default(),
                )?;
                let group_name = source.as_deref().unwrap_or(&group.name);
                let added = &next.participants[first..];
                let count = added.len();
                let names: Vec<_> = added.iter().map(|p| p.name.as_str()).collect();
                let added = names.join(", ");
                let row = &next.participants[first];
                // A World NPC from the reader travels as a group under the person's own id.
                let person = crate::world::run_npc_id(&row.definition) == Some(group.id);
                let who = if count == 1 && (by_hand || person) {
                    row.shown_name()
                } else if by_hand {
                    format!("{}{}", crate::encounters::times(count as u64), group.name)
                } else {
                    group_name.to_owned()
                };
                // Use the source of the choice. Lookup can offer creatures outside this run’s catalogue.
                let file = match how {
                    Joins::Creature => group.members[0].file.as_deref(),
                    _ => None,
                };
                let named = |name: &str| crate::library::presentation::list_subtitle(name, file);
                let who = named(&who);
                let mut label = StepWords::on("add", format!(" {who}"));
                if !by_hand
                    && !person
                    && let Some(file) = self.arrival_offer.file_clue(&group)
                {
                    label.short[1] = format!(" {} · {}", group.name, file.trim_end_matches('/'));
                }
                let line = if by_hand && count == 1 {
                    let added = named(&added);
                    let at = display(row.initiative);
                    // The words for a group name the row again.
                    let own = initiative.strip_prefix(&format!("{}: ", row.shown_name()));
                    match (own, initiative.strip_prefix("Joins ")) {
                        (Some(roll), _) => format!("{added} joins at {at} ({}).", sum(roll)),
                        (_, Some(side)) => format!("{added} joins {side}."),
                        _ => format!("{added} joins at {at}."),
                    }
                } else {
                    let who = if by_hand { "" } else { "Encounter group " };
                    format!("{who}{} joined: {added}. {initiative}.", named(group_name))
                };
                (label, line)
            }
            C::PartyHp(label, line, rows) => {
                for (row, p) in rows {
                    next.participants[row] = p;
                }
                (label.into(), line)
            }
            C::Several(commands) => several(next, commands, ties)?,
            C::TableRoll(roll) => {
                next.random = roll.random;
                (format!("roll {}", roll.dice).into(), roll.line)
            }
            C::ConcSave(index, made) => {
                let word = if made { "made" } else { "failed" };
                let who = format!(" for {}", name(index));
                let label = StepWords::on(format!("concentration save {word}"), who);
                (label, next.record_conc_save(index, made)?)
            }
            C::Counter(index, at, press) => return counter(next, index, at, press),
            C::Loot(rolls) => {
                let label = loot::describe(&rolls);
                let mut lines = loot::roll(next, rolls)?;
                let last = lines.pop().ok_or("Choose a loot roll first.")?;
                next.log.append(&mut lines);
                (label, last)
            }
            other => participant(next, other, ties)?,
        };
        Ok((did, false))
    }
}

/// Who gets one more turn in this round, or waits for the next round, since `before`.
fn turn_words(before: &State, next: &State, ties: bool) -> String {
    if before.phase != Phase::Running || next.phase != Phase::Running {
        return String::new();
    }
    let (was, now) = (before.acts_later(ties), next.acts_later(ties));
    let current = next.order[next.cursor];
    let here = |state: &State, row: usize| {
        let p = state.participants.get(row);
        p.is_some_and(Participant::takes_turns)
    };
    let words = |later: bool, when: &str| {
        let moved = |row: &usize| {
            here(next, *row)
                && now.contains(row) == later
                && if here(before, *row) {
                    was.contains(row) != later
                } else {
                    !later && *row != current
                }
        };
        let rows = (0..next.participants.len()).filter(moved);
        let names: Vec<_> = rows
            .map(|row| next.participants[row].shown_name())
            .collect();
        let act = if names.len() == 1 { "acts" } else { "act" };
        let who = splat_campaign::name_list(&names);
        (!names.is_empty()).then(|| format!(" {who} {act} {when}."))
    };
    let turns = [words(true, "again this round"), words(false, "next round")];
    turns.into_iter().flatten().collect()
}

fn counter(
    next: &mut State,
    index: usize,
    at: usize,
    press: effect::Move<'_>,
) -> Result<(Did, bool), String> {
    use effect::Move;
    let p = next.participants.get(index);
    let p = p.ok_or("Participant is missing.")?;
    let what = p.counter_label(p.conditions.get(at).ok_or("Condition is missing.")?);
    let who = p.shown_name();
    let (line, rolled) = effect::press(next, index, at, press)?;
    let on = |act: &str| StepWords::on(format!("{act} {what}"), format!(" on {who}"));
    let did = match press {
        Move::Spend => (on("spend"), format!("{who}: {line}")),
        Move::Refill => (on("refill"), line),
        _ if rolled => {
            let label = StepWords::on(format!("{what} recharge roll"), format!(" for {who}"));
            (label, line)
        }
        _ => (
            StepWords::on(format!("{what} spent"), format!(" by {who}")),
            line,
        ),
    };
    Ok((did, rolled))
}

fn several(next: &mut State, commands: Vec<Command>, ties: bool) -> Result<Did, String> {
    let hit = |one: &Command| matches!(one, Command::Damage(..) | Command::Hit(..));
    let kind = std::mem::discriminant::<Command>;
    let same = |two: &[Command]| kind(&two[0]) == kind(&two[1]) || two.iter().all(hit);
    // Two hits on one row are not two participants.
    let rows: HashSet<_> = commands.iter().filter_map(Command::row).collect();
    let many = rows.len() > 1 && rows.len() == commands.len() && commands.windows(2).all(same);
    // One amount or level can describe the step only if all rows agree.
    let mut amounts = commands.iter().filter_map(|command| match command {
        Command::Damage(_, n) | Command::Hit(_, n, _) => Some(("damage", *n)),
        Command::Heal(_, n) => Some(("healing", *n)),
        Command::TempHp(_, n) => Some(("temporary HP", *n)),
        Command::RemoveCondition(row, at) => {
            let condition = next.participants.get(*row)?.conditions.get(*at)?;
            Some((
                "remove Exhaustion",
                i64::from(view::exhaustion(condition.name())?),
            ))
        }
        _ => None,
    });
    let summary = match amounts.next() {
        Some((act, first)) if amounts.any(|(_, n)| n != first) => Some(act),
        None if matches!(commands.first(), Some(Command::Health(..))) => Some("HP set"),
        _ => None,
    };
    let mut labels: Vec<StepWords> = Vec::new();
    for command in commands {
        let counts = matches!(command, Command::Counter(..));
        let (label, line) = match command {
            // An action spends counters together. A manual recharge roll is a step of its own.
            Command::Counter(index, at, press) => counter(next, index, at, press)?.0,
            command => participant(next, command, ties)?,
        };
        // Two uses of one counter are one act.
        let again = counts && labels.last().is_some_and(|last| last.whole == label.whole);
        labels.extend((!again).then_some(label));
        next.log.push(line);
    }
    let last = next.log.pop().filter(|_| !labels.is_empty());
    let last = last.ok_or("Choose a target first.")?;
    let count = labels.len();
    let [act, who] = &labels[0].short;
    let label = if count == 1 {
        labels.remove(0)
    } else if many && !who.is_empty() {
        let mut label = StepWords::on(summary.unwrap_or(act), format!(" for {count} participants"));
        if labels.iter().any(|label| label.whole.ends_with(FOCUS_ENDS)) {
            label.whole.push_str(FOCUS_ENDS);
        }
        label
    } else {
        // Of several creatures none can stand for the step.
        let mut who = labels.iter().map(|label| label.short[1].clone());
        let who = who.find(|who| rows.len() == 1 && !who.is_empty());
        let short = [format!("{count} changes"), who.unwrap_or_default()];
        let whole: Vec<_> = labels.into_iter().map(|label| label.whole).collect();
        let whole = whole.join(" and ");
        StepWords { whole, short }
    };
    Ok((label, last))
}

/// Reads the words of a condition. They can name a creature of this fight: `end of Mara's turn`.
pub(super) fn read_condition(state: &State, typed: &str) -> Result<Condition, String> {
    Condition::read_for(typed, |name| {
        let wanted = turn_name(name);
        state
            .here()
            .filter(move |(_, p)| turn_name(&p.name) == wanted)
            .map(|(_, p)| p.key.clone())
    })
}

fn participant(state: &mut State, command: Command, ties: bool) -> Result<Did, String> {
    use Command as C;
    let setup = state.phase == Phase::Setup;
    let waiting = state.moves_after_turn();
    let index = command.row().ok_or("Invalid participant command.")?;
    let from = match &command {
        C::Hit(.., from) => format!(" ({from})"),
        _ => String::new(),
    };
    let typed = match &command {
        C::Condition(_, typed) => Some(read_condition(state, typed)?),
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
    let concentrated = p.concentrates();
    let focus = |p: &Participant| match concentrated && !p.concentrates() {
        true => FOCUS_ENDS,
        false => "",
    };
    let did = |act: String, link: &str| StepWords::on(act, format!(" {link} {name}"));
    let (label, detail) = match command {
        C::Npc(_, value) => {
            p.npc = value;
            (did("NPC control".into(), "on"), format!(": {value}"))
        }
        C::RollMode(_, value) => {
            p.initiative_mode = value;
            let mode = mode_label(value);
            (did("roll mode".into(), "on"), format!(": {mode}"))
        }
        C::Tag(_, typed) => {
            let tag = start::tag_words(&typed)?;
            if tag == p.tag {
                return Err("The row already has this short note.".into());
            }
            p.tag = tag;
            let tag = match p.tag.as_str() {
                "" => " removed".into(),
                tag => format!(": “{tag}”"),
            };
            (StepWords::on("short note", format!(" on {}", p.name)), tag)
        }
        C::Health(_, hp, max) => {
            let old = p.max_hp;
            p.set_health(hp, max).map_err(|reason| match max {
                Some(limit) if limit > 0 => format!("{name} needs 0 to {limit} HP."),
                _ => format!("{name} · {reason}"),
            })?;
            if max != old {
                // The dice gave the old maximum. This one is the DM's.
                p.hp_by = start::HpBy::Average;
            }
            let hp = crate::design::fraction(display(hp), display(max));
            let mut label = did(format!("HP set to {hp}"), "on");
            label.whole.push_str(focus(p));
            (label, String::new())
        }
        C::TempHp(_, amount) => {
            p.temporary_hp = amount;
            (did(format!("{amount} temporary HP"), "on"), String::new())
        }
        C::Damage(_, amount) | C::Hit(_, amount, _) => {
            let (absorbed, left) = p.damage(amount).map_err(|why| format!("{name} · {why}"))?;
            let absorbed = match absorbed {
                0 => String::new(),
                absorbed => format!(", {absorbed} from temporary HP"),
            };
            let detail = format!("{from}{absorbed}; {left} HP left");
            let mut label = did(format!("{amount} damage"), "to");
            label.whole.push_str(focus(p));
            (label, detail)
        }
        C::Heal(_, amount) => {
            let left = p.heal(amount)?;
            (
                did(format!("{amount} healing"), "to"),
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
            if elsewhere.is_some_and(|at| !state.in_place(at, ties, waiting)) {
                state.take_place_in_order(index, ties, waiting);
            }
            let label = did("initiative".into(), "for");
            (label, format!(": {}", display(total)))
        }
        C::Bonus(_, bonus) => {
            p.initiative_bonus = bonus;
            let label = did("initiative bonus".into(), "on");
            (label, format!(": {}", display(bonus)))
        }
        C::RollInitiative(_) => {
            let bonus = p.initiative_bonus;
            let bonus = bonus.ok_or("Set an initiative bonus or enter a total.")?;
            let (die, total) = roll_initiative(&mut state.random, bonus, p.initiative_mode)?;
            p.initiative = Some(total);
            p.shared_roll = None;
            let sum = format!(": {die} + {bonus} = {total}");
            (did("initiative".into(), "for"), sum)
        }
        C::Presence(_, present) => {
            p.present = present;
            let word = if present { "present" } else { "absent" };
            let last = present && !setup && p.initiative.is_none();
            let last = last.then_some(" with no initiative: last in the order until you set it");
            if !state.has(index) {
                state.enter(index, ties, waiting);
            }
            (
                format!("mark {name} {word}").into(),
                last.unwrap_or_default().into(),
            )
        }
        C::Turns(_, keep) => {
            p.out_at_zero = !keep;
            let act = if keep { "keep" } else { "skip" };
            (did(format!("{act} the turns"), "of"), String::new())
        }
        C::Condition(..) => {
            let condition = typed.filter(|condition| !condition.name().is_empty());
            let condition = condition.ok_or("Enter a condition name.")?;
            let new = condition.name().to_owned();
            let own = condition.is_effect()
                || (recognized_condition(&new).is_none() && view::exhaustion(&new).is_none());
            let words = condition.words();
            let words = if words == new {
                String::new()
            } else {
                format!(": {words}")
            };
            let Some(at) = p.conditions.iter().position(|c| c.named(&new)) else {
                p.conditions.push(condition);
                let kind = if own { "effect " } else { "" };
                return Ok(said(did(format!("add {kind}{new}"), "on"), &words));
            };
            let old = p.conditions[at].clone();
            let levels = view::exhaustion(old.name()).zip(view::exhaustion(&new));
            let levels = levels.filter(|_| old.name() != new);
            if condition.is_effect() {
                let kept = levels.map_or(old.name(), |_| &new);
                p.conditions[at] = condition.renamed(kept.to_owned());
                (did(format!("change {kept}"), "on"), words)
            } else if let Some((from, to)) = levels {
                p.conditions[at] = old.renamed(new);
                (
                    did(format!("exhaustion {from} → {to}"), "on"),
                    String::new(),
                )
            } else {
                return Err("That condition is already recorded.".into());
            }
        }
        C::RemoveCondition(_, at) => {
            if at >= p.conditions.len() {
                return Err("Condition is missing.".into());
            }
            let label = p.counter_label(&p.conditions[at]);
            let old = p.conditions.remove(at);
            let label = match view::exhaustion(old.name()) {
                Some(level) => did(format!("exhaustion {level} → 0"), "on"),
                None => did(format!("remove {label}"), "from"),
            };
            (label, String::new())
        }
        C::Concentration(_, on) => {
            p.mark_concentration(on);
            let act = if on { "start" } else { "stop" };
            (did(format!("{act} concentration"), "for"), String::new())
        }
        C::Concentrate(_, spell) => {
            let old = p.cast(&spell);
            let ends = old.map(|old| format!("; concentration on {old} ends"));
            let label = did(format!("concentration on {spell}"), "for");
            (label, ends.unwrap_or_default())
        }
        C::DeathSaves(_, successes, failures) => {
            p.set_death_saves(successes, failures);
            let words = format!("successes {successes}, failures {failures}");
            (did("death saves".into(), "of"), format!(": {words}"))
        }
        C::Note(_, note) => {
            append_note(&mut p.notes, &note);
            (did("note".into(), "on"), format!(": {}", note.trim()))
        }
        _ => return Err("Invalid participant command.".into()),
    };
    if setup {
        state.sort_initiative(ties);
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
    let npcs = next.here().filter(|(_, p)| p.npc);
    let npcs: Vec<_> = npcs.map(|(at, _)| at).collect();
    if npcs.is_empty() {
        return Err("No NPCs are marked for initiative.".into());
    }
    let results = roll_blocks(next, npcs, grouping)?;
    Ok(format!("NPC initiative — {}. {results}", grouping.label()))
}

fn give_total(state: &mut State, rows: &[usize], total: i64) {
    // The old roll can still belong to rows outside this choice, even if
    // the same participant leads both rolls and gets the same total.
    let key = crate::hermetic::new_uuid().to_string();
    for &row in rows {
        let p = &mut state.participants[row];
        (p.initiative, p.shared_roll) = (Some(total), Some(key.clone()));
    }
}

/// `7 +2 = 9` as `7 + 2`, for a line that has the total. A score has no die.
fn sum(roll: &str) -> String {
    let parts = roll.rsplit_once(" = ").and_then(|(sum, _)| {
        let (die, bonus) = sum.rsplit_once(' ')?;
        let sign = bonus.chars().next()?;
        Some(format!("{die} {sign} {}", &bonus[sign.len_utf8()..]))
    });
    parts.unwrap_or_else(|| "score".into())
}

/// A shared roll uses the leader's bonus. A score always uses the row's own bonus,
/// even when the whole arrival normally rolls together.
pub(super) fn initiative_blocks(
    state: &State,
    rows: impl IntoIterator<Item = usize>,
    grouping: Grouping,
    by: impl Fn(&Participant) -> start::InitiativeBy,
) -> Vec<Vec<usize>> {
    #[derive(PartialEq)]
    enum Key {
        Roll(String),
        Score(String, Option<i64>),
    }
    let mut blocks: Vec<(Key, Vec<usize>)> = Vec::new();
    for row in rows {
        let p = &state.participants[row];
        let key = match by(p) {
            start::InitiativeBy::Roll => Key::Roll(roll_key(p, grouping)),
            start::InitiativeBy::Score => {
                Key::Score(roll_key(p, Grouping::Identical), p.initiative_bonus)
            }
        };
        match blocks.iter_mut().find(|(other, _)| *other == key) {
            Some((_, block)) => block.push(row),
            None => blocks.push((key, vec![row])),
        }
    }
    blocks.into_iter().map(|(_, rows)| rows).collect()
}

pub(super) fn roll_blocks(
    state: &mut State,
    rows: impl IntoIterator<Item = usize>,
    grouping: Grouping,
) -> Result<String, String> {
    let blocks = initiative_blocks(state, rows, grouping, |p| p.initiative_by);
    let mut lines = Vec::new();
    for block in blocks {
        let names = block.iter().map(|row| &state.participants[*row]);
        let names: Vec<_> = names.map(Participant::shown_name).collect();
        let leader = &state.participants[block[0]];
        let bonus = leader.initiative_bonus;
        let bonus = bonus.ok_or_else(|| {
            let name = leader.shown_name();
            let help = if state.has(block[0]) {
                "Set one in Edit before rolling NPCs."
            } else {
                "Type a total in Add to fight."
            };
            format!("{name} has no initiative bonus. {help}")
        })?;
        let (total, words) = if leader.initiative_by == start::InitiativeBy::Score {
            let total = start::score(bonus);
            (total, format!("score {total}"))
        } else {
            let mode = leader.initiative_mode;
            let (die, total) = roll_initiative(&mut state.random, bonus, mode)?;
            let bonus = crate::design::signed(bonus);
            (total, format!("{die} {bonus} = {total}"))
        };
        give_total(state, &block, total);
        lines.push(format!("{}: {words}", names.join(", ")));
    }
    Ok(lines.join("; "))
}

/// Before an arrival has row keys, the form can use its member positions.
pub(super) fn arrival_key<'a>(
    grouping: Grouping,
    side: &'a str,
    instance: &'a str,
    member: &'a str,
) -> &'a str {
    match grouping {
        Grouping::Identical | Grouping::Explicit => instance,
        Grouping::Individual => member,
        Grouping::BySide => side,
    }
}

fn roll_key(p: &Participant, grouping: Grouping) -> String {
    match (grouping, &p.added_from) {
        (_, Some(added)) => arrival_key(grouping, &p.side, &added.instance, &p.key).to_owned(),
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

pub(super) fn same_roll(a: &Participant, b: &Participant) -> bool {
    a.shared_roll.is_some() && a.shared_roll == b.shared_roll && a.initiative == b.initiative
}

pub(super) fn roll_block_first(state: &State, index: usize) -> usize {
    let rows = &state.participants;
    let same = |i: &usize| rows[*i].takes_turns() && same_roll(&rows[index], &rows[*i]);
    let mut order = state.order.iter().copied();
    order.find(|i| *i == index || same(i)).unwrap_or(index)
}

/// The last step appended these rows. Each player has a separate roll, but the
/// offer moves all the arrivals with the first tied total.
pub(super) fn tied_arrivals(rows: &[Participant], first: usize) -> impl Fn(&usize) -> bool + '_ {
    move |&i| i >= first && rows[i].initiative == rows[first].initiative
}

fn move_arrival(next: &mut State, first: usize, before: usize) -> Result<Did, String> {
    let rows = &next.participants;
    let total = rows.get(first).map(|p| p.initiative);
    let tied = before < first && total == Some(rows[before].initiative);
    if !tied || !rows[before].present || next.moves_after_turn() == Some(before) {
        return Err("Choose a present participant with the same initiative.".into());
    }
    let arrival = &rows[first];
    let from = arrival
        .added_from
        .as_ref()
        .ok_or("This arrival is no longer here.")?;
    let before = roll_block_first(next, before);
    let current = (next.phase == Phase::Running).then(|| next.order[next.cursor]);
    let moves = tied_arrivals(rows, first);
    let (members, mut order): (Vec<_>, Vec<_>) = next.order.iter().copied().partition(moves);
    let who = if from.group.is_empty() {
        let names: Vec<_> = members.iter().map(|&i| rows[i].name.as_str()).collect();
        splat_campaign::name_list(&names)
    } else {
        format!("{} ({})", from.group, arrival.name)
    };
    let at = order.iter().position(|i| *i == before);
    let at = at.ok_or("This participant is no longer here.")?;
    order.splice(at..at, members);
    next.order = order;
    if let Some(at) = next.order.iter().position(|i| Some(*i) == current) {
        next.cursor = at;
    }
    let label = format!("move {who} before {}", rows[before].shown_name());
    Ok(said(label, ""))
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
    Ok(p)
}

pub(super) fn side_holder<'a>(
    state: &'a State,
    grouping: Grouping,
    side: &str,
) -> Option<&'a Participant> {
    if grouping != Grouping::BySide {
        return None;
    }
    state
        .here()
        .map(|(_, p)| p)
        .find(|p| p.npc && p.side == side && p.initiative.is_some())
}

fn group_initiative(
    state: &mut State,
    first: usize,
    total: Option<i64>,
    grouping: Grouping,
) -> Result<String, String> {
    let rows: Vec<usize> = (first..state.participants.len()).collect();
    if let Some(total) = total {
        give_total(state, &rows, total);
        return Ok(format!("Initiative {total}, entered by the DM"));
    }
    let mut words = Vec::new();
    let mut to_roll = Vec::new();
    for row in rows {
        let p = &state.participants[row];
        let held = side_holder(state, grouping, &p.side);
        let Some((total, shared)) = held.map(|p| (p.initiative, p.shared_roll.clone())) else {
            to_roll.push(row);
            continue;
        };
        let joined = format!("Joins {} at\u{a0}{}", p.side, display(total));
        if !words.contains(&joined) {
            words.push(joined);
        }
        let p = &mut state.participants[row];
        (p.initiative, p.shared_roll) = (total, shared);
    }
    if !to_roll.is_empty() {
        words.push(roll_blocks(state, to_roll, grouping)?);
    }
    Ok(words.join("; "))
}

fn join_group(
    state: &mut State,
    group: &RunGroup,
    total: Option<i64>,
    rule: &Initiative,
    how: &Joins,
    source: &str,
) -> Result<String, String> {
    let waiting = state.moves_after_turn();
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
    for p in &mut added {
        state.sides.admit(&p.side, &group.sides);
        p.added_from = Some(AddedFrom {
            group: source.to_owned(),
            instance: instance.clone(),
            round: state.round,
            group_id: group.id,
        });
        if let Joins::Member(carry) = how {
            let given = p.follow(carry, &mut p.mark(CarryHp::Both));
            given.iter().for_each(|given| p.take_hp(given));
        }
        p.follow_rule(rule);
    }
    state.participants.extend(added);
    let initiative = match how {
        // Before round 1 the players say their totals.
        Joins::Member(_) if total.is_none() && state.phase == Phase::Setup => {
            "No initiative yet".to_owned()
        }
        Joins::Member(_) => group_initiative(state, first, total, Grouping::Individual)?,
        _ => group_initiative(state, first, total, rule.grouping)?,
    };
    for index in first..state.participants.len() {
        state.enter(index, rule.roster_ties, waiting);
    }
    if state.phase == Phase::Setup {
        state.sort_initiative(rule.roster_ties);
    }
    Ok(initiative)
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
            copy.key = key.unwrap_or(first);
            made.push(copy);
        }
    }
    made
}

/// Effect text folds spaces before it looks up a turn. Reserve the same names
/// when numbering a new roster and when more creatures join it.
fn turn_name(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub(super) fn number_added(existing: &[Participant], added: &mut [Participant]) {
    let number = |name: &str, base: &str| -> Option<u64> {
        if name == base {
            return Some(1);
        }
        let number = name.strip_prefix(base)?.strip_prefix(' ')?;
        number.parse::<u32>().ok().map(u64::from)
    };
    let existing: HashSet<_> = existing.iter().map(|p| turn_name(&p.name)).collect();
    let mut used = existing.clone();
    let bases: Vec<_> = added.iter().map(|p| turn_name(&p.name)).collect();
    for (at, p) in added.iter_mut().enumerate() {
        let base = &bases[at];
        let taken = existing
            .iter()
            .filter_map(|other| number(other, base))
            .max();
        let given = bases[..=at].iter().filter(|name| *name == base).count() as u64;
        let alone = taken.is_none() && bases.iter().filter(|name| *name == base).count() == 1;
        if alone && used.insert(base.clone()) {
            continue;
        }
        let mut names = (taken.unwrap_or(0) + given..).map(|n| format!("{} {n}", p.name));
        if let Some(name) = names.find(|name| used.insert(turn_name(name))) {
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
