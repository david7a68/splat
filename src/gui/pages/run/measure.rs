//! Text widths in the theme's type, for the run's fitted words:
//! the turn name's size, the panel's tabs, the Undo label's form, the roster's columns.
pub(super) use crate::gui::kit::measure::exact_width as width;
use crate::gui::kit::measure::shaped;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{HAIRLINE_WIDTH, ICON_SLOT, M, Type};
use gpui::{Pixels, Window, px};

/// The width of `words` in `ty` at `size` (the role's own size when `None`), on one line.
pub(super) fn width_at(window: &Window, ty: Type, size: Option<Pixels>, words: &str) -> Pixels {
    shaped(window, ty.font(), size.unwrap_or(ty.size_px()), words)
}

/// The width of an icon glyph (`gui::icons`) at `ty`'s size, in the icon font it is drawn in.
pub(super) fn icon_width(window: &Window, ty: Type, glyph: &str) -> Pixels {
    shaped(window, Type::icons(), ty.size_px(), glyph)
}

/// The natural width of a secondary or quiet kit button at `M` with these words, an icon and a
/// key letter (`kit::Button`'s frame: `M` at each side, the hairline, the icon's slot, and the
/// key after `S`).
pub(super) fn button_width(window: &Window, words: &str, icon: bool, key: Option<&str>) -> Pixels {
    width(window, Type::Strong, words)
        + M * 2.0
        + HAIRLINE_WIDTH * 2.0
        + if icon { ICON_SLOT } else { px(0.0) }
        + key.map_or(px(0.0), |key| {
            crate::gui::theme::S + width(window, Type::Small, key)
        })
}

/// A creature's name in `room`: whole, or whole words then `…`, keeping a copy number or letter
/// (`Ember Cultist… 12`; `turn_heading::whole_words_name`).
pub(super) fn fit_name(window: &Window, ty: Type, name: &str, room: Pixels) -> String {
    fit_name_at(window, ty, ty.size_px(), name, room)
}

/// Use the same fallback for a scaled roster name and the ordinary panel or strip type.
/// A copy number on its own cannot tell an Archmage from a Cinder Wolf.
pub(super) fn fit_name_at(
    window: &Window,
    ty: Type,
    size: Pixels,
    name: &str,
    room: Pixels,
) -> String {
    let measure = |words: &str| width_at(window, ty, Some(size), words);
    let fitted = crate::design::turn_heading::whole_words_name_by(name, f32::from(room), |words| {
        f32::from(measure(words))
    });
    if fitted.starts_with('…') || measure(&fitted) > room {
        return letters(name, |cut| measure(cut) <= room).unwrap_or(fitted);
    }
    fitted
}

/// The most letters of the name's first word that `fit` allows, then `…`, then the copy mark of
/// a numbered name (`Seraph… 12`). At least one letter.
pub(super) fn letters(name: &str, fit: impl Fn(&str) -> bool) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first: Vec<char> = words.first().copied().unwrap_or(name).chars().collect();
    let mark = words
        .last()
        .filter(|last| {
            words.len() > 1
                && (last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1)
        })
        .map_or_else(String::new, |last| format!(" {last}"));
    (1..=first.len())
        .rev()
        .map(|count| format!("{}…{mark}", first[..count].iter().collect::<String>()))
        .find(|cut| fit(cut))
}
