use super::Pane;
use crate::gui::kit::{UndoScope, flex_row, v_flex};
use crate::gui::theme::{
    FORM_WIDTH, L, PANEL_MIN_WIDTH, READER_MEASURE, S, SCROLL_BAR_WIDTH, XL, XS, XXL,
};
use gpui::{AnyElement, Div, IntoElement, ParentElement, Pixels, ScrollHandle, Styled, div, px};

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

    pub fn with_instructions(self, fields: Div, instructions: impl IntoElement) -> Div {
        let fields = fields.w_full().max_w(FORM_WIDTH * 2.0 + XL);
        if self.room() >= FORM_WIDTH * 2.0 + XL * 2.0 + PANEL_MIN_WIDTH {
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

    pub fn settings(
        self,
        first: &'static str,
        second: &'static str,
        together: &'static str,
        scroll: &ScrollHandle,
    ) -> Settings {
        let split = self.width >= (READER_MEASURE + SCROLL_BAR_WIDTH) * 2.0 + XL;
        let scope = |own| UndoScope::new(if split { own } else { together });
        Settings {
            split,
            panes: [first, second].map(|own| (own, scope(own))),
            scroll: scroll.clone(),
        }
    }
}

pub struct Settings {
    split: bool,
    panes: [(&'static str, UndoScope); 2],
    scroll: ScrollHandle,
}

impl Settings {
    pub fn split(&self) -> bool {
        self.split
    }

    pub fn scopes(&self) -> (&UndoScope, &UndoScope) {
        (&self.panes[0].1, &self.panes[1].1)
    }

    pub fn draw(self, first: impl IntoElement, second: impl IntoElement) -> AnyElement {
        let [(left, left_scope), (right, right_scope)] = self.panes;
        let left = Pane::form(left, &left_scope).scroll(&self.scroll);
        if !self.split {
            let column = v_flex().w_full().max_w(FORM_WIDTH).pt(L);
            let column = column.child(first).child(second);
            return left.child(column).into_any_element();
        }
        let right = Pane::form(right, &right_scope).child(second);
        let half = || div().flex_1().min_w_0().h_full();
        let slot = half().max_w(FORM_WIDTH + SCROLL_BAR_WIDTH);
        flex_row()
            .size_full()
            .pt(L)
            .gap(XL)
            .child(slot.child(left.child(first)))
            .child(half().child(right))
            .into_any_element()
    }
}
