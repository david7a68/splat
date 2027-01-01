//! One act of the fight as an Undo step: what it changed, before and after.
use super::*;

/// Each pair is before the act and after it.
#[derive(Clone, Default)]
pub(super) struct Step {
    /// The row whose setup total this step typed.
    pub typed: Option<usize>,
    /// Only the inputs this step consumed in Add to fight.
    pub arrival: ad_hoc::ArrivalInput,
    /// Its act and its creature ([`command::StepWords`]).
    pub short: [String; 2],
    pub cast: Option<rolling::Cast>,
    /// The attacks and saves whose spell is cast while this step stands.
    pub spells: Vec<u64>,
    /// Applying several amounts can spend uses of several actions together.
    pub used: Vec<rolling::Usage>,
    /// What the DM chose for the armed action before this step. Undo gives it back.
    pub chosen: Vec<rolling::Chosen>,
    /// The numbers that this step applied. Undo gives them back.
    pub numbers: dock::Applied,
    /// A turn starts with this act. Its creature can be the one that had the turn before it.
    pub starts_turn: bool,
    pub file: Option<Arc<[u8]>>,
    /// The rows that the act changed or added.
    pub rows: BTreeMap<usize, [Option<Participant>; 2]>,
    /// Where the act's lines start in the Log, and the lines.
    pub log: (usize, Vec<String>),
    /// The rest, with no rows and no Log. Only what differs is the act's.
    pub rest: [State; 2],
}

/// Whose turn it is, and in which round.
pub(super) fn turn(state: &State) -> (Phase, u64, Option<usize>) {
    let row = (state.phase != Phase::Setup).then(|| state.order[state.cursor]);
    (state.phase.clone(), state.round, row)
}

impl Step {
    pub fn between(mut before: State, mut after: State) -> Self {
        let mut was = std::mem::take(&mut before.participants).into_iter();
        let rows = std::mem::take(&mut after.participants).into_iter();
        let rows = rows.map(|now| [was.next(), Some(now)]).enumerate();
        let log = std::mem::take(&mut before.log).len();
        Self {
            rows: rows.filter(|(_, [was, now])| was != now).collect(),
            log: (log, std::mem::take(&mut after.log).split_off(log)),
            rest: [before, after],
            ..Self::default()
        }
    }

    /// A roll on a table changes no row, and its result is only in this file's Log.
    pub fn only_in_log(&self) -> bool {
        self.rows.is_empty() && !self.log.1.is_empty()
    }

    /// The first row that this step added.
    pub fn added(&self) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.find(|(_, both)| both[0].is_none()).map(|(at, _)| *at)
    }

    pub(super) fn turned(&self) -> bool {
        turn(&self.rest[0]) != turn(&self.rest[1])
    }

    /// Whether the act changed whose turn it is, the order of the turns, or what they come from:
    /// a total, who is present or who takes turns.
    pub fn turns(&self) -> bool {
        let place = |row: &Option<Participant>| {
            let place = |p: &Participant| (p.initiative, p.present, p.takes_turns());
            row.as_ref().map(place)
        };
        let mut rows = self.rows.values();
        self.turned()
            || self.rest[0].order != self.rest[1].order
            || rows.any(|[was, now]| place(was) != place(now))
    }

    /// Take the act back in this state, or do it again (`forward`). The turns are as the act left
    /// them: a step of the turns never ends alone (`Run::end_steps`).
    pub fn travel(&self, state: &mut State, forward: bool) {
        let side = usize::from(forward);
        let (from, to) = (&self.rest[1 - side], &self.rest[side]);
        let mut row = turn(state).2;
        for (&at, both) in &self.rows {
            match (both[side].clone(), state.participants.get_mut(at)) {
                (Some(mut p), Some(now)) => {
                    // What the sheet confirmed is no part of the act.
                    p.combat_values = std::mem::take(&mut now.combat_values);
                    *now = p;
                }
                (Some(p), None) => state.participants.push(p),
                (None, _) => state.participants.truncate(at),
            }
        }
        if self.turned() {
            (state.phase, state.round, row) = turn(to);
        }
        if from.order != to.order {
            state.order.clone_from(&to.order);
        }
        let at = state.order.iter().position(|at| Some(*at) == row);
        state.cursor = at.unwrap_or(0);
        macro_rules! put {
            ($($field:ident)*) => {$(
                // A value that something else changed since the act stays.
                if state.$field == from.$field {
                    state.$field.clone_from(&to.$field);
                }
            )*};
        }
        put!(count said sides random loot last_change);
        if self.turned() {
            state.turn_counters.clone_from(&to.turn_counters);
        } else if let (Some(from), Some(to), Some(now)) = (
            &from.turn_counters,
            &to.turn_counters,
            &mut state.turn_counters,
        ) {
            // A sheet update can end an unrelated step while its charge still stands.
            for key in from.paid.difference(&to.paid) {
                now.paid.remove(key);
            }
            now.paid.extend(to.paid.difference(&from.paid).cloned());
        }
        let (at, lines) = &self.log;
        let gone = if forward { 0 } else { lines.len() };
        let new = lines.iter().filter(|_| forward).cloned();
        state.log.splice(*at..at + gone, new);
    }
}
