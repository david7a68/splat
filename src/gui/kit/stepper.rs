use super::{IconButton, TextField};
use crate::gui::icons;
use crate::gui::theme::{Density, HAIRLINE_WIDTH, S, Type, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, px,
};
use std::ops::RangeInclusive;
use std::rc::Rc;

pub const MIN_WELL: Pixels = px(40.0);

fn gap() -> Pixels {
    XS / 2.0
}

pub(crate) fn well_offset() -> Pixels {
    Density::Read.control() + gap()
}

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

#[derive(Clone)]
enum Commit {
    Immediate(OnValue),
    OnLeave(OnValue),
    Review {
        rejected: Option<String>,
        report: OnReview,
    },
}
#[derive(Default)]
struct Entry {
    value: i64,
    typed: Option<String>,
}

impl Entry {
    fn current(&self, shown: Shown, range: &RangeInclusive<i64>) -> Option<i64> {
        match &self.typed {
            Some(words) => {
                parse(words).filter(|n| range.contains(n) && (*n != 0 || shown != Shown::Change))
            }
            None => Some(self.value),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Shown {
    #[default]
    Plain,
    Change,
    Signed,
    Grouped,
}

enum Feedback {
    Below,
    Beside(Option<String>),
}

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
    step: i64,
}

impl Stepper {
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

    pub fn inline_note(mut self, note: Option<String>) -> Self {
        self.feedback = Feedback::Beside(note);
        self
    }

    pub fn step(mut self, step: i64) -> Self {
        self.step = step.max(1);
        self
    }

    properties! {
        compact,
        well(Pixels),
        blocked(reason),
    }

    event_handler!(on_escape());

    pub fn on_enter_or_leave(
        self,
        change: impl Fn(&i64, &mut Window, &mut App) + 'static,
    ) -> Bound {
        Bound {
            field: self,
            commit: Commit::OnLeave(Rc::new(change)),
        }
    }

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

    pub fn grouped(mut self) -> Self {
        self.shown = Shown::Grouped;
        self
    }

    pub fn on_change(self, change: impl Fn(&i64, &mut Window, &mut App) + 'static) -> Bound {
        Bound {
            field: self,
            commit: Commit::Immediate(Rc::new(change)),
        }
    }
}

impl Bound {
    pub fn change(mut self) -> Self {
        self.field.shown = Shown::Change;
        self
    }

    pub fn signed(mut self) -> Self {
        self.field.shown = Shown::Signed;
        self
    }
}

const FIELD_CHROME: Pixels = px(36.0);

pub fn well_for(window: &Window, digits: usize) -> Pixels {
    well_for_digit_width(super::measure::digit_width(window, Type::Body), digits)
}

pub fn well_for_digit_width(digit: Pixels, digits: usize) -> Pixels {
    (digit * digits as f32 + FIELD_CHROME).max(MIN_WELL)
}

pub fn digits(value: i64) -> usize {
    value.to_string().len()
}

fn parse(words: &str) -> Option<i64> {
    crate::design::parse_signed(
        &words
            .chars()
            .filter(|c| *c != ',' && !c.is_whitespace())
            .collect::<String>(),
    )
}

impl Shown {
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

    fn step(self, value: i64, by: i64) -> i64 {
        let next = value.saturating_add(by);
        if self == Self::Change && next == 0 {
            next.saturating_add(by)
        } else {
            next
        }
    }
}

impl RenderOnce for Bound {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { field, commit } = self;
        let child = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(field.id.clone()), name.into())
        };
        let entry = window.use_keyed_state(child("entry"), cx, |_, _| Entry::default());
        let shown = field.shown;
        let range = field.range;
        let (low, high) = (*range.start(), *range.end());
        let locked = field.blocked.is_some();
        let (words, current) = entry.update(cx, |e, _| {
            if let Commit::Review { rejected, .. } = &commit
                && rejected.is_some()
            {
                e.typed.clone_from(rejected);
            } else if matches!(commit, Commit::Review { .. }) && e.current(shown, &range).is_none()
            {
                e.typed = None;
            }
            e.value = field.value;
            (
                e.typed.clone().unwrap_or_else(|| shown.words(e.value)),
                e.current(shown, &range),
            )
        });
        let warning: Option<SharedString> = current.is_none().then(|| match parse(&words) {
            None => "Enter a whole number.".into(),
            Some(0) if shown == Shown::Change => "Enter a change other than zero.".into(),
            _ => format!("Enter {} to {}.", shown.words(low), shown.words(high)).into(),
        });
        enum Edit<'a> {
            Type(&'a str),
            Step(i64),
            Accept,
            Cancel,
        }
        let mouse = entry.clone();
        let edit = move |action: Edit, window: &mut Window, cx: &mut App| {
            if locked {
                return;
            }
            let result = entry.update(cx, |e, _| {
                let old = e.value;
                let next = match action {
                    Edit::Type(words) => {
                        e.typed = Some(words.to_owned());
                        if matches!(commit, Commit::OnLeave(_)) {
                            return None;
                        }
                        let Some(n) = e.current(shown, &range) else {
                            return Some(Err(words.to_owned()));
                        };
                        n
                    }
                    Edit::Accept => {
                        e.typed.as_ref()?;
                        let n = e.current(shown, &range)?;
                        e.typed = None;
                        n
                    }
                    Edit::Step(by) => {
                        let n = e.current(shown, &range)?;
                        e.typed = None;
                        shown
                            .step(n, by * field.step)
                            .clamp(low.min(n), high.max(n))
                    }
                    Edit::Cancel => {
                        e.typed = None;
                        return None;
                    }
                };
                e.value = next;
                (old != next
                    || matches!(action, Edit::Type(_)) && matches!(commit, Commit::Review { .. }))
                .then_some(Ok(next))
            });
            if matches!(action, Edit::Cancel) {
                if let Some(cancel) = &field.on_escape {
                    cancel(window, cx);
                } else if let Commit::Review {
                    rejected: Some(_),
                    report,
                } = &commit
                {
                    report(&Ok(entry.read(cx).value), window, cx);
                }
            } else if let Some(result) = result {
                match &commit {
                    Commit::Review { report, .. } => report(&result, window, cx),
                    Commit::Immediate(f) | Commit::OnLeave(f) => {
                        if let Ok(n) = result {
                            f(&n, window, cx);
                        }
                    }
                }
            }
            window.refresh();
        };
        let button = |by, id, icon, verb, limit: i64, reason| {
            let action = edit.clone();
            let blocked = field
                .blocked
                .clone()
                .or_else(|| warning.clone())
                .or_else(|| {
                    current
                        .filter(|n| if by < 0 { *n <= limit } else { *n >= limit })
                        .map(|_| format!("{reason} {}", shown.words(limit)).into())
                });
            let mouse = mouse.clone();
            gpui::div()
                .flex_none()
                .capture_any_mouse_down(move |event, window, cx| {
                    if event.button == gpui::MouseButton::Left && mouse.read(cx).typed.is_some() {
                        window.prevent_default();
                    }
                })
                .child(
                    IconButton::new(child(id), icon, format!("{verb} {}", field.name))
                        .compact(field.compact)
                        .blocked(blocked)
                        .on_click(move |_, window, cx| action(Edit::Step(by), window, cx)),
                )
        };
        let on_change = edit.clone();
        let key = |by| {
            let edit = edit.clone();
            move |window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                edit(Edit::Step(by), window, cx);
            }
        };
        let (up, down) = (key(1), key(-1));
        let (enter, leave, cancel) = (edit.clone(), edit.clone(), edit.clone());
        let well = TextField::new(child("well"), words)
            .compact(field.compact)
            .name(field.name.clone())
            .warning(warning.clone())
            .width(field.well)
            .disabled(locked)
            .on_change(move |words, w, c| on_change(Edit::Type(words), w, c))
            .on_enter(move |w, c| enter(Edit::Accept, w, c))
            .on_blur(move |w, c| leave(Edit::Accept, w, c))
            .on_escape(move |w, c| cancel(Edit::Cancel, w, c));
        let controls = super::h_flex()
            .capture_action(move |_: &gpui_component::input::MoveUp, window, cx| up(window, cx))
            .capture_action(move |_: &gpui_component::input::MoveDown, window, cx| down(window, cx))
            .flex_none()
            .gap(gap())
            .h(if field.compact {
                crate::gui::theme::MIN_TARGET
            } else {
                Density::Read.control()
            })
            .child(button(
                -1,
                "less",
                icons::SUBTRACT,
                "Decrease",
                low,
                "Minimum",
            ))
            .child(well)
            .child(button(1, "more", icons::ADD, "Increase", high, "Maximum"));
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

        let mut shell =
            crate::gui::harness::Shell::new("cancel-step", crate::fixtures::Seed::Empty);
        let changes = Rc::new(std::cell::Cell::new(None));
        let saved = changes.clone();
        let model = Rc::new(std::cell::Cell::new(("players", 4)));
        let shown = model.clone();
        shell.show_preview(Rc::new(move |_, _, _| {
            let saved = saved.clone();
            let (id, value) = shown.get();
            Stepper::new(id, "Players", value, 1..=12)
                .on_enter_or_leave(move |n, _, _| saved.set(Some(*n)))
                .into_any_element()
        }));
        shell.replace_in("Players", "x");
        assert!(shell.shows_text("Enter a whole number."));
        shell.press("escape");
        assert_eq!(changes.get(), None);
        shell.replace_in("Players", "5");
        shell.press("enter");
        assert_eq!(changes.get(), Some(5));
        shell.replace_in("Players", "-");
        shell.update_and_notify(|_| model.set(("players", 6)));
        assert!(shell.shows_text("Enter a whole number."));
        shell.update_and_notify(|_| model.set(("monsters", 6)));
        assert!(!shell.shows_text("Enter a whole number."));
    }

    #[test]
    fn steps_saturate() {
        assert_eq!(Shown::Plain.step(i64::MAX, 1), i64::MAX);
        assert_eq!(Shown::Plain.step(i64::MIN, -1), i64::MIN);
    }
}
