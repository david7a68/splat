//! Results leave at least two thirds of a long body, a repair section half. A short form
//! lets its results use all the space below it, without moving the body.
use crate::gui::kit;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, S, SCROLL_BAR_WIDTH, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle,
    Styled, Window, prelude::FluentBuilder, px, relative,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

pub(super) const SHARE: f32 = 1. / 3.;

/// Room for the actual message, clear of the keyboard outline and the bar.
pub fn footer_width(width: Pixels) -> Pixels {
    (width - SCROLL_BAR_WIDTH - (FOCUS_WIDTH + HAIRLINE_WIDTH) * 2.).max(px(0.))
}

/// A form scroll exposes its content's natural height. That stays the same
/// while we give the room under it to the footer, so the layout settles once.
pub(super) struct Room {
    body: ScrollHandle,
    space: Rc<Cell<Space>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Space {
    menu: Pixels,
    footer: Option<Pixels>,
}

impl Room {
    pub(super) fn new(
        id: &ElementId,
        body: &ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let key = ElementId::NamedChild(Arc::new(id.clone()), "footer-room".into());
        Self {
            body: body.clone(),
            space: window
                .use_keyed_state(key, cx, |_, _| Rc::new(Cell::new(Space::default())))
                .read(cx)
                .clone(),
        }
    }

    pub(super) fn below_form(&self) -> Pixels {
        self.space.get().menu
    }

    pub(super) fn watch(self, share: f32) -> impl IntoElement {
        kit::on_paint(move |pane, window, _| {
            let body = self.body.bounds();
            // A menu can cover results whenever the whole form fits. Only
            // the footer's height depends on its share of the pane.
            let space = Space {
                menu: if self.body.max_offset().y > px(0.) {
                    px(0.)
                } else {
                    pane.bottom() - body.bottom()
                },
                footer: self
                    .body
                    .bounds_for_item(0)
                    .map(|item| pane.bottom() - body.top() - item.size.height)
                    .filter(|height| *height > pane.size.height * share),
            };
            if self.space.replace(space) != space {
                kit::refresh_next_frame(window);
            }
        })
    }
}

/// An editor, a virtual list or another fixed body keeps the results at its foot.
pub fn message_footer(id: impl Into<ElementId>, lines: Vec<AnyElement>) -> Option<Div> {
    footer(id.into(), lines, SHARE, None)
}

pub(super) fn footer(
    id: ElementId,
    lines: Vec<AnyElement>,
    share: f32,
    room: Option<&Room>,
) -> Option<Div> {
    (!lines.is_empty()).then(|| {
        // A form draws its own rule only while its body has more below.
        kit::v_flex()
            .flex_none()
            .min_h_0()
            .max_h(relative(share))
            .when_some(
                room.and_then(|room| room.space.get().footer),
                |footer, height| footer.max_h(height),
            )
            .when(room.is_none(), |footer| {
                footer
                    .border_t(HAIRLINE_WIDTH)
                    .border_color(colors().hairline)
            })
            .child(Results {
                id: ElementId::NamedChild(Arc::new(id), "results".into()),
                lines,
            })
    })
}

#[derive(IntoElement)]
struct Results {
    id: ElementId,
    lines: Vec<AnyElement>,
}

impl RenderOnce for Results {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let lines = kit::v_flex()
            .gap(S)
            .py(S)
            .px(FOCUS_WIDTH + HAIRLINE_WIDTH)
            .children(self.lines);
        kit::scroll::results(self.id, lines, window, cx)
    }
}
