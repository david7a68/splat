//! A checkbox (a yes-or-no setting with words: `Remember my D&D Beyond sign-in on this computer`)
//! and a switch (a setting that acts at once, such as Combat sync). The whole line is the target,
//! at least 24 px high.
use super::{OnClick, button::element_name, target, tooltip::tip};
use crate::gui::icons::phosphor;
use crate::gui::theme::{
    FOCUS_WIDTH, HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, XS, colors,
};
use gpui::{
    App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};
use std::rc::Rc;

/// `Checkbox::new("remember", "Remember my sign-in", checked).on_click(...)`; the handler flips
/// the caller's value.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    mixed: bool,
    name: Option<SharedString>,
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            mixed: false,
            name: None,
            blocked: None,
            on_click: None,
        }
    }

    /// Disabled with a reason on hover.
    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    /// An accessible name that says more than its words (`Filter Habitat: Underdark` for a box
    /// whose words are `Underdark (12)`); the harness finds it by this name too.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Partly chosen (an indeterminate box): a dash in place of the check.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let size = px(16.0);
        let enabled = self.blocked.is_none();
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(size)
            .rounded(RADIUS_CONTROL)
            .border(HAIRLINE_WIDTH)
            .border_color(c.field_border)
            .bg(c.well)
            .icon_font(Type::Small)
            .text_color(c.text)
            .when(self.checked && !self.mixed, |mark| {
                mark.child(SharedString::new_static(phosphor::CHECK))
            })
            .when(self.mixed, |mark| {
                mark.child(SharedString::new_static(phosphor::MINUS))
            });
        line(
            (window, cx),
            self.id,
            self.label,
            self.name,
            (mark, gpui::accesskit::Toggled::from(self.checked)),
            self.blocked,
            enabled.then_some(self.on_click).flatten(),
        )
    }
}

/// A switch: a track with a knob, on or off, then its words.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    label: SharedString,
    on: bool,
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            blocked: None,
            on_click: None,
        }
    }

    pub fn blocked(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.blocked = reason.map(Into::into);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let enabled = self.blocked.is_none();
        let track = div()
            .flex()
            .flex_none()
            .items_center()
            .w(px(28.0))
            .h(px(16.0))
            .px(px(2.0))
            .rounded(px(8.0))
            .bg(if self.on {
                c.accent_fill
            } else {
                c.field_border
            })
            .when(self.on, |track| track.justify_end())
            .child(div().size(px(12.0)).rounded(px(6.0)).bg(if self.on {
                c.on_accent
            } else {
                c.text
            }));
        line(
            (window, cx),
            self.id,
            self.label,
            None,
            (track, gpui::accesskit::Toggled::from(self.on)),
            self.blocked,
            enabled.then_some(self.on_click).flatten(),
        )
    }
}

fn line(
    (window, cx): (&mut Window, &mut App),
    id: ElementId,
    label: SharedString,
    name: Option<SharedString>,
    (mark, toggled): (gpui::Div, gpui::accesskit::Toggled),
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
) -> impl IntoElement {
    let c = colors();
    let enabled = blocked.is_none();
    // Its own handle, kept under its id: a line that gains the keyboard comes into view
    // (`reveal::on_focus`).
    let keyboard = window
        .use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "focus".into()),
            cx,
            |_, cx| cx.focus_handle(),
        )
        .read(cx)
        .clone()
        .tab_stop(enabled);
    let mut line = div()
        .id(id.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(S)
        .min_h(MIN_TARGET)
        .pr(XS)
        .rounded(RADIUS_CONTROL)
        .relative()
        .track_focus(&keyboard)
        .child(super::reveal::on_focus(&id, &keyboard))
        .role(gpui::Role::CheckBox)
        .focus_visible(|s| s.border(FOCUS_WIDTH).border_color(c.focus))
        .aria_label(name.clone().unwrap_or_else(|| label.clone()))
        .aria_toggled(toggled)
        .child(mark)
        .child(div().ty(Type::Body).text_color(c.text).child(label.clone()));
    if let Some(reason) = blocked {
        line = line
            .opacity(super::button::DISABLED_OPACITY)
            .tooltip(tip(reason));
    }
    if enabled && let Some(on_click) = on_click {
        line = line
            .cursor_pointer()
            .on_click(move |event, window, cx| on_click(event, window, cx));
    }
    let line = target(line, label.clone());
    let line = match name.filter(|name| *name != label) {
        Some(name) => target(line, name),
        None => line,
    };
    target(line, element_name(&id))
}
