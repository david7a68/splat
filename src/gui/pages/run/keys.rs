//! The run's keys: one table ([`KEYS`]) that both the dispatch here and the Keys panel read, so
//! a key cannot exist without its row.
//!
//! Single letters work wherever no text field has the keyboard, beside Lookup or Notes too, and
//! in Amount, which takes only an amount's characters. Beside Notes, words typed with nothing
//! focused, and letters in Amount, are the note's. Enter and Shift+Enter in Amount are the
//! dock's (`dock::amount_keys`), from the same table. Every run key listener passes one gate
//! ([`listener`]): no key while a dialog or a menu is open. A key the run takes goes no further, so a
//! letter never lands in Amount.
use crate::encounter_run::dock::Press;
use crate::encounter_run::{Panel, Phase, Run};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Chord, Held, KeyRow};
use gpui::{Context, KeyDownEvent, Window};

/// What a key of the run does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunKey {
    Next,
    Damage,
    Heal,
    Undo,
    Redo,
    Select,
    KeyboardRow,
    Target,
    Half,
    RowMenu,
    Escape,
    FocusAmount,
    TypeAmount,
    Conditions,
    Effect,
    TempHp,
    Concentration,
    Absent,
    HitOffer,
    Arm,
    ArmedClick,
    AddToFight,
    RollNpcs,
    /// The app's own keys (`gui/mod.rs`), listed here so the panel names them.
    Lookup,
    BackForward,
    Notes,
    Trackers,
}

/// The run's keys, in the order the Keys panel lists them.
pub(super) const KEYS: &[KeyRow<RunKey>] = &[
    KeyRow {
        action: RunKey::Next,
        chords: &[Chord::Plain("n")],
        words: "Next turn",
    },
    KeyRow {
        action: RunKey::Damage,
        chords: &[Chord::Plain("enter")],
        words: "Damage the targets by the amount. +5 heals, \u{2212}7 damages, =20 sets HP. With an action armed and no amount, use it on the keyboard\u{2019}s row",
    },
    KeyRow {
        action: RunKey::Heal,
        chords: &[Chord::Shift("enter")],
        words: "Heal the targets by the amount",
    },
    KeyRow {
        action: RunKey::TempHp,
        chords: &[Chord::Plain("t")],
        words: "Replace temporary HP with the amount",
    },
    KeyRow {
        action: RunKey::TypeAmount,
        chords: &[Chord::Digit],
        words: "Type the amount",
    },
    KeyRow {
        action: RunKey::FocusAmount,
        chords: &[Chord::Plain("a")],
        words: "Focus the amount",
    },
    KeyRow {
        action: RunKey::Undo,
        chords: &[Chord::Plain("u"), Chord::Ctrl("z")],
        words: "Undo",
    },
    KeyRow {
        action: RunKey::Redo,
        chords: &[Chord::CtrlShift("z")],
        words: "Redo the step Undo took back",
    },
    KeyRow {
        action: RunKey::Select,
        chords: &[Chord::Plain("up"), Chord::Plain("down")],
        words: "Select another row",
    },
    KeyRow {
        action: RunKey::KeyboardRow,
        chords: &[Chord::Ctrl("up"), Chord::Ctrl("down")],
        words: "Move the keyboard\u{2019}s row and keep the targets",
    },
    KeyRow {
        action: RunKey::Target,
        chords: &[Chord::Plain("space"), Chord::Click(Held::Ctrl)],
        words: "Add the row to the targets of one amount, or take it back. With an action armed, Ctrl+click rolls with disadvantage",
    },
    KeyRow {
        action: RunKey::Half,
        chords: &[Chord::Plain("h")],
        words: "Half damage for the target, rounded down",
    },
    KeyRow {
        action: RunKey::RowMenu,
        chords: &[Chord::Shift("f10"), Chord::Plain("menu")],
        words: "The row\u{2019}s menu",
    },
    KeyRow {
        action: RunKey::Escape,
        chords: &[Chord::Plain("escape")],
        words: "Stop the armed action, or select the current turn again",
    },
    KeyRow {
        action: RunKey::Conditions,
        chords: &[Chord::Plain("c")],
        words: "Conditions, with the keyboard there",
    },
    KeyRow {
        action: RunKey::Concentration,
        chords: &[Chord::Shift("c")],
        words: "Mark or clear concentration",
    },
    KeyRow {
        action: RunKey::Absent,
        chords: &[Chord::Shift("a")],
        words: "Mark absent or present",
    },
    KeyRow {
        action: RunKey::Effect,
        chords: &[Chord::Plain("e")],
        words: "Effect",
    },
    KeyRow {
        action: RunKey::HitOffer,
        chords: &[Chord::Plain("i")],
        words: "If it hits: put the offered damage in the amount",
    },
    KeyRow {
        action: RunKey::Arm,
        chords: &[Chord::CtrlDigit],
        words: "Arm an action; Enter or a click uses it on a row; Escape stops",
    },
    KeyRow {
        action: RunKey::ArmedClick,
        chords: &[Chord::Click(Held::Shift)],
        words: "With an action armed, roll with advantage",
    },
    KeyRow {
        action: RunKey::AddToFight,
        chords: &[Chord::Ctrl("g")],
        words: "Add to fight",
    },
    KeyRow {
        action: RunKey::RollNpcs,
        chords: &[Chord::Ctrl("r")],
        words: "Before combat: roll NPC initiative",
    },
    KeyRow {
        action: RunKey::Lookup,
        chords: &[Chord::Ctrl("k")],
        words: "Open Lookup, or move into it when it is open. In it, Ctrl+K or Escape closes it",
    },
    KeyRow {
        action: RunKey::BackForward,
        chords: &[Chord::Alt("left"), Chord::Alt("right")],
        words: "Back and Forward: in Lookup while you are in it, else between pages",
    },
    KeyRow {
        action: RunKey::Notes,
        chords: &[Chord::Ctrl("j")],
        words: "Open or close Notes. Escape also closes them",
    },
    KeyRow {
        action: RunKey::Trackers,
        chords: &[Chord::Ctrl("t")],
        words: "Open or close Trackers",
    },
];

/// Where the keyboard is, for the run's keys.
#[derive(Clone, Copy)]
struct Place {
    /// A text field other than Amount has it: its keys are its own.
    typing: bool,
    /// Amount has it.
    in_amount: bool,
    /// The page area has it: nothing is focused.
    at_page: bool,
    /// Outside the run's page area (beside it, in Lookup): only letters and Ctrl keys.
    beside: bool,
}

/// The one gate of every run key listener: while a dialog or a kit layer (a row menu, a
/// drop-down) is open, the run takes no key, in Amount, a run field or the page, so a key
/// meant for the layer never acts on a row behind it. Every run `on_key_down` is built here.
pub(crate) fn listener(
    cx: &mut Context<SplatRoot>,
    handle: impl Fn(&mut SplatRoot, &KeyDownEvent, &mut Window, &mut Context<SplatRoot>) + 'static,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(
        move |root: &mut SplatRoot, event: &KeyDownEvent, window, cx| {
            if root.modal_open(cx) {
                return;
            }
            handle(root, event, window, cx);
        },
    )
}

/// The run page's keys.
pub(super) fn key_down(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    take_key(root, event, false, window, cx);
}

/// The run's keys while the keyboard is outside the run's page area (Lookup beside the run, a
/// panel's control): on the root, so N still moves the turn there.
pub(crate) fn side_listener(
    cx: &mut Context<SplatRoot>,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    listener(cx, side_key_down)
}

fn side_key_down(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    if root.app.page != crate::Page::Run
        || window
            .context_stack()
            .iter()
            .any(|context| context.contains("RunPage"))
    {
        return;
    }
    take_key(root, event, true, window, cx);
}

fn take_key(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    beside: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let stack = window.context_stack();
    let in_amount = stack.iter().any(|context| context.contains("RunAmount"));
    let place = Place {
        typing: kit::field::typing(window) && !in_amount,
        in_amount,
        at_page: root.focus.is_focused(window),
        beside,
    };
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx) && !keys.modifiers.shift && !keys.modifiers.alt;
    let Some(action) = kit::key_table::find(KEYS, &keys.key, keys.modifiers, ctrl) else {
        return;
    };
    let menu = take(run, action, &keys.key, place);
    match menu {
        Took::No => return,
        Took::Yes => {}
        Took::Menu(key) => {
            kit::menu::open_popup(super::roster::row_menu_id(&key), window, cx);
        }
        Took::SetupMenu(key) => {
            kit::menu::open_popup(super::setup::row_menu_id(&key), window, cx);
        }
    }
    cx.stop_propagation();
    cx.notify();
}

/// Whether the run took a key, and the row menu it opens.
#[derive(Debug, PartialEq)]
enum Took {
    No,
    Yes,
    /// Open the menu of the row with this key.
    Menu(String),
    /// Open the Setup menu of the row with this key.
    SetupMenu(String),
}

/// What the run does with a key of its table.
fn take(run: &mut Run, action: RunKey, key: &str, place: Place) -> Took {
    let ended = matches!(run.state.phase, Phase::Ended { .. });
    let setup = run.state.phase == Phase::Setup;
    // Ctrl keys a text field does not use: the run's wherever the keyboard is.
    match action {
        RunKey::AddToFight if !ended => {
            run.panel = Panel::Groups;
            run.close_lookup = true;
            return Took::Yes;
        }
        RunKey::RollNpcs if setup => {
            run.roll_npcs(run.initiative.grouping);
            return Took::Yes;
        }
        _ => {}
    }
    // Another field's keys are its own. Beside Notes, words typed with nothing focused and
    // letters in Amount are the note's.
    let note_takes = run.notes_open && (place.at_page || place.in_amount);
    if place.typing {
        return Took::No;
    }
    // Ctrl+Z is the run's only on its page, which claims it while the run runs (`page_keys`).
    // Beside it (Lookup), the key is the Undo of the scope the keyboard is in (`kit::undo_key`).
    if place.beside && matches!(action, RunKey::Undo | RunKey::Redo) && key == "z" {
        return Took::No;
    }
    // Outside the page area only letters and Ctrl keys: arrows, Enter, Space, Escape and digits
    // are the panel's own there.
    let letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
    if place.beside && !letter {
        return Took::No;
    }
    if letter && note_takes {
        return Took::No;
    }
    // Escape backs out of a footer's second step, in every phase.
    if action == RunKey::Escape && run.footer_step_open() {
        run.closing.shut();
        run.ending = false;
        run.return_focus = run.lookup_open;
        return Took::Yes;
    }
    // In setup, the row menu key opens the keyboard's row's Setup menu (`Correct…`, `Heal…`).
    if setup && action == RunKey::RowMenu {
        return run
            .state
            .participants
            .get(run.key_row())
            .map_or(Took::No, |p| Took::SetupMenu(p.key.clone()));
    }
    if run.state.phase != Phase::Running {
        return Took::No;
    }
    // Enter and Space press a focused control; they are the run's in Amount or at the page.
    let free = place.in_amount || place.at_page;
    match action {
        RunKey::Escape => {
            // A row's initiative field closes, and nothing else.
            if run.live_initiative.is_some() {
                run.live_initiative = None;
            } else if run.armed.is_some() {
                run.disarm();
            } else if let Some(current) = run.current()
                && (run.selected != current || !run.also.is_empty())
            {
                // Back to whose turn it is, after a look at someone else.
                run.select(current);
                run.panel = Panel::Reference;
            } else {
                return Took::No;
            }
        }
        RunKey::Arm => {
            if let Ok(number) = key.parse::<usize>() {
                run.arm_by_number(number);
            }
        }
        RunKey::Undo => {
            run.undo();
            run.follow_with_keyboard();
        }
        RunKey::Redo => {
            run.redo();
            run.follow_with_keyboard();
        }
        RunKey::Next => run.run_command(crate::encounter_run::Command::Next),
        RunKey::Select => run.step_selection(if key == "up" { -1 } else { 1 }),
        RunKey::KeyboardRow => run.step_key_row(if key == "up" { -1 } else { 1 }),
        RunKey::Damage | RunKey::Heal if free => run.enter(if action == RunKey::Heal {
            Press::ShiftEnter
        } else {
            Press::Enter
        }),
        RunKey::Target if free => run.toggle_key_row_target(),
        RunKey::Half => run.toggle_key_row_half(),
        RunKey::RowMenu => {
            let row = run.key_row();
            if run.row_menu_sections(row).is_empty()
                && run.asking.as_ref().is_none_or(|asking| asking.row != row)
            {
                return Took::No;
            }
            return Took::Menu(run.state.participants[row].key.clone());
        }
        RunKey::FocusAmount => run.focus_amount = true,
        RunKey::TypeAmount if !place.in_amount => {
            run.edit_amount(format!("{}{key}", run.amount));
            run.focus_amount = true;
        }
        RunKey::Conditions => run.open_conditions_tab(),
        RunKey::Effect => run.open_effect_field(),
        RunKey::TempHp => run.use_amount(Press::TempHp),
        RunKey::Concentration => {
            let row = run.selected;
            let on = run.state.participants[row].concentration;
            run.run_command(crate::encounter_run::Command::Concentration(row, !on));
        }
        RunKey::Absent => {
            let row = run.selected;
            let present = run.state.participants[row].present;
            run.run_command(crate::encounter_run::Command::Presence(row, !present));
        }
        RunKey::HitOffer if run.hit_offer().is_some() => run.take_hit_offer(),
        _ => return Took::No,
    }
    Took::Yes
}

/// The run's key table holds no chord twice, and every key action but the app's own and the
/// pointer's is dispatched here.
#[cfg(test)]
mod tests {
    use super::{KEYS, RunKey};

    #[test]
    fn no_chord_is_in_two_rows() {
        let mut seen = Vec::new();
        for row in KEYS {
            for chord in row.chords {
                assert!(!seen.contains(chord), "{chord:?} is in two rows");
                seen.push(*chord);
            }
        }
        // The panel lists the app's keys too, so the DM finds them here.
        for action in [
            RunKey::Lookup,
            RunKey::BackForward,
            RunKey::Notes,
            RunKey::Trackers,
        ] {
            assert!(KEYS.iter().any(|row| row.action == action));
        }
    }
}
