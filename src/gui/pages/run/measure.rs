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

/// The words of a step in this room. The creature stays, so the words before it are cut, and
/// never inside a number: `Undo: spend Legend… on Ember Cultist`. A name with no room stays
/// whole here, and the button cuts its end.
pub(super) fn fit_step(window: &Window, words: &str, room: Pixels) -> String {
    let fits = |words: &str| width(window, Type::Body, words) <= room;
    if fits(words) {
        return words.to_owned();
    }
    let who = [" on ", " to ", " for "];
    let who = who.iter().filter_map(|word| words.rfind(word)).max();
    let (step, who) = words.split_at(who.unwrap_or(words.len()));
    // Without what comes after the name: `, concentration ends`.
    let who = who.split(',').next().unwrap_or_default();
    let digit = |c: char| c.is_ascii_digit();
    let ends = step.char_indices().rev().map(|(at, _)| step.split_at(at));
    std::iter::once((step, ""))
        .chain(ends)
        .take_while(|(kept, _)| kept.len() > "Undo: ".len())
        .filter(|(kept, cut)| !(kept.ends_with(digit) && cut.starts_with(digit)))
        .map(|(kept, _)| format!("{}…{who}", kept.trim_end()))
        .find(|words| fits(words))
        .unwrap_or_else(|| words.to_owned())
}
