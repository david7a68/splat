use crate::note_draft::{not_saved_because, not_saved_for_sure};
#[cfg(any(test, feature = "test-support"))]
use crate::note_draft::{FAILING_WRITES, WRITES};
use std::{fs, path::Path};

/// What the one guarded writer did (`write_guarded`, its only maker): the exact bytes it replaced
/// (`None`: it made the file) and the exact bytes it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote {
    replaced: Option<String>,
    pub(crate) written: String,
    /// The write is on disk, but the system did not confirm its folder: the DM's words.
    unsynced: Option<String>,
}

impl Wrote {
    /// The write is on disk, but the system did not confirm it: what to tell the DM.
    pub fn unsynced(&self) -> Option<&str> {
        self.unsynced.as_deref()
    }

    /// The bytes the write replaced; `None` when it made the file.
    pub fn replaced(&self) -> Option<&str> {
        self.replaced.as_deref()
    }

    /// The bytes the write left in the file.
    pub fn written(&self) -> &str {
        &self.written
    }
}

/// The Undo of one write: the one record of a saved act, for every World action and the session
/// note's acts. Only `WriteUndo::of` makes one, from what the guarded writer did, so its bytes
/// are the file's and never a draft's. Its Undo is `FileDraft::undo_write` with a draft, or
/// `write_back` with none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUndo {
    pub(crate) replaced: String,
    pub(crate) written: String,
}

impl WriteUndo {
    /// The Undo of `wrote`. `None` for a write that made its file (nothing to put back).
    pub fn of(wrote: &Wrote) -> Option<Self> {
        Some(Self {
            replaced: wrote.replaced.clone()?,
            written: wrote.written.clone(),
        })
    }

    /// The bytes the write replaced, which its Undo puts back.
    pub fn replaced(&self) -> &str {
        &self.replaced
    }

    /// The bytes the write left, which the file must hold for the Undo.
    pub fn written(&self) -> &str {
        &self.written
    }

    /// The Undo of a note with no draft: exactly the replaced bytes, only while the file holds
    /// exactly the written bytes (the guarded writer compares).
    pub fn write_back(&self, root: Option<&Path>, path: &Path) -> Result<Wrote, Refusal> {
        write_guarded(root, path, Some(&self.written), &self.replaced)
    }
}

/// Why the guarded writer wrote nothing.
#[derive(Debug)]
pub enum Refusal {
    /// The file or its folder is read only: the reason, in the DM's words.
    ReadOnly(&'static str),
    /// The file does not hold the bytes the writer expected (or is gone).
    Changed,
    /// A new note's file is already there.
    Exists,
    /// The file is there and cannot be read: its error.
    Unreadable(std::io::Error),
    /// The system refused: its error and the act that failed, for the DM's words
    /// (`Refusal::not_saved`).
    Io(splat_campaign::file_batch::Failed),
    /// The file changed while Splat wrote it, and the other file could not go back: it is kept
    /// beside, and these words name both files. Read the file again before the next write.
    NotRestored(String),
}

/// The one way Splat puts a note's bytes on disk (a world note, a Library note, the session
/// note, a draft's save): only when the file and its folder can be written, only while the file
/// holds `expected` (`None`: a new file, which must not be there), through the one conditional
/// write (`splat_campaign::file_batch::write`): a temporary file beside it, swapped in, and the
/// file it displaced checked.
pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    text: &str,
) -> Result<Wrote, Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(Refusal::Io(splat_campaign::file_batch::Failed::new(
            splat_campaign::file_batch::Act::Save,
        )(std::io::Error::from_raw_os_error(
            code,
        ))));
    }
    // A read-only file says so; a folder that refuses the write fails it, and its error names
    // the cause (`FileFault`).
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(Refusal::ReadOnly(crate::library::ReadOnly::File.reason()));
    }
    // The campaign folder, by `write_note`'s own rule (`ReadOnly::of`).
    if let Some(read_only) = root.and_then(|root| crate::library::ReadOnly::of(root, path)) {
        return Err(Refusal::ReadOnly(read_only.reason()));
    }
    // The one conditional write: it checks the very file it replaces (`file_batch`).
    use splat_campaign::file_batch::{self, Written};
    let outcome = file_batch::write(path, expected.map(str::as_bytes), text.as_bytes());
    let unsynced = match outcome {
        Written::Done(()) => None,
        // The bytes are on disk: the write is done, and its fault rides with it.
        Written::Unsynced((), error) => Some(not_saved_for_sure(&error)),
        Written::Refused(refusal) => {
            return Err(match refusal {
                file_batch::Refusal::Changed => Refusal::Changed,
                file_batch::Refusal::Exists => Refusal::Exists,
                file_batch::Refusal::Unreadable(error) => Refusal::Unreadable(error),
                file_batch::Refusal::Io(error) => Refusal::Io(error),
            });
        }
        Written::NotRestored { kept, error } => {
            return Err(Refusal::NotRestored(file_batch::not_restored_words(
                path, &kept, &error,
            )));
        }
    };
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(Wrote {
        replaced: expected.map(str::to_owned),
        written: text.to_owned(),
        unsynced,
    })
}

impl Refusal {
    /// A system fault's words, with the act that failed; `None` for the other refusals.
    pub fn not_saved(&self) -> Option<String> {
        use crate::world::file_fault::FileFault;
        match self {
            Self::Unreadable(error) => Some(not_saved_because(&FileFault::read("", error))),
            Self::Io(failed) => Some(not_saved_because(&failed.fault(""))),
            Self::ReadOnly(_) | Self::Changed | Self::Exists | Self::NotRestored(_) => None,
        }
    }
}
