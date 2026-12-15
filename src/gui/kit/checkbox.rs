//! A checkbox (a yes-or-no setting with words: `Remember my D&D Beyond sign-in on this computer`)
//! and a switch (a setting that acts at once, such as Combat sync). The whole line is the target,
//! at least 24 px high.
use super::{OnClick, button::element_name, target};
use crate::gui::icons::phosphor;
use crate::gui::theme::{HAIRLINE_WIDTH, MIN_TARGET, RADIUS_CONTROL, S, Type, TypeExt, XS, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*, px,
};

/// `Checkbox::new("remember", "Remember my sign-in", checked).on_click(...)`; the handler flips
/// the caller's value.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: SharedString,
    checked: bool,
    focus: Option<gpui::FocusHandle>,
    mixed: bool,
    name: Option<SharedString>,
    hint: Option<SharedString>,
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
}

impl Checkbox {
    pub(crate) const MARK_SIZE: gpui::Pixels = px(16.0);

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, checked: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked,
            focus: None,
            mixed: false,
            name: None,
            hint: None,
            blocked: None,
            on_click: None,
        }
    }

    /// As on a button, a jump can give this box the keyboard and show its ring.
    pub fn focus_handle(mut self, handle: &gpui::FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    properties! {
        /// Disabled with a reason on hover and keyboard focus.
        blocked(reason),
        /// An accessible name that says more than its words (`Filter Habitat: Underdark` for a box
        /// whose words are `Underdark (12)`); the harness finds it by this name too.
        name(text),
        /// The choice and what pressing it will do, on hover and keyboard focus.
        hint(text),
        /// Partly chosen (an indeterminate box): a dash in place of the check.
        mixed(bool),
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let mark = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(Self::MARK_SIZE)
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
            (window, cx, self.focus),
            self.id,
            self.label,
            (self.name, self.hint),
            (
                mark,
                gpui::Role::CheckBox,
                if self.mixed {
                    gpui::accesskit::Toggled::Mixed
                } else {
                    self.checked.into()
                },
            ),
            self.blocked,
            self.on_click,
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

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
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
            (window, cx, None),
            self.id,
            self.label,
            (None, None),
            (
                track,
                gpui::Role::Switch,
                gpui::accesskit::Toggled::from(self.on),
            ),
            self.blocked,
            self.on_click,
        )
    }
}

fn line(
    (window, cx, focus): (&mut Window, &mut App, Option<gpui::FocusHandle>),
    id: ElementId,
    label: SharedString,
    (name, hint): (Option<SharedString>, Option<SharedString>),
    (mark, role, toggled): (gpui::Div, gpui::Role, gpui::accesskit::Toggled),
    blocked: Option<SharedString>,
    on_click: Option<OnClick>,
) -> impl IntoElement {
    let c = colors();
    let always = focus.is_some();
    let keyboard = focus.unwrap_or_else(|| super::focus::own_handle(&id, window, cx));
    let line = div()
        .id(id.clone())
        .flex()
        .flex_row()
        .items_center()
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
        .child(div().ty(Type::Body).text_color(c.text).child(label.clone()));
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
