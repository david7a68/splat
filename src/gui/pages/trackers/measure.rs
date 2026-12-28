//! Text widths, and the room of an amount field.
use crate::gui::kit::measure::exact_width as width;
use crate::gui::theme::{HAIRLINE_WIDTH, M, S, Type};
use gpui::{Pixels, Window, px};

/// Keep the same room for text and the caret when the hint changes to Esc.
pub(super) fn key_width(window: &Window) -> Pixels {
    width(window, Type::Small, "Enter")
}

/// The width of an amount field: a signed five-digit number, `Enter` and the padding.
pub(crate) fn amount_width(window: &Window) -> Pixels {
    let words = width(window, Type::Body, "-00000") + key_width(window);
    (words + M * 2.0 + HAIRLINE_WIDTH * 2.0).max(px(64.0))
}

/// The room of a button that asks for an amount: its label, then its field.
pub(crate) fn amount_slot(window: &Window, words: &str) -> Pixels {
    width(window, Type::Strong, words).ceil() + S + amount_width(window)
}
