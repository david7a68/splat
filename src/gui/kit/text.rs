//! Words, icons, headings, rules and gaps: the text styles of the type ramp.
use crate::gui::kit::{flex_row, v_flex};
use crate::gui::theme::TypeFace;
use crate::gui::theme::{Type, TypeExt, XL, XS, colors};
use gpui::prelude::FluentBuilder;
use gpui::{Div, Hsla, IntoElement, ParentElement, Pixels, SharedString, Styled, div, px};

/// Words in one role of the type ramp and one colour token. Use it for any text a page shows:
/// `body_text("Words")`. Long words wrap at the parent's width; add
/// `.truncate()` for one line cut with an ellipsis, or `.whitespace_nowrap()` to keep one line.
pub fn text(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    let words = words.into();
    let words = if ty.capitals() {
        SharedString::from(tracked(&words.to_uppercase()))
    } else {
        words
    };
    as_written(ty, color, words)
}

/// The main words of a control or a page.
pub fn body_text(words: impl Into<SharedString>) -> Div {
    text(Type::Body, colors().text, words)
}

/// Supporting information beside or below the main words.
pub fn secondary_text(words: impl Into<SharedString>) -> Div {
    text(Type::Small, colors().muted, words)
}

/// The DM's own words in a role of the type ramp, as they wrote them: the role's size, weight
/// and colour, and never its capitals (a section tile's title, `NPCs`, in `Label`). Use it only
/// for words the DM wrote.
pub fn as_written(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    let words = words.into();
    let element = div().ty(ty).text_color(color);
    #[cfg(test)]
    let element = element.child(super::probe::Mark::Text(words.clone()));
    element.child(super::markdown::select::label(words))
}

/// Words with each place the search's `terms` are in them marked, behind the words as a find
/// marks a match (`found`): a result's title or its quiet match line (`matching::match_line`).
/// The one way a page marks a search's words in a result. One line, cut with an ellipsis.
pub fn marked(ty: Type, color: Hsla, words: impl Into<SharedString>, terms: &[String]) -> Div {
    let words = words.into();
    let mark = gpui::HighlightStyle {
        background_color: Some(colors().found),
        ..gpui::HighlightStyle::default()
    };
    let marks = crate::matching::marks(&words, terms);
    let element = div().ty(ty).text_color(color).truncate();
    #[cfg(test)]
    let element = element.child(super::probe::Mark::Text(words.clone()));
    element
        .child(gpui::StyledText::new(words).with_highlights(marks.into_iter().map(|at| (at, mark))))
}

/// A hair space (U+200A): 0.059 em in IBM Plex Sans, 0.65 px at `Label`'s 11 px.
const HAIR_SPACE: char = '\u{200A}';

/// `words` with `Label`'s tracking (+0.6 letter spacing): a hair space between the
/// letters of each word. Spaces between words are left as they are, so a label still wraps only
/// between its words.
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

/// A Phosphor icon (`gui::icons`) at a role's size, in a colour token. An icon supports words:
/// put its name beside it, or give the control around it a name.
pub fn icon(glyph: &'static str, ty: Type, color: Hsla) -> Div {
    div()
        .icon_font(ty)
        .text_color(color)
        .flex_none()
        .child(SharedString::new_static(glyph))
}

/// A column heading or compact caption in capitals with a muted nonzero count.
/// Use [`group_label`] for a group heading such as `Campaigns 3`.
pub fn label(words: impl Into<SharedString>, count: usize) -> Div {
    counted_label(Type::Label, words.into(), count)
}

/// A group name and optional count on an existing line, without extra spacing.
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

/// A section of a character sheet or a live stat block.
pub fn stat_heading(title: impl Into<SharedString>) -> Div {
    text(Type::Section, colors().stat_heading, title)
}

/// The kinds of heading (`design::Heading`).
#[derive(Clone, Copy, Debug)]
pub enum Heading<'a> {
    /// A group of controls: sentence case and a nonzero count.
    Group { title: &'a str, count: usize },
    /// A reader's or stat block's section, in the serif.
    Section(&'a str),
    /// A panel's, form's or band's own title, in `Heading` type.
    Panel(&'a str),
    /// A sheet's own name, in `Display` type.
    Name(&'a str),
}

/// A group heading with its count and the spacing for its position in the column.
pub fn group_heading(title: &str, count: usize, first: bool) -> Div {
    heading(Heading::Group { title, count }, first)
}

/// A heading and its own space: `L` above (`XL` for a serif section or a name) unless it is
/// first in its column (`first`), and `XS` under it, so it belongs to what follows.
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

/// An entry's section heading: `XL` above it unless it is `first`, its words, a hairline 2 px
/// under them, then `XS`. An entry reader draws it outside its documents and a document of the
/// entry's sections draws it in place of each H2 (`Markdown::sections`), so both are this one.
pub fn ruled_heading(title: impl Into<gpui::SharedString>, first: bool) -> Div {
    v_flex()
        .when(!first, |heading| heading.pt(XL))
        .child(text(Type::Section, colors().text, title))
        .child(gap(gpui::px(2.0)))
        .child(rule())
        .child(gap(XS))
}

/// A hairline rule across its parent.
pub fn rule() -> Div {
    div()
        .w_full()
        .h(crate::gui::theme::HAIRLINE_WIDTH)
        .flex_none()
        .bg(colors().hairline)
}

/// Empty room of a token's height (a space between blocks in a column).
pub fn gap(height: Pixels) -> Div {
    div().h(height).w(px(0.0)).flex_none()
}

/// The width of `words` set in `ty` on one line: to choose between a
/// long and a short form of words by what fits.
pub use super::measure::exact_width as width;

/// Words that wrap on at most `lines` lines, the last cut with an ellipsis when they need more
/// (a Due notice's words in a tile row: the whole words are its hover).
pub fn lines(ty: Type, color: Hsla, words: impl Into<SharedString>, lines: usize) -> Div {
    text(ty, color, words).line_clamp(lines).text_ellipsis()
}

/// One line that is cut with an ellipsis when it does not fit.
pub fn one_line(ty: Type, color: Hsla, words: impl Into<SharedString>) -> Div {
    text(ty, color, words).truncate()
}

/// A file path on one line, cut at its start (`…/Spells/Fireball 46d7cb49.md`): its end is the
/// part that tells two files apart.
pub fn path_line(ty: Type, color: Hsla, path: impl Into<SharedString>) -> Div {
    text(ty, color, path)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
}

/// Turn any `IntoElement` into a boxed element, for heterogeneous lists of children.
pub fn any(element: impl IntoElement) -> gpui::AnyElement {
    element.into_any_element()
}

#[cfg(test)]
mod tests {
    /// Label tracking goes between the letters of a word, never beside a space.
    #[test]
    fn tracking_is_between_letters() {
        assert_eq!(
            super::tracked("IN PLAY 2"),
            "I\u{200A}N P\u{200A}L\u{200A}A\u{200A}Y 2"
        );
    }
}
