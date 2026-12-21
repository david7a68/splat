use super::{OnClick, button::element_name, target};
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
        let Self {
            id,
            label: value,
            count,
            focus,
            name,
            hint,
            checked,
            mixed,
            blocked,
            on_click,
        } = self;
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
                .when(mixed || checked, |mark| {
                    mark.child(if mixed {
                        phosphor::MINUS
                    } else {
                        phosphor::CHECK
                    })
                })
        };
        let always = focus.is_some();
        let keyboard = focus.unwrap_or_else(|| super::focus::own_handle(&id, window, cx));
        let words = div().ty(Type::Body).text_color(c.text);
        let (label, words, hint) = if let Some((count, width)) = count {
            let label: SharedString = format!("{value} ({count})").into();
            let needed =
                Checkbox::MARK_SIZE + S + super::measure::width(window, Type::Body, &label) + XS;
            let hint = hint.or_else(|| (needed > width).then(|| label.clone()));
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
            (value.clone(), words.child(value), hint)
        };
        let line = super::h_flex()
            .id(id.clone())
            .gap(S)
            .min_h(MIN_TARGET)
            .pr(XS)
            .rounded(RADIUS_CONTROL)
            .when(
                always && keyboard.is_focused(window) && !window.last_input_was_keyboard(),
                |line| line.child(super::focus::stroke(c.focus)),
            )
            .role(role)
            .aria_label(name.clone().unwrap_or_else(|| label.clone()))
            .aria_toggled(toggled)
            .child(mark)
            .child(words);
        let show = keyboard.is_focused(window) && window.last_input_was_keyboard();
        let line = super::button::action(
            line,
            keyboard,
            super::focus::Ring::Border,
            blocked,
            window,
            cx,
            |line| {
                let line = line.when_some(hint, |line, hint| {
                    line.aria_description(hint.clone())
                        .tooltip(super::tooltip::tip(hint.clone()))
                        .when(show, |line| {
                            line.relative()
                                .child(super::tooltip::anchored("choice-hint", hint))
                        })
                });
                line.when_some(on_click, |line, on_click| {
                    line.cursor_pointer()
                        .on_click(move |event, window, cx| on_click(event, window, cx))
                })
            },
        );
        let line = target(line, label.clone());
        let line = match name.filter(|name| *name != label) {
            Some(name) => target(line, name),
            None => line,
        };
        target(line, element_name(&id))
    }
}
