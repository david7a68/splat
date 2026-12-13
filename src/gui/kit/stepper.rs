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
use crate::gui::theme::{Density, HAIRLINE_WIDTH, S, Type, XS};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    ScrollDelta, SharedString, Styled, Window, div, px,
};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// The narrowest well: a control's least width.
pub const MIN_WELL: Pixels = px(40.0);

fn gap() -> Pixels {
    XS / 2.0
}

/// Reserve both buttons and start the resting value at the text field's first digit.
/// A long list can reveal the field on demand without keeping an input per row.
pub fn resting(well: Pixels, value: impl IntoElement) -> gpui::Div {
    let side = Density::Read.control() + gap();
    super::h_flex()
        .flex_none()
        .w(well + side * 2.)
        .pl(side + HAIRLINE_WIDTH + S)
        .child(value)
}

type OnValue = Rc<dyn Fn(&i64, &mut Window, &mut App)>;
/// Steps by a count (down when negative); whether the value changed.
type StepBy = Rc<dyn Fn(i64, &mut Window, &mut App) -> bool>;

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

    event_handler!(
        /// The new value, after a − or + or a typed number.
        on_change(&i64)
    );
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
    /// It adds with saturation, so a step from near a limit of `i64` stays at that limit.
    fn step(self, value: i64, by: i64) -> i64 {
        let next = value.saturating_add(by);
        if self == Self::Change && next == 0 {
            next.saturating_add(by)
        } else {
            next
        }
    }

    /// `steps` steps of `step` from `from` (down when negative), each kept to `low..=high`; it
    /// stops at a limit. The one path of every step: − and +, Up and Down, and the wheel.
    fn steps(self, from: i64, step: i64, steps: i64, (low, high): (i64, i64)) -> i64 {
        let by = if steps < 0 { -step } else { step };
        let mut at = from;
        for _ in 0..steps.unsigned_abs() {
            let next = self.step(at, by).clamp(low, high);
            if next == at {
                break;
            }
            at = next;
        }
        at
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
        // The value a step starts from: the drawn one, or the last one a step sent since this
        // frame was drawn, so two steps before the next frame are two (`steps`). Each frame
        // starts again from the drawn value.
        let sent = window.use_keyed_state(child("sent"), cx, |_, _| None::<i64>);
        sent.update(cx, |sent, _| *sent = None);
        let (shown, step, range) = (self.shown, self.step, (low, high));
        let from = {
            let sent = sent.clone();
            move |cx: &App| sent.read(cx).unwrap_or(value)
        };
        // `by` steps (down when negative); whether the value changed.
        let step_by: StepBy = {
            let (typed, on_change, from) = (typed.clone(), self.on_change.clone(), from.clone());
            Rc::new(move |by: i64, window: &mut Window, cx: &mut App| {
                let start = from(cx);
                let to = shown.steps(start, step, by, range);
                if to == start {
                    return false;
                }
                sent.update(cx, |sent, _| *sent = Some(to));
                typed.update(cx, |typed, _| *typed = None);
                if let Some(on_change) = &on_change {
                    on_change(&to, window, cx);
                }
                window.refresh();
                true
            })
        };
        let press = |by: i64| {
            let step_by = step_by.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                step_by(by, window, cx);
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
        // Up and Down in the well: a step, as + and − take it. The well's text input binds them to
        // its caret moves, so the stepper takes them before it (the capture phase).
        let key_step = |by: i64| {
            let (step_by, disabled) = (step_by.clone(), self.disabled);
            move |window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if !disabled {
                    step_by(by, window, cx);
                }
            }
        };
        let (up, down) = (key_step(1), key_step(-1));
        // The wheel steps it only while the well has the keyboard (the well's focus and blur keep
        // `focused`), up and down, without Ctrl (a zoom), and while a step in its direction can
        // change the value. Any other scroll goes on to the scroll the stepper stands in. It takes
        // the wheel before that scroll does (the capture phase, `wheel_layer`): a scroll area and
        // its bar hear the wheel first in the bubble phase.
        let wheel = window.use_keyed_state(child("wheel"), cx, |_, _| Wheel::default());
        let on_wheel = {
            let (wheel, step_by, disabled) = (wheel.clone(), step_by.clone(), self.disabled);
            move |event: &gpui::ScrollEvent, window: &mut Window, cx: &mut App| {
                if disabled
                    || !wheel.read(cx).focused
                    || event.modifiers.control
                    || event.modifiers.platform
                {
                    return;
                }
                // As the device sent it, before the page's touchpad speed.
                let delta = crate::gui::touchpad::as_sent(event);
                let up = match delta {
                    ScrollDelta::Lines(lines) => lines.y,
                    ScrollDelta::Pixels(moved) => f32::from(moved.y),
                };
                let start = from(cx);
                let room = shown.steps(start, step, if up > 0.0 { 1 } else { -1 }, range);
                if up == 0.0 || room == start {
                    wheel.update(cx, |wheel, _| wheel.rest = px(0.0));
                    return;
                }
                cx.stop_propagation();
                let (steps, rest) = wheel_steps(delta, wheel.read(cx).rest);
                wheel.update(cx, |wheel, _| wheel.rest = rest);
                if steps != 0 {
                    step_by(steps, window, cx);
                }
            }
        };
        div()
            .capture_action(move |_: &gpui_component::input::MoveUp, window, cx| up(window, cx))
            .capture_action(move |_: &gpui_component::input::MoveDown, window, cx| down(window, cx))
            .relative()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(gap())
            .h(Density::Read.control())
            .child(
                IconButton::new(
                    child("less"),
                    icons::SUBTRACT,
                    format!("Decrease {}", self.name),
                )
                .disabled(self.disabled || value <= low)
                .on_click(press(-1)),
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
                    .on_click(press(1)),
            )
            .child(wheel_layer(on_wheel))
    }
}

/// An element over the stepper that hears the wheel over it before any scroll area around it
/// (the capture phase); `on_wheel` stops the scroll there when it takes it.
fn wheel_layer(
    on_wheel: impl Fn(&gpui::ScrollEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    super::covering_canvas(gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                    on_wheel(event, window, cx);
                }
            });
        },
    ))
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

    /// Steps add with saturation and stop at a limit: two steps from one below the largest
    /// number give the largest, never a wrapped one.
    #[test]
    fn steps_saturate_and_stop_at_a_limit() {
        let near = i64::MAX - 1;
        assert_eq!(Shown::Plain.steps(near, 1, 2, (0, i64::MAX)), i64::MAX);
        assert_eq!(Shown::Plain.steps(2, 1, -5, (0, 10)), 0);
        assert_eq!(Shown::Change.steps(1, 1, -1, (-5, 5)), -1);
        assert_eq!(Shown::Plain.steps(3, 4, 2, (0, 100)), 11);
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
