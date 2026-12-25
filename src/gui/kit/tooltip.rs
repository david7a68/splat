use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use std::rc::Rc;

pub struct Tip {
    words: SharedString,
    clearance: Option<(Pixels, Pixels)>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tip_box(self.words.clone()).when_some(self.clearance, |tip, (below, above)| {
            div().pt(below).pb(above).child(tip.py_0())
        })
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
    let tip = super::shown_text(tip, &words);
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
    let (words, name) = (words.into(), name.into());
    super::layer::passive(&id.into(), move |width, _| {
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

type Build = Rc<dyn Fn(&mut Window, &mut App) -> AnyView>;

/// The hint of the innermost control or row that heard the last move of the pointer. Cut words
/// share its place.
#[derive(Clone)]
pub(super) struct Around {
    words: SharedString,
    build: Build,
}

fn hinted<T: StatefulInteractiveElement>(
    element: T,
    words: SharedString,
    build: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
) -> T {
    let build: Build = Rc::new(build);
    let shown = build.clone();
    element
        .on_mouse_move(move |_, window, cx| {
            // The innermost one hears the pointer first.
            let hint = &mut super::layer::of(window, cx).hint;
            hint.get_or_insert_with(|| Around {
                words: words.clone(),
                build: build.clone(),
            });
        })
        .tooltip(move |window, cx| shown(window, cx))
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

/// The whole of words that were drawn with `…`. `Label` puts it over them, so no page has to.
pub(super) fn whole_words(words: SharedString, at: Bounds<Pixels>) -> AnyElement {
    // Equal words can be cut twice in one row, so the place is the name.
    let id = format!("whole-words-{:?}", at.origin);
    let place = div().id(SharedString::from(id)).size_full();
    place
        .tooltip(move |_, cx| {
            let words = words.clone();
            let whole = |_: &mut Context<Whole>| Whole {
                words,
                around: None,
                selects: false,
            };
            cx.new(whole).into()
        })
        .into_any_element()
}

struct Whole {
    words: SharedString,
    around: Option<(SharedString, AnyView)>,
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
        let around = super::layer::of(window, cx).hint.clone();
        // An icon can stand before a note, and `…` before the part of a line that a search found.
        let bare = self.words.trim_matches(|c: char| !c.is_alphanumeric());
        match around {
            Some(Around { words, build }) if words.contains(bare) => {
                self.around.take_if(|(of, _)| *of != words);
                let around = &mut self.around;
                let (_, view) = around.get_or_insert_with(|| (words, build(window, cx)));
                div().child(view.clone())
            }
            Some(more) => tip_box(format!("{}\n{}", self.words, more.words).into()),
            None => tip_box(self.words.clone()),
        }
    }
}

/// A tip above the part of its element that shows: that part and the words below it stay in view.
pub fn above(
    element: gpui::Stateful<gpui::Div>,
    words: impl Into<SharedString>,
) -> gpui::Stateful<gpui::Div> {
    let words = words.into();
    let at = std::rc::Rc::new(std::cell::Cell::<Bounds<Pixels>>::default());
    let drawn = at.clone();
    let shown = super::on_prepaint(move |bounds, window, _| {
        drawn.set(bounds.intersect(&window.content_mask().bounds));
    });
    let above = words.clone();
    hinted(element.relative().child(shown), words, move |window, cx| {
        let rise = window.mouse_position().y - at.get().top() + XS;
        let words = above.clone();
        cx.new(|_| Above { words, rise }).into()
    })
}

struct Above {
    words: SharedString,
    rise: Pixels,
}

impl Render for Above {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tip = tip_box(self.words.clone());
        let tip = div().absolute().left_0().bottom(self.rise).child(tip);
        div().w(TOOLTIP_WIDTH).child(tip)
    }
}

pub(super) fn line_tip(
    words: SharedString,
    line: Bounds<Pixels>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let y = window.mouse_position().y;
        cx.new(|_| Tip {
            words: words.clone(),
            clearance: Some((line.bottom() - y + XS, y - line.top() + XS)),
        })
        .into()
    }
}

pub trait WithTooltip: StatefulInteractiveElement + Sized {
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        let words = words.into();
        hinted(self, words.clone(), move |_, cx| {
            let words = words.clone();
            let clearance = None;
            cx.new(|_| Tip { words, clearance }).into()
        })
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
