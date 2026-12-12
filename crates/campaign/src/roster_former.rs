//! Convert former roster headers and side declarations together in one write per note.
//! Saved formats are `advance once` (`AGENTS.md`). The conversion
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

/// Convert each flagged encounter in `folder`. Replace it only while it holds the bytes the
/// load read. Leave a changed or unreadable note alone and name it in `kept`.
pub fn convert(root: &Path, folder: &Folder) -> Converted {
    let mut converted = Converted::default();
    for entry in folder
        .entries
        .iter()
        .filter(|entry| entry.kind == "encounter")
    {
        let flagged = |kind| entry.flags.iter().any(|flag| flag.kind == kind);
        let roster = flagged(FlagKind::FormerRoster);
        let sides = flagged(FlagKind::FormerSides);
        if !roster && !sides {
            continue;
        }
        let Some(text) = folder.text(&entry.path) else {
            continue;
        };
        let convert = || {
            let counted = if roster {
                former::convert(&entry.path, text)?
            } else {
                None
            };
            if sides {
                former::convert_sides(&entry.path, counted.as_deref().unwrap_or(text)).map(Some)
            } else {
                Ok(counted)
            }
        };
        let after = match convert() {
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
