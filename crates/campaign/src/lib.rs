use splat_content::content;

pub mod campaign;
pub mod changes;
pub mod file_batch;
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
