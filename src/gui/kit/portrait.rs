//! A round portrait (`art::portrait`): the picture, cropped to a circle, or the name's initial
//! on a quiet disc when there is none, or when its file cannot be read as an image.
use crate::gui::theme::{Type, TypeExt, colors};
use gpui::{Div, IntoElement, ObjectFit, ParentElement, Pixels, Styled, StyledImage, div, img};
use std::path::Path;

/// A portrait `size` across, of `name`.
pub fn portrait(path: Option<&Path>, name: &str, size: Pixels) -> Div {
    let c = colors();
    let disc = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size)
        .rounded_full()
        .overflow_hidden()
        .bg(c.hover);
    let letter = name
        .chars()
        .next()
        .map(|letter| letter.to_uppercase().collect::<String>())
        .unwrap_or_default();
    let initial = move || {
        div()
            .ty(Type::Name)
            .text_color(colors().muted)
            .child(letter.clone())
    };
    match path.filter(|path| path.is_file()) {
        // A file that is not an image Splat can draw shows the initial, as no file does.
        Some(path) => disc.child({
            let initial = initial.clone();
            img(path.to_path_buf())
                .size(size)
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || {
                    div()
                        .size(size)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(initial())
                        .into_any_element()
                })
        }),
        None => disc.child(initial()),
    }
}
