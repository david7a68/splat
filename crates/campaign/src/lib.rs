//! Campaign data and actions shared by the desktop app and command-line tools.
use splat_content::content;

pub mod campaign;
pub mod changes;
pub mod encounter_run;
pub mod file_batch;
pub mod folder_check;
pub mod former;
pub mod loot;
pub mod note;
pub mod pieces;
pub mod roll_table;
pub mod timeline;
pub mod trackers;

/// `a`, `a and b`, `a, b and c`.
pub fn and_list<S: std::borrow::Borrow<str>>(words: &[S]) -> String {
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{} and {}", rest.join(", "), last.borrow())
        }
        _ => words.concat(),
    }
}
