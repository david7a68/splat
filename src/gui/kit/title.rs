use crate::design;
use crate::gui::kit::{self, flex_row, v_flex, wrapping_row};
use crate::gui::theme::{Density, L, LINE_GAP, S, Type, XS, colors};
use gpui::{
    AnyElement, Div, IntoElement, ParentElement, Pixels, SharedString, Styled, div,
    prelude::FluentBuilder, px,
};

pub struct Action {
    element: AnyElement,
    inset: Pixels,
}

trait Control: IntoElement {
    fn inset(&self) -> Pixels {
        px(0.)
    }
}

impl Control for kit::Button {
    fn inset(&self) -> Pixels {
        if self.is_quiet() {
            self.padding()
        } else {
            px(0.)
        }
    }
}

impl Control for kit::MenuButton {
    fn inset(&self) -> Pixels {
        self.button_trigger().map_or(px(0.), Control::inset)
    }
}

impl Control for kit::Segmented {
    fn inset(&self) -> Pixels {
        S
    }
}

impl Control for kit::Link {}
impl Control for kit::Switch {}
impl Control for kit::StatusMenu {}
impl Control for kit::status::StatusLink {}
impl Control for kit::Popover {}
// A status or a group of related controls such as Record and its settings link.
impl Control for Div {}

impl<T: Control> From<T> for Action {
    fn from(control: T) -> Self {
        Self {
            inset: control.inset(),
            element: control.into_any_element(),
        }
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
    planned_header(heading, actions, None, 0)
}

#[derive(Clone, Copy, Debug)]
pub struct HeaderWidths {
    pub heading: Pixels,
    pub minimum: Pixels,
    pub lead: Pixels,
    pub tools: Pixels,
    pub last: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HeaderPlan {
    Inline,
    Below,
    BesideTitle,
    Separate,
}

impl HeaderPlan {
    pub fn extra_rows(self) -> usize {
        match self {
            Self::Inline => 0,
            Self::Below | Self::BesideTitle => 1,
            Self::Separate => 2,
        }
    }
}

impl HeaderWidths {
    pub fn lead(first: &kit::Button) -> Pixels {
        L - first.inset()
    }

    pub fn plan(self, end: Pixels, title_room: Pixels) -> HeaderPlan {
        let placement = design::title_placement(
            self.heading.into(),
            self.lead.into(),
            &[self.tools.into(), self.last.into()],
            end.into(),
            end.into(),
        );
        match placement {
            design::TitlePlacement::OnTitle => HeaderPlan::Inline,
            design::TitlePlacement::Under(rows) if rows.len() == 1 => HeaderPlan::Below,
            _ if self.minimum + XS + self.tools <= title_room => HeaderPlan::BesideTitle,
            _ => HeaderPlan::Separate,
        }
    }
}

pub fn planned_header(
    heading: Div,
    actions: Vec<Action>,
    last_column: Option<(Pixels, Pixels)>,
    extra_rows: usize,
) -> Div {
    let mut row = wrapping_row()
        .min_h(Density::Scan.control())
        .gap_y(XS)
        .child(heading);
    if let Some(first) = actions.first() {
        let gap = L - first.inset;
        row = row.gap_x(gap).child(action_group(actions).when_some(
            last_column,
            |group, (width, needed)| {
                group.ml_auto().when(width >= needed + gap, |group| {
                    group.flex_grow(1.).max_w(width - gap)
                })
            },
        ));
    }
    if extra_rows > 0 {
        row = row
            .min_h(Density::Glance.control() + (XS + Density::Scan.control()) * extra_rows as f32);
    }
    v_flex()
        .w_full()
        .flex_none()
        .child(row)
        .child(kit::rule().mt(LINE_GAP))
        .child(kit::gap(L))
}

pub fn action_group(actions: Vec<Action>) -> Div {
    wrapping_row()
        .flex_none()
        .max_w_full()
        .gap(px(design::ACTION_GAP))
        .children(actions.into_iter().map(|action| action.element))
}
