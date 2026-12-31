use crate::gui::theme::{
    HAIRLINE_WIDTH, L, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, TypeFace, XS, colors,
};
use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use std::cell::Cell;
use std::rc::Rc;

type Visible = Rc<Cell<Bounds<Pixels>>>;

#[derive(Clone)]
enum Place {
    Pointer,
    Control(Visible),
    Picker(Visible, Option<Pixels>),
    Above(Visible),
    Line(Bounds<Pixels>),
}

impl Place {
    fn show(&self, words: SharedString, y: Pixels) -> gpui::Div {
        let tip = tip_box(words);
        let area = match self {
            Self::Pointer => return tip,
            Self::Control(at) => at.get(),
            Self::Picker(at, after) => {
                let row = at.get();
                let (room, after) = (beside(row), *after);
                if room.is_some() || after.is_some() {
                    // A hover can be on the cut label itself. Use the same place for its
                    // hint, the enclosing row's hint and the keyboard hint.
                    return div().child(
                        gpui::canvas(
                            move |_, window, cx| {
                                use gpui::AvailableSpace::MaxContent;
                                let mut tip = tip.into_any_element();
                                let size = tip.layout_as_root(
                                    gpui::size(MaxContent, MaxContent),
                                    window,
                                    cx,
                                );
                                let viewport = window.viewport_size();
                                let end = viewport.height - S - size.height;
                                let down = row.bottom() + XS;
                                let x = row.left().min(viewport.width - S - size.width).max(S);
                                let position = if let Some(after) = after
                                    && down + after <= end
                                {
                                    gpui::point(x, down + after)
                                } else if let Some(room) = room {
                                    room.position(size, window)
                                } else if down <= end {
                                    gpui::point(x, down)
                                } else {
                                    gpui::point(x, (row.top() - XS - size.height).max(S))
                                };
                                tip.prepaint_at(position, window, cx);
                                tip
                            },
                            |_, mut tip, window, cx| tip.paint(window, cx),
                        )
                        .absolute()
                        .size_0(),
                    );
                }
                row
            }
            Self::Line(line) => *line,
            Self::Above(at) => {
                let rise = y - at.get().top() + XS;
                let tip = div().absolute().left_0().bottom(rise).child(tip);
                return div().w(TOOLTIP_WIDTH).child(tip);
            }
        };
        // GPUI counts both gaps when it decides to flip above the pointer.
        // Keep the gap outside so the tip fits below a button or between paragraphs.
        div()
            .pt(area.bottom() - y + XS)
            .pb(y - area.top() + XS)
            .child(tip.py_0())
    }
}

/// Put a hint on the left when it fits there. A pane can also have room on its right.
pub(super) enum Beside {
    Left(Bounds<Pixels>),
    Right(Bounds<Pixels>),
}

pub(super) fn beside(row: Bounds<Pixels>) -> Option<Beside> {
    (row.left() >= S + TOOLTIP_WIDTH + L).then_some(Beside::Left(row))
}

pub(super) fn beside_pane(
    mut row: Bounds<Pixels>,
    room: Bounds<Pixels>,
    window: &Window,
) -> Option<Beside> {
    row.origin.x = room.left();
    row.size.width = room.size.width;
    beside(row).or_else(|| {
        let space = window.viewport_size().width - row.right();
        (space >= S + TOOLTIP_WIDTH + L).then_some(Beside::Right(row))
    })
}

impl Beside {
    pub(super) fn position(
        &self,
        size: gpui::Size<Pixels>,
        window: &Window,
    ) -> gpui::Point<Pixels> {
        let (x, top) = match self {
            Self::Left(row) => (row.left() - L - size.width, row.top()),
            Self::Right(row) => (row.right() + L, row.top()),
        };
        let last = window.viewport_size().height - S - size.height;
        let y = top.min(last).max(S);
        gpui::point(x.round(), y.round())
    }
}

struct Tip {
    hint: Around,
    y: Pixels,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.hint.place.show(self.hint.words.clone(), self.y)
    }
}

pub fn tip_box(words: SharedString) -> gpui::Div {
    let c = colors();
    let tip = div()
        .max_w(TOOLTIP_WIDTH)
        .px(S)
        .py(XS)
        .bg(c.raised)
        .border(HAIRLINE_WIDTH)
        .border_color(c.rule)
        .rounded(RADIUS_LAYER)
        .ty(Type::Small)
        .text_color(c.text);
    #[cfg(test)]
    let (tip, words) = {
        let tip = super::shown_text(tip, &words);
        let text = gpui::StyledText::new(words);
        (super::drawn_text(tip, &text), text)
    };
    tip.child(words)
}

/// A tip that shows without the pointer.
pub fn anchored(id: impl Into<gpui::ElementId>, words: SharedString) -> gpui::Div {
    anchored_named(id, words, "")
}

pub fn anchored_named(
    id: impl Into<gpui::ElementId>,
    words: impl Into<SharedString>,
    name: impl Into<SharedString>,
) -> gpui::Div {
    anchored_at(id, words, name, super::layer::Side::Below)
}

pub(super) fn anchored_at(
    id: impl Into<gpui::ElementId>,
    words: impl Into<SharedString>,
    name: impl Into<SharedString>,
    side: super::layer::Side,
) -> gpui::Div {
    let (words, name) = (words.into(), name.into());
    super::layer::passive_at(&id.into(), side, move |width, _| {
        let tip = wrapped(words, width);
        tip.when(!name.is_empty(), |tip| super::target(tip, name))
            .into_any_element()
    })
}

/// A tip that takes the press on itself. What it covers does not get it.
pub fn pressable(
    id: gpui::ElementId,
    words: SharedString,
    name: &'static str,
    press: impl Fn(&mut Window) + 'static,
) -> gpui::Div {
    super::layer::passive(&id, move |width, _| {
        let tip = wrapped(words, width).block_mouse_except_scroll();
        let tip = tip.on_any_mouse_down(move |_, window, _| press(window));
        super::target(tip, name).into_any_element()
    })
}

fn wrapped(words: SharedString, width: Pixels) -> gpui::Div {
    let tip = tip_box(words).max_w(width.min(TOOLTIP_WIDTH));
    tip.whitespace_normal()
}

fn title_lines(height: Pixels) -> usize {
    let room = height - (XS + HAIRLINE_WIDTH) * 2.;
    (room / Type::Small.line_px()).max(1.) as usize
}

/// The hint of the innermost control or row that heard the last move of the pointer. Cut words
/// share its place.
#[derive(Clone)]
pub(super) struct Around {
    words: SharedString,
    place: Place,
}

impl Around {
    fn build(self) -> impl Fn(&mut Window, &mut App) -> AnyView {
        move |window, cx| {
            let y = window.mouse_position().y;
            cx.new(|_| Tip {
                hint: self.clone(),
                y,
            })
            .into()
        }
    }
}

fn hinted<T: StatefulInteractiveElement>(element: T, words: SharedString, place: Place) -> T {
    let shown = Around { words, place };
    let around = shown.clone();
    element
        .on_mouse_move(move |_, window, cx| {
            // The innermost one hears the pointer first.
            let hint = &mut super::layer::of(window, cx).hint;
            hint.get_or_insert_with(|| around.clone());
        })
        .tooltip(shown.build())
}

/// Each move of the pointer starts with no hint, also a move to the same place.
pub(crate) fn forget_on_move() -> impl IntoElement {
    super::on_paint(|_, window, _| {
        window.on_mouse_event(|_: &gpui::MouseMoveEvent, phase, window, cx| {
            if phase == gpui::DispatchPhase::Capture {
                super::layer::of(window, cx).hint = None;
            }
        });
    })
}

/// All labels of one choice report to the same hint during prepaint. The passive
/// layer runs after the labels, when we know whether any of them lost words.
pub(super) struct ChoiceHint {
    words: SharedString,
    row: Visible,
    /// For a title above or beside facts, leave these other rows in view too.
    after: Option<Pixels>,
    cut: Cell<bool>,
}

impl ChoiceHint {
    pub(super) fn new(words: SharedString, after: Option<Pixels>) -> Rc<Self> {
        Rc::new(Self {
            words,
            row: Visible::default(),
            after,
            cut: Cell::new(false),
        })
    }

    pub(super) fn anchor(
        self: Rc<Self>,
        keyboard: Option<(gpui::ElementId, super::layer::Side)>,
    ) -> gpui::Div {
        let row = self.row.clone();
        let measure = super::on_prepaint(move |bounds, window, _| {
            row.set(bounds.intersect(&window.content_mask().bounds));
        });
        let hint = keyboard.map(|(id, side)| {
            super::layer::passive_at(&id, side, move |width, height| {
                if self.cut.get() {
                    wrapped(self.words.clone(), width)
                        .when(self.after.is_some(), |tip| {
                            tip.line_clamp(title_lines(height))
                        })
                        .into_any_element()
                } else {
                    div().into_any_element()
                }
            })
        });
        div().absolute().inset_0().child(measure).children(hint)
    }
}

/// The whole of words that were drawn with `…`. `Label` puts it over them, so no page has to.
pub(super) fn whole_words(
    words: SharedString,
    at: Bounds<Pixels>,
    keyboard: Option<(&gpui::ElementId, super::layer::Side)>,
    choice: Option<&ChoiceHint>,
) -> AnyElement {
    // Equal words can be cut twice in one row, so the place is the name.
    let id = format!("whole-words-{:?}", at.origin);
    let place = div().id(SharedString::from(id)).size_full();
    let picker = choice.map(|choice| {
        choice.cut.set(true);
        Place::Picker(choice.row.clone(), choice.after)
    });
    let words = choice.map_or(words, |choice| choice.words.clone());
    place
        .when_some(keyboard, |place, (id, side)| {
            let whole = words.clone();
            place
                .relative()
                .child(super::layer::passive_at(id, side, move |width, height| {
                    // The label's ellipsis also applies here. Let the hint use every line that fits.
                    wrapped(whole, width)
                        .line_clamp(title_lines(height))
                        .into_any_element()
                }))
        })
        .tooltip(move |window, cx| {
            let words = words.clone();
            let whole = |_: &mut Context<Whole>| Whole {
                words,
                picker: picker.clone(),
                y: window.mouse_position().y,
                selects: false,
            };
            cx.new(whole).into()
        })
        .into_any_element()
}

struct Whole {
    words: SharedString,
    picker: Option<Place>,
    y: Pixels,
    /// It came during a selection, which it would cover. It stays away until the pointer comes back.
    selects: bool,
}

impl Render for Whole {
    /// GPUI shows the innermost hint alone, and the outer one can come a moment later.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.selects |= super::markdown::select::held(window, cx);
        if self.selects || super::link_card::is_shown(window, cx) {
            return div();
        }
        if let Some(place) = &self.picker {
            return place.show(self.words.clone(), self.y);
        }
        let Some(around) = &super::layer::of(window, cx).hint else {
            return tip_box(self.words.clone());
        };
        // An icon can stand before a note, and `…` before the part of a line that a search found.
        let bare = self.words.trim_matches(|c: char| !c.is_alphanumeric());
        let words = if around.words.contains(bare) {
            around.words.clone()
        } else {
            format!("{}\n{}", self.words, around.words).into()
        };
        around.place.show(words, self.y)
    }
}

type Control = gpui::Stateful<gpui::Div>;

fn visible_part(element: Control) -> (Control, Visible) {
    let at = Visible::default();
    let drawn = at.clone();
    let shown = super::on_prepaint(move |bounds, window, _| {
        drawn.set(bounds.intersect(&window.content_mask().bounds));
    });
    (element.relative().child(shown), at)
}

/// Keep the visible part of the button clear on either side of the pointer.
pub(super) fn on_control(element: Control, words: SharedString) -> Control {
    let (element, at) = visible_part(element);
    hinted(element, words, Place::Control(at))
}

pub(super) fn picker_row(element: Control, words: SharedString) -> Control {
    let (element, at) = visible_part(element);
    hinted(element, words, Place::Picker(at, None))
}

/// Keep both the element and the words below it in view.
pub fn above(element: Control, words: impl Into<SharedString>) -> Control {
    let (element, at) = visible_part(element);
    hinted(element, words.into(), Place::Above(at))
}

pub(super) fn line_tip(
    words: SharedString,
    line: Bounds<Pixels>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    Around {
        words,
        place: Place::Line(line),
    }
    .build()
}

pub trait WithTooltip: StatefulInteractiveElement + Sized {
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        hinted(self, words.into(), Place::Pointer)
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}

#[cfg(test)]
mod tests {
    use crate::fixtures::Seed;
    use crate::gui::harness::Shell;
    use crate::gui::kit::{self, WithTooltip as _};
    use crate::gui::theme::{Type, colors};
    use gpui::{App, ClickEvent, InteractiveElement as _, IntoElement, ParentElement as _};
    use gpui::{Styled as _, Window, div, point, px};
    use std::cell::Cell;
    use std::rc::Rc;

    /// `Label` gives the hint, so no page has to. It takes nothing from the control under it, and
    /// tells nothing of a control that the pointer has left.
    #[test]
    fn cut_words_show_whole_in_one_hint() {
        const WHOLE: &str = "The lantern keeper of the northern harbour";
        let mut shell = Shell::new("cut-words", Seed::Empty);
        let presses = Rc::new(Cell::new(0));
        let count = presses.clone();
        let days = Rc::new(Cell::new(12));
        let left = days.clone();
        shell.show_preview(Rc::new(move |_, _, _| {
            let press = || {
                let count = count.clone();
                move |_: &ClickEvent, _: &mut Window, _: &mut App| count.set(count.get() + 1)
            };
            let line = || kit::body_text(WHOLE).truncate();
            let place = |id: &'static str, hint: String| div().id(id).with_tooltip(hint);
            let muted = colors().muted;
            let more = |id| kit::IconButton::more(id, id);
            let pair = |id, line: gpui::Div| {
                let line = line.flex_1().min_w_0();
                kit::flex_row().child(line).child(more(id))
            };
            let icon = crate::gui::icons::OK;
            kit::v_flex()
                .relative()
                .child(kit::markdown::select::entry("entry", None))
                .w(px(160.))
                .child(kit::Row::new("row", "row").on_click(press()).child(line()))
                .child({
                    let button = kit::Button::secondary("button", WHOLE).fit();
                    kit::flex_row().child(button.on_click(press()))
                })
                .child(
                    kit::Dropdown::keyed("menu", "Menu", [(WHOLE, WHOLE)], Some(WHOLE)).one_line(),
                )
                .child(kit::nav::NavItem::new("page", icon, WHOLE))
                .child(kit::Checkbox::new("box", WHOLE, false).counted(3, px(160.)))
                .child(kit::status(&kit::Status::new(icon, WHOLE, muted)).truncate())
                .child(kit::Link::new("link", WHOLE).cut())
                .child(kit::text::path_line(Type::Small, muted, WHOLE))
                .child(pair("beside", line()))
                .child(place("has-it", format!("{WHOLE} · 12 days")).child(line()))
                .child(place("adds", format!("{} days", left.get())).child(pair("inside", line())))
                .child(
                    kit::flex_row().child(
                        kit::Button::secondary("fits", WHOLE)
                            .fit()
                            .hint("Go to the harbour"),
                    ),
                )
                .child(kit::body_text("Short").truncate())
                .child(kit::markdown::select::end())
                .into_any_element()
        }));
        let mut cut = shell.drawn_words();
        cut.retain(|(words, _)| words.contains('…'));
        let whole = || WHOLE.to_owned();
        let hints = [
            whole(),
            whole(),
            whole(),
            whole(),
            format!("{WHOLE} (3)"),
            whole(),
            whole(),
            whole(),
            whole(),
            format!("{WHOLE} · 12 days"),
            format!("{WHOLE}\n12 days"),
            format!("{WHOLE}\nGo to the harbour"),
        ];
        assert_eq!(cut.len(), hints.len(), "{cut:?}");
        let before = shell.texts().len();
        let places: Vec<_> = cut.iter().map(|(_, at)| at.center()).zip(hints).collect();
        let rest = |shell: &mut Shell, at, hint: &str| {
            shell.hint_at(at, hint);
            let new = shell.texts().split_off(before).into_iter();
            let new: Vec<_> = new.map(|(words, _)| words).collect();
            assert_eq!(new, [hint], "one hint, and it is whole");
        };
        // Down and up, so that each place comes after one with a hint of its own.
        for (at, hint) in places.iter().chain(places.iter().rev()) {
            rest(&mut shell, *at, hint);
        }
        let button = shell.expect_unclipped("id:fits");
        let hint = format!("{WHOLE}\nGo to the harbour");
        rest(&mut shell, button.center(), &hint);
        let tip = shell.expect_text(hint.as_str().into());
        assert!(!tip.intersects(&button), "{tip:?} over {button:?}");
        for (name, line) in [("beside", 8), ("inside", 10)] {
            let button = shell.expect_unclipped(&format!("id:{name}")).center();
            for _ in 0..2 {
                shell.hint_at(button, "More");
                rest(&mut shell, places[line].0, &places[line].1);
            }
        }
        // The row under a pointer that stands still changes, and the pointer moves to the same place.
        days.set(30);
        shell.update_and_notify(|_| {});
        rest(&mut shell, places[10].0, &format!("{WHOLE}\n30 days"));
        for (at, _) in &places[..2] {
            shell.click_at(*at);
        }
        assert_eq!(presses.get(), 2, "the row and the button took their press");
        let short = shell.expect_text("Short".into()).center();
        shell.hint_at(short, "");
        assert_eq!(shell.texts().len(), before, "whole words have no hint");
        // A selection that rests on cut words stays free. The hint comes with the next pointer.
        let at = places[8].0;
        shell.hold_and_move(at - point(px(30.), px(0.)), at);
        for held in [true, false] {
            if !held {
                shell.release(at);
            }
            shell.wait(std::time::Duration::from_millis(600));
            assert_eq!(shell.texts().len(), before, "no hint, held: {held}");
        }
        shell.hint_at(short, "");
        shell.hint_at(at, WHOLE);
    }
}
