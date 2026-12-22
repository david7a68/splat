//! One act of the fight as an Undo step: what it changed, before and after.
use super::*;

/// Each pair is before the act and after it.
#[derive(Clone, Default)]
pub(super) struct Step {
    pub label: String,
    pub id: u64,
    /// The row whose setup total this step typed.
    pub typed: Option<usize>,
    pub cast: Option<rolling::Cast>,
    pub file: Option<Arc<[u8]>>,
    /// The rows that the act changed or added.
    pub rows: BTreeMap<usize, [Option<Participant>; 2]>,
    /// Where the act's lines start in the Log, and the lines.
    pub log: (usize, Vec<String>),
    /// The rest, with no rows and no Log. Only what differs is the act's.
    pub rest: [State; 2],
    /// The row that waits, after the act, for the end of its turn to move.
    pub waits: Option<usize>,
}

fn turn(state: &State) -> (Phase, u64, Option<usize>) {
    let row = (state.phase != Phase::Setup).then(|| state.order[state.cursor]);
    (state.phase.clone(), state.round, row)
}

impl Step {
    pub fn between(mut before: State, mut after: State) -> Self {
        let waits = after.moves_after_turn();
        let mut was = std::mem::take(&mut before.participants).into_iter();
        let rows = std::mem::take(&mut after.participants).into_iter();
        let rows = rows.map(|now| [was.next(), Some(now)]).enumerate();
        let log = std::mem::take(&mut before.log).len();
        Self {
            rows: rows.filter(|(_, [was, now])| was != now).collect(),
            log: (log, std::mem::take(&mut after.log).split_off(log)),
            rest: [before, after],
            waits,
            ..Self::default()
        }
    }

    /// The first row that this step added.
    pub fn added(&self) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.find(|(_, both)| both[0].is_none()).map(|(at, _)| *at)
    }

    /// If the act changed the turn: whether the phase changed too, and whose turn it became.
    pub fn turned(&self) -> Option<(bool, Option<usize>)> {
        let [was, now] = [turn(&self.rest[0]), turn(&self.rest[1])];
        (was != now).then(|| (was.0 != now.0, now.2))
    }

    /// Whether the act changed the order of the turns or a total, which the order comes from.
    pub fn orders(&self) -> bool {
        let mut rows = self.rows.values();
        self.rest[0].order != self.rest[1].order
            || rows.any(|[was, now]| {
                was.as_ref().map(|p| p.initiative) != now.as_ref().map(|p| p.initiative)
            })
    }

    /// Take the act back in this state, or do it again (`forward`). Of the steps that order the
    /// turns only the newest one goes (`Run::end_steps`), so the order is as the act left it.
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
        if self.turned().is_some() {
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
        put!(sides random loot last_change roll_results);
        let (at, lines) = &self.log;
        let gone = if forward { 0 } else { lines.len() };
        let new = lines.iter().filter(|_| forward).cloned();
        state.log.splice(*at..at + gone, new);
    }

    /// Whether its Undo would take back a part of what a later act left on these rows and the turn.
    pub fn is_under(&self, rows: &BTreeSet<usize>, turn: Option<usize>) -> bool {
        let last = rows.last().copied().max(turn);
        self.added().is_some_and(|first| last >= Some(first))
            || (turn.is_some() && self.turned().is_some())
            || self.rows.keys().any(|row| rows.contains(row))
    }
}
