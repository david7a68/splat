use super::{
    OnClick,
    button::{element_name, with_hint},
    target,
};
use crate::gui::kit::h_flex;
use crate::gui::theme::{Density, MARK_WIDTH, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

const ICON_LEFT: f32 = 4.0;
const WORDS_LEFT: f32 = 22.0;

#[derive(IntoElement)]
pub struct Rail<const PANEL: bool> {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    key: Option<SharedString>,
    state: PanelState,
    count: Option<super::Button>,
    hint: Option<SharedString>,
    on_click: Option<OnClick>,
}

pub type NavItem = Rail<false>;
pub type NavToggle = Rail<true>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelState {
    Closed,
    Open,
    Waiting,
}

impl NavItem {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::make(id.into(), icon, label.into())
    }

    pub fn hint(mut self, hint: Option<String>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }
}

impl NavToggle {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        key: impl Into<SharedString>,
        open: bool,
    ) -> Self {
        let mut row = Self::make(id.into(), icon, label.into()).selected(open);
        row.key = Some(key.into());
        row
    }

    properties! { count(Option<super::Button>), }

    pub fn waiting(mut self, waiting: bool) -> Self {
        if waiting {
            self.state = PanelState::Waiting;
        }
        self
    }

    properties! { hint(text), }
}

impl<const PANEL: bool> Rail<PANEL> {
    fn make(id: ElementId, icon: &'static str, label: SharedString) -> Self {
        Self {
            id,
            icon,
            label,
            key: None,
            count: None,
            hint: None,
            state: PanelState::Closed,
            on_click: None,
        }
    }

    pub fn selected(mut self, on: bool) -> Self {
        self.state = if on {
            PanelState::Open
        } else {
            PanelState::Closed
        };
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl<const PANEL: bool> RenderOnce for Rail<PANEL> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let open = self.state == PanelState::Open;
        let waiting = self.state == PanelState::Waiting;
        let color = if open { c.text } else { c.muted };
        // Keep the whole word beside the key even when the count grows to 99+.
        let label_type = if self
            .count
            .as_ref()
            .is_some_and(|count| count.width(window) > Density::Read.control())
        {
            Type::Small
        } else if !PANEL && open {
            Type::Strong
        } else {
            Type::Body
        };
        let name = if waiting {
            format!("{} (waiting)", self.label).into()
        } else {
            self.label.clone()
        };
        let mark = |left| {
            div()
                .absolute()
                .top_0()
                .left(left)
                .h_full()
                .w(MARK_WIDTH)
                .rounded(px(1.))
                .bg(if waiting { c.muted } else { c.accent })
        };
        let mut item = h_flex()
            .id(self.id.clone())
            .relative()
            .w_full()
            .h(Density::Scan.control())
            .flex_none()
            .rounded(RADIUS_CONTROL)
            .text_color(color)
            .when(open, |item| item.bg(c.selected))
            .when(!open, |item| item.hover(|s| s.bg(c.hover)))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(name.clone())
            .when(self.count.is_some(), |item| item.gap(XS))
            .children(self.count.is_none().then(|| {
                div()
                    .w(px(WORDS_LEFT))
                    .pl(px(ICON_LEFT))
                    .flex_none()
                    .icon_font(Type::Body)
                    .child(SharedString::new_static(if waiting {
                        crate::gui::icons::EDIT
                    } else {
                        self.icon
                    }))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ty(label_type)
                    .truncate()
                    .child(self.label.clone()),
            )
            .when(!PANEL, |item| item.pr(S).aria_selected(open))
            .children(self.key.map(|key| {
                super::text(Type::Small, if open { c.text } else { c.faint }, key)
                    .when(self.count.is_none(), |key| key.pr(XS))
                    .flex_none()
            }))
            .when((open || waiting) && self.count.is_none(), |item| {
                item.child(mark(px(0.)))
            });
        let keyboard = super::focus::own_stop(&self.id, window, cx);
        item = super::focus::tab_stop(item, &keyboard, super::focus::Ring::Border, window, cx);
        if let Some(hint) = self.hint {
            item = with_hint(
                item,
                hint,
                keyboard.is_focused(window) && window.last_input_was_keyboard(),
            );
        }
        if let Some(on_click) = self.on_click {
            item = item.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        let item = item.when(PANEL, |item| super::expanded(item, &self.label, open));
        let item = if waiting { target(item, name) } else { item };
        let item = target(item, self.label.clone());
        let item = target(item, element_name(&self.id));
        if let Some(count) = self.count {
            let wide = label_type == Type::Small;
            super::h_flex()
                .relative()
                .when(!wide, |row| row.ml(-XS))
                .when(wide, |row| row.mr(-XS))
                .child(count)
                .child(div().flex_1().min_w_0().child(item))
                .when(open, |row| row.child(mark(if wide { px(0.) } else { XS })))
                .into_any_element()
        } else {
            item.into_any_element()
        }
    }
}
