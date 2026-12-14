//! Keys as tables (`docs/design-system.md`, Keys): each row is an action, the keys that do it
//! and its words. A page's key dispatch finds a pressed key here ([`find`]), or GPUI binds the
//! row's keys to its action ([`bindings`]); the one Keys panel lists the same rows ([`panel`]).
//! So a key cannot exist without its row, and a row cannot name a key that does nothing.
//!
//! The app's table and each page's tables become [`Section`]s; [`clashes`] refuses one keystroke
//! in two rows that are live together, which a test runs over every page.
//!
//! A pointer chord (`Ctrl+click`) is listed and never found by a key. A table that a part
//! dispatches itself (a DM screen tile's keys) still names its real chords, so the clash check
//! sees them.
use crate::gui::theme::{Type, XS, colors};
use gpui::{Action, App, IntoElement, KeyBinding, Modifiers, ParentElement, Styled, div, px};
use std::rc::Rc;

/// The keys held with a pointer press, for a row that a click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Shift,
    Ctrl,
}

/// One way to do a row's action. Key names are GPUI's (`n`, `enter`, `up`, `space`, `f10`,
/// `menu`, `,`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    /// The key with no modifier.
    Plain(&'static str),
    /// The key with Shift only.
    Shift(&'static str),
    /// The key with Ctrl (the platform's command key) only.
    Ctrl(&'static str),
    /// The key with Ctrl and Shift only.
    CtrlShift(&'static str),
    /// The key with Alt only.
    Alt(&'static str),
    /// The key with Ctrl and Alt only.
    CtrlAlt(&'static str),
    /// A digit 0 to 9 with no modifier.
    Digit,
    /// Ctrl and a digit 1 to 9.
    CtrlDigit,
    /// Alt and a digit 1 to 9.
    AltDigit,
    /// Left, Right, Up or Down with no modifier.
    Arrows,
    /// Left, Right, Up or Down with Shift only.
    ShiftArrows,
    /// Left, Right, Up or Down with Ctrl and Alt only.
    CtrlAltArrows,
    /// A pointer press with these keys held: shown in the panel, never dispatched.
    Click(Held),
    /// A digit 1 to 9 with no modifier.
    OneToNine,
}

/// A key as the DM reads it: `N`, `Enter`, `F6`, `PageDown`, `,`.
fn key_words(key: &str) -> String {
    match key {
        "pagedown" => "PageDown".to_owned(),
        "pageup" => "PageUp".to_owned(),
        "\\" => "\\".to_owned(),
        key if key.len() > 1 && key.starts_with('f') && key[1..].parse::<u8>().is_ok() => {
            key.to_uppercase()
        }
        key => {
            let mut chars = key.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

/// One keystroke, as [`clashes`] compares them: the modifiers and the key, or a pointer press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    ctrl: bool,
    shift: bool,
    alt: bool,
    key: String,
}

impl Stroke {
    fn new(ctrl: bool, shift: bool, alt: bool, key: impl Into<String>) -> Self {
        Self {
            ctrl,
            shift,
            alt,
            key: key.into(),
        }
    }
}

const ARROWS: [&str; 4] = ["left", "right", "up", "down"];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

impl Chord {
    /// How the panel names it.
    pub fn words(self) -> String {
        match self {
            Self::Plain(key) => key_words(key),
            Self::Shift(key) => format!("Shift+{}", key_words(key)),
            Self::Ctrl(key) => format!("Ctrl+{}", key_words(key)),
            Self::CtrlShift(key) => format!("Ctrl+Shift+{}", key_words(key)),
            Self::Alt(key) => format!("Alt+{}", key_words(key)),
            Self::CtrlAlt(key) => format!("Ctrl+Alt+{}", key_words(key)),
            Self::Digit => "0 to 9".to_owned(),
            Self::CtrlDigit => "Ctrl+1 to 9".to_owned(),
            Self::AltDigit => "Alt+1 to 9".to_owned(),
            Self::Arrows => "Arrows".to_owned(),
            Self::ShiftArrows => "Shift+arrows".to_owned(),
            Self::CtrlAltArrows => "Ctrl+Alt+arrows".to_owned(),
            Self::Click(Held::Shift) => "Shift+click".to_owned(),
            Self::Click(Held::Ctrl) => "Ctrl+click".to_owned(),
            Self::OneToNine => "1 to 9".to_owned(),
        }
    }

    /// Every keystroke it takes (none for a part's keys).
    fn strokes(self) -> Vec<Stroke> {
        let digits = |from: usize, ctrl: bool, alt: bool| {
            DIGITS[from..]
                .iter()
                .map(|digit| Stroke::new(ctrl, false, alt, *digit))
                .collect()
        };
        match self {
            Self::Plain(key) => vec![Stroke::new(false, false, false, key)],
            Self::Shift(key) => vec![Stroke::new(false, true, false, key)],
            Self::Ctrl(key) => vec![Stroke::new(true, false, false, key)],
            Self::CtrlShift(key) => vec![Stroke::new(true, true, false, key)],
            Self::Alt(key) => vec![Stroke::new(false, false, true, key)],
            Self::CtrlAlt(key) => vec![Stroke::new(true, false, true, key)],
            Self::Digit => digits(0, false, false),
            Self::CtrlDigit => digits(1, true, false),
            Self::AltDigit => digits(1, false, true),
            Self::CtrlAltArrows => ARROWS
                .iter()
                .map(|key| Stroke::new(true, false, true, *key))
                .collect(),
            Self::Arrows | Self::ShiftArrows => ARROWS
                .iter()
                .map(|key| Stroke::new(false, self == Self::ShiftArrows, false, *key))
                .collect(),
            Self::Click(Held::Shift) => vec![Stroke::new(false, true, false, "click")],
            Self::Click(Held::Ctrl) => vec![Stroke::new(true, false, false, "click")],
            Self::OneToNine => digits(1, false, false),
        }
    }

    /// GPUI's words for each keystroke it takes, for a binding (`ctrl-k`, `alt-left`, `f1`).
    fn keystrokes(self) -> Vec<String> {
        self.strokes()
            .into_iter()
            .filter(|stroke| stroke.key != "click")
            .map(|stroke| {
                let mut words = String::new();
                if stroke.ctrl {
                    words.push_str("ctrl-");
                }
                if stroke.alt {
                    words.push_str("alt-");
                }
                if stroke.shift {
                    words.push_str("shift-");
                }
                words.push_str(&stroke.key);
                words
            })
            .collect()
    }

    /// Whether this key press is this chord. `ctrl` is the platform's command key alone (the
    /// caller reads it, `Modifiers::secondary`).
    pub fn is(self, key: &str, modifiers: Modifiers, ctrl: bool) -> bool {
        let plain = !modifiers.modified();
        let shift_only =
            modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform;
        let alt_only =
            modifiers.alt && !modifiers.shift && !modifiers.control && !modifiers.platform;
        let digit =
            |from: char| key.len() == 1 && key.chars().all(|c| c.is_ascii_digit() && c >= from);
        match self {
            Self::Plain(name) => plain && key == name,
            Self::Shift(name) => shift_only && key == name,
            Self::Ctrl(name) => ctrl && !modifiers.shift && !modifiers.alt && key == name,
            Self::CtrlShift(name) => ctrl && modifiers.shift && !modifiers.alt && key == name,
            Self::Alt(name) => alt_only && key == name,
            Self::CtrlAlt(name) => ctrl && !modifiers.shift && modifiers.alt && key == name,
            Self::Digit => plain && digit('0'),
            Self::CtrlDigit => ctrl && !modifiers.shift && !modifiers.alt && digit('1'),
            Self::AltDigit => alt_only && digit('1'),
            Self::Arrows => plain && ARROWS.contains(&key),
            Self::ShiftArrows => shift_only && ARROWS.contains(&key),
            Self::CtrlAltArrows => {
                ctrl && !modifiers.shift && modifiers.alt && ARROWS.contains(&key)
            }
            Self::OneToNine => plain && digit('1'),
            Self::Click(_) => false,
        }
    }
}

/// For a table with one row per action, declare the two together in panel order.
/// Tables with several rows for one action use `KeyRow::new` directly.
macro_rules! actions {
    ($vis:vis $action:ident, $table:ident { $($name:ident [$($key:expr),+] => $words:literal,)+ }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        $vis enum $action { $($name),+ }

        $vis const $table: &[$crate::gui::kit::KeyRow<$action>] = &[
            $($crate::gui::kit::KeyRow::new($action::$name, &[$($key),+], $words)),+
        ];
    };
}
pub(crate) use actions;

/// One row of a key table.
#[derive(Clone, Copy, Debug)]
pub struct KeyRow<A: 'static> {
    pub action: A,
    pub chords: &'static [Chord],
    pub words: &'static str,
}

impl<A> KeyRow<A> {
    pub const fn new(action: A, chords: &'static [Chord], words: &'static str) -> Self {
        Self {
            action,
            chords,
            words,
        }
    }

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

/// What GPUI binds for one row: its action, in a key context (`None`: everywhere).
pub type Bound = (Box<dyn Action>, Option<&'static str>);

/// GPUI's bindings for a table whose rows are GPUI actions: each chord of each row, to each of
/// `bind(row.action)`. A row that binds nothing is a key that something else takes (a part's,
/// the run's listener): it binds no key here.
pub fn bindings<A: Copy>(
    rows: &[KeyRow<A>],
    bind: impl Fn(A) -> Vec<Bound>,
    cx: &App,
) -> Vec<KeyBinding> {
    let mut out = Vec::new();
    for row in rows {
        for (action, context) in bind(row.action) {
            let predicate = context.map(|context| {
                Rc::new(
                    gpui::KeyBindingContextPredicate::parse(context)
                        .expect("a key context is one word"),
                )
            });
            for chord in row.chords {
                for keys in chord.keystrokes() {
                    out.push(
                        KeyBinding::load(
                            &keys,
                            action.boxed_clone(),
                            predicate.clone(),
                            false,
                            None,
                            cx,
                        )
                        .expect("every chord of a table is a keystroke"),
                    );
                }
            }
        }
    }
    out
}

/// One line of the Keys panel: the keys, the words, and the chords [`clashes`] compares.
#[derive(Clone, Debug)]
pub struct Line {
    keys: String,
    words: &'static str,
    chords: &'static [Chord],
}

/// A table as the Keys panel shows it, under a heading. `mode` names when its rows act: a page's
/// mode (the DM screen's Arrange), or a place the keyboard must be (a row of tabs). Rows of two
/// different modes are never live together. `None`: whenever the page is shown.
#[derive(Clone, Debug)]
pub struct Section {
    pub heading: &'static str,
    mode: Option<&'static str>,
    /// Its rows are a text field's own keys (`in_field`).
    field: bool,
    lines: Vec<Line>,
    /// One line of words under the rows: when the keys work.
    note: Option<&'static str>,
    /// The keys whose order its rows say (`orders`).
    orders: &'static [Chord],
}

impl Section {
    /// Add a shared shortcut to an existing group with the same context.
    pub(crate) fn push<A>(&mut self, row: &KeyRow<A>) {
        self.lines.push(Line {
            keys: row.keys(),
            words: row.words,
            chords: row.chords,
        });
    }

    /// A table whose rows act whenever its page (or the app) is shown.
    pub fn new<A>(heading: &'static str, rows: &[KeyRow<A>]) -> Self {
        let mut section = Self {
            heading,
            mode: None,
            field: false,
            lines: Vec::with_capacity(rows.len()),
            note: None,
            orders: &[],
        };
        for row in rows {
            section.push(row);
        }
        section
    }

    /// The app's table: its rows of `chords` are the order of every press of them. Escape:
    /// an open menu or dialog, then Notes, then Lookup, then the page's own step
    /// (`SplatRoot::take_escape`). Ctrl+Z: a field's own, else the Undo of the place the
    /// keyboard is, where a page that claims the key is that place (`kit::undo_key`). A page's
    /// one row of such a key is its step in that order, so it is no clash with this row; two rows
    /// of it live together anywhere else are.
    pub fn orders(mut self, chords: &'static [Chord]) -> Self {
        self.orders = chords;
        self
    }

    /// Whether its rows say the order of `stroke` (`orders`).
    fn orders_stroke(&self, stroke: &Stroke) -> bool {
        self.orders
            .iter()
            .any(|chord| chord.strokes().contains(stroke))
    }

    /// One line of words under the rows: when the keys work.
    pub fn note(mut self, words: &'static str) -> Self {
        self.note = Some(words);
        self
    }

    /// A table whose rows act only in the page's `mode`.
    pub fn in_mode<A>(heading: &'static str, mode: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            mode: Some(mode),
            ..Self::new(heading, rows)
        }
    }

    /// A text field's own keys (a find bar's Enter and Escape), acting while `field` has the
    /// keyboard. They are bound in the field's own context, the deepest one there, so the field
    /// takes their strokes before any page or app row: they meet only other rows of the same
    /// field, never a page's or the app's.
    pub fn in_field<A>(heading: &'static str, field: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            mode: Some(field),
            field: true,
            ..Self::new(heading, rows)
        }
    }

    /// Its lines as the panel shows them: keys, then words.
    pub fn lines(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.lines
            .iter()
            .map(|line| (line.keys.as_str(), line.words))
    }
}

/// Every keystroke that two rows live together take, as `Ctrl+K: "Open Lookup" and "…"`.
/// Rows of one section in two modes are never live together.
pub fn clashes(sections: &[Section]) -> Vec<String> {
    let mut rows: Vec<(&Section, &Line, Stroke)> = Vec::new();
    for section in sections {
        for line in &section.lines {
            for chord in line.chords {
                for stroke in chord.strokes() {
                    rows.push((section, line, stroke));
                }
            }
        }
    }
    let mut found = Vec::new();
    for (at, (section, line, stroke)) in rows.iter().enumerate() {
        for (other_section, other, other_stroke) in &rows[at + 1..] {
            let (mode, other_mode) = (section.mode, other_section.mode);
            // A field's own rows take their strokes first while it has the keyboard.
            let live_together = if section.field || other_section.field {
                section.field && other_section.field && mode == other_mode
            } else {
                mode.is_none() || other_mode.is_none() || mode == other_mode
            };
            // A page's step under the app's order of that key.
            let ordered = section.orders_stroke(stroke) != other_section.orders_stroke(stroke);
            if live_together && !ordered && stroke == other_stroke && !std::ptr::eq(*line, *other) {
                found.push(format!(
                    "{stroke:?}: \u{201c}{}\u{201d} and \u{201c}{}\u{201d}",
                    line.words, other.words
                ));
            }
        }
    }
    found
}

/// The Keys panel: each section's heading, then its rows, each row's keys in `Heading` and its
/// words beside them, in two columns.
pub fn panel(sections: &[Section]) -> gpui::Div {
    let c = colors();
    super::v_flex()
        .gap(XS)
        .children(sections.iter().map(|section| {
            super::v_flex()
                .gap(px(2.0))
                .child(super::text(Type::Heading, c.text, section.heading))
                .children(section.lines().map(|(keys, words)| {
                    super::flex_row()
                        .items_start()
                        .gap(XS)
                        .child(div().w(px(136.0)).flex_none().child(super::text(
                            Type::Body,
                            c.muted,
                            keys.to_owned(),
                        )))
                        .child(div().flex_1().min_w_0().child(super::text(
                            Type::Body,
                            c.text,
                            words,
                        )))
                }))
                .children(
                    section
                        .note
                        .map(|note| super::text(Type::Small, c.muted, note)),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::{Chord, Held, KeyRow, Section, clashes, find};
    use gpui::Modifiers;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Act {
        Next,
        Undo,
        Heal,
        Arm,
        Target,
        Tab,
    }

    const ROWS: &[KeyRow<Act>] = &[
        KeyRow::new(Act::Next, &[Chord::Plain("n")], "Next turn"),
        KeyRow::new(Act::Undo, &[Chord::Plain("u"), Chord::Ctrl("z")], "Undo"),
        KeyRow::new(Act::Heal, &[Chord::Shift("enter")], "Heal"),
        KeyRow::new(Act::Arm, &[Chord::CtrlDigit], "Arm"),
        KeyRow::new(Act::Target, &[Chord::Click(Held::Ctrl)], "Target"),
        KeyRow::new(
            Act::Tab,
            &[Chord::CtrlShift("tab"), Chord::Alt("f6")],
            "Tab",
        ),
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
        let control_shift = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(find(ROWS, "n", none, false), Some(Act::Next));
        assert_eq!(find(ROWS, "n", shift, false), None);
        assert_eq!(find(ROWS, "z", control, true), Some(Act::Undo));
        assert_eq!(find(ROWS, "enter", shift, false), Some(Act::Heal));
        assert_eq!(find(ROWS, "enter", none, false), None);
        assert_eq!(find(ROWS, "3", control, true), Some(Act::Arm));
        assert_eq!(find(ROWS, "0", control, true), None);
        assert_eq!(find(ROWS, "tab", control_shift, true), Some(Act::Tab));
        assert_eq!(find(ROWS, "tab", control, true), None);
        assert_eq!(ROWS[1].keys(), "U or Ctrl+Z");
        assert_eq!(ROWS[2].keys(), "Shift+Enter");
        assert_eq!(ROWS[4].keys(), "Ctrl+click");
        assert_eq!(ROWS[5].keys(), "Ctrl+Shift+Tab or Alt+F6");
        assert_eq!(Chord::Ctrl(",").words(), "Ctrl+,");
        assert_eq!(Chord::Plain("f11").words(), "F11");
        assert_eq!(
            Chord::CtrlShift("tab").keystrokes(),
            vec!["ctrl-shift-tab".to_owned()]
        );
        assert_eq!(Chord::CtrlDigit.keystrokes().len(), 9);
    }

    /// One keystroke in two rows that are live together is a clash; two modes of one page may
    /// share a key; a page's one Escape is its step under the app's order, but two Escape rows
    /// of pages live together clash; a digit range meets its digit.
    #[test]
    fn one_keystroke_in_two_live_rows_is_a_clash() {
        const APP: &[KeyRow<Act>] = &[
            KeyRow {
                action: Act::Next,
                chords: &[Chord::Ctrl("3")],
                words: "App",
            },
            KeyRow {
                action: Act::Undo,
                chords: &[Chord::Plain("escape")],
                words: "Close",
            },
        ];
        const PLAY: &[KeyRow<Act>] = &[KeyRow {
            action: Act::Heal,
            chords: &[Chord::Plain("delete"), Chord::Plain("escape")],
            words: "Dismiss",
        }];
        const ARRANGE: &[KeyRow<Act>] = &[KeyRow {
            action: Act::Arm,
            chords: &[Chord::Plain("delete")],
            words: "Remove",
        }];
        let modes = [
            Section::new("App", APP).orders(&[Chord::Plain("escape")]),
            Section::in_mode("Play", "play", PLAY),
            Section::in_mode("Arrange", "arrange", ARRANGE),
        ];
        assert_eq!(clashes(&modes), Vec::<String>::new());
        let found = clashes(&[Section::new("App", APP), Section::new("Page", ROWS)]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("\u{201c}App\u{201d} and \u{201c}Arm\u{201d}"));
        let found = clashes(&[
            Section::new("Play", PLAY),
            Section::in_mode("Arrange", "arrange", ARRANGE),
        ]);
        assert_eq!(found.len(), 1, "{found:?}");
        // Two Escape rows live together, neither the app's order: a clash.
        const STEP: &[KeyRow<Act>] = &[KeyRow {
            action: Act::Tab,
            chords: &[Chord::Plain("escape")],
            words: "Step back",
        }];
        let found = clashes(&[
            Section::new("App", APP).orders(&[Chord::Plain("escape")]),
            Section::in_mode("Play", "play", PLAY),
            Section::new("Page", STEP),
        ]);
        assert_eq!(found.len(), 1, "two page Escapes clash: {found:?}");
        assert!(found[0].contains("Dismiss") && found[0].contains("Step back"));
        // A field's own keys meet no page or app row, only the same field's other rows.
        let found = clashes(&[
            Section::new("App", APP).orders(&[Chord::Plain("escape")]),
            Section::new("Page", STEP),
            Section::in_field("Field", "a field", STEP),
        ]);
        assert_eq!(found, Vec::<String>::new());
        let found = clashes(&[
            Section::in_field("Field", "a field", STEP),
            Section::in_field("Field", "a field", PLAY),
            Section::in_field("Other", "another field", STEP),
        ]);
        assert_eq!(found.len(), 1, "one field's two Escapes clash: {found:?}");
    }
}
