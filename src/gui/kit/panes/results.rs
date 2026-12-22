use crate::gui::kit;
use crate::gui::theme::{FOCUS_WIDTH, HAIRLINE_WIDTH, S, colors};
use gpui::{AnyElement, Div, ElementId, ParentElement, Styled, relative};

/// The lines under a pane's body, in at most half of the pane.
pub fn message_footer(id: impl Into<ElementId>, lines: Vec<AnyElement>) -> Option<Div> {
    (!lines.is_empty()).then(|| {
        let lines = kit::v_flex()
            .gap(S)
            .py(S)
            .px(FOCUS_WIDTH + HAIRLINE_WIDTH)
            .children(lines);
        kit::v_flex()
            .flex_none()
            .min_h_0()
            .max_h(relative(0.5))
            .border_t(HAIRLINE_WIDTH)
            .border_color(colors().hairline)
            .child(
                kit::scroll_column((id.into(), "results"), lines)
                    .fit()
                    .results(),
            )
    })
}
