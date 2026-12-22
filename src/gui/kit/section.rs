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
pub struct Collapsible<const QUIET: bool> {
    id: ElementId,
    title: SharedString,
    open: bool,
    blocked: Option<SharedString>,
    on_toggle: Option<OnToggle>,
    warning: bool,
    focus: bool,
    body: Vec<AnyElement>,
    later: Option<Later>,
}

type Later = Box<dyn FnOnce(&mut Window, &mut App) -> Vec<AnyElement>>;
pub type Section = Collapsible<false>;

impl Section {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self::make(id, title, open)
    }

    properties! { blocked(reason), warning, focus(bool), }
}

impl Collapsible<true> {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self::make(id, title, false)
    }

    pub fn default_open(self, open: bool) -> Self {
        self.open(open)
    }

    properties! { open(bool), }

    pub fn children_when_open(
        mut self,
        make: impl FnOnce(&mut Window, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.later = Some(Box::new(make));
        self
    }
}

impl<const QUIET: bool> Collapsible<QUIET> {
    fn make(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            open,
            blocked: None,
            on_toggle: None,
            warning: false,
            focus: false,
            body: Vec::new(),
            later: None,
        }
    }

    event_handler!(on_toggle(&bool));
}

impl<const QUIET: bool> ParentElement for Collapsible<QUIET> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl<const QUIET: bool> RenderOnce for Collapsible<QUIET> {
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
        let keyboard = super::focus::own_handle(&self.id, window, cx);
        if self.focus {
            window.focus(&keyboard, cx);
        }
        let header = if QUIET {
            super::fold::compact_header(
                self.id,
                self.title.clone(),
                open,
                super::secondary_text(self.title),
            )
            .pr(XS)
        } else {
            let color = if self.warning {
                c.result.warning
            } else {
                c.text
            };
            super::fold::header(self.id, self.title.clone(), open, |header| {
                header
                    .when(self.warning, |h| {
                        h.child(
                            super::icon(icons::WARN, Type::Strong, color)
                                .pr(XS)
                                .flex_none(),
                        )
                    })
                    .child(div().ty(Type::Strong).child(self.title))
            })
            .h(Density::Read.control())
            .pr(S)
            .text_color(color)
        };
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
                    .hover(|s| {
                        if QUIET {
                            s.bg(c.hover)
                        } else {
                            s.text_color(c.text)
                        }
                    })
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
                let body = if QUIET {
                    v_flex().gap(S).pl(S)
                } else {
                    v_flex().gap(XS).pl(ICON_SLOT)
                };
                let later = self.later.map(|make| make(window, cx)).unwrap_or_default();
                section.child(body.children(self.body).children(later))
            })
            .when(self.focus, |section| {
                section
                    .relative()
                    .child(super::reveal::reveal(super::reveal::Align::Top))
            })
    }
}
