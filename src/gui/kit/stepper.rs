use super::{IconButton, TextField};
use crate::gui::icons;
use crate::gui::theme::{Density, HAIRLINE_WIDTH, S, Type, colors};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, px,
};
use std::ops::RangeInclusive;
use std::rc::Rc;

pub const MIN_WELL: Pixels = px(40.0);

const GAP: Pixels = px(2.0);

pub(crate) fn well_offset() -> Pixels {
    Density::Read.control() + GAP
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
    of: Option<SharedString>,
    typed: Option<String>,
    /// Another value took the place of a typed number that was not sent.
    lost: bool,
    /// The caller takes amounts such as `−9` too.
    amounts: bool,
}

impl Entry {
    fn current(&self, shown: Shown, range: &RangeInclusive<i64>) -> Option<i64> {
        let Some(words) = &self.typed else {
            return Some(self.value);
        };
        if self.amounts && words.trim_start().starts_with(['+', '-', '\u{2212}']) {
            let now = self.value.saturating_add(parse(words)?);
            return Some(now.clamp(*range.start(), *range.end()));
        }
        parse(words).filter(|n| range.contains(n) && (*n != 0 || shown != Shown::Change))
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
    of: Option<SharedString>,
    well: Pixels,
    blocked: Option<SharedString>,
    shown: Shown,
    /// The reason why a number is wrong goes beside the field, in a row that cannot grow.
    beside: bool,
    on_escape: Option<super::OnAct>,
    in_layer: bool,
    focus_selected: bool,
    amounts: bool,
    step: i64,
    report: Option<Report>,
    /// The page hears each key, and keeps the words that are no number: these, or none.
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
            of: None,
            well: MIN_WELL,
            blocked: None,
            shown: Shown::Plain,
            beside: false,
            on_escape: None,
            in_layer: false,
            focus_selected: false,
            amounts: false,
            step: 1,
            report: None,
            kept: None,
        }
    }

    properties! {
        beside,
        well(Pixels),
        blocked(reason),
        /// What the number counts (`of 4 left`), as the caller shows it. Another meaning ends a typed
        /// number, as another value does.
        of(reason),
        /// How much one press changes; 1 or more.
        step(i64),
        on_escape(fn()),
        /// The number stands in the layer of a value. Enter with a valid number closes the layer, and
        /// so does Escape, which takes the typed number back. When a new value took the place of the
        /// typed number, the next Enter shows that value and keeps the layer.
        in_layer,
        /// The number takes the keyboard in this frame, with its text selected.
        focus_selected(bool),
        /// `−9` and `+5` change the number by that much, up to its limits.
        amounts(bool),
    }

    pub fn on_enter_or_leave(
        mut self,
        change: impl Fn(&i64, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.report = Some(Rc::new(move |value, window, cx| {
            if let Ok(value) = value {
                change(value, window, cx);
            }
        }));
        self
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
        let (shown, kept, report) = (field.shown, field.kept, field.report);
        let child = |name: &'static str| ElementId::from((field.id.clone(), name));
        let entry = window.use_keyed_state(child("entry"), cx, |_, _| Entry::default());
        let range = field.range;
        let (low, high) = (*range.start(), *range.end());
        let locked = field.blocked.is_some();
        let (words, current) = entry.update(cx, |e, _| {
            // Never submit an old number on blur. Unfinished words still need correction.
            let same = e.value == field.value && e.of == field.of;
            if !same && e.current(shown, &range).is_some() {
                e.lost |= e.typed.take().is_some();
            }
            (e.of, e.amounts) = (field.of, field.amounts);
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
        // With nothing to put back, Escape is for the panel or the page around the field.
        let puts_back =
            entry.read(cx).typed.is_some() || field.on_escape.is_some() || field.in_layer;
        let typing = entry.clone();
        let limits = range.clone();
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
                    kept.is_some().then(|| next.ok_or_else(|| words.to_owned()))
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
                (Edit::Cancel, None, _) if field.in_layer => {
                    super::menu::close_open_popup(window, cx);
                }
                (_, _, Some(result)) if kept.is_some() || result != Ok(value) => {
                    if let Some(report) = &report {
                        report(&result, window, cx);
                    }
                }
                _ => {}
            }
            entry.update(cx, |e, _| e.lost = false);
            window.refresh();
        };
        let mut button = |by, id, icon, name: &str, end: Option<String>| {
            let (action, typing) = (edit.clone(), typing.clone());
            let stop = super::focus::own_handle(&child(id), window, cx);
            let locked = field.blocked.clone().or_else(|| warning.clone());
            let button = IconButton::new(child(id), icon, format!("{name} {}", field.name))
                .track(&stop)
                .blocked(locked.or(end.map(Into::into)))
                .on_click(move |_, window, cx| {
                    action(Edit::Step(by), window, cx);
                    window.focus(&stop, cx);
                });
            // The typed words stay an entry until the press ends: both are one change.
            let press = move |_: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
                if typing.read(cx).typed.is_some() {
                    window.prevent_default();
                }
            };
            gpui::div().capture_any_mouse_down(press).child(button)
        };
        let least = current.is_some_and(|n| n <= low);
        let least = least.then(|| format!("Minimum {}", shown.words(low)));
        let most = current.is_some_and(|n| n >= high);
        let most = most.then(|| format!("Maximum {}", shown.words(high)));
        let less = button(-1, "less", icons::SUBTRACT, "Decrease", least);
        let more = button(1, "more", icons::ADD, "Increase", most);
        let on_change = edit.clone();
        let entered = typing.clone();
        let (up, down) = (edit.clone(), edit.clone());
        let (enter, leave, save, cancel) = (edit.clone(), edit.clone(), edit.clone(), edit);
        let well = TextField::new(child("well"), words)
            .number()
            .name(field.name.clone())
            .warning(warning.clone())
            .width(field.well)
            .disabled(locked)
            .focus_selected(field.focus_selected)
            .on_change(move |words, w, c| on_change(Edit::Type(words), w, c))
            .on_enter(move |w, c| {
                let now = entered.read(c);
                let took = !now.lost && now.current(shown, &limits).is_some();
                enter(Edit::Accept, w, c);
                if field.in_layer && took {
                    super::menu::close_open_popup(w, c);
                }
            })
            .on_blur(move |w, c| leave(Edit::Accept, w, c))
            .when(puts_back, |well| {
                well.on_escape(move |w, c| cancel(Edit::Cancel, w, c))
            });
        let controls = super::h_flex()
            // The page saves after this, with the typed number.
            .capture_action(move |_: &crate::gui::Save, window, cx| {
                save(Edit::Accept, window, cx);
            })
            .capture_action(move |_: &gpui_component::input::MoveUp, window, cx| {
                cx.stop_propagation();
                up(Edit::Step(1), window, cx);
            })
            .capture_action(move |_: &gpui_component::input::MoveDown, window, cx| {
                cx.stop_propagation();
                down(Edit::Step(-1), window, cx);
            })
            .flex_none()
            .gap(GAP)
            .h(Density::Read.control())
            .children([less.into_any_element(), well.into_any_element()])
            .child(more);
        let reason =
            warning.map(|reason| super::text(Type::Small, colors().result.warning, reason));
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
        let typed = |words: &str, amounts| {
            let entry = Entry {
                value: 41,
                typed: Some(words.to_owned()),
                amounts,
                ..Entry::default()
            };
            entry.current(Shown::Plain, &(0..=50))
        };
        assert_eq!(typed("-9", true), Some(32));
        assert_eq!(typed("\u{2212}60", true), Some(0));
        assert_eq!(typed("+20", true), Some(50));
        assert_eq!((typed("-", true), typed("-9", false)), (None, None));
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
        let at = shell.expect_unclipped("Players").center();
        let [mut down, up] = crate::gui::harness::pointer::click(
            at,
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
            1,
        );
        if let gpui::PlatformInput::MouseDown(press) = &mut down {
            press.first_mouse = true;
        }
        shell.pointer_batch(vec![down, up]);
        shell.settle();
        shell.press("ctrl-c");
        shell.expect_clipboard("4", "a first click selects the count");
        shell.type_text("1");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("1", "one digit replaces the count");
        shell.click_at(at);
        shell.type_text("1");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("11", "a second click places the caret");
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
        let mut end = at;
        end.x += px(8.);
        shell.drag(at, end);
        shell.type_text("1");
        shell.press("ctrl-a ctrl-c");
        shell.expect_clipboard("61", "a drag past the number keeps the caret there");
    }

    /// Enter closes the layer, unless the number is wrong. With a press outside, the layer goes
    /// before its field can say that the DM left it.
    #[test]
    fn enter_and_a_press_outside_a_layer_leave_its_number() {
        let mut shell = crate::gui::harness::Shell::new("leave-step", crate::fixtures::Seed::Empty);
        let changes = Rc::new(std::cell::Cell::new(None));
        let saved = changes.clone();
        let read = Rc::new(std::cell::Cell::new(4));
        let shown = read.clone();
        shell.show_preview(Rc::new(move |_, _, _| {
            let saved = saved.clone();
            let players = Stepper::new("players", "Players", shown.get(), 1..=12)
                .in_layer()
                .on_enter_or_leave(move |n, _, _| saved.set(Some(*n)));
            let open = crate::gui::kit::Button::quiet("open-players", "Players…");
            crate::gui::kit::MenuButton::popover("players-layer", open, players).into_any_element()
        }));
        for (typed, closes, sent) in [("x", false, None), ("7", true, Some(7)), ("", true, None)] {
            changes.set(None);
            if !shell.has_target("Increase Players") {
                shell.click("Players…");
            }
            match typed {
                "" => shell.click("Players"),
                _ => shell.replace_in("Players", typed),
            }
            shell.press("enter");
            assert_eq!(!shell.has_target("Increase Players"), closes, "{typed}");
            assert_eq!(changes.get(), sent, "{typed}");
        }
        // A read replaces the typed number: the DM sees it before Enter closes the layer.
        shell.click("Players…");
        shell.replace_in("Players", "5");
        shell.update_and_notify(|_| read.set(8));
        for closes in [false, true] {
            shell.press("enter");
            assert_eq!(!shell.has_target("Increase Players"), closes);
            assert_eq!(changes.get(), None, "the typed number is gone");
        }
        shell.click("Players…");
        shell.replace_in("Players", "5");
        let layer = shell.expect_bounds("Increase Players", "in the layer");
        shell.click_at(layer.bottom_right() + gpui::point(gpui::px(200.), gpui::px(200.)));
        shell.expect_no_target("Increase Players", "the press closes the layer");
        assert_eq!(changes.get(), Some(5));
    }
}
