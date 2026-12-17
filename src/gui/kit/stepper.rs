//! A whole number with − and +: `Decrease <name>`, the number in a well
//! the DM can type in, then `Increase <name>`. At a limit the − or + is disabled. A typed number
//! keeps to the range; a value already outside it only steps back towards it, never further, as
//! the stepper does. `.change()` shows a change (`+3`, `−1`) whose steps skip 0; `.signed()` a
//! modifier (`+0`, `−1`); `.grouped()` a count with its digits grouped (`1,000`).
//!
//! The well keeps the DM's words while they type: an empty well, a lone sign or a number out of
//! range stays as typed, and never jumps back to the old number between keys. Each whole number
//! typed is the value at once, or with `.on_enter_or_leave(handler)` only on Enter or when the well loses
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

/// Width before the well when a plain value lines up with a stepper.
pub(crate) fn well_offset() -> Pixels {
    Density::Read.control() + gap()
}

/// Align the resting value with the field's first digit. A row that never
/// shows a stepper can use the decrease button's space for its description.
pub fn resting(well: Pixels, adjustable: bool, value: impl IntoElement) -> gpui::Div {
    let side = well_offset();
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
    Immediate(OnValue),
    OnLeave(OnValue),
    Review {
        rejected: Option<String>,
        report: OnReview,
    },
}
/// Step down for a negative count.
type StepBy = Rc<dyn Fn(i64, &mut Window, &mut App)>;

/// Between draws, a key may already have committed a different number.
/// Keep that number even through another unfinished edit.
struct Entry {
    accepted: i64,
    words: Words,
}

enum Words {
    Formatted,
    Typed(String),
    /// Kept in the review as well, even when its row scrolls out of view.
    Rejected(String),
}

impl Entry {
    fn new(accepted: i64) -> Self {
        Self {
            accepted,
            words: Words::Formatted,
        }
    }

    fn current(&self, (low, high): (i64, i64)) -> Option<i64> {
        match &self.words {
            Words::Formatted => Some(self.accepted),
            Words::Typed(words) => parse(words).filter(|n| (low..=high).contains(n)),
            Words::Rejected(_) => None,
        }
    }

    fn edit(
        &mut self,
        words: &str,
        range: (i64, i64),
        commit: &Commit,
        shown: Shown,
    ) -> Option<Result<i64, String>> {
        self.words = Words::Typed(words.to_owned());
        let number = self.current(range);
        match commit {
            Commit::OnLeave(_) => None,
            Commit::Immediate(_) => {
                let next = number.filter(|n| *n != self.accepted)?;
                self.accepted = next;
                Some(Ok(next))
            }
            Commit::Review { .. } => {
                Some(match number.filter(|n| shown != Shown::Change || *n != 0) {
                    Some(next) => {
                        self.accepted = next;
                        Ok(next)
                    }
                    None => {
                        self.words = Words::Rejected(words.to_owned());
                        Err(words.to_owned())
                    }
                })
            }
        }
    }

    fn settle(&mut self, range: (i64, i64)) -> Option<i64> {
        if !matches!(self.words, Words::Typed(_)) {
            return None;
        }
        let number = self.current(range)?;
        let changed = self.accepted != number;
        *self = Self::new(number);
        changed.then_some(number)
    }

    fn step(&mut self, shown: Shown, step: i64, by: i64, range: (i64, i64)) -> Option<i64> {
        let start = self.current(range)?;
        let to = shown.steps(start, step, by, range);
        if to == start {
            return None;
        }
        *self = Self::new(to);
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

/// Only a stepper bound to exactly one owner can be drawn.
#[derive(IntoElement)]
pub struct Bound {
    field: Stepper,
    commit: Commit,
}

pub struct Stepper {
    compact: bool,
    id: ElementId,
    name: SharedString,
    value: i64,
    range: RangeInclusive<i64>,
    well: Pixels,
    blocked: Option<SharedString>,
    shown: Shown,
    feedback: Feedback,
    on_escape: Option<super::OnAct>,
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
            compact: false,
            blocked: None,
            shown: Shown::Plain,
            feedback: Feedback::Below,
            on_escape: None,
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
        /// Fit the well and both buttons into a minimum-height list row.
        compact,
        /// A reason the whole field is locked takes precedence over a limit.
        blocked(reason),
    }

    event_handler!(
        /// Let the form handle Escape. No value is supplied when the draft has
        /// no accepted number to restore.
        on_escape()
    );

    /// A typed number becomes the value only on Enter or when the well loses the keyboard, so
    /// the words typed in between are one change (a running fight's command, its Log line and
    /// its Undo step). − and + still change it at once.
    pub fn on_enter_or_leave(
        self,
        change: impl Fn(&i64, &mut Window, &mut App) + 'static,
    ) -> Bound {
        Bound {
            field: self,
            commit: Commit::OnLeave(Rc::new(change)),
        }
    }

    /// A separate confirmation must see the whole input, including a rejected
    /// number. Its owner keeps the rejection until correction, Escape or Cancel.
    pub fn review(
        self,
        rejected: Option<&str>,
        report: impl Fn(&Result<i64, String>, &mut Window, &mut App) + 'static,
    ) -> Bound {
        Bound {
            field: self,
            commit: Commit::Review {
                rejected: rejected.map(str::to_owned),
                report: Rc::new(report),
            },
        }
    }

    /// A count that can reach the thousands (a group's member count): `1,000`, typed with or
    /// without the commas.
    pub fn grouped(mut self) -> Self {
        self.shown = Shown::Grouped;
        self
    }

    /// The new value, after a − or + or a typed number.
    pub fn on_change(self, change: impl Fn(&i64, &mut Window, &mut App) + 'static) -> Bound {
        Bound {
            field: self,
            commit: Commit::Immediate(Rc::new(change)),
        }
    }
}

impl Bound {
    /// A change (`+3`, `−1`): its − and + step over 0, which changes nothing.
    pub fn change(mut self) -> Self {
        self.field.shown = Shown::Change;
        self
    }

    /// A modifier (`+2`, `+0`, `−1`): typed with a true minus, a hyphen or a `+`.
    pub fn signed(mut self) -> Self {
        self.field.shown = Shown::Signed;
        self
    }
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

impl RenderOnce for Bound {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { field, mut commit } = self;
        let value = field.value;
        let (low, high) = field.range.into_inner();
        let child = |part: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(field.id.clone()), part.into())
        };
        let (shown, step, range) = (field.shown, field.step, (low, high));
        let entry = window.use_keyed_state(child("entry"), cx, |_, _| Entry::new(value));
        entry.update(cx, |entry, _| {
            entry.accepted = value;
            if let Commit::Review { rejected, .. } = &mut commit
                && let Some(words) = rejected.take()
            {
                entry.words = Words::Rejected(words);
            } else if matches!(entry.words, Words::Rejected(_)) {
                entry.words = Words::Formatted;
            }
        });
        let words = match &entry.read(cx).words {
            Words::Typed(words) | Words::Rejected(words) => words.clone(),
            Words::Formatted => shown.words(value),
        };
        let current = entry.read(cx).current(range);
        let locked = field.blocked.is_some();
        let commit = Rc::new(commit);
        let warning = current.is_none().then(|| {
            match parse(&words) {
                None => return SharedString::from("Enter a whole number."),
                Some(0) if shown == Shown::Change => {
                    return SharedString::from("Enter a change other than zero.");
                }
                _ => {}
            }
            SharedString::from(format!(
                "Enter {} to {}.",
                shown.words(low),
                shown.words(high)
            ))
        });
        let step_by: StepBy = {
            let (entry, commit) = (entry.clone(), commit.clone());
            Rc::new(move |by: i64, window: &mut Window, cx: &mut App| {
                if locked {
                    return;
                }
                let Some(to) = entry.update(cx, |entry, _| entry.step(shown, step, by, range))
                else {
                    return;
                };
                match &*commit {
                    Commit::Immediate(change) | Commit::OnLeave(change) => change(&to, window, cx),
                    Commit::Review { report, .. } => report(&Ok(to), window, cx),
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
            let (entry, commit) = (entry.clone(), commit.clone());
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if locked || !matches!(entry.read(cx).words, Words::Typed(_)) {
                    return;
                }
                if let Some(number) = entry.update(cx, |entry, _| entry.settle(range))
                    && let Commit::OnLeave(change) = &*commit
                {
                    change(&number, window, cx);
                }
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
                        && matches!(entry.read(cx).words, Words::Typed(_))
                    {
                        window.prevent_default();
                    }
                })
                .child(button.compact(field.compact))
        };
        // Up and Down in the well: a step, as + and − take it. The well's text input binds them to
        // its caret moves, so the stepper takes them before it (the capture phase).
        let key_step = |by: i64| {
            let step_by = step_by.clone();
            move |window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                step_by(by, window, cx);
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
            .h(if field.compact {
                crate::gui::theme::MIN_TARGET
            } else {
                Density::Read.control()
            })
            .child(button(
                IconButton::new(
                    child("less"),
                    icons::SUBTRACT,
                    format!("Decrease {}", field.name),
                )
                .blocked(
                    field
                        .blocked
                        .clone()
                        .or_else(|| warning.clone())
                        .or_else(|| {
                            current
                                .is_some_and(|n| n <= low)
                                .then(|| format!("Minimum {}", field.shown.words(low)).into())
                        }),
                )
                .on_click(press(-1)),
            ))
            .child(
                TextField::new(child("well"), words)
                    .compact(field.compact)
                    .name(field.name.clone())
                    .warning(warning.clone())
                    .width(field.well)
                    .disabled(locked)
                    .on_change({
                        let entry = entry.clone();
                        let commit = commit.clone();
                        move |words: &str, window, cx| {
                            if locked {
                                return;
                            }
                            let edit = entry
                                .update(cx, |entry, _| entry.edit(words, range, &commit, shown));
                            match (&*commit, edit) {
                                (Commit::Review { report, .. }, Some(result)) => {
                                    report(&result, window, cx)
                                }
                                (Commit::Immediate(change), Some(Ok(number))) => {
                                    change(&number, window, cx)
                                }
                                _ => {}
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
                            if let Some(escape) = &field.on_escape {
                                escape(window, cx);
                            } else if !locked
                                && matches!(entry.read(cx).words, Words::Rejected(_))
                                && let Commit::Review { report, .. } = &*commit
                            {
                                let accepted = entry.read(cx).accepted;
                                report(&Ok(accepted), window, cx);
                            }
                            entry.update(cx, |entry, _| entry.words = Words::Formatted);
                            window.refresh();
                        }
                    }),
            )
            .child(button(
                IconButton::new(
                    child("more"),
                    icons::ADD,
                    format!("Increase {}", field.name),
                )
                .blocked(field.blocked.or_else(|| warning.clone()).or_else(|| {
                    current
                        .is_some_and(|n| n >= high)
                        .then(|| format!("Maximum {}", field.shown.words(high)).into())
                }))
                .on_click(press(1)),
            ));
        if let Feedback::Beside(note) = field.feedback {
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
            .w(field.well + well_offset() * 2.)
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
        let delayed = Commit::OnLeave(Rc::new(|_, _, _| {}));
        let mut entry = Entry::new(7);
        assert_eq!(entry.edit("6", (0, 4), &delayed, Shown::Plain), None);
        assert_eq!(entry.current((0, 4)), None);
        assert_eq!(entry.settle((0, 4)), None);
        assert_eq!(entry.accepted, 7);

        // No redraw between presses. The last drawn value stays at 6.
        let mut entry = Entry::new(6);
        let live = Commit::Immediate(Rc::new(|_, _, _| {}));
        assert_eq!(entry.edit("10", (0, 12), &live, Shown::Plain), Some(Ok(10)));
        assert_eq!(entry.edit("6", (0, 12), &live, Shown::Plain), Some(Ok(6)));

        let mut entry = Entry::new(6);
        assert_eq!(entry.edit("10", (0, 12), &delayed, Shown::Plain), None);
        assert_eq!(entry.settle((0, 12)), Some(10));
        assert_eq!(entry.settle((0, 12)), None);
        assert_eq!(entry.step(Shown::Plain, 1, 1, (0, 12)), Some(11));

        let mut entry = Entry::new(6);
        let _ = entry.edit("10", (0, 12), &delayed, Shown::Plain);
        assert_eq!(entry.step(Shown::Plain, 1, 1, (0, 12)), Some(11));
        assert_eq!(entry.step(Shown::Plain, 1, 1, (0, 12)), Some(12));
        assert_eq!(entry.step(Shown::Plain, 1, 1, (0, 12)), None);
        assert_eq!(entry.step(Shown::Plain, 1, -1, (0, 12)), Some(11));

        // The review must hear a correction even when it restores the original value.
        let review = Commit::Review {
            rejected: None,
            report: Rc::new(|_, _, _| {}),
        };
        let mut entry = Entry::new(6);
        assert_eq!(
            entry.edit("99", (0, 12), &review, Shown::Plain),
            Some(Err("99".into()))
        );
        assert_eq!(entry.step(Shown::Plain, 1, -1, (0, 12)), None);
        assert_eq!(entry.edit("6", (0, 12), &review, Shown::Plain), Some(Ok(6)));
    }
}
