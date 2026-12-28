use super::markdown::select::CutHint;
use crate::gui::kit::flex_row;
use crate::gui::theme::TypeFace;
use crate::gui::theme::{HAIRLINE_WIDTH, L, S, Type, TypeExt, XL, XS, colors};
use gpui::{Div, Hsla, ParentElement, Pixels, SharedString, Styled, div, px};

pub fn text(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    let words = words.into();
    let words = if ty == Type::Label {
        SharedString::from(tracked(&words.to_uppercase()))
    } else {
        words
    };
    let element = div().ty(ty).text_color(color);
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone()));
    element.child(super::markdown::select::label(words))
}

pub fn body_text(words: impl Into<SharedString>) -> Div {
    text(Type::Body, colors().text, words)
}

pub fn secondary_text(words: impl Into<SharedString>) -> Div {
    text(Type::Small, colors().muted, words)
}

/// The words that a search found are stronger than the words around them, with no ground.
pub fn marked(ty: Type, color: Hsla, words: impl Into<SharedString>, terms: &[String]) -> Div {
    let words = words.into();
    let mark = gpui::HighlightStyle {
        color: Some(colors().text),
        font_weight: Some(Type::Strong.weight()),
        ..gpui::HighlightStyle::default()
    };
    let marks = crate::matching::marks(&words, terms);
    let marks = marks.into_iter().map(|at| (at, mark));
    parted(ty, color, words, marks).truncate()
}

/// Words with parts in their own look: a label, a name that starts its text.
pub fn parted(
    ty: Type,
    color: Hsla,
    words: impl Into<SharedString>,
    parts: impl IntoIterator<Item = (std::ops::Range<usize>, gpui::HighlightStyle)>,
) -> Div {
    let words = words.into();
    let element = div().ty(ty).text_color(color);
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone()));
    element.child(super::markdown::select::parted(words, parts))
}

fn strong() -> gpui::HighlightStyle {
    gpui::HighlightStyle {
        color: Some(colors().text),
        font_weight: Some(gpui::FontWeight::SEMIBOLD),
        ..Default::default()
    }
}

/// Small muted words with `strong` parts.
pub fn with_strong(words: String, parts: Vec<std::ops::Range<usize>>) -> Div {
    let parts = parts.into_iter().map(|range| (range, strong()));
    parted(Type::Small, colors().muted, words, parts)
}

/// A named text as a book prints it: `name` in strong type and `note` in muted brackets start the
/// first line of `words`.
pub fn run_in(name: &str, note: &str, words: &str) -> Div {
    let mut line = name.trim().to_owned();
    let mut parts = vec![(0..line.len(), strong())];
    if !note.is_empty() {
        let from = line.len();
        line.push_str(&format!(" ({note})"));
        let muted = gpui::HighlightStyle::color(colors().muted);
        parts.push((from..line.len(), muted));
    }
    if !words.is_empty() {
        line = format!("{line} {words}");
    }
    parted(Type::ProseCompact, colors().text, line, parts)
}

pub(super) const HAIR_SPACE: char = '\u{200A}';

pub(crate) fn tracked(words: &str) -> String {
    let mut out = String::with_capacity(words.len() * 2);
    let mut previous: Option<char> = None;
    for letter in words.chars() {
        if previous.is_some_and(|p| !p.is_whitespace()) && !letter.is_whitespace() {
            out.push(HAIR_SPACE);
        }
        out.push(letter);
        previous = Some(letter);
    }
    out
}

/// The words that `tracked` took.
pub(super) fn untracked(words: SharedString) -> SharedString {
    match words.contains(HAIR_SPACE) {
        true => words.replace(HAIR_SPACE, "").into(),
        false => words,
    }
}

pub fn icon(glyph: &'static str, ty: Type, color: Hsla) -> Div {
    div()
        .icon_font(ty)
        .text_color(color)
        .flex_none()
        .child(SharedString::new_static(glyph))
}

pub fn label(words: impl Into<SharedString>, count: usize) -> Div {
    counted_label(Type::Label, words.into(), count)
}

pub fn group_label(words: impl Into<SharedString>, count: usize) -> Div {
    counted_label(Type::Group, words.into(), count)
}

fn counted_label(role: Type, words: SharedString, count: usize) -> Div {
    let c = colors();
    let title = text(role, c.text, words.clone());
    let row = flex_row().items_baseline().gap(XS).child(title);
    row.children((count > 0).then(|| {
        // Named by the heading and its count, so a test finds the count as the DM reads it.
        let counted = crate::design::count(count, "", "");
        let name = format!("{words} {counted}");
        super::target(text(role, c.muted, counted), name)
    }))
}

pub fn stat_heading(title: impl Into<SharedString>) -> Div {
    text(Type::Section, colors().stat_heading, title)
}

pub fn group_heading(title: &str, count: usize, first: bool) -> Div {
    with_room(group_label(title.to_owned(), count), L, first)
}

/// `ty` is the title's rank: `Section`, a panel's `Heading` or an object's `Display` name.
pub fn heading(ty: Type, title: impl Into<SharedString>, first: bool) -> Div {
    let above = if ty == Type::Heading { L } else { XL };
    with_room(text(ty, colors().text, title), above, first)
}

fn with_room(title: Div, above: Pixels, first: bool) -> Div {
    let heading = div().pb(XS).child(title);
    if first { heading } else { heading.pt(above) }
}

pub fn ruled_heading(title: impl Into<gpui::SharedString>, first: bool) -> Div {
    with_room(text(Type::Section, colors().text, title), XL, first)
        .pb(px(0.0))
        .child(gap(px(2.0)))
        .child(rule())
        .child(gap(XS))
}

pub fn rule() -> Div {
    div()
        .w_full()
        .h(HAIRLINE_WIDTH)
        .flex_none()
        .bg(colors().hairline)
}

pub fn gap(height: Pixels) -> Div {
    div().h(height).w(px(0.0)).flex_none()
}

pub fn lines(ty: Type, color: Hsla, words: impl Into<SharedString>, lines: usize) -> Div {
    text(ty, color, words).line_clamp(lines).text_ellipsis()
}

pub fn one_line(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    text(ty, color, words).truncate()
}

/// One line with no hint while it is cut, for an object that the DM is moving.
pub fn still_line(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    hinted_line(ty, color, words.into(), CutHint::Silent)
}

pub(super) fn hinted_line(ty: Type, color: Hsla, words: SharedString, hint: CutHint) -> Div {
    let element = div().ty(ty).text_color(color).truncate();
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone()));
    element.child(super::markdown::select::label(words).cut_hint(hint))
}

pub fn path_line(ty: Type, color: Hsla, path: impl Into<SharedString>) -> Div {
    text(ty, color, path)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
}

/// For equal names, give the shortest end of each path that tells them apart.
/// Its first folder and the file name can both be needed.
pub fn file_hint(color: Hsla, file: &str, detail: &str, name: Option<Div>) -> Div {
    let nested = file.trim_end_matches('/').contains('/');
    let words = match (detail, nested) {
        ("", _) => file.to_owned(),
        (_, true) => format!("{file} · {detail}"),
        (_, false) => format!("{detail} · {file}"),
    };
    let line = if nested {
        hinted_line(Type::Small, color, words.into(), CutHint::File(file.len()))
    } else {
        path_line(Type::Small, color, words)
    };
    let Some(name) = name else { return line };
    // A long chain of folders can use the space a short name leaves free.
    let (name, line) = if nested {
        (name.flex_none().max_w_1_2(), line.min_w_0())
    } else {
        (name.min_w_0(), line.flex_none().max_w_1_2())
    };
    super::h_flex().child(name).child(line.pl(S))
}

/// Omit the folders between the two clues before shortening either clue.
pub(super) fn short_file(
    path: &str,
    drawn: &str,
    room: Pixels,
    window: &gpui::Window,
) -> Option<String> {
    let (first, rest) = path.strip_prefix("…/").unwrap_or(path).split_once('/')?;
    let file = rest.rsplit('/').next()?;
    if drawn.starts_with(path) || (file.is_empty() && drawn.contains(first)) {
        return None;
    }
    let small = Type::Small;
    let width = |words: &str| super::measure::width(window, small, words);
    if !file.is_empty() {
        let short = format!("{}…/{file}", path.strip_suffix(rest)?);
        if width(&short) <= room {
            return Some(short);
        }
    }
    let mut line = window
        .text_system()
        .line_wrapper(small.font(), small.size_px());
    let mut fit = |words: &str, room: Pixels| {
        // A shared opening can leave just the last word to tell two folders apart.
        // Keep that word whole if at least a third of the space remains for the start.
        let tail = words.rsplit_once(' ').map(|(_, last)| format!("…{last}"));
        let tail = tail.filter(|last| width(last) <= room * (2. / 3.));
        let (ellipsis, from) = match tail.as_deref() {
            Some(tail) => (tail, gpui::TruncateFrom::End),
            None => ("…", gpui::TruncateFrom::Middle),
        };
        let mut shown = words.to_owned();
        if let Some(range) = line.truncation_range(words, room, ellipsis, from) {
            shown.replace_range(range, ellipsis);
        }
        shown
    };
    let room = room - width("/");
    let file = fit(file, (room / 2.).max(room - width(first)));
    let folder = fit(first, room - width(&file));
    Some(format!("{folder}/{file}"))
}
