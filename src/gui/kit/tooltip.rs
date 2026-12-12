//! Words on hover. Use a tooltip for a hint that says more than a control's name (its key, what it
//! opens) or for a blocked control's reason. Never put something the DM needs only there.
use crate::gui::theme::{
    HAIRLINE_WIDTH, RADIUS_LAYER, S, TOOLTIP_WIDTH, Type, TypeExt, XS, colors,
};
use gpui::{
    AnyView, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};

/// The hover layer's own view.
pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        tip_box(self.0.clone())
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

/// Only one control per window has the keyboard. Its reason wraps even inside a single-line
/// button and opens above it when there is no room below.
pub(super) fn blocked_reason(words: SharedString) -> gpui::Div {
    super::layer::passive(
        &gpui::ElementId::Name("blocked-reason".into()),
        move |width, _| {
            tip_box(words)
                .max_w(width.min(TOOLTIP_WIDTH))
                .whitespace_normal()
                .into_any_element()
        },
    )
}

/// Build a tooltip view of `words` (for `StatefulInteractiveElement::tooltip`).
pub fn tip(words: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |_, cx| cx.new(|_| Tip(words.clone())).into()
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
            let corner = div().absolute().bottom_0();
            let corner = match anchor {
                gpui::Anchor::TopRight | gpui::Anchor::BottomRight => corner.right_0(),
                _ => corner.left_0(),
            };
            element.relative().child(
                corner.child(
                    gpui::deferred(
                        gpui::anchored()
                            .anchor(anchor)
                            .child(super::target(tip_box(shown), box_name)),
                    )
                    .with_priority(1),
                ),
            )
        })
}

/// `.with_tooltip(words)` on any element with an id.
pub trait WithTooltip: StatefulInteractiveElement + Sized {
    /// Show `words` on hover.
    fn with_tooltip(self, words: impl Into<SharedString>) -> Self {
        self.tooltip(tip(words.into()))
    }
}

impl<T: StatefulInteractiveElement> WithTooltip for T {}
