//! A text link (`design::link`, `small_link`, `wrapped_link`): accent words with an underline that
//! turn to the focus colour on hover, for a move to another place (`Open this session`, `Show all
//! events`, a note's name, a file). A link never changes data; an act that does is a quiet
//! `Button`. Its target is at least `XL` wide and `MIN_TARGET` high, so two short links side by
//! side never share a press area.
//!
//! A middle click on a link to an object (`Link::object`) opens the object beside, in Lookup, as
//! a page's "open beside" does, from this one place (`open_beside`). A link to an act or a web
//! address has no second place to open in: a middle click on it does nothing.
use super::{OnClick, button::element_name, target, tooltip::tip};
use crate::gui::theme::{MIN_TARGET, RADIUS_CONTROL, Type, TypeExt, XL, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::*,
};

/// A link of `Body` words on one line (`.small()` for `Small`, `.wrap()` or `.cut()` for words
/// of unknown length).
///
/// ```ignore
/// kit::Link::new("open-session", "Open this session")
///     .on_click(cx.listener(|root, _, _, cx| { …; cx.notify() }))
/// ```
#[derive(IntoElement)]
pub struct Link {
    id: ElementId,
    words: SharedString,
    ty: Type,
    fit: Fit,
    hint: Option<SharedString>,
    name: Option<SharedString>,
    expanded: Option<bool>,
    /// Where an object link goes (`Link::object`): its card (`kit::link_card`).
    opens: Option<super::link_card::Destination>,
    on_click: Option<OnClick>,
    /// The caller's focus handle, the reveal it carries while it takes the keyboard, and its
    /// harness name while it shows the ring (`keyboard`).
    keyboard: Option<(
        gpui::FocusHandle,
        Option<gpui::AnyElement>,
        Option<SharedString>,
    )>,
}

/// How a link's words meet a row narrower than they are.
#[derive(Clone, Copy)]
enum Fit {
    /// One line, whole: the row gives way.
    Whole,
    /// They wrap at the column's edge.
    Wrap,
    /// One line, cut with `…`.
    Cut,
}

/// `link(id, "Open this session").on_click(…)`: the same as `Link::new`.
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

    /// `Small` words (a link in a row's detail or a message's file line).
    pub fn small(mut self) -> Self {
        self.ty = Type::Small;
        self
    }

    /// The unwrapped target, including the minimum for short names.
    pub fn width(&self, window: &Window) -> gpui::Pixels {
        super::measure::width(window, self.ty, &self.words).max(XL)
    }

    /// The words wrap at the column's edge (`design::wrapped_link`): a note's name, a path, a
    /// check's line, whose length the app does not choose.
    pub fn wrap(mut self) -> Self {
        self.fit = Fit::Wrap;
        self
    }

    /// The words stay on one line and are cut with `…` at the room left beside the row's other
    /// parts (a name in a tile's row, whose other lines say the rest).
    pub fn cut(mut self) -> Self {
        self.fit = Fit::Cut;
        self
    }

    /// Words on hover (a path).
    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// A link to a campaign or Library object: `to` is where its press goes, found once by its
    /// host (`lookup::card`), or `None` when its host has no link index (no campaign is open).
    /// Resting the pointer on it, or the keyboard, shows the card of `to` (`kit::link_card`); it
    /// has no `hint`. A link to an act or a web address is a `Link::new`, and has no card.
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

    /// The accessible name, when it says more than the words. The harness finds the link by it
    /// too.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// A link that opens a choice of next steps (`MenuButton::link`).
    pub(super) fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    /// A link whose keyboard its reader keeps: `focus` is its tab stop (in place of the
    /// link's own), `reveal` brings it into the reader's view in the frame it takes the keyboard,
    /// and `ring` names it for the harness while it shows the ring.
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
            .underline()
            .cursor_pointer()
            .hover(|s| s.text_color(c.focus))
            .role(gpui::Role::Link)
            .when_some(self.expanded, super::menu::trigger)
            .aria_label(name.clone());
        let mut ring = None;
        let mut card = None;
        let beside = self.opens.clone();
        link = match self.keyboard {
            Some((focus, reveal, named)) => {
                ring = named;
                if let Some(subject) = self.opens.take() {
                    let keyboard = super::link_card::keyboard_on(&focus, window);
                    let drawn = super::link_card::prepare(&self.id, &subject, keyboard, window, cx);
                    card = Some((subject, drawn));
                }
                super::focus::tab_stop(link, &focus, super::focus::Ring::Border, window, cx)
                    .children(reveal)
            }
            None => match self.opens.take() {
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
        link = match self.fit {
            // GPUI measures a text's smallest width as its whole line, so in a row a wrapped
            // link's words would never give way: the link and its words may shrink to the room
            // left beside the row's other parts, and the words wrap there.
            Fit::Wrap => link.min_w_0().flex_shrink_1().child(
                div()
                    .min_w_0()
                    .child(super::markdown::select::label(self.words.clone())),
            ),
            Fit::Cut => link.min_w_0().flex_shrink_1().child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(super::markdown::select::label(self.words.clone())),
            ),
            Fit::Whole => link
                .flex_none()
                .whitespace_nowrap()
                .child(super::markdown::select::label(self.words.clone())),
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

/// A link's object opened beside, in Lookup (a middle click): the app takes it from its context
/// in the next frame (`markdown_view::take_destination`, `Splat::route`), as it takes a Reader
/// link's press. The link's card goes, as for a followed link.
pub(super) fn open_beside(to: &super::link_card::Destination, window: &mut Window, cx: &mut App) {
    super::link_card::followed(window, cx);
    if let Some(host) = cx.try_global::<super::markdown::Host>() {
        crate::markdown_view::send_destination(&host.0, to.clone());
    }
    window.refresh();
}
