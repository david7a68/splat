//! A sheet's labelled fact (`design::fact`, ruling M5): one form, `Label: value`, its values
//! joined by the middle dot (`Coins: 12 cp · 40 sp`). The part owns the colon, the separator and
//! how a joined line wraps; a caller gives a label and its values, never a separator.
//!
//! - [`fact_line`]: a fact on a line of its own. A line breaks only at a space that does not follow
//!   a middle dot, so every dot stays with the word after it; a word too long for a line breaks
//!   between whole characters (graphemes). So no line ends at a dot.
//! - [`words`] and [`tile_label`]: the same form as words (`Str: 8`), from `design::fact`.
//! - [`roll_tile`]: a score beside its modifier inside one roll link.
use crate::gui::theme::S;
use gpui::{Div, IntoElement, ParentElement, Styled, px};
use std::fmt::Display;

pub use crate::design::fact::{tile_label, words};

/// The no-break space that keeps a middle dot with the word after it.
const AFTER_DOT: &str = "·\u{a0}";

/// `Resistance: Fire · Cold` on a line of its own, in `Body`, wrapped so no line ends at a dot.
pub fn fact_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    super::body_text(line_words(label, values))
}

/// A supporting fact that uses the same wrapping as a full-size fact.
pub fn secondary_line(label: &str, values: impl IntoIterator<Item = impl Display>) -> Div {
    super::secondary_text(line_words(label, values))
}

fn line_words(label: &str, values: impl IntoIterator<Item = impl Display>) -> String {
    keep_dots(&words(label, values))
}

/// The same wrap for compact facts that have no label.
pub(super) fn keep_dots(words: &str) -> String {
    words.replace("· ", AFTER_DOT)
}

/// A compact line of several labelled facts. Keep the first word of
/// each value beside its label. Accessible names keep ordinary spaces.
pub fn secondary_summary(words: String) -> Div {
    super::secondary_text(if words.contains(" · ") {
        summary_words(&words)
    } else {
        words
    })
}

fn summary_words(words: &str) -> String {
    let mut line = String::with_capacity(words.len());
    let mut previous = "";
    for word in words.split(' ') {
        if !line.is_empty() {
            // The next word after a quantity is its unit, unless a new
            // fact starts here. Keep "60 feet" and "1 action" together.
            let joined = previous == "·"
                || previous.ends_with(':')
                || (word != "·" && previous.parse::<u64>().is_ok());
            line.push(if joined { '\u{a0}' } else { ' ' });
        }
        line.push_str(word);
        previous = word;
    }
    line
}

/// The short score column is shared by combat facts, passive values and ability rolls.
/// A longer label may give up space so the number is always readable.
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

pub const SCORE_LABEL: gpui::Pixels = px(76.0);

pub fn roll_tile(label: &str, number: impl IntoElement) -> Div {
    score_line(label, number, SCORE_LABEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_stays_with_the_word_after_it() {
        let shown = words("Coins", ["12 cp", "40 sp"]).replace("· ", AFTER_DOT);
        assert_eq!(shown, "Coins: 12 cp ·\u{a0}40 sp");
        assert_eq!(words("Resistance", [" "]), "Resistance: —");
        assert_eq!(
            summary_words("Range: 60 feet · Cast at level: 3 · Save DC: 15"),
            "Range:\u{a0}60\u{a0}feet ·\u{a0}Cast at level:\u{a0}3 ·\u{a0}Save DC:\u{a0}15"
        );
    }
}
