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
    /// The row that waits for the end of its turn to move.
    pub waits: [Option<usize>; 2],
    /// Whether the DM settled a tie.
    pub settled: [bool; 2],
}

/// Whether a tie stands against the roster, as the DM can settle it.
fn settled(state: &State) -> bool {
    let total = |row: usize| state.participants[row].initiative;
    let mut rows = state.order.iter().enumerate();
    rows.any(|(at, row)| {
        let mut above = state.order[..at].iter();
        above.any(|other| other > row && total(*other) == total(*row))
    })
}

fn turn(state: &State) -> (Phase, u64, Option<usize>) {
    let row = (state.phase != Phase::Setup).then(|| state.order[state.cursor]);
    (state.phase.clone(), state.round, row)
}

impl Step {
    pub fn between(mut before: State, mut after: State) -> Self {
        let waits = [before.moves_after_turn(), after.moves_after_turn()];
        let settled = [settled(&before), settled(&after)];
        let mut was = std::mem::take(&mut before.participants).into_iter();
        let rows = std::mem::take(&mut after.participants).into_iter();
        let rows = rows.map(|now| [was.next(), Some(now)]).enumerate();
        let log = std::mem::take(&mut before.log).len();
        Self {
            rows: rows.filter(|(_, [was, now])| was != now).collect(),
            log: (log, std::mem::take(&mut after.log).split_off(log)),
            rest: [before, after],
            waits,
            settled,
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

    /// Take the act back in this state, or do it again (`forward`).
    pub fn travel(&self, state: &mut State, roster_ties: bool, forward: bool) {
        let side = usize::from(forward);
        let (from, to) = (&self.rest[1 - side], &self.rest[side]);
        let waits = self.waits[side].or(state.moves_after_turn());
        let current = turn(state).2;
        let roster_ties = roster_ties && !settled(state) && !self.settled[side];
        let mut placed = BTreeSet::new();
        for (&at, both) in &self.rows {
            let [was, now] = [0, 1].map(|side| both[side].as_ref().map(|p| p.initiative));
            placed.extend((was != now).then_some(at));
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
        let mut row = current;
        if self.turned().is_some() {
            (state.phase, state.round, row) = turn(to);
        }
        let moved = from.order != to.order;
        if moved || !placed.is_empty() || row != current {
            // The act's own rows go back beside the rows that they stood after.
            let own = |row: &usize| placed.contains(row) || (moved && placed.is_empty());
            let mut ties = std::mem::take(&mut state.order);
            ties.retain(|row| !own(row));
            for (at, &row) in to.order.iter().enumerate().filter(|(_, row)| own(row)) {
                let mut above = to.order[..at].iter().rev();
                let above = above.find_map(|row| ties.iter().position(|other| other == row));
                ties.insert(above.map_or(0, |at| at + 1), row);
            }
            state.stand(ties, roster_ties, waits.filter(|_| waits == row));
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
