use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, colors};
use gpui::{Font, Pixels, TextRun, Window, px};

pub fn width(window: &Window, ty: Type, words: &str) -> Pixels {
    exact_width(window, ty, words).ceil()
}

pub fn icon_width(window: &Window, ty: Type, glyph: &str) -> Pixels {
    let font = crate::gui::theme::font(icons::FAMILY, ty.weight(), ty.style());
    shaped(window, font, ty.size_px(), glyph).ceil()
}

pub fn digit_width(window: &Window, ty: Type) -> Pixels {
    ('0'..='9')
        .map(|digit| width(window, ty, &digit.to_string()))
        .fold(px(0.0), Pixels::max)
}

pub fn exact_width(window: &Window, ty: Type, words: &str) -> Pixels {
    shaped(window, ty.font(), ty.size_px(), words)
}

pub(crate) fn shaped(window: &Window, font: Font, size: Pixels, words: &str) -> Pixels {
    if words.is_empty() {
        return px(0.0);
    }
    let run = TextRun {
        len: words.len(),
        font,
        color: colors().text,
        ..Default::default()
    };
    runs_width(window, size, words, &[run])
}

/// How far the baseline of a line of this type lies under the middle of the line.
pub(super) fn baseline(window: &Window, ty: Type) -> Pixels {
    let run = TextRun {
        len: 1,
        font: ty.font(),
        ..Default::default()
    };
    let text = window.text_system();
    let line = text.shape_line("x".into(), ty.size_px(), &[run], None);
    (line.ascent - line.descent) / 2.
}

pub(crate) fn runs_width(window: &Window, size: Pixels, words: &str, runs: &[TextRun]) -> Pixels {
    let text = words.to_owned().into();
    if !words.contains('\n') {
        return window
            .text_system()
            .shape_line(text, size, runs, None)
            .width;
    }
    window
        .text_system()
        .shape_text(text, size, runs, None, None)
        .into_iter()
        .flatten()
        .map(|line| line.width())
        .fold(px(0.0), Pixels::max)
}

/// The number of lines of `words`, wrapped in `room`.
pub(crate) fn plain_lines(window: &Window, ty: Type, words: &str, room: Pixels) -> usize {
    let run = TextRun {
        len: words.len(),
        font: ty.font(),
        color: colors().text,
        ..Default::default()
    };
    lines(words, ty, &[run], room, window)
}

pub(crate) fn lines(
    text: &str,
    role: Type,
    runs: &[TextRun],
    width: Pixels,
    window: &Window,
) -> usize {
    if text.is_empty() {
        return 1;
    }
    window
        .text_system()
        .shape_text(
            gpui::SharedString::from(text.to_owned()),
            role.size_px(),
            runs,
            Some(width.max(px(1.0))),
            None,
        )
        .map_or(1, |shaped| {
            shaped
                .iter()
                .map(|line| line.wrap_boundaries().len() + 1)
                .sum::<usize>()
                .max(1)
        })
}
