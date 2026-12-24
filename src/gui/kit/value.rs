use super::{button::Press, h_flex};
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, prelude::*,
};

/// A value on a page that a press changes. It keeps its look, with a line under its words.
/// [`super::MenuButton::value`] opens a layer under it.
#[derive(IntoElement)]
pub struct Value {
    press: Press,
    shown: AnyElement,
    expanded: Option<bool>,
    waits: Option<SharedString>,
}

impl Value {
    /// `name` says what a press does, as the hint and for the keyboard.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        shown: impl IntoElement,
    ) -> Self {
        let name = name.into();
        let mut press = Press::new(id, name.clone(), gpui::Role::Button);
        press.hint = Some(name);
        Self {
            press,
            shown: shown.into_any_element(),
            expanded: None,
            waits: None,
        }
    }

    /// Why nobody can change the value now, as the hint. The value loses its line, and its press can
    /// still open the layer that says what to do.
    pub fn waits(mut self, why: Option<SharedString>) -> Self {
        if why.is_some() {
            self.press.hint.clone_from(&why);
        }
        self.waits = why;
        self
    }

    super::properties! { in press: on_click(fn(&gpui::ClickEvent)), }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }
}

impl RenderOnce for Value {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = h_flex()
            .id(self.press.id.clone())
            .max_w_full()
            .min_w(MIN_TARGET)
            .min_h(MIN_TARGET)
            .rounded(RADIUS_CONTROL)
            .when(self.waits.is_none(), Styled::underline)
            .when_some(self.expanded, super::menu::trigger)
            .child(self.shown);
        self.press.on(super::row_control(value), window, cx)
    }
}
