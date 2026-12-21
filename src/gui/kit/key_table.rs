use crate::gui::theme::{Type, XS, colors};
use gpui::{Action, App, IntoElement, KeyBinding, Modifiers, ParentElement, Styled, div, px};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Shift,
    Ctrl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chord {
    Plain(&'static str),
    Shift(&'static str),
    Ctrl(&'static str),
    CtrlShift(&'static str),
    Alt(&'static str),
    CtrlAlt(&'static str),
    Digit,
    CtrlDigit,
    AltDigit,
    Arrows,
    ShiftArrows,
    CtrlAltArrows,
    Click(Held),
    OneToNine,
}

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

    pub fn keys(&self) -> String {
        self.chords
            .iter()
            .map(|chord| chord.words())
            .collect::<Vec<_>>()
            .join(" or ")
    }
}

pub fn find<A: Copy>(rows: &[KeyRow<A>], key: &str, modifiers: Modifiers, ctrl: bool) -> Option<A> {
    rows.iter()
        .find(|row| {
            row.chords
                .iter()
                .any(|chord| chord.is(key, modifiers, ctrl))
        })
        .map(|row| row.action)
}

pub type Bound = (Box<dyn Action>, Option<&'static str>);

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

#[derive(Clone, Debug)]
pub struct Line {
    keys: String,
    words: &'static str,
    chords: &'static [Chord],
}

#[derive(Clone, Debug)]
pub struct Section {
    pub heading: &'static str,
    mode: Option<&'static str>,
    field: bool,
    lines: Vec<Line>,
    note: Option<&'static str>,
    orders: &'static [Chord],
}

impl Section {
    pub(crate) fn push<A>(&mut self, row: &KeyRow<A>) {
        self.lines.push(Line {
            keys: row.keys(),
            words: row.words,
            chords: row.chords,
        });
    }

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

    pub fn orders(mut self, chords: &'static [Chord]) -> Self {
        self.orders = chords;
        self
    }

    fn orders_stroke(&self, stroke: &Stroke) -> bool {
        self.orders
            .iter()
            .any(|chord| chord.strokes().contains(stroke))
    }

    pub fn note(mut self, words: &'static str) -> Self {
        self.note = Some(words);
        self
    }

    pub fn in_mode<A>(heading: &'static str, mode: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            mode: Some(mode),
            ..Self::new(heading, rows)
        }
    }

    pub fn in_field<A>(heading: &'static str, field: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            mode: Some(field),
            field: true,
            ..Self::new(heading, rows)
        }
    }

    pub fn lines(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.lines
            .iter()
            .map(|line| (line.keys.as_str(), line.words))
    }
}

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
