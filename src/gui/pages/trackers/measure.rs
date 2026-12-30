//! Size tracker actions and amount fields, and place the value beside them or above.
use crate::gui::kit::measure::{exact_width as width, plain_lines, wrapped_rows};
use crate::gui::theme::{CONTROL_HEIGHT, Density, HAIRLINE_WIDTH, M, S, Type, TypeFace, XS};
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

/// Moving the number beside the actions can cost several button rows. Compare
/// the complete heights, including a long name that wraps beside the number.
pub(super) fn value_in_heading(
    window: &Window,
    name: &str,
    widths: &[Pixels],
    gap: Pixels,
    room: Pixels,
    history: Option<Pixels>,
    value: Pixels,
) -> bool {
    let (name_room, head_room, row) = match history {
        Some(width) => (room - width - S, room - width - XS, Density::Read.control()),
        None => (room, room, CONTROL_HEIGHT),
    };
    let beside = name_room - XS - value;
    if widths.is_empty() || widths.iter().any(|&width| width > beside) {
        return true;
    }
    let rows = wrapped_rows(widths, gap, beside);
    let full = wrapped_rows(widths, gap, room);
    if rows == full {
        return false;
    }
    // With more than one row of actions, the name already stands above them.
    let name_height =
        |space| Type::Strong.line_px() * plain_lines(window, Type::Strong, name, space) as f32;
    let extra = (row + XS) * (rows - full) as f32;
    name_height(head_room - XS - value).max(CONTROL_HEIGHT) < name_height(name_room) + extra
}
