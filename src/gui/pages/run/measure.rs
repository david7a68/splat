//! Names cut to their room.
use crate::gui::kit::measure::shaped;
pub(super) use crate::gui::kit::measure::{baseline_at, exact_width as width};
use crate::gui::theme::{Type, TypeFace};
use gpui::{Pixels, Window, px};

/// A name, a note or a reminder keeps this much of its first words.
pub(super) const FEW_LETTERS: Pixels = px(64.0);
/// The act of a step comes before its name, so beside a long act the name keeps only its start.
const NAME_START: Pixels = px(28.0);

pub(super) fn width_at(window: &Window, ty: Type, size: Pixels, words: &str) -> Pixels {
    shaped(window, ty.font(), size, words)
}

pub(crate) fn fit_name(window: &Window, ty: Type, name: &str, room: Pixels) -> String {
    fit_name_at(window, ty, ty.size_px(), name, room)
}

/// The number or single letter that tells otherwise identical creatures apart.
fn name_parts(name: &str) -> (&str, &str) {
    match name.rsplit_once(' ') {
        Some((head, last))
            if last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1 =>
        {
            (head, &name[head.len()..])
        }
        _ => (name, ""),
    }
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
    let (head, mark) = name_parts(name);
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

/// Let the Undo icon stand for the word before cutting the act or the start of a name.
/// Never cut inside a number.
pub(super) fn fit_step(
    window: &Window,
    whole: String,
    [act, who]: [&str; 2],
    room: Pixels,
) -> String {
    let digit = |c: char| c.is_ascii_digit();
    let fits = |words: &String| width(window, Type::Body, words) <= room;
    let short = format!("Undo: {act}{who}");
    if let Some(words) = [whole, short].into_iter().find(fits) {
        return words;
    }
    // Most steps have a preposition, as in ` to Kestrel Dunmoor`. Add starts with the name.
    let who = who.trim_start();
    let (who, gap) = if act == "add" {
        (who, " ")
    } else {
        (who.split_once(' ').map_or(who, |(_, name)| name), ", ")
    };
    let (head, mark) = name_parts(who);
    let minimum = if mark.is_empty() {
        NAME_START
    } else {
        let start: String = head.chars().take(3).collect();
        width(window, Type::Body, &format!("{start}…{mark}"))
    };
    let prefix = if !who.is_empty()
        && width(window, Type::Body, &format!("Undo: {act}{gap}")) + minimum > room
    {
        ""
    } else {
        "Undo: "
    };
    let named = |act: &str| {
        let act = format!("{prefix}{act}");
        if who.is_empty() {
            return act;
        }
        let act = format!("{act}{gap}");
        let free = room - width(window, Type::Body, &act);
        let name = fit_name(window, Type::Body, who, free.max(minimum));
        format!("{act}{name}")
    };
    let ends = act.char_indices().rev().map(|(at, _)| act.split_at(at));
    let cuts = ends
        .take_while(|(kept, _)| !kept.is_empty())
        .filter(|(kept, cut)| !(kept.ends_with(digit) && cut.starts_with(digit)))
        .map(|(kept, _)| named(&format!("{}…", kept.trim_end())));
    let whole = named(act);
    [whole.clone()]
        .into_iter()
        .chain(cuts)
        .find(fits)
        .unwrap_or(whole)
}
