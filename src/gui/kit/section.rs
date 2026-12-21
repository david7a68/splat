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
        blocked(reason),
        warning,
        focus(bool),
    }

    event_handler!(on_toggle(&bool));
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
