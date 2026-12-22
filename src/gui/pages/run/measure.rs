//! Names cut to their room.
pub(super) use crate::gui::kit::measure::exact_width as width;
use crate::gui::kit::measure::shaped;
use crate::gui::theme::{Type, TypeFace};
use gpui::{Pixels, Window};

pub(super) fn width_at(window: &Window, ty: Type, size: Pixels, words: &str) -> Pixels {
    shaped(window, ty.font(), size, words)
}

pub(super) fn fit_name(window: &Window, ty: Type, name: &str, room: Pixels) -> String {
    fit_name_at(window, ty, ty.size_px(), name, room)
}

/// A name in `room`: whole, or cut with `…` before its copy number or letter (`Ember Cul… 12`).
pub(super) fn fit_name_at(
    window: &Window,
    ty: Type,
    size: Pixels,
    name: &str,
    room: Pixels,
) -> String {
    let fits = |words: &str| width_at(window, ty, size, words) <= room;
    if fits(name) {
        return name.to_owned();
    }
    let numbered =
        |last: &str| last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1;
    let (head, mark) = match name.rsplit_once(' ') {
        Some((head, last)) if numbered(last) => (head, format!(" {last}")),
        _ => (name, String::new()),
    };
    let letters: Vec<char> = head.chars().collect();
    let cut = |keep: usize| {
        let words: String = letters[..keep].iter().collect();
        format!("{}…{mark}", words.trim_end())
    };
    (1..letters.len())
        .rev()
        .map(cut)
        .find(|words| fits(words))
        .unwrap_or_else(|| cut(1))
}
