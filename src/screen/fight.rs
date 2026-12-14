//! What the run tile says of the open fight's sides: one line for each side, in the order the
//! sides first appear, by its name on screen, with its count and its HP states
//! (`Party 4 · 1 bloodied`).
use crate::design::{HpState, hp_state};

/// One combatant as the side lines count it: its side, its HP and maximum, and whether it is in
/// the fight now.
pub struct Combatant<'a> {
    pub side: &'a str,
    pub hp: Option<i64>,
    pub max_hp: Option<i64>,
    pub present: bool,
}

/// The side lines of `combatants`: every side that has one in the fight now.
pub fn side_lines<'a>(combatants: impl IntoIterator<Item = Combatant<'a>>) -> Vec<String> {
    let mut sides: Vec<(&str, usize, usize, usize)> = Vec::new();
    for combatant in combatants.into_iter().filter(|c| c.present) {
        let at = match sides.iter().position(|side| side.0 == combatant.side) {
            Some(at) => at,
            None => {
                sides.push((combatant.side, 0, 0, 0));
                sides.len() - 1
            }
        };
        let side = &mut sides[at];
        side.1 += 1;
        match hp_state(combatant.hp, combatant.max_hp) {
            HpState::Bloodied => side.2 += 1,
            HpState::Zero => side.3 += 1,
            _ => {}
        }
    }
    sides
        .into_iter()
        .map(|(side, count, bloodied, zero)| {
            let mut line = format!("{} {count}", crate::design::reader::human_label(side));
            if bloodied > 0 {
                line.push_str(&format!(" · {bloodied} bloodied"));
            }
            if zero > 0 {
                line.push_str(&format!(" · {zero} at 0 HP"));
            }
            line
        })
        .collect()
}

/// The side lines of the open run.
pub fn of_run(run: &crate::encounter_run::Run) -> Vec<String> {
    side_lines(run.state().participants.iter().map(|p| Combatant {
        side: &p.side,
        hp: p.hp(),
        max_hp: p.max_hp,
        present: p.present,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_side_has_its_count_and_hp_states() {
        let c = |side, hp, max_hp, present| Combatant {
            side,
            hp: Some(hp),
            max_hp: Some(max_hp),
            present,
        };
        let lines = side_lines([
            c("party", 30, 30, true),
            c("river_raiders", 4, 10, true),
            c("party", 10, 30, true),
            c("river_raiders", 0, 10, true),
            c("party", 20, 30, true),
            c("river_raiders", 10, 10, false),
            c("river_raiders", 3, 10, true),
        ]);
        assert_eq!(
            lines,
            [
                "Party 3 · 1 bloodied",
                "River raiders 3 · 2 bloodied · 1 at 0 HP"
            ]
        );
    }
}
