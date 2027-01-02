//! The fight's keys, for the dispatch, the hints on buttons and the Keys panel.
use crate::encounter_run::Run;
use crate::encounter_run::view::FightAction;
use crate::gui::kit::{self, Chord, Held};

kit::key_table::actions! {
    pub RunKey, KEYS {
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
    pub fn resolve(self, run: &Run) -> Option<FightAction> {
        use FightAction as A;
        if !crate::is_running(run) {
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

    pub fn matches(self, run: &Run, click: FightAction) -> bool {
        !matches!(click, FightAction::Refuse(_)) && self.resolve(run) == Some(click)
    }

    pub fn menu_row(run: &Run) -> Option<usize> {
        (run.page.keyboard.keys_at.takes_commands() && !run.ended()).then(|| run.key_row())
    }

    pub fn row_menu_hint(run: &Run, row: usize) -> String {
        if Self::menu_row(run) == Some(row) {
            format!("More actions ({})", Self::RowMenu.label())
        } else {
            "More actions".into()
        }
    }

    pub fn label(self) -> String {
        KEYS.iter().find(|key| key.action == self).unwrap().chords[0].words()
    }
}
