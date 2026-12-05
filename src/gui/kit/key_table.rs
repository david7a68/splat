//! A page's keys as one table (`docs/design-system.md`, Keys): each row is an action, the keys
//! that do it and its words. The page's key dispatch finds a pressed key here ([`find`]) and its
//! Keys panel lists the same rows ([`panel`]), so a key cannot exist without its row and a row
//! cannot name a key that does nothing. A pointer chord (`Ctrl+click`) is listed for the panel
//! and never found by a key.
use crate::gui::theme::{Type, colors};
use gpui::{IntoElement, Modifiers, ParentElement, Styled, div, px};

/// The keys held with a pointer press, for a row that a click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Shift,
    Ctrl,
}

/// One way to do a row's action. Key names are GPUI's (`n`, `enter`, `up`, `space`, `f10`,
/// `menu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// The key with no modifier.
    Plain(&'static str),
    /// The key with Shift only.
    Shift(&'static str),
    /// The key with Ctrl (the platform's command key) only.
    Ctrl(&'static str),
    /// The key with Ctrl (the platform's command key) and Shift.
    CtrlShift(&'static str),
    /// A digit 0 to 9 with no modifier.
    Digit,
    /// Ctrl and a digit 1 to 9.
    CtrlDigit,
    /// The key with Alt only.
    Alt(&'static str),
    /// A pointer press with these keys held: shown in the panel, never dispatched.
    Click(Held),
}

/// One row of a page's key table.
#[derive(Clone, Copy, Debug)]
pub struct KeyRow<A: 'static> {
    pub action: A,
    pub chords: &'static [Chord],
    pub words: &'static str,
}

/// A key as the DM reads it: `N`, `Shift+Enter`, `Ctrl+Z`, `Up`.
fn key_words(key: &str) -> String {
    match key {
        "f10" => "F10".to_owned(),
        key => {
            let mut chars = key.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

impl Chord {
    /// How the panel names it.
    pub fn words(self) -> String {
        match self {
            Self::Plain(key) => key_words(key),
            Self::Shift(key) => format!("Shift+{}", key_words(key)),
            Self::Ctrl(key) => format!("Ctrl+{}", key_words(key)),
            Self::CtrlShift(key) => format!("Ctrl+Shift+{}", key_words(key)),
            Self::Digit => "0 to 9".to_owned(),
            Self::CtrlDigit => "Ctrl+1 to 9".to_owned(),
            Self::Alt(key) => format!("Alt+{}", key_words(key)),
            Self::Click(Held::Shift) => "Shift+click".to_owned(),
            Self::Click(Held::Ctrl) => "Ctrl+click".to_owned(),
        }
    }

    /// Whether this key press is this chord. `ctrl` is the platform's command key alone (the
    /// caller reads it, `Modifiers::secondary`).
    pub fn is(self, key: &str, modifiers: Modifiers, ctrl: bool) -> bool {
        let plain = !modifiers.modified();
        let shift_only =
            modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform;
        let digit =
            |from: char| key.len() == 1 && key.chars().all(|c| c.is_ascii_digit() && c >= from);
        match self {
            Self::Plain(name) => plain && key == name,
            Self::Shift(name) => shift_only && key == name,
            Self::Ctrl(name) => ctrl && !modifiers.shift && !modifiers.alt && key == name,
            Self::CtrlShift(name) => {
                (modifiers.control || modifiers.platform)
                    && modifiers.shift
                    && !modifiers.alt
                    && key == name
            }
            Self::Digit => plain && digit('0'),
            Self::CtrlDigit => ctrl && !modifiers.shift && !modifiers.alt && digit('1'),
            Self::Alt(name) => {
                modifiers.alt
                    && !modifiers.shift
                    && !modifiers.control
                    && !modifiers.platform
                    && key == name
            }
            Self::Click(_) => false,
        }
    }
}

impl<A> KeyRow<A> {
    /// Its keys as the panel lists them: `U or Ctrl+Z`.
    pub fn keys(&self) -> String {
        self.chords
            .iter()
            .map(|chord| chord.words())
            .collect::<Vec<_>>()
            .join(" or ")
    }
}

/// The row a key press does, if any.
pub fn find<A: Copy>(rows: &[KeyRow<A>], key: &str, modifiers: Modifiers, ctrl: bool) -> Option<A> {
    rows.iter()
        .find(|row| {
            row.chords
                .iter()
                .any(|chord| chord.is(key, modifiers, ctrl))
        })
        .map(|row| row.action)
}

/// The Keys panel: each row's keys in `Heading`, then its words, in two columns.
pub fn panel<A>(rows: &[KeyRow<A>]) -> gpui::Div {
    let c = colors();
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(rows.iter().map(|row| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(crate::gui::theme::XS)
                .child(div().w(px(112.0)).flex_none().child(super::text(
                    Type::Heading,
                    c.text,
                    row.keys(),
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(super::text(Type::Body, c.muted, row.words)),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::{Chord, Held, KeyRow, find};
    use gpui::Modifiers;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Act {
        Next,
        Undo,
        Heal,
        Arm,
        Target,
    }

    const ROWS: &[KeyRow<Act>] = &[
        KeyRow {
            action: Act::Next,
            chords: &[Chord::Plain("n")],
            words: "Next turn",
        },
        KeyRow {
            action: Act::Undo,
            chords: &[Chord::Plain("u"), Chord::Ctrl("z")],
            words: "Undo",
        },
        KeyRow {
            action: Act::Heal,
            chords: &[Chord::Shift("enter")],
            words: "Heal",
        },
        KeyRow {
            action: Act::Arm,
            chords: &[Chord::CtrlDigit],
            words: "Arm",
        },
        KeyRow {
            action: Act::Target,
            chords: &[Chord::Click(Held::Ctrl)],
            words: "Target",
        },
    ];

    #[test]
    fn a_key_finds_its_row_and_the_panel_names_every_chord() {
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let control = Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(find(ROWS, "n", none, false), Some(Act::Next));
        assert_eq!(find(ROWS, "n", shift, false), None);
        assert_eq!(find(ROWS, "z", control, true), Some(Act::Undo));
        assert_eq!(find(ROWS, "enter", shift, false), Some(Act::Heal));
        assert_eq!(find(ROWS, "enter", none, false), None);
        assert_eq!(find(ROWS, "3", control, true), Some(Act::Arm));
        assert_eq!(find(ROWS, "0", control, true), None);
        assert_eq!(ROWS[1].keys(), "U or Ctrl+Z");
        assert_eq!(ROWS[2].keys(), "Shift+Enter");
        assert_eq!(ROWS[4].keys(), "Ctrl+click");
    }
}
