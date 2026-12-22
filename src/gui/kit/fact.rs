use crate::gui::theme::S;
use gpui::{Div, IntoElement, ParentElement, Styled};
use std::fmt::Display;

pub use crate::design::fact::words;

const AFTER_DOT: &str = "·\u{a0}";

pub fn fact_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    super::body_text(line_words(label, values))
}

pub fn secondary_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    super::secondary_text(line_words(label, values))
}

fn line_words(label: &str, values: impl IntoIterator<Item = impl Display>) -> String {
    keep_dots(&words(label, values))
}

pub(super) fn keep_dots(words: &str) -> String {
    words.replace("· ", AFTER_DOT)
}

pub fn secondary_summary(words: String) -> Div {
    if !words.contains(" · ") {
        return super::secondary_text(words);
    }
    let mut line = String::with_capacity(words.len());
    let mut previous = "";
    for word in words.split(' ') {
        if !line.is_empty() {
            let joined = previous == "·"
                || previous.ends_with(':')
                || (word != "·" && previous.parse::<u64>().is_ok());
            line.push(if joined { '\u{a0}' } else { ' ' });
        }
        line.push_str(word);
        previous = word;
    }
    super::secondary_text(line)
}

pub fn score_line(label: &str, number: impl IntoElement, label_width: gpui::Pixels) -> Div {
    super::h_flex()
        .gap(S)
        .min_w_0()
        .child(
            super::secondary_text(label.to_owned())
                .w(label_width)
                .min_w_0(),
        )
        .child(number)
}
