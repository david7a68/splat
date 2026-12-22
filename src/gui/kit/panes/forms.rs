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
        let scopes = if self.width >= (READER_MEASURE + SCROLL_BAR_WIDTH) * 2.0 + XL {
            Scopes::Separate(UndoScope::new(first), UndoScope::new(second))
        } else {
            Scopes::Together(UndoScope::new(together))
        };
        Settings {
            first,
            second,
            scopes,
            scroll: scroll.clone(),
        }
    }
}

enum Scopes {
    Together(UndoScope),
    Separate(UndoScope, UndoScope),
}

pub struct Settings {
    first: &'static str,
    second: &'static str,
    scopes: Scopes,
    scroll: ScrollHandle,
}

impl Settings {
    pub fn split(&self) -> bool {
        matches!(self.scopes, Scopes::Separate(..))
    }

    pub fn scopes(&self) -> (&UndoScope, &UndoScope) {
        match &self.scopes {
            Scopes::Together(scope) => (scope, scope),
            Scopes::Separate(first, second) => (first, second),
        }
    }

    pub fn draw(self, first: impl IntoElement, second: impl IntoElement) -> AnyElement {
        let (left, right) = self.scopes();
        let first_pane = Pane::form(self.first, left).scroll(&self.scroll);
        if self.split() {
            flex_row()
                .size_full()
                .pt(L)
                .gap(XL)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(FORM_WIDTH + SCROLL_BAR_WIDTH)
                        .h_full()
                        .child(first_pane.child(first)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(Pane::form(self.second, right).child(second)),
                )
                .into_any_element()
        } else {
            first_pane
                .child(
                    v_flex()
                        .w_full()
                        .max_w(FORM_WIDTH)
                        .pt(L)
                        .child(first)
                        .child(second),
                )
                .into_any_element()
        }
    }
}
