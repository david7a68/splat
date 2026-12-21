//! Text widths, and the room of an amount field.
use crate::gui::kit::measure;
use crate::gui::theme::{HAIRLINE_WIDTH, M, S, Type, TypeFace, colors};
use gpui::{Pixels, TextRun, Window, px};

pub(crate) use measure::exact_width as width;

/// The number of lines of `words`, wrapped in `room`.
pub(crate) fn lines(window: &Window, ty: Type, words: &str, room: Pixels) -> usize {
    let run = TextRun {
        len: words.len(),
        font: ty.font(),
        color: colors().text,
        ..Default::default()
    };
    measure::lines(words, ty, &[run], room, window)
}

/// The width of an amount field: a signed five-digit number, `Enter` and the padding.
pub(crate) fn amount_width(window: &Window) -> Pixels {
    let words = width(window, Type::Body, "-00000") + width(window, Type::Small, "Enter");
    (words + M * 2.0 + HAIRLINE_WIDTH * 2.0).max(px(64.0))
}

/// The room of a button that asks for an amount: its label, then its field.
pub(crate) fn amount_slot(window: &Window, words: &str) -> Pixels {
    width(window, Type::Strong, words).ceil() + S + amount_width(window)
}

/// `words` cut at a whole word with `…` when `room` cannot hold them.
pub(crate) fn fit_words(window: &Window, ty: Type, words: &str, room: Pixels) -> String {
    if width(window, ty, words) <= room {
        return words.to_owned();
    }
    let parts: Vec<&str> = words.split_whitespace().collect();
    (1..parts.len())
        .map(|count| format!("{}…", parts[..count].join(" ")))
        .take_while(|cut| width(window, ty, cut) <= room)
        .last()
        .unwrap_or_else(|| "…".to_owned())
}
