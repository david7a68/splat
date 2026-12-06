//! The one conversion of a campaign's encounter notes whose Roster has the former header,
//! without `Count` (`list_formats::former`). Saved formats are `advance once` (`AGENTS.md`): it
//! runs when the campaign loads, over the notes that load read (no second walk), and goes with
//! `list_formats::former`.
use crate::content::{Folder, layout::FlagKind, list_formats::former};
use crate::file_batch::{self, Written};
use std::path::Path;

/// What one load's conversion did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Converted {
    /// How many notes now have the current form: read the folder again.
    pub changed: usize,
    /// The notes that stay as they are, each by its path in the folder, with why.
    pub kept: Vec<(String, String)>,
}

/// Converts each encounter note in `folder` (the reading of the campaign at `root`) whose Roster
/// has the former header. A note is replaced only while it holds the bytes the load read; one
/// that changed since, or that does not convert, stays as it is and is named in `kept`. One
/// note's fault stops only that note.
pub fn convert(root: &Path, folder: &Folder) -> Converted {
    let mut converted = Converted::default();
    let former_notes = folder.entries.iter().filter(|entry| {
        entry.kind == "encounter"
            && entry
                .flags
                .iter()
                .any(|flag| flag.kind == FlagKind::FormerRoster)
    });
    for entry in former_notes {
        let Some(text) = folder.text(&entry.path) else {
            continue;
        };
        let after = match former::convert(&entry.path, text) {
            Ok(Some(after)) => after,
            Ok(None) => continue,
            Err(why) => {
                converted.kept.push((entry.path.clone(), why));
                continue;
            }
        };
        let path = root.join(&entry.path);
        match file_batch::write(&path, Some(text.as_bytes()), after.as_bytes()) {
            Written::Done(()) | Written::Unsynced((), _) => converted.changed += 1,
            refused => {
                let words = refused.words(&path).unwrap_or_default();
                converted.kept.push((entry.path.clone(), words));
            }
        }
    }
    converted
}
