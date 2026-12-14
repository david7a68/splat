//! The rail's items: `NavItem` (a page) and `NavToggle` (a panel
//! beside the page, with its key). Only the shell's rail uses these.
use super::{
    OnClick,
    button::{element_name, with_hint},
    target,
};
use crate::gui::kit::v_flex;
use crate::gui::theme::{Density, MARK_WIDTH, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

/// Keep the same inset as status links. Leave space for Trackers and its shortcut.
const ICON_LEFT: f32 = 4.0;
const WORDS_LEFT: f32 = 22.0;

/// One page in the rail: an icon and a word, the accent bar and selected fill when it is the
/// page shown.
#[derive(IntoElement)]
pub struct NavItem {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    hint: Option<SharedString>,
    selected: bool,
    on_click: Option<OnClick>,
}

impl NavItem {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            hint: None,
            selected: false,
            on_click: None,
        }
    }

    pub fn hint(mut self, hint: Option<String>) -> Self {
        self.hint = hint.map(Into::into);
        self
    }

    properties! {
        /// The page shown.
        selected(bool),
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for NavItem {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let height = Density::Scan.control();
        let color = if self.selected { c.text } else { c.muted };
        let words = v_flex().min_w_0().flex_1().child(
            div()
                .ty(if self.selected {
                    Type::Strong
                } else {
                    Type::Body
                })
                .truncate()
                .child(self.label.clone()),
        );
        let mut item = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(height)
            .flex_none()
            .rounded(RADIUS_CONTROL)
            .text_color(color)
            .when(self.selected, |item| item.bg(c.selected))
            .when(!self.selected, |item| item.hover(|s| s.bg(c.hover)))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(self.label.clone())
            .aria_selected(self.selected)
            .child(
                div()
                    .w(px(WORDS_LEFT))
                    .pl(px(ICON_LEFT))
                    .flex_none()
                    .icon_font(Type::Body)
                    .child(SharedString::new_static(self.icon)),
            )
            .child(words.pr(S))
            .when(self.selected, |item| {
                item.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(MARK_WIDTH)
                        .rounded(px(1.0))
                        .bg(c.accent),
                )
            });
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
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
        let item = target(item, self.label.clone());
        target(item, element_name(&self.id))
    }
}

/// A panel always keeps its shortcut. A filled background and accent mark show an open panel.
#[derive(IntoElement)]
pub struct NavToggle {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    key: SharedString,
    state: PanelState,
    count: usize,
    hint: Option<SharedString>,
    on_click: Option<OnClick>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelState {
    Closed,
    Open,
    Waiting,
}

impl NavToggle {
    pub fn new(
        id: impl Into<ElementId>,
        icon: &'static str,
        label: impl Into<SharedString>,
        key: impl Into<SharedString>,
        open: bool,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            key: key.into(),
            count: 0,
            state: if open {
                PanelState::Open
            } else {
                PanelState::Closed
            },
            hint: None,
            on_click: None,
        }
    }

    /// In the icon slot so a count never displaces the label or the shortcut.
    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    pub fn waiting(mut self, waiting: bool) -> Self {
        if waiting {
            self.state = PanelState::Waiting;
        }
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for NavToggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let open = self.state == PanelState::Open;
        let waiting = self.state == PanelState::Waiting;
        let color = if open { c.text } else { c.muted };
        let name = if waiting {
            format!("{} (waiting)", self.label).into()
        } else {
            self.label.clone()
        };
        let mut item = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(Density::Scan.control())
            .flex_none()
            .rounded(RADIUS_CONTROL)
            .text_color(color)
            .when(open, |item| item.bg(c.selected))
            .when(!open, |item| item.hover(|s| s.bg(c.hover)))
            .cursor_pointer()
            .role(gpui::Role::Button)
            // The name, and the state apart from it (`expanded`): assistive technology reads
            // `Lookup`, expanded, never the shown words run together (`LookupOpen`).
            .aria_label(name.clone())
            .child(if self.count > 0 {
                let count = if self.count > 99 {
                    "99+".to_owned()
                } else {
                    self.count.to_string()
                };
                div()
                    .min_w(px(WORDS_LEFT))
                    .px(XS)
                    .flex_none()
                    .ty(Type::Small)
                    .text_color(c.accent)
                    .child(count)
            } else {
                div()
                    .w(px(WORDS_LEFT))
                    .pl(px(ICON_LEFT))
                    .flex_none()
                    .icon_font(Type::Body)
                    .child(SharedString::new_static(if waiting {
                        crate::gui::icons::BUSY
                    } else {
                        self.icon
                    }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ty(Type::Body)
                    .truncate()
                    .child(self.label.clone()),
            )
            .child(
                super::text(Type::Small, if open { c.text } else { c.faint }, self.key)
                    .pr(XS)
                    .flex_none(),
            )
            .when(open || waiting, |item| {
                item.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(MARK_WIDTH)
                        .rounded(px(1.0))
                        .bg(if waiting { c.muted } else { c.accent }),
                )
            });
        let keyboard = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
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
        let item = super::expanded(item, &self.label, open);
        let item = if waiting { target(item, name) } else { item };
        let item = target(item, self.label.clone());
        target(item, element_name(&self.id))
    }
}
