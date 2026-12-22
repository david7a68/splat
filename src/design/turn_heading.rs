//! The words of the run's turn heading.
use super::words_that_fit_by;

/// From this width of a run's line, `Add` reads `Add to fight`; below it, `Add`.
pub const ADD_WORDS_FROM: f32 = 500.0;

/// A run's name in whole words that fit `width`. A copy's mark stays: `Cinder… 12`.
pub fn whole_words_name_by(name: &str, width: f32, measure: impl Fn(&str) -> f32) -> String {
    let fitted = words_that_fit_by(name, width, &measure);
    let last = name.split_whitespace().last().unwrap_or(name);
    let copy = last.chars().all(|c| c.is_ascii_digit()) || last.chars().count() == 1;
    if !fitted.ends_with('…') || !copy {
        return fitted;
    }
    let room = width - measure(&format!("… {last}"));
    let first = words_that_fit_by(name, room, &measure);
    let shown = format!("{}… {last}", first.trim_end_matches('…'));
    if measure(&shown) <= width {
        shown
    } else {
        format!("… {last}")
    }
}
