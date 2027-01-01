use splat_content::content;

pub mod campaign;
pub mod changes;
pub mod file_batch;
pub mod history;
pub mod loot;
pub mod note;
pub mod party_hp;
pub mod roll_table;
pub mod timeline;
pub mod trackers;

pub fn and_list<S: std::borrow::Borrow<str>>(words: &[S]) -> String {
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{} and {}", rest.join(", "), last.borrow())
        }
        _ => words.concat(),
    }
}

/// The names that a list says before it gives a count.
pub const LISTED_NAMES: usize = 3;

pub fn name_list<S: std::borrow::Borrow<str>>(names: &[S]) -> String {
    match names.len().checked_sub(LISTED_NAMES) {
        Some(more @ 1..) => format!("{} and {more} more", names[..LISTED_NAMES].join(", ")),
        _ => and_list(names),
    }
}
