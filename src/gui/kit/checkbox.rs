use super::{button::Press, target};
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
    press: Press,
    label: SharedString,
    count: Option<(usize, gpui::Pixels)>,
    checked: bool,
    mixed: bool,
}

impl<const SWITCH: bool> Toggle<SWITCH> {
    pub(crate) const MARK_SIZE: gpui::Pixels = px(16.0);

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        let label = label.into();
        let role = if SWITCH {
            gpui::Role::Switch
        } else {
            gpui::Role::CheckBox
        };
        Self {
            press: Press::new(id, label.clone(), role),
            label,
            count: None,
            checked,
            mixed: false,
        }
    }

    pub(super) fn counted(mut self, count: usize, row_width: gpui::Pixels) -> Self {
        self.count = Some((count, row_width));
        self
    }

    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.press.ring_always = true;
        self.press.keyboard = Some(handle.clone());
        self
    }

    properties! { in press: blocked(reason), name(impl Into<SharedString>), hint(text), on_click(fn(&gpui::ClickEvent)), }
    properties! { mixed(bool), }
}

impl<const SWITCH: bool> RenderOnce for Toggle<SWITCH> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (value, checked, mixed) = (self.label, self.checked, self.mixed);
        let c = colors();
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
        let words = if let Some((count, width)) = self.count {
            let label: SharedString = format!("{value} ({count})").into();
            let needed =
                Checkbox::MARK_SIZE + S + super::measure::width(window, Type::Body, &label) + XS;
            if needed > width {
                self.press.hint.get_or_insert(label);
            }
            let suffix = div().flex_none().child(format!(" ({count})"));
            let words = words.flex().min_w_0();
            words
                .child(div().min_w_0().truncate().child(value.clone()))
                .child(target(suffix, format!("Count for {value}")))
        } else {
            words.child(value.clone())
        };
        let line = super::h_flex()
            .id(self.press.id.clone())
            .gap(S)
            .min_h(MIN_TARGET)
            .pr(XS)
            .rounded(RADIUS_CONTROL)
            .aria_toggled(toggled)
            .child(mark)
            .child(words);
        let line = if self.press.name == value {
            line
        } else {
            target(line, value)
        };
        self.press.on(line, window, cx)
    }
}
