//! The die that says that a roll is a natural 20 or a natural 1. It is a line icon with a number.
use super::motion::{self, Length};
use super::target;
use crate::gui::theme::{DIE, Type, TypeExt as _, TypeFace as _, colors};
use crate::rolls::Natural;
use gpui::{
    App, Div, ElementId, Hsla, ParentElement, Pixels, Styled, Transformation, Window, div, px,
    radians, svg,
};

/// Its line is as thick as the line of an icon beside `Body`.
const OUTLINE: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path "#,
    r#"d="M16 2.6 L27.6 9.3 V22.7 L16 29.4 L4.4 22.7 V9.3 Z" "#,
    r#"fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"/></svg>"#
);
/// The empty part of the drawing at each side, in whole pixels, so that the line stays sharp.
const INSET: Pixels = px(2.0);

/// How far a die still has to turn, from 1 to 0. It turns when `natural` is a new roll. Ask in each
/// frame, also before there is a roll: the first frame is at rest.
pub fn turn(
    id: impl Into<ElementId>,
    natural: Option<Natural>,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    let begin = |_: &_, _| f32::from(u8::from(natural.is_some()));
    motion::follow(id, &natural, 0.0, Length::Loss, begin, window, cx)
}

/// The colour of a natural 20 or a natural 1.
pub fn color(face: i64) -> Hsla {
    let c = colors();
    if face == 20 { c.roll.best } else { c.muted }
}

/// The die with its number. Only the outline turns, so the number can be read at once. The outline
/// starts at the left edge that the words above and under it have.
pub fn die(face: i64, turn: f32) -> Div {
    let turned = Transformation::rotate(radians((-60.0 * turn).to_radians()));
    let outline = svg()
        .absolute()
        .inset_0()
        .size_full()
        .text_color(color(face))
        .data(OUTLINE.as_bytes())
        .with_transformation(turned);
    let number = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .ty(Type::NumeralLarge)
        .text_size(Type::Label.size_px())
        .line_height(DIE)
        .text_color(color(face))
        .child(face.to_string());
    let die = div().relative().flex_none().size(DIE).ml(-INSET);
    target(
        die.child(outline).child(number),
        format!("Natural {face} die"),
    )
}
