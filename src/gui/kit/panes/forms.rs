use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::{
    FORM_WIDTH, L, PANEL_MIN_WIDTH, READER_MEASURE, S, SCROLL_BAR_WIDTH, XL, XS, XXL,
};
use gpui::{Div, IntoElement, ParentElement, Pixels, Styled, div, px};

#[derive(Clone, Copy)]
pub struct FormLayout {
    width: Pixels,
}

impl FormLayout {
    pub fn new(width: Pixels) -> Self {
        Self { width }
    }

    pub fn room(self) -> Pixels {
        (self.width - SCROLL_BAR_WIDTH - S).max(px(0.))
    }

    pub fn groups_width(self) -> Pixels {
        let room = self.room();
        self.width.min(if room >= READER_MEASURE * 2.0 + XXL {
            FORM_WIDTH * 2.0 + XXL
        } else {
            FORM_WIDTH
        })
    }

    pub fn groups(self, first: Div, second: Div) -> Div {
        let width = self.room().min(self.groups_width());
        if width > FORM_WIDTH {
            flex_row()
                .w(width)
                .items_start()
                .gap(XXL)
                .children([first, second].map(|group| group.flex_1().min_w_0()))
        } else {
            v_flex().w(width).gap(L).child(first).child(second)
        }
    }

    pub fn pair(first: impl IntoElement, second: impl IntoElement) -> Div {
        let column = || div().flex_1().min_w(PANEL_MIN_WIDTH).max_w(FORM_WIDTH);
        flex_row()
            .w_full()
            .flex_wrap()
            .gap_x(XL)
            .gap_y(XS)
            .child(column().child(first))
            .child(column().child(second))
    }

    /// The instructions have a column of their own beside the fields.
    pub fn beside_pairs(self) -> bool {
        self.room() >= FORM_WIDTH * 2.0 + XL * 2.0 + PANEL_MIN_WIDTH
    }

    pub fn with_instructions(self, fields: Div, instructions: impl IntoElement) -> Div {
        let fields = fields.w_full().max_w(FORM_WIDTH * 2.0 + XL);
        if self.beside_pairs() {
            flex_row().gap(XL).child(fields.flex_none()).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(READER_MEASURE)
                    .child(instructions),
            )
        } else {
            fields.child(instructions)
        }
    }

    pub fn header_width() -> Pixels {
        FORM_WIDTH * 2.0 + XL * 2.0 + READER_MEASURE
    }
}
