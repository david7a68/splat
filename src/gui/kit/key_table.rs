use crate::gui::theme::{M, S, Type, colors};
use gpui::{
    Action, App, KeyBinding, KeyDownEvent, Keystroke, Modifiers, ParentElement, SharedString,
    Styled, Window, px,
};
use std::rc::Rc;

/// A command takes one press. X11 can send another down without marking it as a repeat.
/// Remember the key alone, since the DM can release a modifier before releasing the key.
pub fn once(event: &KeyDownEvent, window: &Window, cx: &mut App) -> bool {
    if event.is_held || !hold(&event.keystroke.key, window, cx) {
        cx.stop_propagation();
        return false;
    }
    true
}

/// A GPUI action can run before the raw key listener. Remember its key until release.
pub fn hold(key: &str, window: &Window, cx: &mut App) -> bool {
    super::layer::of(window, cx).pressed.insert(key.to_owned())
}

/// Stop a repeat before GPUI can send it to a new control, even a text field.
pub fn waiting(key: &Keystroke, window: &Window, cx: &App) -> bool {
    super::layer::get(window, cx).is_some_and(|layer| layer.pressed.contains(&key.key))
}

/// A GPUI binding that submits on Enter runs instead of the raw key handler.
pub fn submitted(window: &Window, cx: &mut App) {
    hold("enter", window, cx);
}

pub fn release(event: &gpui::KeyUpEvent, window: &mut Window, cx: &mut App) {
    super::layer::of(window, cx)
        .pressed
        .remove(&event.keystroke.key);
}

pub fn deactivate(window: &Window, cx: &mut App) {
    super::layer::of(window, cx).pressed.clear();
}

/// Editing bindings (including newlines in a document) run before raw key handlers.
pub fn capture(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    match event.keystroke.key.as_str() {
        "enter" => (),
        "delete" | "space" if !super::field::typing(window) => (),
        _ => return,
    }
    once(event, window, cx);
}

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
    CtrlZeroToFour,
    AltDigit,
    Arrows,
    ShiftArrows,
    CtrlAltArrows,
    Click(Held),
    OneToNine,
}

// The app's key rows and the controls that take these keys first share the chords.
pub const ESCAPE: Chord = Chord::Plain("escape");
pub const UNDO: Chord = Chord::Ctrl("z");
pub const REDO: Chord = Chord::CtrlShift("z");

/// The same keys apply to the text of a field and to its buttons and links.
pub fn undo_direction(event: &KeyDownEvent, cx: &App) -> Option<bool> {
    let redo = REDO.pressed(event, cx);
    (redo || UNDO.pressed(event, cx)).then_some(redo)
}

fn key_words(key: &str) -> String {
    match key {
        "pagedown" => "PageDown".to_owned(),
        "pageup" => "PageUp".to_owned(),
        key => splat_content::content::stat_blocks::capital(key),
    }
}

const ARROWS: [&str; 4] = ["left", "right", "up", "down"];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

impl Chord {
    fn parts(self) -> (&'static str, &'static str) {
        match self {
            Self::Plain(k) => ("", k),
            Self::Shift(k) => ("Shift+", k),
            Self::Ctrl(k) => ("Ctrl+", k),
            Self::CtrlShift(k) => ("Ctrl+Shift+", k),
            Self::Alt(k) => ("Alt+", k),
            Self::CtrlAlt(k) => ("Ctrl+Alt+", k),
            Self::Digit => ("", "0 to 9"),
            Self::CtrlDigit => ("Ctrl+", "1 to 9"),
            Self::CtrlZeroToFour => ("Ctrl+", "0 to 4"),
            Self::AltDigit => ("Alt+", "1 to 9"),
            Self::Arrows => ("", "arrows"),
            Self::ShiftArrows => ("Shift+", "arrows"),
            Self::CtrlAltArrows => ("Ctrl+Alt+", "arrows"),
            Self::Click(Held::Shift) => ("Shift+", "click"),
            Self::Click(Held::Ctrl) => ("Ctrl+", "click"),
            Self::OneToNine => ("", "1 to 9"),
        }
    }

    pub fn words(self) -> String {
        let (prefix, key) = self.parts();
        match key {
            "click" | "arrows" if !prefix.is_empty() => format!("{prefix}{key}"),
            _ => format!("{prefix}{}", key_words(key)),
        }
    }

    fn keys(self) -> &'static [&'static str] {
        match self {
            Self::Digit => &DIGITS,
            Self::CtrlZeroToFour => &DIGITS[..5],
            Self::OneToNine | Self::CtrlDigit | Self::AltDigit => &DIGITS[1..],
            Self::Arrows | Self::ShiftArrows | Self::CtrlAltArrows => &ARROWS,
            _ => &[],
        }
    }

    fn strokes(self) -> Vec<String> {
        let (prefix, key) = self.parts();
        let prefix = prefix.to_lowercase().replace('+', "-");
        match self.keys() {
            [] => vec![format!("{prefix}{key}")],
            keys => keys.iter().map(|key| format!("{prefix}{key}")).collect(),
        }
    }

    pub fn pressed(self, event: &KeyDownEvent, cx: &App) -> bool {
        let keys = &event.keystroke;
        self.is(&keys.key, keys.modifiers, keys.modifiers.secondary(cx))
    }

    pub fn is(self, key: &str, modifiers: Modifiers, ctrl: bool) -> bool {
        let (prefix, name) = self.parts();
        let held = ["Ctrl", "Shift", "Alt"].map(|name| prefix.contains(name));
        let ctrl = ctrl || modifiers.control || modifiers.platform;
        held == [ctrl, modifiers.shift, modifiers.alt]
            && !matches!(self, Self::Click(_))
            && match self.keys() {
                [] => name == key,
                keys => keys.contains(&key),
            }
    }
}

#[macro_export]
macro_rules! key_actions {
    ($(#[$meta:meta])* $vis:vis $action:ident, $table:ident { $($name:ident [$($key:expr),+] => $words:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        $vis enum $action { $($name),+ }

        $vis const $table: &[$crate::gui::kit::KeyRow<$action>] = &[
            $($crate::gui::kit::KeyRow::new($action::$name, &[$($key),+], $words)),+
        ];
    };
}
pub use crate::key_actions as actions;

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
        words(self.chords)
    }
}

fn words(chords: &[Chord]) -> String {
    let words: Vec<_> = chords.iter().map(|chord| chord.words()).collect();
    words.join(" or ")
}

pub fn find<A: Copy>(rows: &[KeyRow<A>], key: &str, modifiers: Modifiers, ctrl: bool) -> Option<A> {
    let pressed = |chord: &Chord| chord.is(key, modifiers, ctrl);
    let row = rows.iter().find(|row| row.chords.iter().any(pressed));
    row.map(|row| row.action)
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
            let when = context
                .map(|c| Rc::new(gpui::KeyBindingContextPredicate::parse(c).expect("key context")));
            for &chord in row.chords {
                if matches!(chord, Chord::Click(_)) {
                    continue;
                }
                for keys in chord.strokes() {
                    let action = action.boxed_clone();
                    let binding = KeyBinding::load(&keys, action, when.clone(), false, None, cx);
                    out.push(binding.expect("table keystroke"));
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Section {
    pub heading: SharedString,
    #[cfg(feature = "test-support")]
    mode: Option<&'static str>,
    #[cfg(feature = "test-support")]
    field: bool,
    lines: Vec<(&'static [Chord], SharedString)>,
    note: Option<&'static str>,
    orders: &'static [Chord],
}

impl Section {
    pub fn push<A>(&mut self, row: &KeyRow<A>) {
        self.push_words(row, row.words);
    }

    /// The row, with what its key does here.
    pub fn push_words<A>(&mut self, row: &KeyRow<A>, words: impl Into<SharedString>) {
        self.lines.push((row.chords, words.into()));
    }

    pub fn new<A>(heading: impl Into<SharedString>, rows: &[KeyRow<A>]) -> Self {
        Self {
            heading: heading.into(),
            lines: rows
                .iter()
                .map(|row| (row.chords, row.words.into()))
                .collect(),
            ..Default::default()
        }
    }

    properties! { orders(&'static [Chord]), note(&'static str), }

    #[cfg(feature = "test-support")]
    fn orders_stroke(&self, stroke: &str) -> bool {
        let mut orders = self.orders.iter().flat_map(|chord| chord.strokes());
        orders.any(|key| key == stroke)
    }

    pub fn in_mode<A>(heading: &'static str, _mode: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            #[cfg(feature = "test-support")]
            mode: Some(_mode),
            ..Self::new(heading, rows)
        }
    }

    pub fn in_field<A>(heading: &'static str, _field: &'static str, rows: &[KeyRow<A>]) -> Self {
        Self {
            #[cfg(feature = "test-support")]
            mode: Some(_field),
            #[cfg(feature = "test-support")]
            field: true,
            ..Self::new(heading, rows)
        }
    }

    /// The rows that have each of the words, in the key, the act or the heading.
    pub fn having(&self, words: &str) -> Option<Self> {
        let words = words.to_lowercase();
        let heading = self.heading.to_lowercase();
        let mut found = self.clone();
        found.note = None;
        found.lines.retain(|(chords, line)| {
            let line = format!("{} {heading} {}", self::words(chords), line).to_lowercase();
            words.split_whitespace().all(|word| line.contains(word))
        });
        (!found.lines.is_empty()).then_some(found)
    }

    pub fn lines(&self) -> impl Iterator<Item = (String, SharedString)> {
        self.lines
            .iter()
            .map(|(keys, line)| (words(keys), line.clone()))
    }
}

#[cfg(feature = "test-support")]
pub fn clashes(sections: &[Section]) -> Vec<String> {
    let mut rows = Vec::new();
    for section in sections {
        for (chords, line) in &section.lines {
            for stroke in chords.iter().flat_map(|chord| chord.strokes()) {
                rows.push((section, line, stroke));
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
            if live_together && !ordered && stroke == other_stroke && line != other {
                found.push(format!(
                    "{stroke:?}: \u{201c}{}\u{201d} and \u{201c}{}\u{201d}",
                    line, other
                ));
            }
        }
    }
    found
}

pub fn panel(sections: &[Section]) -> gpui::Div {
    super::v_flex()
        .gap(M)
        .children(sections.iter().map(|section| {
            super::v_flex()
                .gap(px(2.0))
                .child(super::text(
                    Type::Heading,
                    colors().text,
                    section.heading.clone(),
                ))
                .child(rows(section))
        }))
}

/// The rows of a section under a heading of the caller.
pub fn rows(section: &Section) -> gpui::Div {
    let c = colors();
    super::v_flex()
        .gap(px(2.0))
        .children(section.lines().map(|(keys, words)| {
            let keys = super::text(Type::Strong, c.text, keys);
            super::flex_row()
                .items_start()
                .gap(S)
                .child(keys.w(px(168.)).flex_none())
                .child(super::body_text(words).flex_1().min_w_0())
        }))
        .children(section.note.map(super::secondary_text))
}

#[cfg(test)]
mod tests {
    use super::{Chord, Held, KeyRow, Section, clashes, find};
    use gpui::Modifiers;

    #[test]
    fn dispatch_and_conflicts() {
        use Chord::*;
        const ROWS: &[KeyRow<u8>] = &[
            KeyRow::new(1, &[Plain("n")], "Next"),
            KeyRow::new(2, &[Plain("u"), Ctrl("z")], "Undo"),
            KeyRow::new(3, &[CtrlDigit], "Arm"),
            KeyRow::new(4, &[Click(Held::Ctrl)], "Target"),
            KeyRow::new(5, &[CtrlShift("tab"), Alt("f6")], "Tab"),
        ];
        for (key, control, shift, expected) in [
            ("n", false, false, Some(1)),
            ("n", false, true, None),
            ("z", true, false, Some(2)),
            ("3", true, false, Some(3)),
            ("0", true, false, None),
            ("tab", true, true, Some(5)),
            ("tab", true, false, None),
        ] {
            let mods = Modifiers {
                control,
                shift,
                ..Default::default()
            };
            assert_eq!(find(ROWS, key, mods, control), expected);
        }
        assert_eq!(ROWS[3].keys(), "Ctrl+click");
        assert_eq!(ROWS[4].keys(), "Ctrl+Shift+Tab or Alt+F6");
        const APP: &[KeyRow<u8>] = &[KeyRow::new(0, &[Ctrl("3")], "App")];
        assert_eq!(
            clashes(&[Section::new("App", APP), Section::new("Page", ROWS)]).len(),
            1
        );
        assert!(
            clashes(&[
                Section::in_mode("Play", "play", ROWS),
                Section::in_mode("Arrange", "arrange", APP)
            ])
            .is_empty()
        );
    }
}
