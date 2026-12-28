use crate::gui::theme::{S, Type, XS, colors};
use gpui::{Div, HighlightStyle, IntoElement, ParentElement, Styled};
use std::fmt::Display;

pub use crate::design::fact::words;

/// The label is quiet, so the eye lands on the value beside it.
pub fn fact_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    let quiet = HighlightStyle::color(colors().muted);
    let parts = [(0..keep_dots(label).len() + 1, quiet)];
    super::text::parted(Type::Body, colors().text, line_words(label, values), parts)
}

pub fn secondary_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    super::secondary_text(line_words(label, values))
}

fn line_words(label: &str, values: impl IntoIterator<Item = impl Display>) -> String {
    keep_dots(&words(label, values))
}

pub(super) fn keep_dots(words: &str) -> String {
    words.replace(" ·", "\u{a0}·")
}

pub fn secondary_summary(words: String) -> Div {
    if !words.contains(" · ") {
        return super::secondary_text(words);
    }
    let mut line = String::with_capacity(words.len());
    let mut previous = "";
    for word in words.split(' ') {
        if !line.is_empty() {
            let joined = word == "·" || previous.ends_with(':') || previous.parse::<u64>().is_ok();
            line.push(if joined { '\u{a0}' } else { ' ' });
        }
        // A measure such as `30-ft` stays on one line.
        match word.starts_with(|c: char| c.is_ascii_digit()) {
            true => line.push_str(&word.replace('-', "\u{2011}")),
            false => line.push_str(word),
        }
        previous = word;
    }
    super::secondary_text(line)
}

/// Facts in a line that wraps, with a dot between two facts of one line. Each fact ends with its
/// own room, `XS`. The dot before the first fact of a line lies outside the clip.
pub fn dotted_line(facts: impl IntoIterator<Item = impl IntoElement>) -> Div {
    cut_dots(super::wrapping_row().children(facts.into_iter().map(dotted)))
}

/// Keep the control's flex basis and growth. Its fact can wrap to the next line.
pub fn dotted_after(control: Div, fact: Div) -> Div {
    let line = super::wrapping_row().gap_x(S).gap_y(XS);
    cut_dots(line.child(control.ml(S)).child(dotted(fact)))
}

fn dotted(fact: impl IntoElement) -> Div {
    let dot = super::secondary_text("·").flex_none().w(XS).mr(XS);
    super::flex_row()
        .items_center()
        .min_w_0()
        .max_w_full()
        .child(dot)
        .child(fact)
}

fn cut_dots(line: Div) -> Div {
    // This cuts the first dot of each line.
    super::focus::cut_past_ring(gpui::div().flex_none()).child(line.ml(-S))
}

/// A [`dotted_line`] that gives each fact its room and shrinks with its row.
pub fn dotted_facts(facts: impl IntoIterator<Item = impl IntoElement>) -> Div {
    let facts = facts.into_iter();
    let facts = facts.map(|fact| gpui::div().min_w_0().pr(XS).child(fact));
    dotted_line(facts).flex_shrink(1.).min_w_0()
}
