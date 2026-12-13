//! Initiative changes move one row at a time. The order contains each roster index once.
//! A change to the current row takes effect at the end of its turn.
use std::cmp::Reverse;

pub(super) struct Ranks<F> {
    pub total: F,
    pub roster_ties: bool,
}

impl<F: Fn(usize) -> Option<i64>> Ranks<F> {
    /// Earlier turns have smaller keys. A missing total comes last.
    pub fn key(&self, row: usize) -> (Reverse<Option<i64>>, usize) {
        (
            Reverse((self.total)(row)),
            if self.roster_ties { row } else { 0 },
        )
    }

    /// Only a different total can delay the current row. A tie may have been
    /// ordered by hand, even if the campaign now uses roster order.
    fn waiting(&self, order: &[usize], cursor: usize) -> Option<usize> {
        let row = order[cursor];
        let total = (self.total)(row);
        let higher = cursor > 0 && total > (self.total)(order[cursor - 1]);
        let lower = cursor + 1 < order.len() && total < (self.total)(order[cursor + 1]);
        (higher || lower).then_some(row)
    }

    /// The first lower rank after taking out the moving row. Leave a waiting
    /// row in the order, but do not use its new total to place another row.
    fn destination(&self, order: &[usize], at: usize, waiting: Option<usize>) -> usize {
        let key = self.key(order[at]);
        order
            .iter()
            .copied()
            .filter(|&row| row != order[at])
            .position(|row| Some(row) != waiting && key < self.key(row))
            .unwrap_or(order.len() - 1)
    }

    /// Place a new arrival or a corrected total without changing whose turn it is.
    fn place(&self, order: &mut [usize], cursor: &mut usize, at: usize, waiting: Option<usize>) {
        let current = order[*cursor];
        let to = self.destination(order, at, waiting);
        shift(order, at, to);
        *cursor = order.iter().position(|&row| row == current).unwrap();
    }

    /// The new rows start at the end. Each takes its place among those already
    /// in the fight, including earlier members of the same arrival.
    pub fn arrivals(&self, order: &mut [usize], cursor: &mut usize, first: usize) {
        let waiting = self.waiting(&order[..first], *cursor);
        for at in first..order.len() {
            self.place(&mut order[..=at], cursor, at, waiting);
        }
    }

    pub fn correct(&self, order: &mut [usize], cursor: &mut usize, row: usize, total: i64) {
        if order[*cursor] == row {
            return;
        }
        // Read this before changing a neighbour's total.
        let waiting = self.waiting(order, *cursor);
        let at = order.iter().position(|&i| i == row).unwrap();
        let new = Ranks {
            total: |i| {
                if i == row {
                    Some(total)
                } else {
                    (self.total)(i)
                }
            },
            roster_ties: self.roster_ties,
        };
        let other = |i: &&usize| Some(**i) != waiting;
        let previous = order[..at].iter().rfind(other);
        let next = order[at + 1..].iter().find(other);
        // Leave a tie in its existing order whenever the new total fits.
        if previous.is_some_and(|&i| new.key(row) < new.key(i))
            || next.is_some_and(|&i| new.key(i) < new.key(row))
        {
            new.place(order, cursor, at, waiting);
        }
    }

    pub fn after_turn(&self, order: &[usize], cursor: usize) -> Option<usize> {
        self.waiting(order, cursor)
            .map(|_| self.destination(order, cursor, None))
    }

    pub fn advance(
        &self,
        order: &mut [usize],
        cursor: &mut usize,
        round: &mut u64,
        present: impl Fn(usize) -> bool,
    ) -> Result<(), &'static str> {
        let to = self.after_turn(order, *cursor).unwrap_or(*cursor);
        // Moving down puts the old actor among the rows still to come. Moving up
        // leaves the boundary after the same number of completed turns.
        let from = if to > *cursor { *cursor } else { *cursor + 1 };
        shift(order, *cursor, to);
        let error = match next_present(order, from, present) {
            None => NOBODY_PRESENT,
            Some(at) => {
                if let Some(next) = round.checked_add(u64::from(at < from)) {
                    *round = next;
                    *cursor = at;
                    return Ok(());
                }
                "Round limit reached."
            }
        };
        shift(order, to, *cursor);
        Err(error)
    }
}

/// Search from the boundary between completed and remaining turns. An
/// earlier position means that we crossed into the next round.
pub(super) fn next_present(
    order: &[usize],
    from: usize,
    present: impl Fn(usize) -> bool,
) -> Option<usize> {
    (from..order.len())
        .chain(0..from)
        .find(|&at| present(order[at]))
}

pub const NOBODY_PRESENT: &str =
    "No participants are present. Mark one present or end the encounter.";

fn shift(order: &mut [usize], from: usize, to: usize) {
    for i in from..to {
        order.swap(i, i + 1);
    }
    for i in (to..from).rev() {
        order.swap(i, i + 1);
    }
}
