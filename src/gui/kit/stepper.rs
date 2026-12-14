//! A whole number with − and +: `Decrease <name>`, the number in a well
//! the DM can type in, then `Increase <name>`. At a limit the − or + is disabled. A typed number
//! keeps to the range; a value already outside it only steps back towards it, never further, as
//! the stepper does. `.change()` shows a change (`+3`, `−1`) whose steps skip 0; `.signed()` a
//! modifier (`+0`, `−1`); `.grouped()` a count with its digits grouped (`1,000`).
//!
//! The well keeps the DM's words while they type: an empty well, a lone sign or a number out of
//! range stays as typed, and never jumps back to the old number between keys. Each whole number
//! typed is the value at once, or with `.on_enter_or_leave()` only on Enter or when the well loses
//! the keyboard (one command for a running fight). A step starts at the number on screen.
//! With a separate confirmation the review keeps rejected words too. Up and Down in
//! the well do what + and − do, and nothing at a limit.
//! The wheel and touchpad always scroll the enclosing view.
//!
//! ```ignore
//! kit::Stepper::new(("hp", id), "Current HP", hp, 0..=max)
//!     .well(well)
//!     .on_change(cx.listener(move |root, value: &i64, _, cx| { …; cx.notify() }))
//! ```
use super::{IconButton, TextField};
use crate::gui::icons;
use crate::gui::theme::{Density, HAIRLINE_WIDTH, S, Type, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div, px,
};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// The narrowest well: a control's least width.
pub const MIN_WELL: Pixels = px(40.0);

fn gap() -> Pixels {
    XS / 2.0
}

/// Align the resting value with the field's first digit. A row that never
/// shows a stepper can use the decrease button's space for its description.
pub fn resting(well: Pixels, adjustable: bool, value: impl IntoElement) -> gpui::Div {
    let side = Density::Read.control() + gap();
    let before = if adjustable { side } else { px(0.) };
    super::h_flex()
        .flex_none()
        .w(well + before + side)
        .pl(before + HAIRLINE_WIDTH + S)
        .child(value)
}

type OnValue = Rc<dyn Fn(&i64, &mut Window, &mut App)>;
type OnReview = Rc<dyn Fn(&Result<i64, String>, &mut Window, &mut App)>;

/// A live value, one command on Enter or blur, or a proposal with a
/// separate confirmation. Only that last owner also keeps invalid input.
enum Commit {
    Immediate,
    OnLeave,
    Review {
        rejected: Option<String>,
        report: OnReview,
    },
}
/// Step down for a negative count.
type StepBy = Rc<dyn Fn(i64, &mut Window, &mut App)>;

/// Between draws, another key may have typed or stepped a value already.
#[derive(Default)]
enum Entry {
    #[default]
    Drawn,
    Typed(String),
    /// Kept in the review as well, even when its row scrolls out of view.
    Rejected(String),
    Stepped(i64),
}

impl Entry {
    fn current(&self, value: i64, (low, high): (i64, i64)) -> Option<i64> {
        match self {
            Self::Drawn => Some(value),
            Self::Typed(words) => parse(words).filter(|n| (low..=high).contains(n)),
            Self::Rejected(_) => None,
            Self::Stepped(next) => Some(*next),
        }
    }

    fn step(
        &mut self,
        value: i64,
        shown: Shown,
        step: i64,
        by: i64,
        range: (i64, i64),
    ) -> Option<i64> {
        let start = self.current(value, range)?;
        let to = shown.steps(start, step, by, range);
        if to == start {
            return None;
        }
        *self = Self::Stepped(to);
        Some(to)
    }
}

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

/// A grid replaces the note beside a number with its validation error.
enum Feedback {
    Below,
    Beside(Option<String>),
}

#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    name: SharedString,
    value: i64,
    range: RangeInclusive<i64>,
    well: Pixels,
    blocked: Option<SharedString>,
    shown: Shown,
    on_change: Option<OnValue>,
    commit: Commit,
    feedback: Feedback,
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
            blocked: None,
            shown: Shown::Plain,
            on_change: None,
            commit: Commit::Immediate,
            feedback: Feedback::Below,
            step: 1,
        }
    }

    /// In a grid an invalid entry replaces this optional note without adding another row.
    pub fn inline_note(mut self, note: Option<String>) -> Self {
        self.feedback = Feedback::Beside(note);
        self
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

    properties! {
        /// A reason the whole field is locked takes precedence over a limit.
        blocked(reason),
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
        self.commit = Commit::OnLeave;
        self
    }

    /// A separate confirmation must see the whole input, including a rejected
    /// number. Its owner keeps the rejection until correction, Escape or Cancel.
    pub fn review(
        mut self,
        rejected: Option<&str>,
        report: impl Fn(&Result<i64, String>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.commit = Commit::Review {
            rejected: rejected.map(str::to_owned),
            report: Rc::new(report),
        };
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
    well_for_digit_width(super::measure::digit_width(window, Type::Body), digits)
}

/// A list measures its digits once for all the rows on screen.
pub fn well_for_digit_width(digit: Pixels, digits: usize) -> Pixels {
    (digit * digits as f32 + FIELD_CHROME).max(MIN_WELL)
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
    /// stops at a limit. The one path of every step: − and +, Up and Down.
    fn steps(self, from: i64, step: i64, steps: i64, (low, high): (i64, i64)) -> i64 {
        let by = if steps < 0 { -step } else { step };
        let mut at = from;
        for _ in 0..steps.unsigned_abs() {
            // A stale value may move back toward the current range. It
            // cannot extend the range for typing or for a step away.
            let next = self.step(at, by).clamp(low.min(at), high.max(at));
            if next == at {
                break;
            }
            at = next;
        }
        at
    }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = self.value;
        let (low, high) = self.range.into_inner();
        let child = |part: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), part.into())
        };
        let (shown, step, range) = (self.shown, self.step, (low, high));
        let at_once = !matches!(self.commit, Commit::OnLeave);
        let entry = window.use_keyed_state(child("entry"), cx, |_, _| Entry::Drawn);
        if let Commit::Review {
            rejected: Some(words),
            ..
        } = &self.commit
        {
            if !matches!(entry.read(cx), Entry::Rejected(previous) if previous == words) {
                entry.update(cx, |entry, _| *entry = Entry::Rejected(words.clone()));
            }
        } else if matches!(entry.read(cx), Entry::Stepped(_) | Entry::Rejected(_)) {
            entry.update(cx, |entry, _| *entry = Entry::Drawn);
        }
        let (on_change, review) = match self.commit {
            Commit::Review { report, .. } => {
                let accepted = report.clone();
                let change: OnValue = Rc::new(move |n, window, cx| accepted(&Ok(*n), window, cx));
                (Some(change), Some(report))
            }
            _ => (self.on_change, None),
        };
        let words = match entry.read(cx) {
            Entry::Typed(words) | Entry::Rejected(words) => words.clone(),
            _ => shown.words(value),
        };
        let current = entry.read(cx).current(value, range);
        let warning = current.is_none().then(|| {
            if parse(&words).is_none() {
                return SharedString::from("Enter a whole number.");
            }
            SharedString::from(format!(
                "Enter {} to {}.",
                shown.words(low),
                shown.words(high)
            ))
        });
        let step_by: StepBy = {
            let (entry, on_change) = (entry.clone(), on_change.clone());
            Rc::new(move |by: i64, window: &mut Window, cx: &mut App| {
                let Some(to) =
                    entry.update(cx, |entry, _| entry.step(value, shown, step, by, range))
                else {
                    return;
                };
                if let Some(on_change) = &on_change {
                    on_change(&to, window, cx);
                }
                window.refresh();
            })
        };
        let press = |by: i64| {
            let step_by = step_by.clone();
            move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                step_by(by, window, cx);
            }
        };
        // Never send a prefix or a clamped substitute for a deferred command.
        let settle = {
            let (entry, on_change) = (entry.clone(), on_change.clone());
            let locked = self.blocked.is_some();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if !matches!(entry.read(cx), Entry::Typed(_)) {
                    return;
                }
                let Some(number) = entry.read(cx).current(value, range) else {
                    return;
                };
                if !at_once
                    && !locked
                    && number != value
                    && let Some(change) = &on_change
                {
                    change(&number, window, cx);
                }
                entry.update(cx, |entry, _| *entry = Entry::Drawn);
                window.refresh();
            })
        };
        // A pointer step on a pending edit must not blur the well and commit the
        // unstepped number on mouse-down. Only a completed click takes the step.
        let button = |button: IconButton| {
            let entry = entry.clone();
            div()
                .flex_none()
                .capture_any_mouse_down(move |event, window, cx| {
                    if event.button == gpui::MouseButton::Left
                        && matches!(entry.read(cx), Entry::Typed(_))
                    {
                        window.prevent_default();
                    }
                })
                .child(button)
        };
        // Up and Down in the well: a step, as + and − take it. The well's text input binds them to
        // its caret moves, so the stepper takes them before it (the capture phase).
        let key_step = |by: i64| {
            let (step_by, disabled) = (step_by.clone(), self.blocked.is_some());
            move |window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                if !disabled {
                    step_by(by, window, cx);
                }
            }
        };
        let (up, down) = (key_step(1), key_step(-1));
        let controls = div()
            .capture_action(move |_: &gpui_component::input::MoveUp, window, cx| up(window, cx))
            .capture_action(move |_: &gpui_component::input::MoveDown, window, cx| down(window, cx))
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(gap())
            .h(Density::Read.control())
            .child(button(
                IconButton::new(
                    child("less"),
                    icons::SUBTRACT,
                    format!("Decrease {}", self.name),
                )
                .blocked(
                    self.blocked
                        .clone()
                        .or_else(|| warning.clone())
                        .or_else(|| {
                            current
                                .is_some_and(|n| n <= low)
                                .then(|| format!("Minimum {}", self.shown.words(low)).into())
                        }),
                )
                .on_click(press(-1)),
            ))
            .child(
                TextField::new(child("well"), words)
                    .name(self.name.clone())
                    .warning(warning.clone())
                    .width(self.well)
                    .disabled(self.blocked.is_some())
                    .on_change({
                        let entry = entry.clone();
                        let review = review.clone();
                        move |words: &str, window, cx| {
                            let next = Entry::Typed(words.to_owned());
                            let number = next.current(value, range);
                            if number.is_none()
                                && let Some(report) = &review
                            {
                                entry.update(cx, |entry, _| {
                                    *entry = Entry::Rejected(words.to_owned())
                                });
                                report(&Err(words.to_owned()), window, cx);
                                window.refresh();
                                return;
                            }
                            entry.update(cx, |entry, _| *entry = next);
                            if at_once
                                && let Some(number) = number
                                && (review.is_some() || number != value)
                                && let Some(change) = &on_change
                            {
                                change(&number, window, cx);
                            }
                            window.refresh();
                        }
                    })
                    .on_enter({
                        let settle = settle.clone();
                        move |window, cx| settle(window, cx)
                    })
                    .on_blur(move |window, cx| settle(window, cx))
                    .on_escape({
                        let entry = entry.clone();
                        move |window, cx| {
                            if matches!(entry.read(cx), Entry::Rejected(_))
                                && let Some(report) = &review
                            {
                                report(&Ok(value), window, cx);
                            }
                            entry.update(cx, |entry, _| *entry = Entry::Drawn);
                            window.refresh();
                        }
                    }),
            )
            .child(button(
                IconButton::new(child("more"), icons::ADD, format!("Increase {}", self.name))
                    .blocked(self.blocked.or_else(|| warning.clone()).or_else(|| {
                        current
                            .is_some_and(|n| n >= high)
                            .then(|| format!("Maximum {}", self.shown.words(high)).into())
                    }))
                    .on_click(press(1)),
            ));
        if let Feedback::Beside(note) = self.feedback {
            let note = match warning {
                Some(reason) => Some(super::text(Type::Small, colors().result.warning, reason)),
                None => note.map(super::help),
            };
            return super::h_flex()
                .gap(S)
                .child(controls)
                .children(note)
                .into_any_element();
        }
        let Some(reason) = warning else {
            return controls.into_any_element();
        };
        super::v_flex()
            .flex_none()
            .w(self.well + (Density::Read.control() + gap()) * 2.)
            .child(controls)
            .child(super::text(Type::Small, colors().result.warning, reason))
            .into_any_element()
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

    /// Steps add with saturation and stop at a limit: two steps from one below the largest
    /// number give the largest, never a wrapped one.
    #[test]
    fn steps_saturate_and_stop_at_a_limit() {
        let near = i64::MAX - 1;
        assert_eq!(Shown::Plain.steps(near, 1, 2, (0, i64::MAX)), i64::MAX);
        assert_eq!(Shown::Plain.steps(2, 1, -5, (0, 10)), 0);
        assert_eq!(Shown::Change.steps(1, 1, -1, (-5, 5)), -1);
        assert_eq!(Shown::Plain.steps(3, 4, 2, (0, 100)), 11);
        assert_eq!(Shown::Plain.steps(7, 1, -1, (0, 4)), 6);
        assert_eq!(Shown::Plain.steps(7, 1, 1, (0, 4)), 7);
        assert_eq!(Entry::Typed("6".into()).current(7, (0, 4)), None);

        // No redraw between presses. The last drawn value stays at 6.
        let mut entry = Entry::Typed("10".into());
        assert_eq!(entry.step(6, Shown::Plain, 1, 1, (0, 12)), Some(11));
        assert_eq!(entry.step(6, Shown::Plain, 1, 1, (0, 12)), Some(12));
        assert_eq!(entry.step(6, Shown::Plain, 1, 1, (0, 12)), None);
        assert_eq!(entry.step(6, Shown::Plain, 1, -1, (0, 12)), Some(11));
    }
}
