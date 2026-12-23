use crate::gui::theme::{Type, TypeExt, colors};
use gpui::{
    App, Div, ImageCacheError, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage, Styled,
    StyledImage, Window, div, img,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A picture cut to a square of so many pixels. A list shows many portraits, and the whole pictures
/// would fill the memory.
enum Face {}

impl gpui::Asset for Face {
    type Source = (PathBuf, u32);
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(
        (path, side): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            use image::ImageDecoder as _;
            let fault = |error: image::ImageError| ImageCacheError::Other(Arc::new(error.into()));
            let reader = image::ImageReader::open(&path)?.with_guessed_format()?;
            let mut decoder = reader.into_decoder().map_err(fault)?;
            let turned = decoder.orientation().map_err(fault)?;
            let mut picture = image::DynamicImage::from_decoder(decoder).map_err(fault)?;
            picture.apply_orientation(turned);
            let filter = image::imageops::FilterType::Triangle;
            let mut face = picture.resize_to_fill(side, side, filter).into_rgba8();
            // The renderer reads blue first.
            for pixel in face.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            Ok(Arc::new(RenderImage::new(vec![image::Frame::new(face)])))
        }
    }
}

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
            let path = path.to_path_buf();
            let (failed, loading) = (initial.clone(), initial.clone());
            disc.child(
                img(move |window: &mut Window, cx: &mut App| {
                    let side = f32::from(size) * window.scale_factor();
                    window.use_asset::<Face>(&(path.clone(), side.ceil() as u32), cx)
                })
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
