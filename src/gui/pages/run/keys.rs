//! The run's keys: one table for the dispatch here and for the Keys panel.
use crate::encounter_run::dock::Act;
use crate::encounter_run::view::FightAction;
use crate::encounter_run::{FocusTarget, Keyboard, KeyboardAt, NotesBeside, Panel, Phase, Run};
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Chord, Held};
use gpui::{Context, KeyDownEvent, Window};

kit::key_table::actions! {
    pub(super) RunKey, KEYS {
        Next [Chord::Ctrl("enter")] => "Next turn",
        Enter [Chord::Plain("enter")] =>
            "Go on with the armed action, as the button with this key says. With an amount: damage the targets. +5 heals, \u{2212}7 damages, =20 sets HP",
        Heal [Chord::Shift("enter")] => "Heal the targets by the amount",
        TempHp [Chord::Alt("t")] => "Give the amount as temporary HP. A higher value stays",
        TypeAmount [Chord::Digit, Chord::Plain("+"), Chord::Plain("-"), Chord::Plain("\u{2212}"), Chord::Plain("=")] => "Type the amount",
        FocusAmount [Chord::Plain("a")] => "Focus the amount",
        Select [Chord::Plain("up"), Chord::Plain("down")] => "Select another row",
        KeyboardRow [Chord::Ctrl("up"), Chord::Ctrl("down")] =>
            "Move the keyboard\u{2019}s row and keep the targets",
        Target [Chord::Plain("space"), Chord::Click(Held::Ctrl)] =>
            "Add the row to the targets of one amount, or take it back. With an action armed, Ctrl+click rolls with disadvantage. Beside Notes, Space after a number that began outside Amount is for the note",
        Half [Chord::Plain("h")] =>
            "Half damage for the target, rounded down. While a save is open: it is made",
        Failed [Chord::Plain("f")] => "The open save fails, and the keyboard goes to the next one",
        RowMenu [Chord::Shift("f10"), Chord::Plain("menu")] => "The row\u{2019}s menu, including rolls and saves",
        Escape [Chord::Plain("escape")] =>
            "Leave the amount on its row, close Edit or Conditions, stop the armed action or return to the current turn",
        Conditions [Chord::Plain("c")] =>
            "Conditions for the keyboard row, or for all targets when it is one. Move with arrows or type the first letters. Enter changes one and closes, Space keeps them open",
        Concentration [Chord::Alt("c")] => "Mark or clear concentration",
        Cast [Chord::Alt("s")] =>
            "Cast the keyboard row\u{2019}s concentration spell that rolls nothing; again for the next",
        Absent [Chord::Alt("a")] => "Mark absent or present. At 0 HP: skip or keep the turns of a monster",
        Effect [Chord::Plain("e")] => "Effect on the keyboard row, or on all targets when it is one",
        Remove [Chord::Plain("delete")] =>
            "With the keyboard in the list: remove the row from the fight",
        Hit [Chord::Plain("i")] => "Make the attack a hit",
        Miss [Chord::Plain("m")] => "Make the attack a miss",
        Arm [Chord::CtrlDigit] => "Arm an action for one use; Enter or a click uses it on a row; Escape stops",
        Repeat [Chord::Alt("enter")] => "Repeat against the same target with a normal roll. Enter applies the damage",
        ArmedClick [Chord::Click(Held::Shift)] => "With an action armed, roll with advantage",
        AddToFight [Chord::Ctrl("g")] => "Add to fight",
        Dice [Chord::CtrlShift("d")] => "Open Dice beside Lookup or Notes in a narrow window",
        RollNpcs [Chord::Ctrl("r")] => "Before combat: roll NPC initiative",
    }
}

impl RunKey {
    /// Resolve the press before comparing it with a button. A refusal still takes the
    /// press, but never advertises the action that would have run.
    fn resolve(self, run: &Run) -> Option<FightAction> {
        use FightAction as A;
        if !super::is_running(run) {
            return None;
        }
        let row = run.key_row();
        let modified = run.page.keyboard.keys_at.takes_commands();
        Some(match self {
            Self::Concentration if modified => run.concentration_action(row),
            Self::Absent if modified => A::Turns(row),
            Self::Repeat if modified && run.again().is_some() => A::Repeat,
            Self::Half | Self::Failed => return run.ruling_key(self == Self::Half),
            _ if !run.letters_are_keys() => return None,
            Self::Conditions => A::Conditions(row),
            Self::Effect => A::Effect(row),
            Self::Hit | Self::Miss if run.strike().is_some() => A::RuleHit(self == Self::Hit),
            _ => return None,
        })
    }

    pub(super) fn matches(self, run: &Run, click: FightAction) -> bool {
        !matches!(click, FightAction::Refuse(_)) && self.resolve(run) == Some(click)
    }

    fn menu_row(run: &Run) -> Option<usize> {
        (run.page.keyboard.keys_at.takes_commands() && !run.ended()).then(|| run.key_row())
    }

    pub(super) fn row_menu_hint(run: &Run, row: usize) -> String {
        if Self::menu_row(run) == Some(row) {
            format!("More actions ({})", Self::RowMenu.label())
        } else {
            "More actions".into()
        }
    }

    pub(super) fn label(self) -> String {
        KEYS.iter().find(|key| key.action == self).unwrap().chords[0].words()
    }
}

pub(crate) fn sections() -> Vec<kit::key_table::Section> {
    vec![kit::key_table::Section::new("In a fight", KEYS).note(
        "A letter alone never deals damage and never moves the turn. A digit goes to Amount, also from Conditions and Lookup. Undo edits Amount first. When Notes is open, words that you type in the page outside Amount go to Notes. Ctrl+Enter goes to the next turn from each panel beside the fight too, but in a link it opens the link.",
    )]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A field of the fight, or a panel beside it. `next`: Ctrl+Enter is the fight's there.
    /// `digits`: it takes no words now.
    Other {
        beside: bool,
        next: bool,
        digits: bool,
    },
    Amount,
    Roster,
    Control,
}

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

#[derive(Clone, Copy)]
pub(crate) enum KeySource {
    Page,
    Beside,
}

pub(crate) fn key_listener(
    cx: &mut Context<SplatRoot>,
    source: KeySource,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static {
    listener(cx, move |root, event, window, cx| {
        take_key(root, event, source, window, cx);
    })
}

/// What has the keyboard as this input comes, for the end of its act. A request moves the keyboard in
/// a draw, so a frame can only say what had it before.
pub(crate) fn note_keyboard(root: &mut SplatRoot, window: &Window, cx: &mut Context<SplatRoot>) {
    let at = keyboard_at(root, window, cx);
    if let Some(run) = root.app.encounters.run_mut() {
        let hints = run.page.keyboard.keys_at;
        if super::is_running(run) {
            run.page.keyboard.keys_at = at;
            // A click on a condition borrows focus like any other button.
            let origin = match at {
                KeyboardAt::Conditions if !window.last_input_was_keyboard() => KeyboardAt::Button,
                KeyboardAt::Away if kit::menu::any_open(window, cx) => KeyboardAt::Button,
                _ => at,
            };
            run.page.keyboard.is_at(origin);
        } else {
            run.page.keyboard = Keyboard::default();
        }
        if run.page.keyboard.keys_at != hints {
            cx.notify();
        }
    }
}

pub(super) fn keyboard_at(root: &SplatRoot, window: &Window, cx: &gpui::App) -> KeyboardAt {
    // A restored fight can open before the first frame has a key context.
    let within = |name| kit::field::in_context(name, window);
    let mut grid = root.pages.run.conditions_focus.iter();
    if root.app.page != crate::Page::Run
        || !root.focus.is_rendered(window)
        || root.modal_open(window, cx)
    {
        KeyboardAt::Away
    } else if within("RunAmount") {
        KeyboardAt::Amount
    } else if within("Lookup") || within("NotesPanel") {
        KeyboardAt::Side
    } else if kit::field::typing(window) {
        KeyboardAt::Field
    } else if grid.any(|handle| handle.is_focused(window)) {
        KeyboardAt::Conditions
    } else if root.focus.is_focused(window) || roster_has_keyboard(root, window) {
        KeyboardAt::Roster
    } else {
        KeyboardAt::Button
    }
}

fn roster_has_keyboard(root: &SplatRoot, window: &Window) -> bool {
    let roster = root.pages.run.roster_focus.as_ref();
    roster.is_some_and(|handle| handle.is_focused(window))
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
    if beside && kit::field::in_context(kit::pane_step::RUN_PAGE, window) {
        return;
    }
    let within = |name| kit::field::in_context(name, window);
    let typing = kit::field::typing(window);
    let at = keyboard_at(root, window, cx);
    let place = match at {
        KeyboardAt::Amount => Place::Amount,
        _ if beside || typing => Place::Other {
            beside,
            // A picker of a note draws in the note, and its keys are its own.
            next: !kit::note_editor::link_picker_has_keyboard(window),
            digits: !typing || within("RunEffectEmpty"),
        },
        KeyboardAt::Roster => Place::Roster,
        _ => Place::Control,
    };
    let Some(run) = root.app.encounters.run_mut() else {
        return;
    };
    run.page.keyboard.keys_at = at;
    let keys = &event.keystroke;
    let ctrl = keys.modifiers.secondary(cx);
    let mut modifiers = keys.modifiers;
    let key = match keys.key_char.as_deref() {
        Some(sign @ ("+" | "-" | "\u{2212}" | "=")) => {
            modifiers.shift = false;
            sign
        }
        _ => &keys.key,
    };
    if !beside && run.letters_for_note() && gives_to_note(run, place, keys) {
        cx.stop_propagation();
        cx.notify();
        return;
    }
    // Amount holds a number: a letter that is no command does nothing there.
    let letter = |typed: &String| typed.chars().all(char::is_alphabetic);
    if place == Place::Amount && keys.key_char.as_ref().is_some_and(letter) {
        cx.stop_propagation();
    }
    let Some(action) = kit::key_table::find(KEYS, key, modifiers, ctrl) else {
        return;
    };
    if action == RunKey::Dice && run.page.hide_panel && run.state().phase == Phase::Running {
        kit::menu::open_popup("run-quick-dice", window, cx);
        cx.stop_propagation();
        cx.notify();
        return;
    }
    let free = matches!(place, Place::Roster | Place::Amount);
    // In “3 wolves” the space is part of the words too.
    if action == RunKey::Target
        && place == Place::Amount
        && run.amount_is_words()
        && !run.amount().is_empty()
        && run.page.notes == NotesBeside::TakesWords
    {
        return;
    }
    // The window already takes Enter, Delete and Space outside text. Amount is a
    // field too, but owns commands as well as digits.
    let command = match action {
        RunKey::Target => place == Place::Amount,
        RunKey::Half
        | RunKey::Failed
        | RunKey::Hit
        | RunKey::Miss
        | RunKey::Absent
        | RunKey::Concentration
        | RunKey::Cast
        | RunKey::TempHp
        | RunKey::Arm => !matches!(place, Place::Other { .. }),
        RunKey::RollNpcs => run.state().phase == Phase::Setup,
        _ => false,
    };
    if command && !kit::key_table::once(event, window, cx) {
        return;
    }
    if action == RunKey::AddToFight && run.takes_arrivals() {
        super::arrivals::open(root, window, cx);
        cx.stop_propagation();
        return;
    }
    let on_row = !beside && matches!(action, RunKey::RowMenu | RunKey::Remove);
    let on_row = on_row && RunKey::menu_row(run).is_some();
    let stack = window.context_stack();
    let mut setup_rows = stack.iter().rev();
    let setup_row = setup_rows.find_map(|context| context.get(super::setup::ROW_KEY));
    if let Some(row) = setup_row.filter(|_| on_row) {
        run.page.keyboard_row = Some(row.to_string());
    }
    let in_list = place == Place::Roster && run.state().phase == Phase::Running;
    if on_row && action == RunKey::Remove && (in_list || setup_row.is_some()) {
        run.remove_row(run.key_row());
        // The keyboard is on the next row, so the key again takes that one out.
        run.page.focus = Some(FocusTarget::Roster);
        run.page.scroll = true;
    } else if on_row && action == RunKey::RowMenu {
        // The menu opens only from a row that is on screen.
        run.page.scroll = true;
        let key = &run.rows()[run.key_row()].key;
        let id = if run.state().phase == Phase::Setup {
            super::setup::row_menu_id(key)
        } else {
            super::roster::row_menu_id(key)
        };
        kit::menu::open_popup(id, window, cx);
    } else if !take(run, action, key, place, (free, modifiers.alt)) {
        return;
    } else if action == RunKey::Escape
        && place == Place::Amount
        && run.page.notes != NotesBeside::Closed
    {
        // Whatever this press ended, the next words are for the note.
        run.page.focus = Some(FocusTarget::Roster);
    }
    cx.stop_propagation();
    cx.notify();
}

/// The first letter of a word for the note beside the fight takes the keyboard there. A number that
/// the DM began outside Amount is a part of the words.
fn gives_to_note(run: &mut Run, place: Place, keys: &gpui::Keystroke) -> bool {
    let command = keys.modifiers.control || keys.modifiers.alt;
    let word = |typed: &&String| typed.chars().any(char::is_alphabetic) && !command;
    let Some(typed) = keys.key_char.as_ref().filter(word) else {
        return false;
    };
    if run.page.notes != NotesBeside::TakesWords || !super::is_running(run) {
        return false;
    }
    let mut words = typed.clone();
    if place == Place::Amount {
        words.insert_str(0, run.amount());
        run.edit_amount(String::new());
    }
    run.for_note = Some(words);
    run.page.focus = Some(FocusTarget::Side);
    true
}

fn take(run: &mut Run, action: RunKey, key: &str, place: Place, (free, alt): (bool, bool)) -> bool {
    let setup = run.state().phase == Phase::Setup;
    if setup && action == RunKey::RollNpcs {
        run.roll_npcs(run.initiative().grouping);
        return true;
    }
    let beside = matches!(place, Place::Other { beside: true, .. });
    let edits = run.page.panel == Panel::Record && !run.page.hide_panel;
    // A field with a changed value takes the key first and puts the value back.
    if action == RunKey::Escape && edits && !beside {
        super::panel::leave(run);
        return true;
    }
    if let Place::Other { next, digits, .. } = place
        && !(action == RunKey::Next && next || action == RunKey::TypeAmount && digits)
    {
        return false;
    }
    let letter = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic());
    // With Alt a letter is a key of the fight, not a word of the DM.
    if letter && !alt && run.letters_for_note() {
        // With no note to go to, the words of the DM are no commands either.
        return run.page.notes == NotesBeside::NoNote;
    }
    if action == RunKey::Escape && run.page.panel == Panel::Groups && !run.page.hide_panel {
        run.close_arrivals();
        return true;
    }
    if run.state().phase != Phase::Running {
        return false;
    }
    if run.page.panel == Panel::Groups && !run.page.hide_panel {
        match action {
            RunKey::Enter | RunKey::Heal | RunKey::TempHp => return false,
            RunKey::Effect | RunKey::TypeAmount | RunKey::FocusAmount | RunKey::Arm => {
                run.page.show(Panel::Reference)
            }
            _ => {}
        }
    }
    match action {
        RunKey::Escape => {
            if place == Place::Amount && !run.amount().is_empty() {
                run.leave_amount();
            } else if run.page.panel == Panel::Conditions {
                super::panel::leave(run);
            } else if run.armed().is_none() && run.page.panel != Panel::Reference {
                run.page.show(Panel::Reference);
                run.page.focus = Some(FocusTarget::Amount);
            } else if run.armed().is_some() {
                run.disarm();
            } else if let Some(current) = run.current()
                && (run.page.selected != current
                    || run.panel_row() != current
                    || !run.page.also.is_empty()
                    || run.keyboard_mark().is_some())
            {
                run.select(current);
                run.page.show(Panel::Reference);
            } else {
                return false;
            }
        }
        RunKey::Arm => {
            if let Ok(number) = key.parse::<usize>() {
                run.arm_by_number(number);
            }
        }
        RunKey::Next => run.next_turn(),
        RunKey::Select => run.step_selection(if key == "up" { -1 } else { 1 }),
        RunKey::KeyboardRow => run.step_key_row(if key == "up" { -1 } else { 1 }),
        RunKey::Enter if free => run.enter(),
        RunKey::Heal if free => run.use_amount(Some(Act::Heal)),
        RunKey::Target if free => run.toggle_key_row_target(),
        RunKey::FocusAmount => run.page.focus = Some(FocusTarget::Amount),
        RunKey::TypeAmount if place != Place::Amount => run.type_amount(key),
        RunKey::TempHp => run.use_amount(Some(Act::TempHp)),
        RunKey::Cast => return run.cast_next(run.key_row()),
        _ => {
            let Some(act) = action.resolve(run) else {
                return false;
            };
            act.apply(run);
        }
    }
    true
}
