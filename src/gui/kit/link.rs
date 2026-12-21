use super::{OnClick, button::element_name, target, tooltip::tip};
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

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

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

    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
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
        self.keyboard = Some((focus, reveal, ring));
        self
    }

    event_handler!(on_click(&gpui::ClickEvent));
}

impl RenderOnce for Link {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let name = self.name.clone().unwrap_or_else(|| self.words.clone());
        let mut link = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .min_h(MIN_TARGET)
            .min_w(XL)
            .rounded(RADIUS_CONTROL)
            .ty(self.ty)
            .text_color(c.accent)
            .cursor_pointer()
            .hover(|s| s.text_color(c.focus))
            .role(gpui::Role::Link)
            .when_some(self.expanded, super::menu::trigger)
            .aria_label(name.clone());
        let mut ring = None;
        let mut card = None;
        let beside = self.opens.clone();
        let subject = self.opens.take().map(super::link_card::Subject::Link);
        link = match self.keyboard {
            Some((focus, reveal, named)) => {
                ring = named;
                if let Some(subject) = subject {
                    let keyboard = super::link_card::keyboard_on(&focus, window);
                    let drawn = super::link_card::prepare(&self.id, &subject, keyboard, window, cx);
                    card = Some((subject, drawn));
                }
                super::focus::tab_stop(link, &focus, super::focus::Ring::Border, window, cx)
                    .children(reveal)
            }
            None => match subject {
                // A card needs to know when the link has the keyboard: the link keeps its handle.
                Some(subject) => {
                    let focus = window
                        .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                        .read(cx)
                        .clone();
                    let keyboard = super::link_card::keyboard_on(&focus, window);
                    let drawn = super::link_card::prepare(&self.id, &subject, keyboard, window, cx);
                    card = Some((subject, drawn));
                    let focus = focus.tab_stop(true);
                    super::focus::tab_stop(link, &focus, super::focus::Ring::Border, window, cx)
                }
                None => {
                    let focus = super::focus::own_handle(&self.id, window, cx).tab_stop(true);
                    super::focus::tab_stop(link, &focus, super::focus::Ring::Border, window, cx)
                }
            },
        };
        let label = div()
            .underline()
            .child(super::markdown::select::label(self.words.clone()));
        link = match self.fit {
            Fit::Wrap => link.min_w_0().flex_shrink_1().child(label.min_w_0()),
            Fit::Cut => link
                .min_w_0()
                .flex_shrink_1()
                .child(label.min_w_0().truncate()),
            Fit::Whole => link.flex_none().child(label.whitespace_nowrap()),
        };
        let mut link = {
            let shown = link;
            #[cfg(test)]
            let shown = super::shown_text(shown, &self.words);
            shown
        };
        match card {
            // The link is its own box: the card opens from it.
            Some((to, drawn)) => {
                link = super::link_card::hook(link, self.id.clone(), self.id.clone(), to, &drawn)
                    .children(super::link_card::layer(&drawn, None, false));
            }
            None => {
                if let Some(hint) = self.hint {
                    link = link.aria_description(hint.clone()).tooltip(tip(hint));
                }
            }
        }
        if let Some(to) = beside {
            link = link.on_mouse_up(gpui::MouseButton::Middle, move |_, window, cx| {
                open_beside(&to, window, cx);
                cx.stop_propagation();
            });
        }
        if let Some(on_click) = self.on_click {
            // A press by the keyboard follows the link too: its card goes.
            link = link.on_click(move |event, window, cx| {
                super::link_card::followed(window, cx);
                on_click(event, window, cx)
            });
        }
        let link = match self.name.filter(|name| *name != self.words) {
            Some(name) => super::target_as(link, name, Some(gpui::Role::Link)),
            None => link,
        };
        let link = super::target_as(link, self.words, Some(gpui::Role::Link));
        let link = match ring {
            Some(ring) => target(link, ring),
            None => link,
        };
        target(link, element_name(&self.id))
    }
}

pub(super) fn open_beside(to: &super::link_card::Destination, window: &mut Window, cx: &mut App) {
    super::link_card::followed(window, cx);
    if let Some(host) = cx.try_global::<super::markdown::Host>() {
        crate::markdown_view::send_destination(&host.0, to.clone());
    }
    window.refresh();
}
