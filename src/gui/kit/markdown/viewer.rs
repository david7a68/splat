//! A figure full size (egui's `art::show_viewer`, `design::popups::image_viewer`): the image over
//! a rail-coloured backdrop that covers the window, at its own size or shrunk to fit, with
//! `Close` (`Esc`) above it at the right and its name under it. A press on the image, `Close` or
//! Escape closes it. Its size comes from the file's header, so the layer does not grow when the
//! picture arrives. The document that drew the figure owns it (`Prepared::viewing`): the viewer
//! goes when its reader goes.
use crate::gui::icons;
use crate::gui::theme::{Density, S, Type, XXL, colors};
use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement, Pixels, Size,
    StatefulInteractiveElement, Styled, StyledImage, Window, anchored, deferred, div, img, point,
    prelude::*, px, size,
};
use std::path::PathBuf;

/// The figure the DM opened, its name, and its size from the file's header.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Viewing {
    pub path: PathBuf,
    pub name: String,
    pub size: Option<Size<Pixels>>,
}

impl Viewing {
    pub fn new(path: PathBuf, name: String) -> Self {
        let size = image::image_dimensions(&path)
            .ok()
            .map(|(width, height)| size(px(width as f32), px(height as f32)));
        Self { path, name, size }
    }
}

/// The room the image may take: the window less `XXL` on each side, and less the Close line and
/// the name under the image.
fn room(viewport: Size<Pixels>) -> Size<Pixels> {
    size(
        (viewport.width - XXL * 2.0).max(px(1.0)),
        (viewport.height - XXL * 2.0 - Density::Scan.control() - Type::Small.line() - S)
            .max(px(1.0)),
    )
}

/// `image` shrunk to fit `room`, never grown.
pub(super) fn fitted(image: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    let scale = (room.width / image.width)
        .min(room.height / image.height)
        .min(1.0);
    size(image.width * scale, image.height * scale)
}

/// The harness's name for the open viewer's image.
pub(crate) const FULL_SIZE: &str = "Full-size image";

/// The viewer of `viewing`, drawn over the whole window; `close` closes it.
pub(super) fn viewer(
    id: ElementId,
    viewing: &Viewing,
    close: super::super::OnAct,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let c = colors();
    let viewport = window.viewport_size();
    // A layer above the page: the root's Escape and Ctrl+S see it as they see a dialog.
    super::super::dialog::open_layer(cx, close.clone());
    let shown = viewing
        .size
        .filter(|size| size.width > px(0.0) && size.height > px(0.0))
        .map(|size| fitted(size, room(viewport)));
    let child =
        |name: &'static str| ElementId::NamedChild(std::sync::Arc::new(id.clone()), name.into());
    let on_close = close.clone();
    let picture = img(viewing.path.clone()).object_fit(ObjectFit::Contain);
    let picture = match shown {
        Some(shown) => picture.w(shown.width).h(shown.height),
        None => {
            let room = room(viewport);
            picture.max_w(room.width).max_h(room.height)
        }
    };
    let image = super::super::target(
        div()
            .id(child("image"))
            .self_center()
            .cursor_pointer()
            .on_click(move |_, window, cx| on_close(window, cx))
            .child(picture),
        FULL_SIZE,
    );
    let frame = div()
        .flex()
        .flex_col()
        .gap(S)
        // As wide as the image, the Close line or the name, whichever is widest, and never wider
        // than the room; the name wraps there.
        .max_w(room(viewport).width)
        .child(
            div().flex().flex_row().justify_end().child(
                super::super::Button::quiet(child("close"), "Close")
                    .icon(icons::CLOSE)
                    .key("Esc")
                    .on_click(move |_, window, cx| close(window, cx)),
            ),
        )
        .child(image)
        .child(super::super::text(
            Type::Small,
            c.text,
            viewing.name.clone(),
        ));
    deferred(
        anchored().position(point(px(0.0), px(0.0))).child(
            div()
                .id(child("backdrop"))
                .w(viewport.width)
                .h(viewport.height)
                .bg(c.rail)
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(frame),
        ),
    )
    .with_priority(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shrinks_to_fit_and_never_grows() {
        let room = size(px(800.0), px(600.0));
        assert_eq!(
            fitted(size(px(1600.0), px(600.0)), room),
            size(px(800.0), px(300.0))
        );
        assert_eq!(
            fitted(size(px(400.0), px(300.0)), room),
            size(px(400.0), px(300.0))
        );
    }
}
