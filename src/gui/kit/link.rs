use super::{OnClick, button::Press, target, target_as};
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XL, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

#[derive(IntoElement)]
pub struct Link {
    press: Press,
    words: SharedString,
    ty: Type,
    fit: Fit,
    expanded: Option<bool>,
    opens: Option<super::link_card::Destination>,
    reveal: Option<gpui::AnyElement>,
    ring: Option<SharedString>,
    keeps_ctrl: bool,
}

#[derive(Clone, Copy)]
enum Fit {
    Whole,
    Wrap,
    Cut,
}

pub fn link(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Link {
    Link::new(id, words)
}

impl Link {
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        let words = words.into();
        Self {
            press: Press::new(id, words.clone(), gpui::Role::Link),
            words,
            ty: Type::Body,
            fit: Fit::Whole,
            expanded: None,
            opens: None,
            reveal: None,
            ring: None,
            keeps_ctrl: false,
        }
    }

    /// The caller's press reads Ctrl itself, as a pin does to make a new tab.
    pub fn keeps_ctrl(mut self, keeps: bool) -> Self {
        self.keeps_ctrl = keeps;
        self
    }

    pub fn small(mut self) -> Self {
        self.ty = Type::Small;
        self
    }

    pub fn width(&self, window: &Window) -> gpui::Pixels {
        super::measure::width(window, self.ty, &self.words).max(XL)
    }

    pub fn wrap(mut self) -> Self {
        self.fit = Fit::Wrap;
        self
    }

    pub fn cut(mut self) -> Self {
        self.fit = Fit::Cut;
        self
    }

    properties! { in press: hint(text), name(impl Into<SharedString>), }

    pub fn object(
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        to: Option<super::link_card::Destination>,
    ) -> Self {
        Self {
            opens: to,
            ..Self::new(id, words)
        }
    }

    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    pub fn keyboard(
        mut self,
        focus: gpui::FocusHandle,
        reveal: Option<gpui::AnyElement>,
        ring: Option<SharedString>,
    ) -> Self {
        self.press.keyboard = Some(focus);
        (self.reveal, self.ring) = (reveal, ring);
        self
    }

    /// A press also closes the preview of a link.
    pub fn on_click(
        mut self,
        press: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.on_click = Some(std::rc::Rc::new(move |event, window, cx| {
            super::link_card::escape(window, cx);
            press(event, window, cx);
        }));
        self
    }
}

impl RenderOnce for Link {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let label = super::markdown::select::label(self.words.clone());
        let label = div().underline().child(label);
        let link = div()
            .id(self.press.id.clone())
            .flex()
            .items_center()
            .min_h(MIN_TARGET)
            .min_w(XL)
            .rounded(RADIUS_CONTROL)
            .ty(self.ty)
            .text_color(c.accent)
            .hover(|s| s.text_color(c.focus))
            .when_some(self.expanded, super::menu::trigger)
            .children(self.reveal);
        let link = match self.fit {
            Fit::Whole => link.flex_none().child(label.whitespace_nowrap()),
            Fit::Wrap => link.min_w_0().flex_shrink_1().child(label.min_w_0()),
            Fit::Cut => {
                let label = label.min_w_0().truncate();
                link.min_w_0().flex_shrink_1().child(label)
            }
        };
        #[cfg(test)]
        let link = super::shown_text(link, &self.words);
        let link = match self.opens {
            Some(to) => {
                let mut link = link;
                if let Some(press) = self.press.on_click.take_if(|_| !self.keeps_ctrl) {
                    link = ctrl_enter(link, to.clone());
                    let to = to.clone();
                    self.press.on_click = Some(std::rc::Rc::new(move |event, window, cx| {
                        if !beside(Some(&to), event.modifiers(), window, cx) {
                            press(event, window, cx);
                        }
                    }));
                }
                let (_, keyboard) = self.press.keyboard(window, cx);
                self.press.hint = None;
                let card = super::link_card::Subject::Link(to.clone());
                let link =
                    super::link_card::with_card(link, &self.press.id, card, keyboard, window, cx);
                middle_click(link, to)
            }
            None => link,
        };
        let link = if self.press.name == self.words {
            link
        } else {
            target_as(link, self.words, Some(gpui::Role::Link))
        };
        let link = match self.ring {
            Some(ring) => target(link, ring),
            None => link,
        };
        self.press.on(link, window, cx)
    }
}

/// The row captures Ctrl+click before a link can stop it. Give the link its own
/// hitbox for every mouse button, leaving the wheel to the list.
pub(crate) fn in_row<E: InteractiveElement>(link: E) -> E {
    link.block_mouse_except_scroll()
}

/// A key press with Ctrl is no click for GPUI.
fn ctrl_enter<E: InteractiveElement>(link: E, to: super::link_card::Destination) -> E {
    link.on_key_down(move |event, window, cx| {
        let key = &event.keystroke;
        let ctrl = key.modifiers.secondary(cx);
        if super::Chord::Ctrl("enter").is(&key.key, key.modifiers, ctrl)
            && beside(Some(&to), key.modifiers, window, cx)
        {
            cx.stop_propagation();
        }
    })
}

pub(super) fn middle_click<E: InteractiveElement>(link: E, to: super::link_card::Destination) -> E {
    link.on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
        open_beside(&to, window, cx);
        cx.stop_propagation();
    })
}

/// Lookup shows an object, the choices among several, or the link when the index is ready.
pub(super) fn has_place_beside(to: &super::link_card::Destination) -> bool {
    use super::link_card::Destination::{Object, Pending, Several};
    matches!(to, Object { .. } | Several { .. } | Pending(_))
}

/// Ctrl+click on a link to an object, or to one of several, opens it in Lookup and leaves the
/// page. `false`: the press has its usual effect.
pub(super) fn beside(
    to: Option<&super::link_card::Destination>,
    keys: gpui::Modifiers,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let to = to.filter(|to| keys.secondary(cx) && has_place_beside(to));
    if let Some(to) = to {
        open_beside(to, window, cx);
    }
    to.is_some()
}

pub(super) fn open_beside(to: &super::link_card::Destination, window: &mut Window, cx: &mut App) {
    super::link_card::escape(window, cx);
    if let Some(host) = cx.try_global::<super::markdown::Host>() {
        crate::markdown_view::send_destination(&host.0, to.clone());
    }
    window.refresh();
}
