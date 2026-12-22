use super::{OnClick, button::Press, target};
use crate::gui::icons::phosphor;
use crate::gui::theme::{HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

pub type Checkbox = Toggle<false>;
pub type Switch = Toggle<true>;

#[derive(IntoElement)]
pub struct Toggle<const SWITCH: bool> {
    id: ElementId,
    label: SharedString,
    count: Option<(usize, gpui::Pixels)>,
    checked: bool,
    focus: Option<gpui::FocusHandle>,
    mixed: bool,
    name: Option<SharedString>,
    hint: Option<SharedString>,
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl<const SWITCH: bool> Toggle<SWITCH> {
    pub(crate) const MARK_SIZE: gpui::Pixels = px(16.0);

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            count: None,
            checked,
            focus: None,
            mixed: false,
            name: None,
            hint: None,
            blocked: None,
            on_click: None,
        }
    }

    pub(super) fn counted(mut self, count: usize, row_width: gpui::Pixels) -> Self {
        self.count = Some((count, row_width));
        self
    }

    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    properties! {
        blocked(reason),
        name(text),
        hint(text),
        mixed(bool),
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl<const SWITCH: bool> RenderOnce for Toggle<SWITCH> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (value, checked, mixed) = (self.label, self.checked, self.mixed);
        let c = colors();
        let role = if SWITCH {
            gpui::Role::Switch
        } else {
            gpui::Role::CheckBox
        };
        let toggled = if mixed {
            gpui::accesskit::Toggled::Mixed
        } else {
            checked.into()
        };
        let track = super::h_flex().flex_none().h(Self::MARK_SIZE);
        let mark = if SWITCH {
            track
                .w(px(28.))
                .px(px(2.))
                .rounded(px(8.))
                .bg(if checked {
                    c.accent_fill
                } else {
                    c.field_border
                })
                .when(checked, |track| track.justify_end())
                .child(div().size(px(12.)).rounded(px(6.)).bg(if checked {
                    c.on_accent
                } else {
                    c.text
                }))
        } else {
            track
                .w(Self::MARK_SIZE)
                .justify_center()
                .rounded(RADIUS_CONTROL)
                .border(HAIRLINE_WIDTH)
                .border_color(c.field_border)
                .bg(c.well)
                .icon_font(Type::Small)
                .text_color(c.text)
                .children(match (mixed, checked) {
                    (true, _) => Some(phosphor::MINUS),
                    (_, true) => Some(phosphor::CHECK),
                    _ => None,
                })
        };
        let words = div().ty(Type::Body).text_color(c.text);
        let (label, words, hint) = if let Some((count, width)) = self.count {
            let label: SharedString = format!("{value} ({count})").into();
            let needed =
                Checkbox::MARK_SIZE + S + super::measure::width(window, Type::Body, &label) + XS;
            let hint = self
                .hint
                .or_else(|| (needed > width).then(|| label.clone()));
            let suffix = div()
                .flex_none()
                .child(SharedString::from(format!(" ({count})")));
            #[cfg(test)]
            let suffix = target(suffix, format!("Count for {value}"));
            let words = words
                .flex()
                .min_w_0()
                .child(div().min_w_0().truncate().child(value))
                .child(suffix);
            (label, words, hint)
        } else {
            (value.clone(), words.child(value), self.hint)
        };
        let line = super::h_flex()
            .id(self.id.clone())
            .gap(S)
            .min_h(MIN_TARGET)
            .pr(XS)
            .rounded(RADIUS_CONTROL)
            .aria_toggled(toggled)
            .child(mark)
            .child(words);
        let name = self.name.unwrap_or_else(|| label.clone());
        let line = if name == label {
            line
        } else {
            target(line, label)
        };
        let press = Press {
            ring_always: self.focus.is_some(),
            keyboard: self.focus,
            hint,
            blocked: self.blocked,
            on_click: self.on_click,
            ..Press::new(self.id, name, role)
        };
        press.on(line, window, cx)
    }
}
