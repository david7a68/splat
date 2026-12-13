//! All permutations of three participants, the smallest fight with a row
//! on either side of the actor. Totals include missing initiative and all i64s.
//! These are the same moves the app uses, independent of saved files and GPUI.
#[path = "../crates/campaign/src/encounter_run/turns.rs"]
mod turns;
use turns::Ranks;

type Order = [usize; 3];
type Totals = [Option<i64>; 3];

fn lineup() -> (Order, usize) {
    let order: Order = kani::any();
    for row in 0..3 {
        kani::assume(order.contains(&row));
    }
    let cursor = kani::any();
    kani::assume(cursor < 3);
    (order, cursor)
}

fn position(order: Order, row: usize) -> usize {
    order.iter().position(|&i| i == row).unwrap()
}

fn others([a, b, c]: Order, row: usize) -> (usize, usize) {
    if a == row {
        (b, c)
    } else if b == row {
        (a, c)
    } else {
        (a, b)
    }
}

/// Even a hand-ordered tie is in place. Only the neighbouring totals matter.
fn waiting(order: Order, cursor: usize, totals: Totals) -> bool {
    let [a, b, c] = order.map(|i| totals[i]);
    match cursor {
        0 => a < b,
        1 => a < b || b < c,
        _ => b < c,
    }
}

/// Someone who must move goes just before the first lower rank. For a
/// correction the current actor may already be waiting for a different place.
fn destination(
    order: Order,
    row: usize,
    totals: Totals,
    roster: bool,
    skip: Option<usize>,
) -> usize {
    let outranks = |i: usize| {
        Some(i) != skip
            && (totals[row] > totals[i] || (roster && totals[row] == totals[i] && row < i))
    };
    let (a, b) = others(order, row);
    if outranks(a) {
        0
    } else if outranks(b) {
        1
    } else {
        2
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn corrections_keep_the_actor_and_respect_ties_and_pending_moves() {
    let (mut order, mut cursor) = lineup();
    let before = order;
    let actor = order[cursor];
    let row = kani::any();
    kani::assume(row < 3);
    let totals: Totals = kani::any();
    let total: i64 = kani::any();
    let roster = kani::any();
    let ranks = Ranks {
        total: |i: usize| totals[i],
        roster_ties: roster,
    };
    let skip = waiting(before, cursor, totals).then_some(actor);
    ranks.correct(&mut order, &mut cursor, row, total);
    assert_eq!(order[cursor], actor);
    assert_eq!(others(order, row), others(before, row));
    let old = position(before, row);
    let new = position(order, row);
    if row == actor {
        assert_eq!(new, old);
        return;
    }
    // Compare the new total with the closest remaining row on each side.
    let mut updated = totals;
    updated[row] = Some(total);
    let mut fits = true;
    for (at, i) in before.iter().copied().enumerate() {
        if i == row || Some(i) == skip {
            continue;
        }
        if at.abs_diff(old) == 2 && Some(before[1]) != skip {
            continue;
        }
        if at < old {
            fits &= totals[i] > Some(total) || (totals[i] == Some(total) && (!roster || i < row));
        } else {
            fits &= totals[i] < Some(total) || (totals[i] == Some(total) && (!roster || i > row));
        }
    }
    if fits {
        assert_eq!(new, old);
    } else {
        assert_eq!(new, destination(before, row, updated, roster, skip));
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn next_turn_follows_the_remaining_present_rows_or_wraps_once() {
    let (mut order, mut cursor) = lineup();
    let before = order;
    let old = cursor;
    let actor = order[cursor];
    let start: u64 = kani::any();
    let mut round = start;
    let totals: Totals = kani::any();
    let present: [bool; 3] = kani::any();
    let roster = kani::any();
    let ranks = Ranks {
        total: |i: usize| totals[i],
        roster_ties: roster,
    };
    let place =
        waiting(before, old, totals).then(|| destination(before, actor, totals, roster, None));
    assert_eq!(ranks.after_turn(&order, cursor), place);
    let result = ranks.advance(&mut order, &mut cursor, &mut round, |i| present[i]);
    // Only an actor who delays gets another turn among those who have already acted.
    let due = |i: usize| {
        present[i]
            && (position(before, i) > old || (i == actor && place.is_some_and(|at| at > old)))
    };
    let wrap = !(0..3).any(due);
    let empty = !present.iter().any(|&p| p);
    if empty || (wrap && start == u64::MAX) {
        assert!(result.is_err());
        assert_eq!(round, start);
        assert_eq!(cursor, old);
        for i in 0..3 {
            assert_eq!(order[i], before[i]);
        }
        return;
    }
    assert!(result.is_ok());
    assert_eq!(round, start + u64::from(wrap));
    assert_eq!(position(order, actor), place.unwrap_or(old));
    assert_eq!(others(order, actor), others(before, actor));
    let eligible = |i: usize| if wrap { present[i] } else { due(i) };
    assert!(eligible(order[cursor]));
    for i in 0..cursor {
        assert!(!eligible(order[i]));
    }
}

/// Three participants join three already in play. In roster order, equal
/// totals preserve both the old rows and the sequence of new ones.
#[kani::proof]
#[kani::unwind(8)]
fn arrivals_keep_the_turn_and_join_in_stable_rank_order() {
    let mut order = [0, 1, 2, 3, 4, 5];
    let actor: usize = kani::any();
    kani::assume(actor < 3);
    let mut cursor = actor;
    let totals: [Option<i64>; 6] = kani::any();
    let pending = waiting([0, 1, 2], actor, [totals[0], totals[1], totals[2]]).then_some(actor);
    // Only the active row may be awaiting a move in this sorted roster.
    let (a, b) = others([0, 1, 2], actor);
    kani::assume(totals[a] >= totals[b]);
    let ranks = Ranks {
        total: |i: usize| totals[i],
        roster_ties: kani::any(),
    };
    ranks.arrivals(&mut order, &mut cursor, 3);
    assert_eq!(order[cursor], actor);

    let i: usize = kani::any();
    let j: usize = kani::any();
    kani::assume(i < j && j < 6);
    let at = |row| order.iter().position(|&r| r == row).unwrap();
    let first = at(i);
    let second = at(j);
    if j < 3 {
        assert!(first < second);
    }
    if Some(i) != pending && Some(j) != pending {
        assert_eq!(first < second, totals[i] >= totals[j]);
    } else if j >= 3 {
        // An arrival passes the waiting actor only if it also passes the
        // original participant immediately before that actor.
        assert_eq!(second < first, actor > 0 && totals[j] > totals[actor - 1]);
    }
}
