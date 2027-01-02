use crate::gui::icons;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, colors};
use gpui::{Font, Pixels, TextRun, Window, px};

pub fn width(window: &Window, ty: Type, words: &str) -> Pixels {
    exact_width(window, ty, words).ceil()
}

pub fn icon_width(window: &Window, ty: Type, glyph: &str) -> Pixels {
    let font = crate::gui::theme::font(icons::FAMILY, ty.weight(), ty.style());
    shaped(window, font, ty.size_px(), glyph).ceil()
}

pub fn digit_width(window: &Window, ty: Type) -> Pixels {
    ('0'..='9')
        .map(|digit| width(window, ty, &digit.to_string()))
        .fold(px(0.0), Pixels::max)
}

/// A name, a note or a reminder keeps this much of its first words.
pub const FEW_LETTERS: Pixels = px(64.0);

pub fn exact_width(window: &Window, ty: Type, words: &str) -> Pixels {
    shaped(window, ty.font(), ty.size_px(), words)
}

pub fn width_at(window: &Window, ty: Type, size: Pixels, words: &str) -> Pixels {
    shaped(window, ty.font(), size, words)
}

pub fn shaped(window: &Window, font: Font, size: Pixels, words: &str) -> Pixels {
    if words.is_empty() {
        return px(0.0);
    }
    let run = TextRun {
        len: words.len(),
        font,
        color: colors().text,
        ..Default::default()
    };
    runs_width(window, size, words, &[run])
}

pub fn fit_name(window: &Window, ty: Type, name: &str, room: Pixels) -> String {
    fit_name_at(window, ty, ty.size_px(), name, room)
}

/// The number or single letter that tells otherwise identical creatures apart.
pub fn name_parts(name: &str) -> (&str, &str) {
    match name.rsplit_once(' ') {
        Some((head, last))
            if last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1 =>
        {
            (head, &name[head.len()..])
        }
        _ => (name, ""),
    }
}

pub fn fit_name_at(window: &Window, ty: Type, size: Pixels, name: &str, room: Pixels) -> String {
    let fits = |words: &str| shaped(window, ty.font(), size, words) <= room;
    if name.is_empty() || fits(name) {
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
        .unwrap_or_else(|| cut(letters.len().min(1)))
}

/// Split the space between the names. A short name gives its spare room to the other.
pub(super) fn fit_pair(
    window: &Window,
    ty: Type,
    pair: &crate::design::acts::NamePair,
    room: Pixels,
) -> String {
    let fixed = format!("{}  {} ", pair.verb, pair.between);
    let free = room - width(window, ty, &fixed);
    let left = (free / 2.).max(free - width(window, ty, &pair.second));
    let first = fit_name(window, ty, &pair.first, left);
    let second = fit_name(window, ty, &pair.second, free - width(window, ty, &first));
    format!("{} {first} {} {second}", pair.verb, pair.between)
}

/// How far the baseline of a line of this type lies under the middle of the line.
pub fn baseline(window: &Window, ty: Type) -> Pixels {
    let run = TextRun {
        len: 1,
        font: ty.font(),
        ..Default::default()
    };
    let text = window.text_system();
    let line = text.shape_line("x".into(), ty.size_px(), &[run], None);
    (line.ascent - line.descent) / 2.
}

/// The same for a size of a `RunScale`.
pub fn baseline_at(window: &Window, ty: Type, size: Pixels) -> Pixels {
    baseline(window, ty) * (size / ty.size_px())
}

/// How far a part goes down to stand on the baseline of `on`, both in a `line` of one height. GPUI
/// lines up the boxes of two sizes, not their letters, and draws a letter on a whole pixel.
pub fn onto_baseline(window: &Window, line: Pixels, on: (Type, f32), part: (Type, f32)) -> Pixels {
    let scale = window.scale_factor();
    // GPUI rounds a half down.
    let at = |(ty, size)| {
        let at = line.round() / 2. + baseline_at(window, ty, px(size));
        (at * scale - px(0.5)).ceil() / scale
    };
    at(on) - at(part)
}

pub(crate) fn runs_width(window: &Window, size: Pixels, words: &str, runs: &[TextRun]) -> Pixels {
    let text = words.to_owned().into();
    if !words.contains('\n') {
        return window
            .text_system()
            .shape_line(text, size, runs, None)
            .width;
    }
    window
        .text_system()
        .shape_text(text, size, runs, None, None)
        .into_iter()
        .flatten()
        .map(|line| line.width())
        .fold(px(0.0), Pixels::max)
}

/// Count the rows of a wrapping row in display order. A control that cannot
/// fit by itself takes a whole row and cuts its own text.
pub fn wrapped_rows(widths: &[Pixels], gap: Pixels, room: Pixels) -> usize {
    let mut rows = 0;
    let mut used = px(0.);
    for &width in widths {
        if rows == 0 || used + gap + width > room {
            rows += 1;
            used = width;
        } else {
            used += gap + width;
        }
    }
    rows
}

/// The number of lines of `words`, wrapped in `room`.
pub fn plain_lines(window: &Window, ty: Type, words: &str, room: Pixels) -> usize {
    let run = TextRun {
        len: words.len(),
        font: ty.font(),
        color: colors().text,
        ..Default::default()
    };
    lines(words, ty, &[run], room, window)
}

pub fn lines(text: &str, role: Type, runs: &[TextRun], width: Pixels, window: &Window) -> usize {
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
