//! The one rename of `[[links]]` across a campaign's notes, for every page that renames a note:
//! the Library (an entry's name) and World (a note's name or its file's).
//!
//! - **The caller gives the files.** Each with the bytes it read: the Library its loaded notes,
//!   World the notes its link index says link to the renamed one. Nothing here lists a folder.
//! - **Each file is its own write.** A file is replaced only while it holds the bytes that were
//!   read (`note_draft::write_guarded`), whole (a temporary file, then a rename). A file that
//!   changed, or that the system refused, is kept as it is and named (`LinkEdits::kept`); the
//!   others are written. The whole rename is not one unit after a kill (AGENTS.md, Not
//!   guaranteed).
//! - **Undo puts back the exact bytes** of each file it changed that still holds what it wrote,
//!   and names each file that changed since, which keeps its words (`LinkEdits::undo`).
use std::path::{Path, PathBuf};

/// A file that a rename looks at: its root, its path in the root, and the bytes read.
pub struct Linking {
    pub root: PathBuf,
    pub path: String,
    pub text: String,
}

/// One file the rename wrote.
struct Written {
    root: PathBuf,
    path: String,
    before: String,
    after: String,
}

/// A file the rename or its Undo left as it is: its path and why, in the DM's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub reason: String,
}

/// What a rename of links wrote, for its result and its Undo.
pub struct LinkEdits {
    written: Vec<Written>,
    kept: Vec<Kept>,
}

/// `text` with each link to one of `renames`' old names (in any case) naming its new one: its
/// words, heading, block and embed mark stay. The count of links changed.
pub fn renamed_in(text: &str, renames: &[(&str, &str)]) -> (String, usize) {
    let mut text = text.to_owned();
    let mut count = 0;
    for (old, new) in renames {
        let (after, changed) = crate::world::rename_note_links(&text, old, new);
        text = after;
        count += changed;
    }
    (text, count)
}

/// Why a write left a file as it is, in the DM's words.
fn refused(path: &str, refusal: crate::note_draft::Refusal) -> String {
    use crate::note_draft::Refusal;
    match refusal {
        Refusal::Changed | Refusal::Exists => {
            "It changed on disk since Splat read it, so its links stay as they are.".to_owned()
        }
        Refusal::ReadOnly(reason) => reason.to_owned(),
        Refusal::Unreadable(error) => {
            crate::world::file_fault::FileFault::read(path, &error).message()
        }
        Refusal::Io(error) => crate::world::file_fault::write_error(path)(error),
        Refusal::NotRestored(words) => words,
    }
}

/// Write `after` over `before` at `path` in `root`, only while the file holds `before`.
fn write(root: &Path, path: &str, before: &str, after: &str) -> Result<(), String> {
    let file = crate::library::note_path(root, path)?;
    crate::note_draft::write_guarded(Some(root), &file, Some(before), after)
        .map(|_| ())
        .map_err(|refusal| refused(path, refusal))
}

impl LinkEdits {
    /// How many links `renames` would change in `files`.
    pub fn count<'a>(files: impl IntoIterator<Item = &'a str>, renames: &[(&str, &str)]) -> usize {
        files
            .into_iter()
            .map(|text| renamed_in(text, renames).1)
            .sum()
    }

    /// Change the links in `files`. `check` runs once, directly before the first write; its
    /// refusal writes nothing. A file that cannot be written is kept and named; the others are
    /// written.
    pub fn write(
        files: Vec<Linking>,
        renames: &[(&str, &str)],
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<Self, String> {
        let changes: Vec<Written> = files
            .into_iter()
            .filter_map(|file| {
                let (after, count) = renamed_in(&file.text, renames);
                (count > 0).then_some(Written {
                    root: file.root,
                    path: file.path,
                    before: file.text,
                    after,
                })
            })
            .collect();
        check()?;
        let mut edits = Self {
            written: Vec::new(),
            kept: Vec::new(),
        };
        for change in changes {
            match write(&change.root, &change.path, &change.before, &change.after) {
                Ok(()) => edits.written.push(change),
                Err(reason) => edits.kept.push(Kept {
                    path: change.path,
                    reason,
                }),
            }
        }
        Ok(edits)
    }

    /// Tests only: edits that wrote `after` over `before` in each file.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(files: Vec<(PathBuf, String, String, String)>) -> Self {
        Self {
            written: files
                .into_iter()
                .map(|(root, path, before, after)| Written {
                    root,
                    path,
                    before,
                    after,
                })
                .collect(),
            kept: Vec::new(),
        }
    }

    /// How many files the rename changed.
    pub fn files(&self) -> usize {
        self.written.len()
    }

    /// The files the rename left as they were, and why.
    pub fn kept(&self) -> &[Kept] {
        &self.kept
    }

    /// True while a file it changed still holds what it wrote, so its Undo has work to do.
    pub fn on_disk(&self) -> bool {
        self.written
            .iter()
            .any(|file| crate::content_workspace::holds(&file.root, &file.path, &file.after))
    }

    /// Put back the bytes of each file it changed. A file that changed since keeps its words
    /// and is named, with why. Err: no file could be put back.
    pub fn undo(&self) -> Result<Vec<Kept>, String> {
        let mut kept = Vec::new();
        let mut restored = 0;
        for file in &self.written {
            match write(&file.root, &file.path, &file.after, &file.before) {
                Ok(()) => restored += 1,
                Err(reason) => kept.push(Kept {
                    path: file.path.clone(),
                    reason,
                }),
            }
        }
        if restored == 0 && !kept.is_empty() {
            return Err(kept_words(&kept));
        }
        Ok(kept)
    }
}

/// `Kept <path>: <reason>` for each file, one sentence each, for a result's line.
pub fn kept_words(kept: &[Kept]) -> String {
    kept.iter()
        .map(|kept| format!("Kept {}: {}", kept.path, kept.reason))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linking(root: &Path, path: &str) -> Linking {
        Linking {
            root: root.to_path_buf(),
            path: path.to_owned(),
            text: std::fs::read_to_string(root.join(path)).unwrap(),
        }
    }

    #[test]
    fn a_changed_file_is_kept_and_named_and_undo_puts_back_each_file_it_still_owns() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files = [
            (
                "A.md",
                "See [[Old|the inn]], [[old#Door]], ![[Old]] and `[[Old]]`.\n",
            ),
            ("B.md", "B meets [[Old#^gate]].\n"),
            ("C.md", "C meets [[Old]].\n"),
            ("D.md", "D names no link.\n"),
        ];
        for (path, text) in files {
            #[allow(clippy::disallowed_methods, reason = "a test's fixture")]
            std::fs::write(root.join(path), text).unwrap();
        }
        let read: Vec<Linking> = files.iter().map(|(path, _)| linking(root, path)).collect();
        // C changes after it was read, so its bytes are not the ones the rename read.
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        std::fs::write(root.join("C.md"), "C meets [[Old]] again.\n").unwrap();
        let renames = [("Old", "New")];
        assert_eq!(
            LinkEdits::count(read.iter().map(|file| file.text.as_str()), &renames),
            5
        );
        let edits = LinkEdits::write(read, &renames, || Ok(())).unwrap();
        let on_disk = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(
            on_disk("A.md"),
            "See [[New|the inn]], [[New#Door]], ![[New]] and `[[Old]]`.\n"
        );
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]].\n");
        assert_eq!(
            on_disk("C.md"),
            "C meets [[Old]] again.\n",
            "C keeps its words"
        );
        assert_eq!(edits.files(), 2);
        assert_eq!(
            edits
                .kept()
                .iter()
                .map(|kept| kept.path.as_str())
                .collect::<Vec<_>>(),
            ["C.md"]
        );
        // A sync changes B after the rename: Undo puts A back, and names B, which keeps its words.
        #[allow(clippy::disallowed_methods, reason = "an outside edit")]
        std::fs::write(root.join("B.md"), "B meets [[New#^gate]] by boat.\n").unwrap();
        assert!(edits.on_disk());
        let kept = edits.undo().unwrap();
        assert_eq!(on_disk("A.md"), files[0].1);
        assert_eq!(on_disk("B.md"), "B meets [[New#^gate]] by boat.\n");
        assert_eq!(
            kept.iter()
                .map(|kept| kept.path.as_str())
                .collect::<Vec<_>>(),
            ["B.md"]
        );
        assert!(!edits.on_disk());
        // A refused check writes nothing.
        let read = vec![linking(root, "A.md")];
        assert!(LinkEdits::write(read, &renames, || Err("No.".into())).is_err());
        assert_eq!(on_disk("A.md"), files[0].1);
    }
}
