//! A caret section (`design::section`, `design::Section`; the quiet one is `QuietSection`): a `Strong` title after a caret that
//! points right while closed and down while open; the body shows under the title while open.
//! The caller keeps whether it is open when it gives `on_toggle` (its state, so a reopened page
//! keeps it); without `on_toggle` the section keeps it under its id, starting at `open`.
//!
//! ```ignore
//! kit::Section::new("cookie-help", "How to get your sign-in cookie", state.cookie_help)
//!     .on_toggle(cx.listener(|root, open: &bool, _, cx| { root.pages.settings.cookie_help = *open; cx.notify() }))
//!     .child(kit::body_text("1. Sign in…"))
//! ```
use crate::gui::icons;
use crate::gui::kit::v_flex;
use crate::gui::theme::{Density, ICON_SLOT, S, Type, TypeExt, XS, colors};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, prelude::*,
};
use std::rc::Rc;

type OnToggle = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Section {
    id: ElementId,
    title: SharedString,
    open: bool,
    blocked: Option<SharedString>,
    on_toggle: Option<OnToggle>,
    warning: bool,
    focus: bool,
    body: Vec<AnyElement>,
}

impl Section {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open,
            blocked: None,
            on_toggle: None,
            warning: false,
            focus: false,
            body: Vec::new(),
        }
    }

    properties! {
        /// The title cannot open or close now, with the reason on hover and keyboard focus.
        blocked(reason),
        /// A collapsing content issue count (`issue_count_title`): the warning icon and colour
        /// before the title, so the count reads as a status on every page.
        warning,
        /// Give the title the keyboard and reveal this section. Request for one frame only.
        focus(bool),
    }

    event_handler!(
        /// The DM opened (`true`) or closed it.
        on_toggle(&bool)
    );
}

impl ParentElement for Section {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Section {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors();
        let first = self.open;
        let kept = self.on_toggle.is_none().then(|| {
            window.use_keyed_state(
                ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "open".into()),
                cx,
                move |_, _| first,
            )
        });
        let open = kept.as_ref().map_or(self.open, |kept| *kept.read(cx));
        let (ty, color) = if self.warning {
            (Type::Strong, c.result.warning)
        } else {
            (Type::Strong, c.text)
        };
        let keyboard = super::focus::own_handle(&self.id, window, cx);
        if self.focus {
            window.focus(&keyboard, cx);
        }
        let header = super::fold::header(self.id, self.title.clone(), open, |header| {
            header
                .when(self.warning, |header| {
                    header.child(
                        div()
                            .icon_font(ty)
                            .pr(XS)
                            .flex_none()
                            .child(SharedString::new_static(icons::WARN)),
                    )
                })
                .child(div().ty(ty).child(self.title))
        })
        .h(Density::Read.control())
        .pr(S)
        .text_color(color);
        let header = super::button::action(
            header,
            keyboard,
            super::focus::Ring::Border,
            self.blocked,
            window,
            cx,
            |header| {
                let on_toggle = self.on_toggle;
                header
                    .cursor_pointer()
                    .hover(|s| s.text_color(c.text))
                    .on_click(move |_, window, cx| match (&kept, &on_toggle) {
                        (Some(kept), _) => {
                            kept.update(cx, |open, _| *open = !*open);
                            window.refresh();
                        }
                        (None, Some(on_toggle)) => on_toggle(&!open, window, cx),
                        (None, None) => {}
                    })
            },
        );
        v_flex()
            .child(header)
            .when(open, |section| {
                section.child(v_flex().gap(XS).pl(ICON_SLOT).children(self.body))
            })
            .when(self.focus, |section| {
                section
                    .relative()
                    .child(super::reveal::reveal(super::reveal::Align::Top))
            })
    }
}
