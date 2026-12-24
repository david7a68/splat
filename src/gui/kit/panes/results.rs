use crate::gui::kit;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, S, Type, TypeFace as _, colors};
use gpui::{AnyElement, Div, ElementId, Window, div, prelude::*, relative};

/// The lines under a pane's body, in at most half of the pane.
pub fn message_footer(id: impl Into<ElementId>, lines: Vec<AnyElement>) -> Option<Div> {
    footer(id.into(), lines, None)
}

/// `texts` has the room that the lines leave. When that is less than its head and one line, both
/// scroll together.
pub(super) fn footer(id: ElementId, lines: Vec<AnyElement>, texts: Option<Div>) -> Option<Div> {
    (!lines.is_empty()).then(|| {
        let lines = kit::v_flex()
            .gap(S)
            .py(S)
            .px(FOCUS_WIDTH + HAIRLINE_WIDTH)
            .children(lines);
        let lines = kit::scroll_column((id, "results"), lines).fit().results();
        kit::v_flex()
            .flex_none()
            .min_h_0()
            .max_h(relative(0.5))
            .border_t(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .relative()
            .child(kit::results::keep_messages_clear())
            .child(lines.when_some(texts, kit::scroll::ScrollColumn::tail))
    })
}

pub(super) fn compared(texts: kit::DraftComparison, window: &Window) -> Div {
    div()
        .h(window.viewport_size().height * 0.3)
        .min_h(Type::Prose.line_px() * 4.)
        .flex_shrink(1000.)
        .pb(S)
        .px(FOCUS_WIDTH + HAIRLINE_WIDTH)
        .child(texts)
}
