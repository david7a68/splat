//! Names cut to their room.
pub(super) use crate::gui::kit::measure::exact_width as width;
use crate::gui::kit::measure::shaped;
use crate::gui::theme::{Type, TypeFace};
use gpui::{Pixels, Window};

pub(super) fn width_at(window: &Window, ty: Type, size: Pixels, words: &str) -> Pixels {
    shaped(window, ty.font(), size, words)
}

/// How far the baseline lies under the middle of a line of this size.
pub(super) fn baseline_at(window: &Window, ty: Type, size: Pixels) -> Pixels {
    crate::gui::kit::measure::baseline(window, ty) * (size / ty.size_px())
}

pub(super) fn fit_name(window: &Window, ty: Type, name: &str, room: Pixels) -> String {
    fit_name_at(window, ty, ty.size_px(), name, room)
}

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

/// The words of a step in this room: all of them, else its act and its creature, else a part of
/// the act, never of a number, and the creature: `Undo: spend Legend… on Ember Cultist`. A name with
/// no room stays whole here, and the button cuts its end.
pub(super) fn fit_step(
    window: &Window,
    whole: String,
    [act, who]: [&str; 2],
    room: Pixels,
) -> String {
    let digit = |c: char| c.is_ascii_digit();
    let short = format!("Undo: {act}{who}");
    let ends = act.char_indices().rev().map(|(at, _)| act.split_at(at));
    let cuts = ends
        .take_while(|(kept, _)| !kept.is_empty())
        .filter(|(kept, cut)| !(kept.ends_with(digit) && cut.starts_with(digit)))
        .map(|(kept, _)| format!("Undo: {}…{who}", kept.trim_end()));
    [whole, short.clone()]
        .into_iter()
        .chain(cuts)
        .find(|words| width(window, Type::Body, words) <= room)
        .unwrap_or(short)
}
