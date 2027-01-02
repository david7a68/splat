use super::super::tests::{index, index_in, on_run, play};
use super::super::tests_open::open_saved;
use super::*;
use crate::encounter_run::{Command, Condition, Run};
use crate::fixtures::{RUN_20, Seed};
use crate::gui::harness::Shell;
use gpui::{Window, px};

/// The widest numbers and the most states of one row, in lists of some widths.
#[test]
fn a_row_counts_each_state_that_does_not_show() {
    let mut shell = Shell::small("run-roster-counts", Seed::LargeRosters);
    open_saved(&mut shell, RUN_20);
    shell.update(|root, window, _| {
        let run = root.app.encounters.run().unwrap();
        let p = &run.rows()[0];
        let scale = Plan::new(run, &[0], 560.0, 540.0, window).scale;
        let names = ["Blinded", "Incapacitated"];
        let conditions = || names.map(|name| condition_parts(p, &Condition::read(name), false));
        let [first, second] = conditions();
        let full = |part: &Part| part.width(scale, window);
        let short = |part: &Part, words| part.width_as(words, scale, window);
        let room = full(&first[0]) + short(&second[0], "Incap.") - dot(scale, window);
        let both = full(&first[0]) + full(&second[0]) - dot(scale, window);
        assert!(room < both);
        for extra in 0..=(f32::from(both - room) as usize) {
            let width = room + px(extra as f32);
            let mut states = States::default();
            states.conditions = conditions().into();
            let (parts, ..) = states.fitted(p, width, scale, window);
            let last = if width < both {
                "Incap."
            } else {
                "Incapacitated"
            };
            let words = Vec::from_iter(parts.iter().map(|part| part.words.as_str()));
            assert_eq!(words, ["Blinded", last], "{width:?}");
            for (part, name) in parts.iter().zip(names) {
                assert_eq!(part.press.as_ref().unwrap().0, format!("Rule: {name}"));
            }
        }
    });
    // A hero can have the open save of an attack too.
    for (name, attacked) in [("Cinder Wolf 1", false), ("Sable Harrowgate", true)] {
        let row = index(&mut shell, name);
        on_run(&mut shell, |run| {
            run.fixture_state().participants[row].mark_concentration(true);
        });
        // The save is open, and the row shows no change.
        play(&mut shell, Command::Damage(row, 1));
        play(&mut shell, Command::Note(row + 1, format!("After {name}")));
        if attacked {
            on_run(&mut shell, |run| {
                run.select(index_in(run, "Ember Cultist 1"));
                run.arm_by_number(2);
                run.row_click(row, None);
                assert!(run.save_open(row));
            });
        }
        // One update, because each one draws the page.
        let (hidden, wrong) = shell.update(|root, window, _| {
            counts(
                root.app.encounters.run_mut().unwrap(),
                row,
                attacked,
                window,
            )
        });
        assert!(hidden > 500, "{hidden} rows of {name} hide a state");
        let count = wrong.len();
        assert!(
            wrong.is_empty(),
            "{name}, {count} wrong:\n{}",
            wrong.join("\n")
        );
    }
}

/// How many rows hide a state, and those that do not say so.
fn counts(run: &mut Run, row: usize, attacked: bool, window: &Window) -> (usize, Vec<String>) {
    let names = ["Prone", "Blinded", "Poisoned", "Restrained"];
    let saved = run.rows()[row].clone();
    // A list without the column for passive Perception, and one with it.
    let others = run.state().listed().into_iter().filter(|at| *at != row);
    let others = others.partition(|at| perception(&run.rows()[*at]).is_none());
    let (unknown, known): (Vec<_>, Vec<_>) = others;
    let orders = [unknown, known].map(|rows| {
        let rows = rows.into_iter().take(5).chain([row]);
        Vec::from_iter(rows)
    });
    let plans = |run: &Run| {
        let plans = orders.iter().flat_map(|order| {
            let widths = [430.0, 441.0, 500.0, 560.0, 620.0, 900.0].into_iter();
            widths.map(|width| (width, Plan::new(run, order, width, 540.0, window)))
        });
        Vec::from_iter(plans)
    };
    let (mut hidden, mut wrong) = (0, Vec::new());
    for step in 0..3 * 3 * 2 * 2 * 2 * 6 {
        let mut at = step;
        let mut pick = |count: usize| {
            let picked = at % count;
            at /= count;
            picked
        };
        let hp = [22, 128, 1000][pick(3)];
        let temp = [0, 12, 120][pick(3)];
        let (save, total, note) = (pick(2) == 0, pick(2) == 0, pick(2) == 0);
        let conditions = [0, 1, 2, 4, 8, 13][pick(6)];
        let p = &mut run.fixture_state().participants[row];
        *p = saved.clone();
        p.set_health(Some(hp - 1), Some(hp)).unwrap();
        p.temporary_hp = temp;
        p.initiative = p.initiative.filter(|_| total);
        p.notes = if note { "Holds the bridge" } else { "" }.into();
        if !save {
            p.mark_concentration(false);
        }
        let given = (0..conditions).map(|at| match names.get(at) {
            Some(name) => Condition::read(name),
            None => Condition::read(&format!("Mark {at}")),
        });
        p.conditions = given.collect();
        let before = plans(run);
        for (width, plan) in &before {
            let (_, room) = plan.room(run, row, window);
            let states = States::new(run, row);
            let first = states.first.iter().filter(|part| !part.said).count();
            let want = first + conditions;
            let (parts, ..) = states.fitted(&run.rows()[row], px(room), plan.scale, window);
            let words = Vec::from_iter(parts.iter().map(|part| part.words.as_str()));
            let count = words.iter().find_map(|words| {
                let count = words.strip_prefix('+').or(words.strip_suffix(" more"));
                count?.parse::<usize>().ok()
            });
            let waits = |words: &&str| {
                let waits = ["DC ", "Save DC ", "No initiative", "Failed", "Saved"];
                waits.iter().any(|start| words.starts_with(start))
            };
            let is_state = |words: &&&str| {
                waits(words)
                    || words.starts_with("Mark ")
                    || names.contains(words)
                    || ["Blind", "Pois.", "Rstr."].contains(words)
            };
            let shown = words.iter().filter(is_state).count();
            hidden += usize::from(shown < want);
            // An answer can stand in one group with the word before it.
            let told = match attacked {
                true => shown == want || count.is_some(),
                false => shown + count.unwrap_or(0) == want,
            };
            // What waits stands beside the count, until the names have no more room to give.
            let waiting = words.iter().filter(|words| waits(words)).count();
            if !told || (plan.name > 72.0 && !attacked && waiting < first) {
                let (pp, name) = (plan.perception, plan.name);
                wrong.push(format!(
                    "{width} px, PP {pp}, {hp} HP, +{temp}, {want} states: {words:?} in {room}, name {name}"
                ));
            }
        }
        // The change that a hit shows moves no name.
        if temp == 0 {
            run.run_command(Command::Damage(row, 1));
            assert!(run.hp_change(row).is_some());
            for ((width, was), (_, now)) in before.iter().zip(plans(run)) {
                if was.name != now.name {
                    wrong.push(format!("{width} px, {hp} HP: a hit moves the names"));
                }
            }
            run.run_command(Command::Note(row + 1, format!("After {step}")));
        }
    }
    (hidden, wrong)
}
