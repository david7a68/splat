//! The history: each version of a file or a draft that Splat replaced or removed, for 30 days, on
//! this computer.
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[allow(dead_code, reason = "`file_batch` calls it in the next change")]
mod rules;
#[allow(dead_code, reason = "`file_batch` calls it in the next change")]
mod store;

pub use rules::DAYS;

/// What took the words away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Another version has its place.
    Replaced,
    Deleted,
}

/// A version, and nothing else: a row that the file uses again for other bytes has another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id {
    pub row: i64,
    pub print: [u8; 32],
}

/// One version that the history has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub id: Id,
    /// Milliseconds since 1970.
    pub at: i64,
    pub path: PathBuf,
    /// The key of one draft in a file of drafts, or nothing for a whole file.
    pub draft: String,
    /// The id of a note: another program can rename its file.
    pub note: Option<Uuid>,
    pub why: Why,
    pub size: u64,
    /// One of the lines that went: the first one, or the one that the search found.
    pub line: String,
    /// Where the search found a word in `line`.
    pub mark: Range<usize>,
}

/// Looks for words in a path and in the lines that went. It gives the line to show when the words
/// are there, or no line when only the path has them.
pub type Find<'a> = &'a dyn Fn(&str, &str) -> Option<(Option<String>, Range<usize>)>;

/// One file, and whether its note can have the versions of another path. A copy of a campaign has
/// the same ids, and its notes are other notes.
pub type Of<'a> = (&'a Path, &'a dyn Fn(&Path) -> bool);

/// Which versions to list. A search reads the lost lines of each one.
#[allow(dead_code, reason = "`file_batch` calls it in the next change")]
pub(crate) struct Ask<'a> {
    /// One file, and the id of its note.
    pub file: Option<(Of<'a>, String)>,
    pub find: Option<Find<'a>>,
}

impl Version {
    /// The words as the DM reads them, or nothing for bytes that are not text.
    pub fn words(&self, bytes: &[u8]) -> Option<String> {
        rules::words(bytes, is_json(&self.path))
    }
}

fn is_json(path: &Path) -> bool {
    let end = path.extension();
    end.is_some_and(|end| end == "json" || end == "canvas")
}

fn print_of(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests;
