use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, InteractiveElement, IntoElement, ParentElement,
    Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};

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

pub fn tip(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        cx.new(|_| Tip {
            words: words.clone(),
            clearance: None,
        })
        .into()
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
    element.relative().child(shown).tooltip(move |window, cx| {
        let rise = window.mouse_position().y - at.get().top() + XS;
        let words = words.clone();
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
        self.tooltip(tip(words.into()))
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}
