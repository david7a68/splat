use crate::gui::theme::{Type, TypeExt, colors};
use gpui::{Div, IntoElement, ObjectFit, ParentElement, Pixels, Styled, StyledImage, div, img};
use std::path::Path;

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
    match path {
        Some(path) => {
            let centred = move |initial: &dyn Fn() -> gpui::Div| {
                div()
                    .size(size)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(initial())
                    .into_any_element()
            };
            let (failed, loading) = (initial.clone(), initial.clone());
            disc.child(
                img(path.to_path_buf())
                    .size(size)
                    .rounded_full()
                    .object_fit(ObjectFit::Cover)
                    .with_fallback(move || centred(&failed))
                    .with_loading(move || centred(&loading)),
            )
        }
        None => disc.child(initial()),
    }
}
