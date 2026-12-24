use super::{Button, Link, h_flex, text, v_flex, wrapping_row};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use gpui::{
    App, Div, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
};

pub fn steps(buttons: impl IntoIterator<Item = Button>) -> Div {
    super::button::inline_line(buttons).gap_x(L)
}

pub fn empty_state(
    icon: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<impl IntoElement>,
) -> Div {
    content(icon, title, text(Type::Body, colors().muted, body), action)
}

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

/// A search of a page that found nothing: the line with its words, `Clear search`, then what the
/// page can do instead.
#[derive(IntoElement)]
pub struct NoMatches {
    field: ElementId,
    line: SharedString,
    acts: Vec<Button>,
    link: Option<Link>,
}

impl NoMatches {
    /// `field` is the id of the search. Clear gives it the keyboard.
    pub fn new(field: impl Into<ElementId>, things: &str, words: &str) -> Self {
        Self {
            field: field.into(),
            line: crate::design::none_match(things, words).into(),
            acts: Vec::new(),
            link: None,
        }
    }

    /// Other words for the line, for example the kind that has no match.
    pub fn line(mut self, line: impl Into<SharedString>) -> Self {
        self.line = line.into();
        self
    }

    pub fn act(mut self, act: Option<Button>) -> Self {
        self.acts.extend(act);
        self
    }

    pub fn link(mut self, link: Option<Link>) -> Self {
        self.link = link;
        self
    }
}

impl RenderOnce for NoMatches {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let id = ElementId::NamedChild(std::sync::Arc::new(self.field.clone()), "none".into());
        let field = self.field;
        let clear = Button::quiet(id, "Clear search")
            .name("Clear the search")
            .on_click(move |_, window, cx| super::find::clear_search(&field, window, cx));
        let acts = std::iter::once(clear).chain(self.acts);
        let acts = acts.map(|act| act.density(Density::Read));
        v_flex()
            .items_start()
            .child(text(Type::Body, colors().muted, self.line))
            .child(
                wrapping_row()
                    .gap(S)
                    .child(super::button::flush_line(acts))
                    .children(self.link),
            )
    }
}
