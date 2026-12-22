use crate::design;
use crate::gui::kit::{self, flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, L, LINE_GAP, S, Type, XS, colors};
use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div, px};

pub struct Action(AnyElement);

impl<T: IntoElement> From<T> for Action {
    fn from(control: T) -> Self {
        Self(control.into_any_element())
    }
}

pub fn page_header(
    title: impl Into<SharedString>,
    context: Option<SharedString>,
    actions: Vec<Action>,
) -> Div {
    let context = context.map(|words| kit::secondary_text(words).into_any_element());
    page_header_with(title, context, actions)
}

pub struct Reload(super::Button);

impl Reload {
    pub fn new(
        id: &'static str,
        hint: &'static str,
        blocked: Option<impl Into<SharedString>>,
        action: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        Self(
            super::Button::quiet(id, "Reload from disk")
                .icon(crate::gui::icons::REFRESH)
                .hint(hint)
                .blocked(blocked)
                .on_click(action),
        )
    }
}

pub fn with_reload(
    title: impl Into<SharedString>,
    context: Option<SharedString>,
    mut actions: Vec<Action>,
    reload: Option<Reload>,
) -> Div {
    if let Some(Reload(button)) = reload {
        actions.push(button.into());
    }
    page_header(title, context, actions)
}

pub fn page_header_with(
    title: impl Into<SharedString>,
    context: Option<AnyElement>,
    actions: Vec<Action>,
) -> Div {
    let heading = flex_row()
        .flex_wrap()
        .items_baseline()
        .gap_x(S + XS)
        .gap_y(XS)
        .flex_none()
        .max_w_full()
        .child(kit::text(Type::Title, colors().text, title).max_w_full())
        .children(context.map(|context| div().max_w_full().child(context)));
    header(heading, actions)
}

pub fn header(heading: Div, actions: Vec<Action>) -> Div {
    let mut row = wrapping_row()
        .min_h(Density::Scan.control())
        .gap_y(XS)
        .child(heading);
    if !actions.is_empty() {
        row = row.gap_x(L).child(action_group(actions));
    }
    v_flex()
        .w_full()
        .flex_none()
        .child(row)
        .child(kit::rule().mt(LINE_GAP))
        .child(kit::gap(L))
}

fn action_group(actions: Vec<Action>) -> Div {
    wrapping_row()
        .flex_none()
        .max_w_full()
        .gap(px(design::ACTION_GAP))
        .children(actions.into_iter().map(|action| action.0))
}
