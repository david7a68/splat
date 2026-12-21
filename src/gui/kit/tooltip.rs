use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, IntoElement, ParentElement, Pixels, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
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

pub fn beside(target: Bounds<Pixels>, words: SharedString, cx: &mut App) -> AnyView {
    cx.new(|_| Beside { target, words }).into()
}

struct Beside {
    target: Bounds<Pixels>,
    words: SharedString,
}

impl Render for Beside {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        side_box(self.words.clone()).attach(self.target, gpui::Anchor::BottomRight)
    }
}

fn side_box(words: SharedString) -> gpui::Anchored {
    gpui::anchored()
        .offset(gpui::point(S * 2., XS))
        .snap_to_window_with_margin(S)
        .child(tip_box(words).whitespace_normal())
}

pub(super) fn beside_focus(words: SharedString) -> gpui::Div {
    div()
        .absolute()
        .right_0()
        .bottom_0()
        .child(gpui::deferred(side_box(words)).with_priority(4))
}

pub(super) fn show_at(rect: Bounds<Pixels>, tip: gpui::Div, window: &mut Window, cx: &mut App) {
    if rect.intersects(&window.content_mask().bounds) {
        div()
            .size_full()
            .child(tip)
            .into_any_element()
            .prepaint_as_root(rect.origin, rect.size.into(), window, cx);
    }
}

pub fn anchored(id: impl Into<gpui::ElementId>, words: SharedString) -> gpui::Div {
    anchored_tip(id.into(), words, None)
}

pub fn anchored_named(
    id: impl Into<gpui::ElementId>,
    words: impl Into<SharedString>,
    name: impl Into<SharedString>,
) -> gpui::Div {
    anchored_tip(id.into(), words.into(), Some(name.into()))
}

fn anchored_tip(id: gpui::ElementId, words: SharedString, name: Option<SharedString>) -> gpui::Div {
    super::layer::passive(&id, move |width, _| {
        tip_box(words)
            .max_w(width.min(TOOLTIP_WIDTH))
            .whitespace_normal()
            .when_some(name, super::target)
            .into_any_element()
    })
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

pub fn on_focus(
    element: gpui::Stateful<gpui::Div>,
    (id, focus): (gpui::ElementId, Option<&gpui::FocusHandle>),
    ring: super::focus::Ring,
    words: impl Into<SharedString>,
    box_name: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    use gpui::{InteractiveElement as _, prelude::FluentBuilder as _};
    // A caller with no handle of its own gets the kit's, kept under `id`.
    let focus = focus
        .cloned()
        .unwrap_or_else(|| super::focus::own_handle(&id, window, cx).tab_stop(true));
    let focus = &focus;
    let words: SharedString = words.into();
    let focused = focus.is_focused(window);
    let shown = words.clone();
    super::focus::tab_stop(element, focus, ring, window, cx)
        .role(gpui::Role::Label)
        .aria_label(words.clone())
        .with_tooltip(words)
        .when(focused, move |element| {
            element.relative().child(focus_tip(shown, box_name))
        })
}

pub fn focus_tip(words: SharedString, name: impl Into<SharedString>) -> gpui::Div {
    let name = name.into();
    super::layer::focus_tip(move |width, _| {
        super::target(
            tip_box(words)
                .max_w(width.min(TOOLTIP_WIDTH))
                .whitespace_normal(),
            name,
        )
        .into_any_element()
    })
}

pub trait WithTooltip: StatefulInteractiveElement + Sized {
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        self.tooltip(tip(words.into()))
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}
