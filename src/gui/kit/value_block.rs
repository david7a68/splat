use super::{Button, Message, Status, status};
use crate::gui::kit::{h_flex, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Density, FORM_WIDTH, L, S, Type, TypeExt, XS, colors};
use gpui::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div, prelude::*};

pub enum HeadingNote {
    Status(Status),
    Muted(SharedString),
    Busy(SharedString),
}

#[must_use = "give it to `ValueBlock::new`"]
pub struct HeadingRow {
    title: SharedString,
    note: Option<HeadingNote>,
    action: Option<Button>,
}

impl HeadingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            note: None,
            action: None,
        }
    }

    pub fn note(mut self, note: HeadingNote) -> Self {
        self.note = Some(note);
        self
    }

    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action.density(Density::Read));
        self
    }

    fn row(self) -> Div {
        let c = colors();
        let note: Option<AnyElement> = self.note.map(|note| match note {
            HeadingNote::Status(state) => status(&state).into_any_element(),
            HeadingNote::Muted(words) => div()
                .ty(Type::Body)
                .text_color(c.muted)
                .child(words)
                .into_any_element(),
            HeadingNote::Busy(words) => h_flex()
                .gap(XS)
                .child(gpui_component::spinner::Spinner::new().color(c.muted))
                .child(div().ty(Type::Body).text_color(c.muted).child(words))
                .into_any_element(),
        });
        h_flex()
            .gap(S)
            .h(Density::Read.control())
            .child(super::text::group_label(self.title, 0))
            .children(note)
            .child(div().flex_1())
            .children(self.action)
    }
}

pub struct ValueBlock(Div);

impl ValueBlock {
    pub fn new(row: HeadingRow, first: bool) -> Self {
        let inset = (Density::Read.control() - Type::Group.line_px()) / 2.0;
        let block = v_flex()
            .w_full()
            .max_w(FORM_WIDTH)
            .when(!first, |block| block.pt(L - inset))
            .child(row.row())
            .child(super::gap(XS));
        Self(block)
    }

    pub fn field(self, field: impl IntoElement) -> Self {
        Self(self.0.child(field))
    }

    pub fn save_row(self, row: impl IntoElement) -> Self {
        self.field(row)
    }

    pub fn messages(self, messages: Vec<Message>) -> Div {
        self.0.when(!messages.is_empty(), |block| {
            block.child(v_flex().pt(S).gap(S).children(messages))
        })
    }

    pub fn end(self) -> Div {
        self.0
    }
}
