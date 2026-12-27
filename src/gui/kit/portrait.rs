use crate::gui::theme::{Type, TypeExt, colors};
use crate::world::Stamp;
use gpui::{
    App, Div, ImageCacheError, Img, ImgResourceLoader, IntoElement, ObjectFit, ParentElement,
    Pixels, RenderImage, Size, Styled, StyledImage, Window, div, img, px,
};
use image::ImageDecoder;
use image::metadata::Orientation;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Loaded = Result<Arc<RenderImage>, ImageCacheError>;

/// A whole picture, or one cut to a square of so many pixels. A list shows many portraits, and the
/// whole pictures would fill the memory.
enum Picture {}

impl gpui::Asset for Picture {
    type Source = (PathBuf, Option<u32>);
    type Output = Loaded;

    fn load(
        (path, side): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let whole = ImgResourceLoader::load(path.as_path().to_owned().into(), cx);
        async move {
            match side {
                Some(side) => cut(&path, side),
                None => whole.await,
            }
        }
    }
}

/// The stamp that the content index had of each loaded picture.
#[derive(Default)]
struct Stamps(HashMap<(PathBuf, Option<u32>), Stamp>);

impl gpui::Global for Stamps {}

/// The one way to load a picture file, whole or cut to a square. A new index with another stamp of
/// the file loads it again.
fn load(path: &Path, side: Option<u32>, window: &mut Window, cx: &mut App) -> Option<Loaded> {
    let key = (path.to_path_buf(), side);
    let now = super::markdown::link_index_of(cx).and_then(|index| index.stamp_of(path));
    let before = cx.try_global::<Stamps>().and_then(|kept| kept.0.get(&key));
    if let Some(now) = now
        && before != Some(&now)
    {
        if before.is_some() {
            cx.remove_asset::<Picture>(&key);
        }
        cx.default_global::<Stamps>().0.insert(key.clone(), now);
    }
    window.use_asset::<Picture>(&key, cx)
}

/// The size of the first frame as drawn, including the turn of a phone photo.
/// A file header alone can survive a failed sync.
pub(super) fn size(
    path: &Path,
    window: &mut Window,
    cx: &mut App,
) -> Option<Result<Size<Pixels>, ImageCacheError>> {
    const FIRST_FRAME: usize = 0;
    let loaded = load(path, None, window, cx)?;
    Some(loaded.map(|picture| picture.size(FIRST_FRAME).map(|side| px(side.0 as f32))))
}

/// The element of a picture file. `side` gives the square to cut it to.
#[expect(clippy::disallowed_methods, reason = "it loads with `load`")]
pub(super) fn image(path: PathBuf, side: impl Fn(&Window) -> Option<u32> + 'static) -> Img {
    img(move |window: &mut Window, cx: &mut App| load(&path, side(window), window, cx))
}

/// Reads the format from the bytes, because a file can have the extension of another one. Gives the
/// turn of a photo too.
fn decoder(path: &Path) -> image::ImageResult<(impl ImageDecoder, Orientation)> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let turned = decoder.orientation()?;
    Ok((decoder, turned))
}

fn cut(path: &Path, side: u32) -> Loaded {
    let fault = |error: image::ImageError| ImageCacheError::Other(Arc::new(error.into()));
    let (decoder, turned) = decoder(path).map_err(fault)?;
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(fault)?;
    picture.apply_orientation(turned);
    let filter = image::imageops::FilterType::Triangle;
    let mut face = picture.resize_to_fill(side, side, filter).into_rgba8();
    // The renderer reads blue first.
    for pixel in face.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(face)])))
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
                image(path, move |window| {
                    Some((f32::from(size) * window.scale_factor()).ceil() as u32)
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
