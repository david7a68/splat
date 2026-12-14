//! The width words take on one line, measured by GPUI's text system in a type role. For a part that fits its contents to the room it has (the
//! party bar) or lines numbers up in a column (a stepper's well).
use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, colors};
use gpui::{Font, Pixels, TextRun, Window, px};

/// The width of `words` on one line in `ty`.
pub fn width(window: &Window, ty: Type, words: &str) -> Pixels {
    exact_width(window, ty, words).ceil()
}

/// The width of an icon glyph at `ty`'s size, in the icon font (`TypeExt::icon_font`).
pub fn icon_width(window: &Window, ty: Type, glyph: &str) -> Pixels {
    let font = crate::gui::theme::font(icons::FAMILY, ty.weight(), ty.style());
    shaped(window, font, ty.size_px(), glyph).ceil()
}

/// The widest of the ten digits in `ty`, so a column of numbers can hold `n` of any.
pub fn digit_width(window: &Window, ty: Type) -> Pixels {
    ('0'..='9')
        .map(|digit| width(window, ty, &digit.to_string()))
        .fold(px(0.0), Pixels::max)
}

/// The width before rounding to a whole pixel, for comparing text with available space.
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
    window
        .text_system()
        .shape_line(words.to_owned().into(), size, &[run], None)
        .width
}

/// How many lines `text` takes in `role`, wrapped at `width`.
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
