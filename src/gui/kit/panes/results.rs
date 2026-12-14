//! Results leave at least two thirds of a long body, a repair section half. A short form
//! lets its results use all the space below it, without moving the body.
use crate::gui::kit;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, S, SCROLL_BAR_WIDTH, colors};
use gpui::{
    AnyElement, App, Div, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, ScrollHandle,
    Styled, Window, prelude::FluentBuilder, px, relative,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

const SHARE: f32 = 1. / 3.;

/// Room for the actual message, clear of the keyboard outline and the bar.
pub fn footer_width(width: Pixels) -> Pixels {
    (width - SCROLL_BAR_WIDTH - (FOCUS_WIDTH + HAIRLINE_WIDTH) * 2.).max(px(0.))
}

/// A form scroll exposes its content's natural height. That stays the same
/// while we give the room under it to the footer, so the layout settles once.
pub(super) struct Room {
    body: ScrollHandle,
    extra: Rc<Cell<Option<Pixels>>>,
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
            extra: window
                .use_keyed_state(key, cx, |_, _| Rc::new(Cell::new(None)))
                .read(cx)
                .clone(),
        }
    }

    pub(super) fn watch(self) -> impl IntoElement {
        kit::on_paint(move |pane, window, _| {
            let room = self
                .body
                .bounds_for_item(0)
                .map(|item| pane.bottom() - self.body.bounds().top() - item.size.height)
                .filter(|height| *height > pane.size.height * SHARE);
            if self.extra.replace(room) != room {
                kit::refresh_next_frame(window);
            }
        })
    }
}

/// An editor, a virtual list or another fixed body keeps the results at its foot.
pub fn message_footer(id: impl Into<ElementId>, lines: Vec<AnyElement>) -> Option<Div> {
    footer(id.into(), None, lines, None)
}

pub(super) fn footer(
    id: ElementId,
    review: Option<kit::QuietSection>,
    mut lines: Vec<AnyElement>,
    room: Option<&Room>,
) -> Option<Div> {
    let share = if let Some(section) = review {
        lines.insert(0, section.into_any_element());
        0.5
    } else {
        SHARE
    };
    (!lines.is_empty()).then(|| {
        // A form draws its own rule only while its body has more below.
        kit::v_flex()
            .flex_none()
            .min_h_0()
            .max_h(relative(share))
            .when_some(room.and_then(|room| room.extra.get()), |footer, height| {
                footer.max_h(height)
            })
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
