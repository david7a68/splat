//! Guarded writes of one note, and their Undo.
use crate::file_batch::{self, FileAct, Written};
use crate::library::{ReadOnly, note_path};
use crate::note_draft::not_saved_because;
use splat_content::content::Entry;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote(Arc<FileAct<Option<String>, String>>);

impl Wrote {
    pub fn act(&self) -> &FileAct<Option<String>, String> {
        &self.0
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUndo(Arc<FileAct<String, String>>);

impl WriteUndo {
    pub fn of(wrote: &Wrote) -> Option<Self> {
        Some(Self(Arc::new(wrote.0.replacement()?)))
    }

    pub fn act(&self) -> &FileAct<String, String> {
        &self.0
    }

    pub fn replaced(&self) -> &str {
        &self.0.files()[0].before
    }

    pub fn written(&self) -> &str {
        &self.0.files()[0].after
    }

    pub fn path(&self) -> &Path {
        &self.0.files()[0].path
    }

    pub fn restore_session(&self) -> Result<(), String> {
        restore(self, None, self.path()).map_err(|error| error.words(self.path()))
    }
}

pub fn put_back(before: &str, after: &str, now: &str) -> Option<String> {
    (after == now).then(|| before.to_owned())
}

pub(crate) fn put_back_parts([before, after, now]: [(&str, &str); 3]) -> Option<(String, String)> {
    (after == now).then(|| (before.0.to_owned(), before.1.to_owned()))
}

#[derive(Debug)]
pub enum Refusal {
    Disk(file_batch::Refusal),
    Reason(String),
}

impl Refusal {
    pub fn save_words(self) -> Option<String> {
        match self {
            Self::Reason(words) => Some(words),
            Self::Disk(error) => error.fault("").map(|fault| not_saved_because(&fault)),
        }
    }

    pub(crate) fn words(self, path: &Path) -> String {
        match self {
            Self::Reason(words) => words,
            Self::Disk(error) => error.words(path),
        }
    }

    pub fn note_words(self, relative: &str) -> String {
        self.words(Path::new(relative))
    }
}

pub(crate) fn writable(root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(error) = crate::note_draft::failing_write(path) {
        let failed = file_batch::Failed::new(file_batch::Act::Save)(error);
        return Err(Refusal::Disk(file_batch::Refusal::Io(failed)));
    }
    match ReadOnly::of(root.unwrap_or(path), path) {
        Some(read_only) => Err(Refusal::Reason(read_only.reason())),
        None => Ok(()),
    }
}

fn completed<T>(outcome: Written<T>) -> Result<T, Refusal> {
    outcome.map_err(Refusal::Disk)
}

/// Write `after` while the file holds `expected` (`None`: while there is no file).
pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    after: &str,
) -> Result<Wrote, Refusal> {
    writable(root, path)?;
    let act = FileAct::save(path, expected.map(str::to_owned), after);
    Ok(Wrote(Arc::new(completed(act)?)))
}

pub(crate) fn replace(
    root: Option<&Path>,
    path: &Path,
    before: &str,
    after: &str,
) -> Result<WriteUndo, Refusal> {
    writable(root, path)?;
    let act = completed(FileAct::save(path, before.to_owned(), after))?;
    Ok(WriteUndo(Arc::new(act)))
}

pub fn restore(undo: &WriteUndo, root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    writable(root, path)?;
    let back = undo.0.restore_at(path).expect("one replacement");
    completed(back)
}

pub fn restore_entry(undo: &WriteUndo, root: &Path, relative: &str) -> Result<(), String> {
    restore(undo, Some(root), &note_path(root, relative)?)
        .map_err(|error| error.note_words(relative))
}

#[expect(
    clippy::disallowed_methods,
    reason = "a Session note’s save owns its draft"
)]
pub fn replace_session(path: &Path, before: &str, after: &str) -> Result<WriteUndo, String> {
    replace(None, path, before, after).map_err(|error| error.words(path))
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
        reason = "the note is parsed and its path is resolved"
    )]
    let wrote = write_guarded(Some(root), &path, baseline, text)
        .map_err(|error| error.note_words(relative))?;
    Ok((entry, wrote))
}
