//! Words on hover. Use a tooltip for a hint that says more than a control's name (its key, what it
//! opens) or for a blocked control's reason. Never put something the DM needs only there.
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyView, App, AppContext, Bounds, Context, IntoElement, ParentElement, Pixels, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

/// The hover layer's own view.
pub struct Tip {
    words: SharedString,
    clearance: Option<(Pixels, Pixels)>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tip_box(self.words.clone()).when_some(self.clearance, |tip, (below, above)| {
            // The line height already pads the words. Fit the hint in the
            // blank line between paragraphs, including when it flips above.
            div().pt(below).pb(above).child(tip.py_0())
        })
    }
}

/// The tooltip's box with `words`, for a part that shows the same words while it holds keyboard
/// focus (GPUI's tooltip shows on hover only).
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

/// Keep a row's hint out of the neighbouring rows. GPUI flips it to the
/// other side of the trigger if that side has more room.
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

/// A compact menu reserves room to its right for the focused row's details.
pub(super) fn beside_focus(words: SharedString) -> gpui::Div {
    div()
        .absolute()
        .right_0()
        .bottom_0()
        .child(gpui::deferred(side_box(words)).with_priority(4))
}

/// Wrap a hint clear of its whole control or action row, even in a single-line button.
/// Open above when there is no room below.
pub fn anchored(id: impl Into<gpui::ElementId>, words: SharedString) -> gpui::Div {
    anchored_tip(id.into(), words, None)
}

/// Name the tip itself so a test can check its bounds after placement.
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

/// Build a tooltip view of `words` (for `StatefulInteractiveElement::tooltip`).
pub fn tip(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| {
        cx.new(|_| Tip {
            words: words.clone(),
            clearance: None,
        })
        .into()
    }
}

/// GPUI places the tip at the pointer and flips it above near the bottom
/// edge. Keep the line under the pointer clear in either position.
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

/// A keyboard stop whose words show on hover and, the same box, while it holds keyboard focus
/// (GPUI's tooltip shows on hover only): `element` takes `focus` (else a handle the kit keeps
/// under `id`) as a Tab stop with `ring`
/// (`kit::focus::tab_stop`), `words` as its accessible name and hover, and while focused draws
/// the box (named `box_name`) under it, opening from its `anchor` corner so it stays in the
/// window. For a control with its own name and a blocked reason, see `button::action`.
#[allow(
    clippy::too_many_arguments,
    reason = "one call gives each part of the stop"
)]
pub fn on_focus(
    element: gpui::Stateful<gpui::Div>,
    (id, focus): (gpui::ElementId, Option<&gpui::FocusHandle>),
    ring: super::focus::Ring,
    words: impl Into<SharedString>,
    (box_name, anchor): (impl Into<SharedString>, gpui::Anchor),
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
            element.relative().child(focus_tip(shown, box_name, anchor))
        })
}

/// The focused row of a list shares the list's Tab stop. Give it the same
/// tooltip as an independent stop without adding another focus handle.
pub fn focus_tip(
    words: SharedString,
    name: impl Into<SharedString>,
    anchor: gpui::Anchor,
) -> gpui::Div {
    let corner = div().absolute().bottom_0();
    let corner = match anchor {
        gpui::Anchor::TopRight | gpui::Anchor::BottomRight => corner.right_0(),
        _ => corner.left_0(),
    };
    corner.child(
        gpui::deferred(
            gpui::anchored()
                .anchor(anchor)
                .child(super::target(tip_box(words), name)),
        )
        .with_priority(1),
    )
}

/// `.with_tooltip(words)` on any element with an id.
pub trait WithTooltip: StatefulInteractiveElement + Sized {
    /// Show `words` on hover.
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        self.tooltip(tip(words.into()))
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}
