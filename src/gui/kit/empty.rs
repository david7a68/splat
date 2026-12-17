//! The empty state of a pane or page (`design::empty_state`): its icon, a serif title with no full
//! stop, what the place is for, and one next step, at the top of the pane with normal padding.
use super::{Button, Link, h_flex, text, v_flex, wrapping_row};
use crate::gui::theme::{L, READER_MEASURE, S, Type, XS, colors};
use gpui::{Div, IntoElement, ParentElement, SharedString, Styled};

/// First steps are separate choices. Fit even a named fight and keep each
/// target inside the pane, including a quiet button beside the rail.
pub fn steps(buttons: impl IntoIterator<Item = Button>) -> Div {
    super::button::inline_line(buttons).gap_x(L)
}

/// `empty_state(icons::CAMPAIGN, "No campaign yet", "A campaign keeps…", Some(button))`.
pub fn empty_state(
    icon: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<impl IntoElement>,
) -> Div {
    content(icon, title, text(Type::Body, colors().muted, body), action)
}

/// A sentence with a link. Keep punctuation with the link when it wraps.
pub fn with_link(
    icon: &'static str,
    title: impl Into<SharedString>,
    (before, link, after): (impl Into<SharedString>, Link, &'static str),
    action: Option<impl IntoElement>,
) -> Div {
    let muted = colors().muted;
    let body = wrapping_row()
        .gap_x(XS)
        .child(text(Type::Body, muted, before).min_w_0())
        .child(h_flex().child(link).child(text(Type::Body, muted, after)));
    content(icon, title, body, action)
}

/// When the creation form is already open beside this pane, omit the
/// invitation to open it again. The icon and title keep their places.
pub fn beside_form(icon: &'static str, title: impl Into<SharedString>) -> Div {
    let c = colors();
    v_flex()
        .items_start()
        .max_w(READER_MEASURE)
        .gap(S)
        .child(super::text::icon(icon, Type::Title, c.muted))
        .child(text(Type::Title, c.text, title))
}

fn content(
    icon: &'static str,
    title: impl Into<SharedString>,
    body: Div,
    action: Option<impl IntoElement>,
) -> Div {
    let column = beside_form(icon, title).child(body);
    match action {
        Some(action) => column.child(v_flex().w_full().items_start().pt(XS).child(action)),
        None => column,
    }
}
