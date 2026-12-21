//! Guarded writes of one note, and their Undo.
use crate::design::outcome::{PaneFrame, Sentence, Undo, UndoStep, Verb};
use crate::design::results::{Ends, Kept, Owner, Results, Shown};
use crate::file_batch::{self, Action, FileAct, Written};
use crate::library::{ReadOnly, note_path};
use crate::note_draft::not_saved_because;
use splat_content::content::Entry;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// A write that was made.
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

/// A write that replaced a file, so there are bytes to put back.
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

    pub fn file_name(&self) -> String {
        let name = self.path().file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn on_disk(&self) -> bool {
        self.0.file_state().changed_file().is_none()
    }

    pub fn restore_session(&self) -> Result<(), String> {
        restore(self, None, self.path()).map_err(|error| error.session_words(self.path()))
    }
}

/// Why a write was not made.
#[derive(Debug)]
pub enum Refusal {
    Disk(file_batch::Refusal),
    Reason(String),
}

impl Refusal {
    /// `None` when the file changed: the editor asks the DM to choose.
    pub fn save_words(self) -> Option<String> {
        match self {
            Self::Reason(words) => Some(words),
            Self::Disk(error) => error.fault("").map(|fault| not_saved_because(&fault)),
        }
    }

    fn explain(self, path: &Path, action: Action<'_>) -> String {
        match self {
            Self::Reason(words) => words,
            Self::Disk(error) => error.explain(path, action),
        }
    }

    pub fn note_words(self, relative: &str) -> String {
        self.file_words(Path::new(relative))
    }

    pub(crate) fn file_words(self, path: &Path) -> String {
        self.explain(path, Action::Entry)
    }

    pub(crate) fn session_words(self, path: &Path) -> String {
        self.explain(path, Action::RestoreSession)
    }

    pub(crate) fn link_words(self, relative: &str) -> String {
        self.explain(Path::new(relative), Action::UpdateLinks)
    }
}

pub(crate) fn writable(root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = crate::note_draft::FAILING_WRITES.get() {
        let error = std::io::Error::from_raw_os_error(code);
        let failed = file_batch::Failed::new(file_batch::Act::Save)(error);
        return Err(Refusal::Disk(file_batch::Refusal::Io(failed)));
    }
    match ReadOnly::of(root.unwrap_or(path), path) {
        Some(read_only) => Err(Refusal::Reason(read_only.reason().into())),
        None => Ok(()),
    }
}

fn completed<T>(path: &Path, outcome: Written<T>) -> Result<T, Refusal> {
    match outcome {
        Written::Done(value) => Ok(value),
        Written::Refused(error) => Err(Refusal::Disk(error)),
        Written::NotRestored { kept, error } => Err(Refusal::Reason(
            file_batch::not_restored_words(path, &kept, &error),
        )),
    }
}

/// Write `after` while the file holds `expected` (`None`: while there is no file).
pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    after: &str,
) -> Result<Wrote, Refusal> {
    writable(root, path)?;
    let act = completed(
        path,
        FileAct::save(path, expected.map(str::to_owned), after),
    )?;
    Ok(Wrote(Arc::new(act)))
}

pub(crate) fn replace(
    root: Option<&Path>,
    path: &Path,
    before: &str,
    after: &str,
) -> Result<WriteUndo, Refusal> {
    writable(root, path)?;
    let act = completed(path, FileAct::save(path, before.to_owned(), after))?;
    Ok(WriteUndo(Arc::new(act)))
}

/// Put back the bytes that `undo` replaced, in the file at `path` now.
pub fn restore(undo: &WriteUndo, root: Option<&Path>, path: &Path) -> Result<(), Refusal> {
    writable(root, path)?;
    let back = undo.0.restore_at(path).expect("one replacement");
    completed(path, back)
}

pub fn restore_entry(undo: &WriteUndo, root: &Path, relative: &str) -> Result<(), String> {
    restore(undo, Some(root), &note_path(root, relative)?)
        .map_err(|error| error.note_words(relative))
}

/// Undo an act on `relative` and the other files it wrote.
pub fn restore_files(act: &FileAct, root: &Path, relative: &str) -> Result<(), String> {
    writable(Some(root), &note_path(root, relative)?)
        .map_err(|error| error.note_words(relative))?;
    act.undo_with(|_, _| Action::CopyInto(root))
}

pub fn replace_session(path: &Path, before: &str, after: &str) -> Result<WriteUndo, String> {
    replace(None, path, before, after).map_err(|error| error.explain(path, Action::SeparateSession))
}

pub fn replace_entry(
    root: &Path,
    relative: &str,
    before: &str,
    after: &str,
) -> Result<(Entry, WriteUndo), String> {
    let entry = Entry::parse(relative, after)?;
    let undo = replace(Some(root), &note_path(root, relative)?, before, after)
        .map_err(|error| error.note_words(relative))?;
    Ok((entry, undo))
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

pub static UNDO_WAITS_FOR_DRAFT: Sentence = crate::sentence!("Save or discard this draft to undo.");

/// The notes with a draft, which hold the Undo of a separation back. A note can have moved, and
/// one with an unreadable head has no id.
#[derive(Default)]
pub struct FileUndoLock {
    any_note: bool,
    notes: HashSet<Uuid>,
    paths: HashSet<PathBuf>,
}

impl FileUndoLock {
    pub fn add(&mut self, note: Option<Uuid>, path: PathBuf) {
        self.any_note |= note.is_none();
        self.notes.extend(note);
        self.paths.insert(path);
    }
}

/// The new note made of a copy that had another note's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeparationOwner<S> {
    scope: S,
    note: Uuid,
}

crate::design::results::result_scope!(SeparationOwner<PathBuf>, scope: Path);
crate::design::results::result_scope!(SeparationOwner<()>, ());

pub struct Separation<S, T> {
    owner: SeparationOwner<S>,
    pub data: T,
}

pub trait Separated {
    fn write(&self) -> &FileAct<String, String>;
}

impl Separated for WriteUndo {
    fn write(&self) -> &FileAct<String, String> {
        self.act()
    }
}

impl<S: Clone + Eq, T: Separated> Separation<S, T> {
    pub fn new(scope: S, note: Uuid, data: T) -> Self {
        Self {
            owner: SeparationOwner { scope, note },
            data,
        }
    }

    pub fn act(&self) -> &FileAct<String, String> {
        self.data.write()
    }

    pub fn undo_lock<'a>(
        &self,
        locks: impl IntoIterator<Item = &'a FileUndoLock>,
    ) -> Option<&'static Sentence> {
        let path = &self.act().files()[0].path;
        locks
            .into_iter()
            .any(|lock| {
                lock.any_note || lock.notes.contains(&self.owner.note) || lock.paths.contains(path)
            })
            .then_some(&UNDO_WAITS_FOR_DRAFT)
    }

    pub fn undo_step<'a, A>(
        &self,
        undo: Undo<A>,
        locks: impl IntoIterator<Item = &'a FileUndoLock>,
    ) -> Undo<A> {
        match self.undo_lock(locks) {
            Some(reason) => undo.blocked(reason.clone()),
            None => undo,
        }
    }
}

impl<S: Clone + Eq, T: Separated> Kept for Separation<S, T>
where
    SeparationOwner<S>: Owner,
{
    type Owner = SeparationOwner<S>;
    const ENDS: Ends = Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Self::Owner {
        self.owner.clone()
    }
}

/// The separations of `scope`, each with the name of its file and its Undo.
pub fn named_separations<'a, S: 'a, T: Separated + 'a>(
    frame: &PaneFrame,
    store: &'a Results<SeparationOwner<S>, Separation<S, T>>,
    scope: &'a <SeparationOwner<S> as Owner>::Scope,
    root: impl Fn(&'a T) -> Option<&'a Path>,
    single_noun: Option<&'static str>,
) -> Vec<(Shown<'a, Separation<S, T>>, String, UndoStep)>
where
    SeparationOwner<S>: Owner,
    Separation<S, T>: Kept<Owner = SeparationOwner<S>>,
{
    let found: Vec<_> = store
        .positions(scope)
        .filter_map(|(_, shown)| {
            let data = &shown.value().data;
            let path = data.write().files()[0].path.as_path();
            Some((path.strip_prefix(root(data)?).unwrap_or(path), shown))
        })
        .collect();
    let many = found.len() > 1;
    let shown = frame.visible(&found).len();
    found
        .into_iter()
        .take(shown)
        .map(|(path, shown)| {
            let name = if many {
                path
            } else {
                Path::new(path.file_name().unwrap_or_default())
            };
            let name = name.display().to_string();
            let noun = single_noun.filter(|_| !many).unwrap_or(&name);
            (shown, name.clone(), UndoStep::of(Verb::Separate, noun))
        })
        .collect()
}
