//! Text widths in the theme's type, for columns that line up whatever their words are (the
//! trackers' name and value columns) and for words cut at a whole word with `…`.
use crate::gui::theme::TypeFace;
use crate::gui::theme::{HAIRLINE_WIDTH, ICON_SLOT, M, S, Type};
use gpui::{Pixels, SharedString, TextRun, Window, px};

pub(crate) use crate::gui::kit::measure::exact_width as width;

fn wrapped<T>(
    window: &Window,
    ty: Type,
    words: &str,
    room: Pixels,
    read: impl FnOnce(&[gpui::WrappedLine]) -> T,
) -> Option<T> {
    if words.is_empty() {
        return None;
    }
    let run = TextRun {
        len: words.len(),
        font: ty.font(),
        color: gpui::black(),
        ..Default::default()
    };
    let lines = window
        .text_system()
        .shape_text(
            SharedString::from(words.to_owned()),
            ty.size_px(),
            &[run],
            Some(room),
            None,
        )
        .ok()?;
    Some(read(&lines))
}

/// The number of lines GPUI draws at this width.
pub(crate) fn lines(window: &Window, ty: Type, words: &str, room: Pixels) -> usize {
    wrapped(window, ty, words, room, |lines| {
        lines
            .iter()
            .map(|line| line.wrap_boundaries().len() + 1)
            .sum()
    })
    .unwrap_or(1)
}

/// Each wrapped row's break, as a run and glyph index.
pub(crate) fn breaks(window: &Window, ty: Type, words: &str, room: Pixels) -> Vec<(usize, usize)> {
    wrapped(window, ty, words, room, |lines| {
        lines
            .iter()
            .flat_map(|line| {
                line.wrap_boundaries()
                    .iter()
                    .map(|at| (at.run_ix, at.glyph_ix))
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The natural width of a secondary or quiet-at-`M` kit button with these words (and an icon).
pub(crate) fn button_width(window: &Window, words: &str, icon: bool) -> Pixels {
    width(window, Type::Strong, words)
        + M * 2.0
        + HAIRLINE_WIDTH * 2.0
        + if icon { ICON_SLOT } else { px(0.0) }
}

/// The width of an amount field (`super::amount_in_place`): a signed five-digit number and the
/// field's padding, at least 64 px.
pub(crate) fn amount_width(window: &Window) -> Pixels {
    (width(window, Type::Body, "-00000") + M * 2.0 + HAIRLINE_WIDTH * 2.0).max(px(64.0))
}

/// A button that asks for an amount reserves room for its label and field.
pub(crate) fn amount_slot(window: &Window, words: &str) -> Pixels {
    width(window, Type::Strong, words).ceil() + S + amount_width(window)
}

/// `words` as a column of `room` shows them: whole, or cut at a whole word with `…` (`…` alone
/// when the first word does not fit).
pub(crate) fn fit_words(window: &Window, ty: Type, words: &str, room: Pixels) -> String {
    if width(window, ty, words) <= room {
        return words.to_owned();
    }
    let parts: Vec<&str> = words.split_whitespace().collect();
    let mut best = None;
    for count in 1..parts.len() {
        let cut = format!("{}…", parts[..count].join(" "));
        if width(window, ty, &cut) <= room {
            best = Some(cut);
        } else {
            break;
        }
    }
    best.unwrap_or_else(|| "…".to_owned())
}
