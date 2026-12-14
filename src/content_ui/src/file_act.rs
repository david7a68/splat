//! A note write and its result. Only the guarded writer makes the record. A draft
//! and its Undo share that record even when the draft moves to another revision.

use crate::file_batch::{self, FileAct, Written};
use crate::library::{NOTE_CHANGED, ReadOnly, note_path};
use crate::note_draft::{not_saved_because, not_saved_for_sure};
use splat_content::content::Entry;
use std::{path::Path, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote(Arc<FileAct<Option<String>, String>>);

impl Wrote {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        &self.0
    }
    pub fn unsynced(&self) -> Option<&str> {
        self.0.warning()
    }

    pub fn replaced(&self) -> Option<&str> {
        self.0.files()[0].before.as_deref()
    }

    pub fn written(&self) -> &str {
        &self.0.files()[0].after
    }

    pub fn into_act(self) -> FileAct<Option<String>, String> {
        Arc::unwrap_or_clone(self.0)
    }
}

/// A replacement, so the file has words to put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUndo(Arc<FileAct<String, String>>);

impl WriteUndo {
    pub fn of(wrote: &Wrote) -> Option<Self> {
        Some(Self(Arc::new(wrote.0.replacement()?)))
    }

    pub fn replaced(&self) -> &str {
        &self.0.files()[0].before
    }
    pub fn written(&self) -> &str {
        &self.0.files()[0].after
    }
    pub fn act(&self) -> &FileAct<String, String> {
        &self.0
    }
    pub fn on_disk(&self) -> bool {
        self.act().changed_file().is_none()
    }
    pub fn path(&self) -> &Path {
        &self.act().files()[0].path
    }

    pub fn file_name(&self) -> String {
        self.path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "put back a draft overwrite with its guarded baseline"
    )]
    pub fn write_back(&self, root: Option<&Path>, path: &Path) -> Result<Wrote, Refusal> {
        write_guarded(root, path, Some(self.written()), self.replaced())
    }

    pub fn undo(&self) -> Result<(), String> {
        writable(None, self.path()).map_err(|e| e.save_words().unwrap_or_default())?;
        self.act()
            .undo_with(|_, refusal, _| {
                refusal.fault("").map_or_else(
                    || "This session changed on disk. Undo did not replace it.".into(),
                    |fault| not_saved_because(&fault),
                )
            })
            .map(drop)
    }

    pub fn undo_entry(&self, root: &Path, relative: &str) -> Result<(), String> {
        undo_entry(self.act(), root, relative).map(drop)
    }

    pub(crate) fn undo_link(&self, root: &Path, relative: &str) -> Result<(), String> {
        let path = note_path(root, relative)?;
        writable(Some(root), &path).map_err(|e| e.link_words(relative))?;
        self.act()
            .undo_with(|_, error, _| link_fault(error, relative))
            .map(drop)
    }
}

pub fn undo_entry<B: file_batch::FileBytes, A: file_batch::FileBytes>(
    act: &FileAct<B, A>,
    root: &Path,
    relative: &str,
) -> Result<Option<String>, String> {
    let path = note_path(root, relative)?;
    writable(Some(root), &path).map_err(|e| e.note_words(relative))?;
    act.undo_with(|_, error, _| entry_fault(error, Path::new(relative)))
}

pub fn replace_session(path: &Path, before: &str, after: &str) -> Result<WriteUndo, String> {
    replace(None, path, before, after).map_err(|error| {
        error
            .save_words()
            .unwrap_or_else(|| "This session changed on disk. Reload before trying again.".into())
    })
}

pub fn replace_entry(
    root: &Path,
    relative: &str,
    before: &str,
    after: &str,
) -> Result<(Entry, WriteUndo), String> {
    let entry = Entry::parse(relative, after)?;
    let path = note_path(root, relative)?;
    let undo = replace(Some(root), &path, before, after).map_err(|e| e.note_words(relative))?;
    Ok((entry, undo))
}

pub(crate) fn replace(
    root: Option<&Path>,
    path: &Path,
    before: &str,
    after: &str,
) -> Result<WriteUndo, Refusal> {
    save(root, path, before.to_owned(), after).map(|act| WriteUndo(Arc::new(act)))
}

#[derive(Debug)]
pub enum Refusal {
    Disk(file_batch::Refusal),
    Reason(String),
}

impl Refusal {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn failed(code: i32) -> Self {
        Self::Disk(file_batch::Refusal::Io(file_batch::Failed::new(
            file_batch::Act::Save,
        )(
            std::io::Error::from_raw_os_error(code),
        )))
    }

    /// A conflict needs the editor's choice, not a failed-save message.
    pub fn save_words(self) -> Option<String> {
        match self {
            Self::Reason(words) => Some(words),
            Self::Disk(error) => error.fault("").map(|fault| not_saved_because(&fault)),
        }
    }

    pub fn note_words(self, relative: &str) -> String {
        match self {
            Self::Reason(words) => words,
            Self::Disk(error) => entry_fault(&error, Path::new(relative)),
        }
    }

    pub(crate) fn link_words(self, relative: &str) -> String {
        match self {
            Self::Disk(error) => link_fault(&error, relative),
            Self::Reason(words) => words,
        }
    }
}

fn link_fault(error: &file_batch::Refusal, relative: &str) -> String {
    error.fault(relative).map_or_else(
        || "It changed on disk since Splat read it, so its links stay as they are.".into(),
        |fault| fault.message(),
    )
}

pub(crate) fn entry_fault(error: &file_batch::Refusal, relative: &Path) -> String {
    match error {
        file_batch::Refusal::Exists => {
            "A note with this name already exists. Choose another name.".into()
        }
        _ => error
            .fault(relative)
            .map_or_else(|| NOTE_CHANGED.as_str().to_owned(), |fault| fault.message()),
    }
}

pub(crate) fn writable(root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = crate::note_draft::FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(Refusal::failed(code));
    }
    if let Some(read_only) = ReadOnly::of(root.unwrap_or(path), path) {
        return Err(Refusal::Reason(read_only.reason().into()));
    }
    Ok(())
}

pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    after: &str,
) -> Result<Wrote, Refusal> {
    save(root, path, expected.map(str::to_owned), after).map(|act| Wrote(Arc::new(act)))
}

fn save<B: file_batch::FileBytes>(
    root: Option<&Path>,
    path: &Path,
    expected: B,
    after: &str,
) -> Result<FileAct<B, String>, Refusal> {
    writable(root, path)?;
    let act = match FileAct::save(path, expected, after, not_saved_for_sure) {
        Written::Done(act) | Written::Unsynced(act, _) => act,
        Written::Refused(error) => return Err(Refusal::Disk(error)),
        Written::NotRestored { kept, error } => {
            return Err(Refusal::Reason(file_batch::not_restored_words(
                path, &kept, &error,
            )));
        }
    };
    #[cfg(any(test, feature = "test-support"))]
    crate::note_draft::WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(act)
}

pub fn save_entry(
    root: &Path,
    relative: &str,
    baseline: Option<&str>,
    text: &str,
) -> Result<(Entry, Wrote), String> {
    let entry = Entry::parse(relative, text)?;
    let path = note_path(root, relative)?;
    #[allow(
        clippy::disallowed_methods,
        reason = "the entry adapter has parsed the note and resolved its path"
    )]
    let wrote = write_guarded(Some(root), &path, baseline, text)
        .map_err(|error| error.note_words(relative))?;
    Ok((entry, wrote))
}
