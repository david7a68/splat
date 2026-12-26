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
    brief: bool,
}

impl<const SWITCH: bool> Toggle<SWITCH> {
    pub(crate) const MARK_SIZE: gpui::Pixels = px(16.0);
    const MARK_WIDTH: gpui::Pixels = if SWITCH { px(28.0) } else { Self::MARK_SIZE };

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
            brief: false,
        }
    }

    pub fn width(&self, window: &Window) -> gpui::Pixels {
        Self::MARK_WIDTH + self.words_width(window) + XS
    }

    /// The part of the width that [`Self::brief`] takes away.
    pub(super) fn words_width(&self, window: &Window) -> gpui::Pixels {
        S + super::measure::width(window, Type::Body, &self.label)
    }

    /// The mark alone, with the words in the hint.
    pub(super) fn brief(mut self) -> Self {
        self.brief = true;
        self.press.hint = Some(match self.press.hint.take() {
            Some(hint) => format!("{}. {hint}", self.label).into(),
            None => self.label.clone(),
        });
        self
    }

    pub(super) fn counted(mut self, count: usize, row_width: gpui::Pixels) -> Self {
        self.count = Some((count, row_width));
        self
    }

    /// [`super::Button::of_line`].
    pub fn of_line(mut self, words: impl Into<SharedString>) -> Self {
        self.press.line = Some(words.into());
        self
    }

    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.press.ring_always = true;
        self.press.keyboard = Some(handle.clone());
        self
    }

    properties! { in press: blocked(reason), name(words), hint(text), on_click(fn(&gpui::ClickEvent)), }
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
                .w(Self::MARK_WIDTH)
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
                .w(Self::MARK_WIDTH)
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
        let mut words = div().min_w_0().ty(Type::Body).text_color(c.text);
        if let Some((count, width)) = self.count {
            let label: SharedString = format!("{value} ({count})").into();
            let needed = super::measure::width(window, Type::Body, &label) + S + XS;
            if Self::MARK_SIZE + needed > width {
                self.press.hint.get_or_insert(label);
            }
            let suffix = div().flex_none().child(format!(" ({count})"));
            let suffix = target(suffix, format!("Count for {value}"));
            let shown = div().min_w_0().truncate();
            let value = shown.child(super::markdown::select::label(value.clone()));
            words = words.flex().child(value).child(suffix);
        } else {
            words = words.child(value.clone());
        }
        let line = super::h_flex()
            .id(self.press.element_id())
            .gap(S)
            .min_h(MIN_TARGET)
            .pr(XS)
            .rounded(RADIUS_CONTROL)
            .aria_toggled(toggled)
            .child(mark)
            .children((!self.brief).then_some(words));
        let line = if self.press.name == value {
            line
        } else {
            target(line, value)
        };
        self.press.on(line, window, cx)
    }
}
