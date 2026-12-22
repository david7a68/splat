use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, TypeExt, XL, XS, colors};
use gpui::prelude::FluentBuilder;
use gpui::{Div, Hsla, IntoElement, ParentElement, Pixels, SharedString, Styled, div, px};

pub fn text(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    let words = words.into();
    let words = if ty.capitals() {
        SharedString::from(tracked(&words.to_uppercase()))
    } else {
        words
    };
    as_written(ty, color, words)
}

pub fn body_text(words: impl Into<SharedString>) -> Div {
    text(Type::Body, colors().text, words)
}

pub fn secondary_text(words: impl Into<SharedString>) -> Div {
    text(Type::Small, colors().muted, words)
}

pub fn as_written(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    let words = words.into();
    let element = div().ty(ty).text_color(color);
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone()));
    element.child(super::markdown::select::label(words))
}

pub fn marked(ty: Type, color: Hsla, words: impl Into<SharedString>, terms: &[String]) -> Div {
    let words = words.into();
    let mark = gpui::HighlightStyle {
        background_color: Some(colors().found),
        ..gpui::HighlightStyle::default()
    };
    let marks = crate::matching::marks(&words, terms);
    let element = div().ty(ty).text_color(color).truncate();
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone()));
    element
        .child(gpui::StyledText::new(words).with_highlights(marks.into_iter().map(|at| (at, mark))))
}

/// Small muted words with `strong` parts.
pub fn with_strong(words: String, strong: Vec<std::ops::Range<usize>>) -> Div {
    let style = gpui::HighlightStyle {
        color: Some(colors().text),
        font_weight: Some(gpui::FontWeight::SEMIBOLD),
        ..Default::default()
    };
    let strong = strong.into_iter().map(|range| (range, style));
    let element = div().ty(Type::Small).text_color(colors().muted);
    #[cfg(test)]
    let element = element.child(super::probe::text(words.clone().into()));
    element.child(gpui::StyledText::new(words).with_highlights(strong))
}

const HAIR_SPACE: char = '\u{200A}';

fn tracked(words: &str) -> String {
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
    let title = words.clone();
    let row = flex_row()
        .items_baseline()
        .gap(XS)
        .child(text(role, c.text, words));
    if count == 0 {
        row
    } else {
        // Named by the heading and its count, so a test finds the count as the DM reads it.
        let counted = crate::design::count(count, "", "");
        let name = format!("{title} {counted}");
        row.child(super::target(text(role, c.muted, counted), name))
    }
}

pub fn stat_heading(title: impl Into<SharedString>) -> Div {
    text(Type::Section, colors().stat_heading, title)
}

#[derive(Clone, Copy, Debug)]
pub enum Heading<'a> {
    Group { title: &'a str, count: usize },
    Section(&'a str),
    Panel(&'a str),
    Name(&'a str),
}

pub fn group_heading(title: &str, count: usize, first: bool) -> Div {
    heading(Heading::Group { title, count }, first)
}

pub fn heading(heading: Heading<'_>, first: bool) -> Div {
    let c = colors();
    let (above, body) = match heading {
        Heading::Group { title, count } => {
            (crate::gui::theme::L, group_label(title.to_owned(), count))
        }
        Heading::Section(title) => (XL, text(Type::Section, c.text, title.to_owned())),
        Heading::Panel(title) => (
            crate::gui::theme::L,
            text(Type::Heading, c.text, title.to_owned()),
        ),
        Heading::Name(title) => (XL, text(Type::Display, c.text, title.to_owned())),
    };
    div()
        .when(!first, |heading| heading.pt(above))
        .pb(XS)
        .child(body)
}

pub fn ruled_heading(title: impl Into<gpui::SharedString>, first: bool) -> Div {
    v_flex()
        .when(!first, |heading| heading.pt(XL))
        .child(text(Type::Section, colors().text, title))
        .child(gap(gpui::px(2.0)))
        .child(rule())
        .child(gap(XS))
}

pub fn rule() -> Div {
    div()
        .w_full()
        .h(crate::gui::theme::HAIRLINE_WIDTH)
        .flex_none()
        .bg(colors().hairline)
}

pub fn gap(height: Pixels) -> Div {
    div().h(height).w(px(0.0)).flex_none()
}

pub use super::measure::exact_width as width;

pub fn lines(ty: Type, color: Hsla, words: impl Into<SharedString>, lines: usize) -> Div {
    text(ty, color, words).line_clamp(lines).text_ellipsis()
}

pub fn one_line(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    text(ty, color, words).truncate()
}

pub fn path_line(ty: Type, color: Hsla, path: impl Into<SharedString>) -> Div {
    text(ty, color, path)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
}

pub fn any(element: impl IntoElement) -> gpui::AnyElement {
    element.into_any_element()
}
