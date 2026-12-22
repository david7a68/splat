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

type Report = Rc<dyn Fn(&Result<i64, String>, &mut Window, &mut App)>;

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
    /// The reason why a number is wrong goes beside the field, in a row that cannot grow.
    beside: bool,
    on_escape: Option<super::OnAct>,
    step: i64,
    report: Option<Report>,
    /// The page hears each key, not only Enter, a step or the end of the entry.
    live: bool,
    /// The page keeps the words that are no number: these, or none.
    kept: Option<Option<String>>,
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
            blocked: None,
            shown: Shown::Plain,
            beside: false,
            on_escape: None,
            step: 1,
            report: None,
            live: true,
            kept: None,
        }
    }

    pub fn step(mut self, step: i64) -> Self {
        self.step = step.max(1);
        self
    }

    properties! {
        beside,
        well(Pixels),
        blocked(reason),
    }

    event_handler!(on_escape());

    pub fn on_change(mut self, change: impl Fn(&i64, &mut Window, &mut App) + 'static) -> Self {
        self.report = Some(Rc::new(move |value, window, cx| {
            if let Ok(value) = value {
                change(value, window, cx);
            }
        }));
        self
    }

    pub fn on_enter_or_leave(
        mut self,
        change: impl Fn(&i64, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.live = false;
        self.on_change(change)
    }

    pub fn review(
        mut self,
        rejected: Option<&str>,
        report: impl Fn(&Result<i64, String>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.report = Some(Rc::new(report));
        self.kept = Some(rejected.map(str::to_owned));
        self
    }

    /// The number is a change: it has a sign and is not zero.
    pub fn change(mut self) -> Self {
        self.shown = Shown::Change;
        self
    }

    pub fn signed(mut self) -> Self {
        self.shown = Shown::Signed;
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
            Self::Plain if value >= 0 => crate::design::grouped_number(value as usize),
            _ => crate::design::signed(value),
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

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let field = self;
        let (shown, live) = (field.shown, field.live);
        let (kept, report) = (field.kept, field.report);
        let child = |name: &'static str| {
            ElementId::NamedChild(std::sync::Arc::new(field.id.clone()), name.into())
        };
        let entry = window.use_keyed_state(child("entry"), cx, |_, _| Entry::default());
        let range = field.range;
        let (low, high) = (*range.start(), *range.end());
        let locked = field.blocked.is_some();
        let (words, current) = entry.update(cx, |e, _| {
            if let Some(kept) = &kept
                && (kept.is_some() || e.current(shown, &range).is_none())
            {
                e.typed.clone_from(kept);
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
        let edit = move |action: Edit, window: &mut Window, cx: &mut App| {
            if locked {
                return;
            }
            let now = entry.read(cx);
            let (value, current) = (now.value, now.current(shown, &range));
            let typing = now.typed.is_some();
            let result = match action {
                Edit::Type(words) => {
                    let next = entry.update(cx, |e, _| {
                        e.typed = Some(words.to_owned());
                        e.current(shown, &range)
                    });
                    live.then(|| next.ok_or_else(|| words.to_owned()))
                }
                Edit::Accept => current.filter(|_| typing).map(Ok),
                Edit::Step(by) => current.map(|n| {
                    let next = shown.step(n, by * field.step);
                    Ok(next.clamp(low.min(n), high.max(n)))
                }),
                Edit::Cancel => matches!(kept, Some(Some(_))).then_some(Ok(value)),
            };
            if !matches!(action, Edit::Type(_))
                && (current.is_some() || matches!(action, Edit::Cancel))
            {
                entry.update(cx, |e, _| e.typed = None);
            }
            if let Some(Ok(next)) = &result {
                entry.update(cx, |e, _| e.value = *next);
            }
            match (action, &field.on_escape, result) {
                (Edit::Cancel, Some(cancel), _) => cancel(window, cx),
                (_, _, Some(result)) if kept.is_some() || result != Ok(value) => {
                    if let Some(report) = &report {
                        report(&result, window, cx);
                    }
                }
                _ => {}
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
            IconButton::new(child(id), icon, format!("{verb} {}", field.name))
                .blocked(blocked)
                .on_click(move |_, window, cx| action(Edit::Step(by), window, cx))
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
            .h(Density::Read.control())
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
        let reason = warning
            .map(|reason| super::text(Type::Small, colors().result.warning, reason));
        if field.beside {
            return super::h_flex().gap(S).child(controls).children(reason);
        }
        super::v_flex()
            .flex_none()
            .w(field.well + well_offset() * 2.)
            .child(controls)
            .children(reason)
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
        assert_eq!(Shown::Plain.words(12_345), "12,345");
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
}
