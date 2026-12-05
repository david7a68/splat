//! A whole number with − and +: `Decrease <name>`, the number in a well
//! the DM can type in, then `Increase <name>`. At a limit the − or + is disabled. A typed number
//! keeps to the range; a value already outside it only steps back towards it, never further, as
//! the stepper does. `.change()` shows a change (`+3`, `−1`) whose steps skip 0; `.signed()` a
//! modifier (`+0`, `−1`); `.grouped()` a count with its digits grouped (`1,000`).
//!
//! The well keeps the DM's words while they type: an empty well, a lone sign or a number out of
//! range stays as typed, and never jumps back to the old number between keys. Each whole number
//! typed is the value at once, or with `.on_enter_or_leave()` only on Enter or when the well loses
//! the keyboard (one command for a running fight). Escape, − and + drop the typed words; so does
//! leaving the well. Up and Down in the well do what + and − do, and nothing at a limit. So does
//! the wheel over the stepper while its well has the keyboard, a notch or a touchpad's control
//! height a step; without the keyboard the wheel scrolls the page (`wheel_steps`).
//!
//! ```ignore
//! kit::Stepper::new(("hp", id), "Current HP", hp, 0..=max)
//!     .well(well)
//!     .on_change(cx.listener(move |root, value: &i64, _, cx| { …; cx.notify() }))
//! ```
use super::{IconButton, TextField};
use crate::gui::icons;
use crate::gui::theme::{Density, Type, XS};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    ScrollDelta, SharedString, Styled, Window, div, px,
};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// The narrowest well: a control's least width.
pub const MIN_WELL: Pixels = px(40.0);

type OnValue = Rc<dyn Fn(&i64, &mut Window, &mut App)>;

/// How the well shows its number.
#[derive(Clone, Copy, Default, PartialEq)]
enum Shown {
    /// `3`
    #[default]
    Plain,
    /// `+3`, `−1`: a change, whose steps skip 0.
    Change,
    /// `+3`, `+0`, `−1`: a modifier.
    Signed,
    /// `1,000`: a count with its digits grouped.
    Grouped,
}

#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    name: SharedString,
    value: i64,
    range: RangeInclusive<i64>,
    well: Pixels,
    disabled: bool,
    shown: Shown,
    on_change: Option<OnValue>,
    on_enter_or_leave: bool,
    /// How far − and + move it; a typed number is taken as typed.
    step: i64,
}

impl Stepper {
    /// `name` names the value: its − is `Decrease <name>`, its + `Increase <name>`.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: i64,
        range: RangeInclusive<i64>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            value,
            range,
            well: MIN_WELL,
            disabled: false,
            shown: Shown::Plain,
            on_change: None,
            on_enter_or_leave: false,
            step: 1,
        }
    }

    /// The well's width. A block of steppers gives each the same one ([`well_for`]), so every −
    /// and every + of the block share an x.
    pub fn well(mut self, well: Pixels) -> Self {
        self.well = well;
        self
    }

    /// − and + move it by `step` (a row height in steps of 4); a typed number is still the
    /// value as typed, kept to the range, for the caller to fit to its own rule.
    pub fn step(mut self, step: i64) -> Self {
        self.step = step.max(1);
        self
    }

    /// Shown, not changeable (a sheet this sign-in cannot edit).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A change (`+3`, `−1`): its − and + step over 0, which changes nothing.
    pub fn change(mut self) -> Self {
        self.shown = Shown::Change;
        self
    }

    /// A modifier (`+2`, `+0`, `−1`): typed with a true minus, a hyphen or a `+`.
    pub fn signed(mut self) -> Self {
        self.shown = Shown::Signed;
        self
    }

    /// A typed number becomes the value only on Enter or when the well loses the keyboard, so
    /// the words typed in between are one change (a running fight's command, its Log line and
    /// its Undo step). − and + still change it at once.
    pub fn on_enter_or_leave(mut self) -> Self {
        self.on_enter_or_leave = true;
        self
    }

    /// A count that can reach the thousands (a group's member count): `1,000`, typed with or
    /// without the commas.
    pub fn grouped(mut self) -> Self {
        self.shown = Shown::Grouped;
        self
    }

    /// The new value, after a − or + or a typed number.
    pub fn on_change(mut self, handler: impl Fn(&i64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// What a text field takes around its words: the input's own padding (10 px a side), the
/// frame's `XS` a side, a focus border a side, and room for the caret.
const FIELD_CHROME: Pixels = px(36.0);

/// A well that holds `digits` characters of the stepper's number, never below [`MIN_WELL`].
pub fn well_for(window: &Window, digits: usize) -> Pixels {
    (super::measure::digit_width(window, Type::Body) * digits as f32 + FIELD_CHROME).max(MIN_WELL)
}

/// The characters a whole number shows: its digits, and a minus sign when it is negative.
pub fn digits(value: i64) -> usize {
    value
        .unsigned_abs()
        .checked_ilog10()
        .map_or(1, |log| log as usize + 1)
        + usize::from(value < 0)
}

/// A typed number, with a true minus or a hyphen, a `+`, and commas or spaces between digits.
fn parse(words: &str) -> Option<i64> {
    crate::design::parse_signed(
        &words
            .chars()
            .filter(|c| *c != ',' && !c.is_whitespace())
            .collect::<String>(),
    )
}

impl Shown {
    /// The words the well shows for `value`.
    fn words(self, value: i64) -> String {
        match self {
            Self::Plain => value.to_string(),
            Self::Change | Self::Signed => crate::design::signed(value),
            Self::Grouped => {
                let digits = crate::design::grouped_number(value.unsigned_abs() as usize);
                if value < 0 {
                    format!("\u{2212}{digits}")
                } else {
                    digits
                }
            }
        }
    }

    /// One step from `value` by `by` (± the step): a change steps over 0.
    fn step(self, value: i64, by: i64) -> i64 {
        let next = value + by;
        if self == Self::Change && next == 0 {
            next + by
        } else {
            next
        }
    }
}

/// The stepper's wheel: whether its well has the keyboard, and the part of a touchpad's move
/// that has not made a step yet.
#[derive(Default)]
struct Wheel {
    focused: bool,
    rest: Pixels,
}

/// The steps a wheel or touchpad move gives (up is more), with the touchpad's rest for the next
/// move: one step a notch, and one a control height of a touchpad's move.
fn wheel_steps(delta: ScrollDelta, rest: Pixels) -> (i64, Pixels) {
    match delta {
        ScrollDelta::Lines(lines) if lines.y != 0.0 => (lines.y.signum() as i64, px(0.0)),
        ScrollDelta::Lines(_) => (0, rest),
        ScrollDelta::Pixels(moved) => {
            let height = Density::Read.control();
            let total = rest + moved.y;
            let steps = (total / height).trunc();
            (steps as i64, total - height * steps)
        }
    }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = self.value;
        let (low, high) = (
            (*self.range.start()).min(value),
            (*self.range.end()).max(value),
        );
        let child = |part: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), part.into())
        };
        // The DM's words while they type, until Enter, Escape, a step or leaving the well.
        let typed = window.use_keyed_state(child("typed"), cx, |_, _| None::<String>);
        let words = typed
            .read(cx)
            .clone()
            .unwrap_or_else(|| self.shown.words(value));
        let send = |to: i64, on_change: Option<OnValue>| {
            let typed = typed.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                typed.update(cx, |typed, _| *typed = None);
                if let Some(on_change) = &on_change {
                    on_change(&to, window, cx);
                }
            }
        };
        // A whole number typed is the value, kept to the range.
        let apply = {
            let on_change = self.on_change.clone();
            move |words: &str, window: &mut Window, cx: &mut App| {
                let Some(number) = parse(words) else {
                    return;
                };
                let number = number.clamp(low, high);
                if number != value
                    && let Some(on_change) = &on_change
                {
                    on_change(&number, window, cx);
                }
            }
        };
        let apply = Rc::new(apply);
        // Enter or leaving the well: the typed words, once, then the value's own words.
        let settle = {
            let (typed, apply) = (typed.clone(), apply.clone());
            Rc::new(move |window: &mut Window, cx: &mut App| {
                let Some(words) = typed.update(cx, |typed, _| typed.take()) else {
                    return;
                };
                apply(&words, window, cx);
                window.refresh();
            })
        };
        let at_once = !self.on_enter_or_leave;
        let shown = self.shown;
        let (less, more) = (
            shown.step(value, -self.step).clamp(low, high),
            shown.step(value, self.step).clamp(low, high),
        );
        // Up and Down in the well: a step, as + and − take it. The well's text input binds them to
        // its caret moves, so the stepper takes them before it (the capture phase).
        let key_step = |to: i64| {
            let (send, disabled) = (send(to, self.on_change.clone()), self.disabled);
            move |window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if !disabled && to != value {
                    let key = gpui::ClickEvent::Keyboard(gpui::KeyboardClickEvent {
                        button: gpui::KeyboardButton::Enter,
                        bounds: gpui::Bounds::default(),
                    });
                    send(&key, window, cx);
                    window.refresh();
                }
            }
        };
        let (up, down) = (key_step(more), key_step(less));
        // The wheel steps it only while the well has the keyboard (the well's focus and blur keep
        // `focused`); else it goes on to the scroll the stepper stands in.
        let wheel = window.use_keyed_state(child("wheel"), cx, |_, _| Wheel::default());
        let on_wheel = {
            let (wheel, typed, on_change) = (wheel.clone(), typed.clone(), self.on_change.clone());
            let (disabled, step) = (self.disabled, self.step);
            move |event: &gpui::ScrollEvent, window: &mut Window, cx: &mut App| {
                if disabled || !wheel.read(cx).focused {
                    return;
                }
                cx.stop_propagation();
                let rest = wheel.read(cx).rest;
                let (steps, rest) = wheel_steps(event.delta, rest);
                wheel.update(cx, |wheel, _| wheel.rest = rest);
                let by = if steps > 0 { step } else { -step };
                let to = (0..steps.abs()).fold(value, |at, _| shown.step(at, by).clamp(low, high));
                if to != value {
                    typed.update(cx, |typed, _| *typed = None);
                    if let Some(on_change) = &on_change {
                        on_change(&to, window, cx);
                    }
                    window.refresh();
                }
            }
        };
        div()
            .capture_action(move |_: &gpui_component::input::MoveUp, window, cx| up(window, cx))
            .capture_action(move |_: &gpui_component::input::MoveDown, window, cx| down(window, cx))
            .on_scroll(on_wheel)
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(XS / 2.0)
            .h(Density::Read.control())
            .child(
                IconButton::new(
                    child("less"),
                    icons::SUBTRACT,
                    format!("Decrease {}", self.name),
                )
                .disabled(self.disabled || value <= low)
                .on_click(send(less, self.on_change.clone())),
            )
            .child(
                TextField::new(child("well"), words)
                    .name(self.name.clone())
                    .width(self.well)
                    .disabled(self.disabled)
                    .on_change({
                        let typed = typed.clone();
                        move |words: &str, window, cx| {
                            typed.update(cx, |typed, _| *typed = Some(words.to_owned()));
                            if at_once {
                                apply(words, window, cx);
                            }
                        }
                    })
                    .on_enter({
                        let settle = settle.clone();
                        move |window, cx| settle(window, cx)
                    })
                    .on_focused({
                        let wheel = wheel.clone();
                        move |_: &mut Window, cx: &mut App| {
                            wheel.update(cx, |wheel, _| wheel.focused = true)
                        }
                    })
                    .on_blur(move |window: &mut Window, cx: &mut App| {
                        wheel.update(cx, |wheel, _| *wheel = Wheel::default());
                        settle(window, cx)
                    })
                    .on_escape({
                        let typed = typed.clone();
                        move |window, cx| {
                            typed.update(cx, |typed, _| *typed = None);
                            window.refresh();
                        }
                    }),
            )
            .child(
                IconButton::new(child("more"), icons::ADD, format!("Increase {}", self.name))
                    .disabled(self.disabled || value >= high)
                    .on_click(send(more, self.on_change)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_and_typed_numbers() {
        assert_eq!(digits(0), 1);
        assert_eq!(digits(145), 3);
        assert_eq!(digits(-12), 3);
        assert_eq!(parse(" −3 "), Some(-3));
        assert_eq!(parse("12"), Some(12));
        assert_eq!(parse("x"), None);
        assert_eq!(parse("+2"), Some(2));
        assert_eq!(parse("1,000"), Some(1000));
        assert_eq!(Shown::Change.words(-1), "\u{2212}1");
        assert_eq!(Shown::Change.words(3), "+3");
        assert_eq!(Shown::Grouped.words(12_345), "12,345");
        assert_eq!(Shown::Change.step(1, -1), -1);
        assert_eq!(Shown::Change.step(-1, 1), 1);
        assert_eq!(Shown::Plain.step(1, -1), 0);
        assert_eq!(Shown::Signed.words(0), "+0");
        assert_eq!(Shown::Signed.step(1, -1), 0);
        assert_eq!(Shown::Plain.step(72, 4), 76);
    }

    /// A notch is a step whatever lines it reports; a touchpad's move steps once a control
    /// height and keeps the rest for the next move.
    #[test]
    fn wheel_steps_by_notch_and_by_control_height() {
        let lines = |y| ScrollDelta::Lines(gpui::point(0.0, y));
        let moved = |y| ScrollDelta::Pixels(gpui::point(px(0.0), px(y)));
        let height = f32::from(Density::Read.control());
        assert_eq!(wheel_steps(lines(3.0), px(5.0)), (1, px(0.0)));
        assert_eq!(wheel_steps(lines(-1.0), px(0.0)), (-1, px(0.0)));
        assert_eq!(
            wheel_steps(moved(height - 1.0), px(0.0)),
            (0, px(height - 1.0))
        );
        assert_eq!(wheel_steps(moved(2.0), px(height - 1.0)), (1, px(1.0)));
        assert_eq!(wheel_steps(moved(-2.0 * height), px(0.0)), (-2, px(0.0)));
    }
}
