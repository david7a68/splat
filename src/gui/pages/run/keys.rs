//! The run's keys: one table ([`KEYS`]) that both the dispatch here and the Keys panel read, so
//! a key cannot exist without its row.
//!
//! Single letters work inside the run when no text field has the keyboard, and
//! in Amount, which takes only an amount's characters. Beside Notes, words typed with nothing
//! focused, and letters in Amount, are the note's. The roster and Amount share Enter and
//! Shift+Enter through this table. Every run key listener passes one gate
//! ([`listener`]): no key while a dialog or a menu is open. A key the run takes goes no further, so a
//! letter never lands in Amount.
use crate::encounter_run::dock::Press;
use crate::encounter_run::{FocusTarget, Panel, Phase, Run};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Chord, Held};
use gpui::{Context, KeyDownEvent, Window};

kit::key_table::actions! {
    pub(super) RunKey, KEYS {
        Next [Chord::Plain("n")] => "Next turn",
        Enter [Chord::Plain("enter")] =>
            "Damage the targets by the amount. +5 heals, \u{2212}7 damages, =20 sets HP. With an action armed and no amount, use it once. Shift+F10 repeats an attack from the row menu",
        Heal [Chord::Shift("enter")] => "Heal the targets by the amount",
        TempHp [Chord::Plain("t")] => "Replace temporary HP with the amount",
        TypeAmount [Chord::Digit, Chord::Plain("+"), Chord::Plain("-"), Chord::Plain("\u{2212}"), Chord::Plain("=")] => "Type the amount",
        FocusAmount [Chord::Plain("a")] => "Focus the amount",
        Undo [Chord::Plain("u"), Chord::Ctrl("z")] => "Undo a fight step. In Amount use U. Ctrl+Z edits the field",
        Redo [Chord::CtrlShift("z")] => "Redo the step Undo took back",
        Select [Chord::Plain("up"), Chord::Plain("down")] => "Select another row",
        KeyboardRow [Chord::Ctrl("up"), Chord::Ctrl("down")] =>
            "Move the keyboard\u{2019}s row and keep the targets",
        Target [Chord::Plain("space"), Chord::Click(Held::Ctrl)] =>
            "Add the row to the targets of one amount, or take it back. With an action armed, Ctrl+click rolls with disadvantage",
        Half [Chord::Plain("h")] => "Half damage for the target, rounded down",
        RowMenu [Chord::Shift("f10"), Chord::Plain("menu")] => "The row\u{2019}s menu, including repeat attacks and saves",
        Escape [Chord::Plain("escape")] =>
            "Clear Amount, close Conditions, stop the armed action or return to the current turn",
        Conditions [Chord::Plain("c")] => "Conditions for the keyboard row. Move with arrows or type the first letter",
        Concentration [Chord::Shift("c")] => "Mark or clear concentration",
        Cast [Chord::Plain("s")] =>
            "Cast a concentration spell that rolls nothing from the stat block; again for the next",
        Absent [Chord::Shift("a")] => "Mark absent or present",
        Effect [Chord::Plain("e")] => "Effect on the keyboard row",
        HitOffer [Chord::Plain("i")] => "If it hits: put the offered damage in the amount",
        Arm [Chord::CtrlDigit] => "Arm an action; Enter or a click uses it on a row; Escape stops",
        ArmedClick [Chord::Click(Held::Shift)] => "With an action armed, roll with advantage",
        AddToFight [Chord::Ctrl("g")] => "Add to fight",
        Dice [Chord::CtrlShift("d")] => "Open Dice beside Lookup or Notes in a narrow window",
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A text field or a control beside the page takes all but explicit shortcuts.
    FieldOrSide,
    Amount,
    Roster,
    Control,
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
    let place = if beside {
        Place::FieldOrSide
    } else if stack.iter().any(|context| context.contains("RunAmount")) {
        Place::Amount
    } else if kit::field::typing(window) {
        Place::FieldOrSide
    } else if root.focus.is_focused(window)
        || root
            .pages
            .run
            .roster_focus
            .as_ref()
            .is_some_and(|handle| handle.is_focused(window))
    {
        Place::Roster
    } else {
        Place::Control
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
    if action == RunKey::Dice && run.page.hide_panel() && run.state().phase == Phase::Running {
        kit::menu::open_popup("run-quick-dice", window, cx);
        cx.stop_propagation();
        cx.notify();
        return;
    }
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
    let ended = matches!(run.state().phase, Phase::Ended { .. });
    let setup = run.state().phase == Phase::Setup;
    // Ctrl keys a text field does not use: the run's wherever the keyboard is.
    match action {
        RunKey::AddToFight if !ended => {
            run.show_arrivals();
            return Took::Yes;
        }
        RunKey::RollNpcs if setup => {
            run.roll_npcs(run.initiative().grouping);
            return Took::Yes;
        }
        _ => {}
    }
    if place == Place::FieldOrSide {
        return Took::No;
    }
    // Beside Notes, words typed at the page and letters in Amount are the note's.
    let free = matches!(place, Place::Roster | Place::Amount);
    let letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
    if letter && free && run.page.notes_open() {
        return Took::No;
    }
    // Escape backs out of a footer's second step, in every phase.
    if action == RunKey::Escape && run.footer_step_open() {
        run.back_to_fight();
        return Took::Yes;
    }
    if action == RunKey::Escape && run.page.panel() == Panel::Groups && !run.page.hide_panel() {
        run.close_arrivals();
        return Took::Yes;
    }
    // In setup, the row menu key opens the keyboard's row's Setup menu (`Correct…`, `Heal…`).
    if setup && action == RunKey::RowMenu {
        return run
            .state()
            .participants
            .get(run.key_row())
            .map_or(Took::No, |p| Took::SetupMenu(p.key.clone()));
    }
    // Setup can redo the start of a fight. Results can redo loot rolls.
    if (setup || ended) && action == RunKey::Redo {
        run.redo();
        return Took::Yes;
    }
    if run.state().phase != Phase::Running {
        return Took::No;
    }
    // Arrivals owns the entire card. Never apply an amount the DM cannot see.
    if run.page.panel() == Panel::Groups && !run.page.hide_panel() {
        match action {
            RunKey::Enter | RunKey::Heal | RunKey::TempHp => return Took::No,
            RunKey::Effect | RunKey::TypeAmount | RunKey::FocusAmount | RunKey::Arm => {
                run.page.show(Panel::Reference)
            }
            _ => {}
        }
    }
    // Enter and Space press a focused control; they are the run's in Amount or at the page.
    match action {
        RunKey::Escape => {
            // Only the initiative field's own Escape can cancel its draft.
            if run.page.panel() == Panel::Record {
                run.page.show(Panel::Reference);
                run.follow_with_keyboard();
            } else if place == Place::Amount && !run.amount().is_empty() {
                run.edit_amount(String::new());
            } else if run.page.panel() == Panel::Conditions
                || (run.armed().is_none() && run.page.panel() != Panel::Reference)
            {
                run.page.show(Panel::Reference);
                run.page.focus = Some(FocusTarget::Amount);
            } else if run.armed().is_some() {
                run.disarm();
            } else if let Some(current) = run.current()
                && (run.page.selected() != current
                    || !run.page.also().is_empty()
                    || run.keyboard_mark().is_some())
            {
                // Back to whose turn it is, after a look at someone else.
                run.select(current);
                run.page.show(Panel::Reference);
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
        RunKey::Next => run.next_turn(),
        RunKey::Select => run.step_selection(if key == "up" { -1 } else { 1 }),
        RunKey::KeyboardRow => run.step_key_row(if key == "up" { -1 } else { 1 }),
        RunKey::Enter if free => run.enter(),
        RunKey::Heal if free => run.use_amount(Press::Heal),
        RunKey::Target if free => run.toggle_key_row_target(),
        RunKey::Half => run.toggle_key_row_half(),
        RunKey::RowMenu => {
            let row = run.key_row();
            return Took::Menu(run.state().participants[row].key.clone());
        }
        RunKey::FocusAmount => run.page.focus = Some(FocusTarget::Amount),
        RunKey::TypeAmount if place != Place::Amount => {
            // Outside the field a sign starts a fresh instruction. Appending
            // +5 to an old 3 would turn healing into 8 damage.
            let words = if key.chars().all(|c| c.is_ascii_digit()) {
                format!("{}{key}", run.amount())
            } else {
                key.to_owned()
            };
            run.edit_amount(words);
            run.page.focus = Some(FocusTarget::Amount);
        }
        RunKey::Conditions => run.conditions_for(run.key_row()),
        RunKey::Effect => run.effect_for(run.key_row()),
        RunKey::TempHp => run.use_amount(Press::TempHp),
        RunKey::Concentration => {
            let row = run.key_row();
            let on = run.state().participants[row].concentrates();
            run.run_command(crate::encounter_run::Command::Concentration(row, !on));
        }
        RunKey::Cast => {
            if !run.cast_next() {
                return Took::No;
            }
        }
        RunKey::Absent => {
            let row = run.key_row();
            let present = run.state().participants[row].present;
            run.run_command(crate::encounter_run::Command::Presence(row, !present));
        }
        RunKey::HitOffer if run.hit_offer().is_some() => run.take_hit_offer(),
        _ => return Took::No,
    }
    Took::Yes
}
