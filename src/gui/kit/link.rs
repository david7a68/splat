use super::{OnClick, button::Press, target, target_as};
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XL, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    words: SharedString,
    ty: Type,
    fit: Fit,
    hint: Option<SharedString>,
    name: Option<SharedString>,
    expanded: Option<bool>,
    opens: Option<super::link_card::Destination>,
    on_click: Option<OnClick>,
    keyboard: Option<(
        gpui::FocusHandle,
        Option<gpui::AnyElement>,
        Option<SharedString>,
    )>,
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
        Self {
            id: id.into(),
            words: words.into(),
            ty: Type::Body,
            fit: Fit::Whole,
            hint: None,
            name: None,
            expanded: None,
            opens: None,
            on_click: None,
            keyboard: None,
        }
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

    properties! { hint(text), }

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

    properties! { name(text), }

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
        self.keyboard = Some((focus, reveal, ring));
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for Link {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let (focus, reveal, ring) = match self.keyboard {
            Some((focus, reveal, ring)) => (focus, reveal, ring),
            None => (super::focus::own_handle(&self.id, window, cx), None, None),
        };
        let label = super::markdown::select::label(self.words.clone());
        let label = div().underline().child(label);
        let link = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .min_h(MIN_TARGET)
            .min_w(XL)
            .rounded(RADIUS_CONTROL)
            .ty(self.ty)
            .text_color(c.accent)
            .hover(|s| s.text_color(c.focus))
            .when_some(self.expanded, super::menu::trigger)
            .children(reveal);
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
        let hint = self.hint.filter(|_| self.opens.is_none());
        let link =
            match self.opens {
                Some(to) => {
                    let keyboard = super::link_card::keyboard_on(&focus, window);
                    let card = super::link_card::Subject::Link(to.clone());
                    super::link_card::with_card(link, &self.id, card, keyboard, window, cx)
                        .on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
                            open_beside(&to, window, cx);
                            cx.stop_propagation();
                        })
                }
                None => link,
            };
        let role = gpui::Role::Link;
        let name = self.name.unwrap_or_else(|| self.words.clone());
        let link = if name == self.words {
            link
        } else {
            target_as(link, self.words, Some(role))
        };
        let link = match ring {
            Some(ring) => target(link, ring),
            None => link,
        };
        let press = self.on_click.map(|press| -> OnClick {
            std::rc::Rc::new(move |event, window, cx| {
                super::link_card::escape(window, cx);
                press(event, window, cx);
            })
        });
        let press = Press {
            keyboard: Some(focus),
            hint,
            on_click: press,
            ..Press::new(self.id, name, role)
        };
        press.on(link, window, cx)
    }
}

pub(super) fn open_beside(to: &super::link_card::Destination, window: &mut Window, cx: &mut App) {
    super::link_card::escape(window, cx);
    if let Some(host) = cx.try_global::<super::markdown::Host>() {
        crate::markdown_view::send_destination(&host.0, to.clone());
    }
    window.refresh();
}
