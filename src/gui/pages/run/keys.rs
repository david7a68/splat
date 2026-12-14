//! The run's keys: one table ([`KEYS`]) that both the dispatch here and the Keys panel read, so
//! a key cannot exist without its row.
//!
//! Single letters work inside the run when no text field has the keyboard, and
//! in Amount, which takes only an amount's characters. Beside Notes, words typed with nothing
//! focused, and letters in Amount, are the note's. Enter and Shift+Enter in Amount are the
//! dock's (`dock::amount_keys`), from the same table. Every run key listener passes one gate
//! ([`listener`]): no key while a dialog or a menu is open. A key the run takes goes no further, so a
//! letter never lands in Amount.
use crate::encounter_run::dock::Press;
use crate::encounter_run::{Panel, Phase, Run};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Chord, Held};
use gpui::{Context, KeyDownEvent, Window};

kit::key_table::actions! {
    pub(super) RunKey, KEYS {
        Next [Chord::Plain("n")] => "Next turn",
        Damage [Chord::Plain("enter")] =>
            "Damage the targets by the amount. +5 heals, \u{2212}7 damages, =20 sets HP. With an action armed and no amount, use it on the keyboard\u{2019}s row",
        Heal [Chord::Shift("enter")] => "Heal the targets by the amount",
        TempHp [Chord::Plain("t")] => "Replace temporary HP with the amount",
        TypeAmount [Chord::Digit, Chord::Plain("+"), Chord::Plain("-"), Chord::Plain("\u{2212}"), Chord::Plain("=")] => "Type the amount",
        FocusAmount [Chord::Plain("a")] => "Focus the amount",
        Undo [Chord::Plain("u"), Chord::Ctrl("z")] => "Undo",
        Redo [Chord::CtrlShift("z")] => "Redo the step Undo took back",
        Select [Chord::Plain("up"), Chord::Plain("down")] => "Select another row",
        KeyboardRow [Chord::Ctrl("up"), Chord::Ctrl("down")] =>
            "Move the keyboard\u{2019}s row and keep the targets",
        Target [Chord::Plain("space"), Chord::Click(Held::Ctrl)] =>
            "Add the row to the targets of one amount, or take it back. With an action armed, Ctrl+click rolls with disadvantage",
        Half [Chord::Plain("h")] => "Half damage for the target, rounded down",
        RowMenu [Chord::Shift("f10"), Chord::Plain("menu")] => "The row\u{2019}s menu",
        Escape [Chord::Plain("escape")] =>
            "Clear Amount, stop the armed action, close the panel or return to the current turn",
        Conditions [Chord::Plain("c")] => "Conditions, with the keyboard there",
        Concentration [Chord::Shift("c")] => "Mark or clear concentration",
        Cast [Chord::Plain("s")] =>
            "Cast a concentration spell that rolls nothing from the stat block; again for the next",
        Absent [Chord::Shift("a")] => "Mark absent or present",
        Effect [Chord::Plain("e")] => "Effect",
        HitOffer [Chord::Plain("i")] => "If it hits: put the offered damage in the amount",
        Arm [Chord::CtrlDigit] => "Arm an action; Enter or a click uses it on a row; Escape stops",
        ArmedClick [Chord::Click(Held::Shift)] => "With an action armed, roll with advantage",
        AddToFight [Chord::Ctrl("g")] => "Add to fight",
        RollNpcs [Chord::Ctrl("r")] => "Before combat: roll NPC initiative",
    }
}

/// The run's keys as the Keys panel shows them (`gui::keys`), before the app's keys.
pub(crate) fn sections() -> Vec<kit::key_table::Section> {
    vec![kit::key_table::Section::new("In a fight", KEYS).note(
        "Use letters in the roster or Amount. When Notes is open, typing in the page goes to Notes.",
    )]
}

/// Where the keyboard is, for the run's keys.
#[derive(Clone, Copy)]
struct Place {
    /// A text field other than Amount has it: its keys are its own.
    typing: bool,
    /// Amount has it.
    in_amount: bool,
    /// The page area has it: nothing is focused.
    at_page: bool,
    /// Outside the run's page area (beside it, in Lookup): only explicit Ctrl shortcuts.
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
            if root.modal_open(window, cx) {
                return;
            }
            handle(root, event, window, cx);
        },
    )
}

/// The two places that hear the run's keys.
#[derive(Clone, Copy)]
pub(crate) enum KeySource {
    Page,
    Beside,
}

/// The page hears its own keys. The root hears keys from beside it (such as Ctrl+G in Lookup),
/// but only while the Run is shown and the keyboard is outside the page area.
pub(crate) fn key_listener(
    cx: &mut Context<SplatRoot>,
    source: KeySource,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    listener(cx, move |root, event, window, cx| {
        take_key(root, event, source, window, cx);
    })
}

fn take_key(
    root: &mut SplatRoot,
    event: &KeyDownEvent,
    source: KeySource,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) {
    let beside = matches!(source, KeySource::Beside);
    if beside && root.app.page != crate::Page::Run {
        return;
    }
    let stack = window.context_stack();
    if beside && stack.iter().any(|context| context.contains("RunPage")) {
        return;
    }
    let in_amount = stack.iter().any(|context| context.contains("RunAmount"));
    let place = Place {
        typing: kit::field::typing(window) && !in_amount,
        in_amount,
        at_page: root.focus.is_focused(window)
            || root
                .pages
                .run
                .roster_focus
                .as_ref()
                .is_some_and(|handle| handle.is_focused(window)),
        beside,
    };
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    // The same sign can need Shift on one keyboard and a plain key on another.
    let mut modifiers = keys.modifiers;
    let key = match keys.key_char.as_deref() {
        Some(sign @ ("+" | "-" | "\u{2212}" | "=")) => {
            modifiers.shift = false;
            sign
        }
        _ => &keys.key,
    };
    let Some(action) = kit::key_table::find(KEYS, key, modifiers, ctrl) else {
        return;
    };
    let menu = take(run, action, key, place);
    match menu {
        Took::No => return,
        Took::Yes => {}
        Took::Menu(key) => {
            kit::menu::open_popup(super::roster::row_menu_id(&key), window, cx);
        }
        Took::SetupMenu(key) => {
            // Tab can focus another row without changing the selected card.
            let row = stack
                .iter()
                .rev()
                .find_map(|context| context.get(super::setup::ROW_KEY))
                .map_or(key.as_str(), |focused| focused.as_str());
            kit::menu::open_popup(super::setup::row_menu_id(row), window, cx);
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
            run.show_arrivals();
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
    // A focused control outside the fight must never forward ordinary typing,
    // navigation or its own Undo command to the roster.
    if place.typing || place.beside {
        return Took::No;
    }
    let letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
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
    if action == RunKey::Escape && run.panel == Panel::Groups && !run.hide_panel {
        run.close_arrivals();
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
    // Setup can redo the start of a fight. Results can redo loot rolls.
    if (setup || ended) && action == RunKey::Redo {
        run.redo();
        return Took::Yes;
    }
    if run.state.phase != Phase::Running {
        return Took::No;
    }
    // Arrivals owns the entire card. Never apply an amount the DM cannot see.
    if run.panel == Panel::Groups && !run.hide_panel {
        match action {
            RunKey::Damage | RunKey::Heal | RunKey::TempHp => return Took::No,
            RunKey::Effect | RunKey::TypeAmount | RunKey::FocusAmount | RunKey::Arm => {
                run.panel = Panel::Reference
            }
            _ => {}
        }
    }
    // Enter and Space press a focused control; they are the run's in Amount or at the page.
    let free = place.in_amount || place.at_page;
    match action {
        RunKey::Escape => {
            // Only the initiative field's own Escape can cancel its draft.
            if place.in_amount && !run.amount.is_empty() {
                run.edit_amount(String::new());
            } else if run.armed.is_some() {
                run.disarm();
            } else if run.panel != Panel::Reference {
                run.panel = Panel::Reference;
                run.focus_amount = true;
            } else if let Some(current) = run.current()
                && (run.selected != current
                    || !run.also.is_empty()
                    || run.keyboard_mark().is_some())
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
        // A history key leaves the keyboard where it was, so Undo, Undo, Redo, Redo work in a
        // row; only a click on the control sends it to Amount.
        RunKey::Undo => run.undo(),
        RunKey::Redo => run.redo(),
        RunKey::Next => run.run_command(crate::encounter_run::Command::Next),
        RunKey::Select => run.step_selection(if key == "up" { -1 } else { 1 }),
        RunKey::KeyboardRow => run.step_key_row(if key == "up" { -1 } else { 1 }),
        RunKey::Damage | RunKey::Heal if free => run.enter(if action == RunKey::Heal {
            Press::Heal
        } else {
            Press::Enter
        }),
        RunKey::Target if free => run.toggle_key_row_target(),
        RunKey::Half => run.toggle_key_row_half(),
        RunKey::RowMenu => {
            let row = run.key_row();
            return Took::Menu(run.state.participants[row].key.clone());
        }
        RunKey::FocusAmount => run.focus_amount = true,
        RunKey::TypeAmount if !place.in_amount => {
            // Outside the field a sign starts a fresh instruction. Appending
            // +5 to an old 3 would turn healing into 8 damage.
            let words = if key.chars().all(|c| c.is_ascii_digit()) {
                format!("{}{key}", run.amount)
            } else {
                key.to_owned()
            };
            run.edit_amount(words);
            run.focus_amount = true;
        }
        RunKey::Conditions => run.open_conditions_tab(),
        RunKey::Effect => run.open_effect_field(),
        RunKey::TempHp => run.use_amount(Press::TempHp),
        RunKey::Concentration => {
            let row = run.key_row();
            let on = run.state.participants[row].concentrates();
            run.run_command(crate::encounter_run::Command::Concentration(row, !on));
        }
        RunKey::Cast => {
            if !run.cast_next() {
                return Took::No;
            }
        }
        RunKey::Absent => {
            let row = run.key_row();
            let present = run.state.participants[row].present;
            run.run_command(crate::encounter_run::Command::Presence(row, !present));
        }
        RunKey::HitOffer if run.hit_offer().is_some() => run.take_hit_offer(),
        _ => return Took::No,
    }
    Took::Yes
}
