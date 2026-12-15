//! A note write and its result. Only the guarded writer makes the record. A draft
//! and its Undo share that record even when the draft moves to another revision.

use crate::design::outcome::{Sentence, Undo};
use crate::file_batch::{self, Action, FileAct, Written};
use crate::library::{ReadOnly, note_path};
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

    pub fn restore_session(&self) -> Result<Option<String>, String> {
        Restore::Draft(self, None, self.path())
            .put_back(|reason| reason.explain(self.path(), Action::RestoreSession))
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
        self.act().file_state().changed_file().is_none()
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
}

pub static UNDO_WAITS_FOR_DRAFT: Sentence = crate::sentence!("Save or discard this draft to undo.");

/// Drafts that block Undo for the same reason. A note can have a new path after a rename,
/// and a file with an unreadable header may have no ID.
pub struct FileUndoLock {
    any_note: bool,
    notes: std::collections::HashSet<uuid::Uuid>,
    paths: std::collections::HashSet<std::path::PathBuf>,
    reason: &'static Sentence,
}

impl FileUndoLock {
    pub fn new(reason: &'static Sentence) -> Self {
        Self {
            any_note: false,
            notes: Default::default(),
            paths: Default::default(),
            reason,
        }
    }

    pub fn add(&mut self, note: Option<uuid::Uuid>, path: std::path::PathBuf) {
        // Without an ID a renamed draft could belong to any of the separated notes.
        self.any_note |= note.is_none();
        self.notes.extend(note);
        self.paths.insert(path);
    }
}

/// A separated copy belongs to the new note, never to the shared identity it left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeparationOwner<S> {
    scope: S,
    note: uuid::Uuid,
}

crate::design::results::result_scope!(SeparationOwner<std::path::PathBuf>, scope: Path);
crate::design::results::result_scope!(SeparationOwner<()>, ());

/// Resolve path collisions once per scope and revision. Locks and Undo
/// tickets always come from the live result in the current frame.
pub type SeparationIndex<K> =
    crate::design::results::FooterIndex<K, Vec<(crate::design::results::Position, String, bool)>>;

pub fn named_separations<'a, K: Eq, S: 'a, T: Separated + 'a>(
    frame: &crate::design::outcome::PaneFrame,
    index: &SeparationIndex<K>,
    key: K,
    store: &'a crate::design::Results<SeparationOwner<S>, Separation<S, T>>,
    scope: &'a <SeparationOwner<S> as crate::design::results::Owner>::Scope,
    root: impl Fn(&'a T) -> Option<&'a Path>,
    single_noun: Option<&'static str>,
) -> impl Iterator<
    Item = (
        crate::design::results::Shown<'a, Separation<S, T>>,
        String,
        crate::design::outcome::UndoStep,
    ),
>
where
    SeparationOwner<S>: crate::design::results::Owner,
    Separation<S, T>: crate::design::results::Kept<Owner = SeparationOwner<S>>,
{
    let names = index.get(store.revision(), key, || {
        let repairs = store
            .positions(scope)
            .filter_map(|(position, shown)| {
                let data = &shown.value().data;
                Some((
                    position,
                    data.write().files()[0].path.as_path(),
                    root(data)?,
                ))
            })
            .collect();
        separation_names(repairs).collect()
    });
    let count = frame.visible(&names).len();
    (0..count).filter_map(move |at| {
        use crate::design::outcome::{UndoStep, Verb};
        let (position, file, many) = &names[at];
        let object = if *many {
            file
        } else {
            single_noun.unwrap_or(file)
        };
        let step = UndoStep::of(Verb::Separate, object);
        Some((store.at_position(*position)?, file.clone(), step))
    })
}

fn separation_names<T>(repairs: Vec<(T, &Path, &Path)>) -> impl Iterator<Item = (T, String, bool)> {
    let many = repairs.len() > 1;
    let mut paths = std::collections::HashSet::new();
    let unique = repairs
        .iter()
        .all(|(_, path, root)| paths.insert(path.strip_prefix(root).unwrap_or(path)));
    repairs.into_iter().map(move |(item, path, root)| {
        let name = if !many {
            Path::new(path.file_name().unwrap_or_default())
        } else if unique {
            path.strip_prefix(root).unwrap_or(path)
        } else {
            path
        };
        (item, name.display().to_string(), many)
    })
}

#[test]
fn separation_names_distinguish_folders_and_roots() {
    let a = ((), Path::new("A/Earlier/Copy.md"), Path::new("A"));
    let b = ((), Path::new("A/Later/Copy.md"), Path::new("A"));
    let c = ((), Path::new("B/Earlier/Copy.md"), Path::new("B"));
    let names = |rows| {
        separation_names(rows)
            .map(|(_, name, _)| name)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (names(vec![a]), names(vec![a, b]), names(vec![a, c])),
        (
            vec!["Copy.md".to_owned()],
            vec!["Earlier/Copy.md".to_owned(), "Later/Copy.md".to_owned()],
            vec![
                "A/Earlier/Copy.md".to_owned(),
                "B/Earlier/Copy.md".to_owned()
            ]
        )
    );
}

/// Pages keep the information they need to restore the editor alongside the guarded write.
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
    /// Check the same file when drawing Undo and when acting on a ticket from an earlier frame.
    pub fn undo_lock<'a>(
        &self,
        locks: impl IntoIterator<Item = &'a FileUndoLock>,
    ) -> Option<&'static Sentence> {
        locks
            .into_iter()
            .find(|lock| {
                lock.any_note
                    || lock.notes.contains(&self.owner.note)
                    || lock.paths.contains(&self.data.write().files()[0].path)
            })
            .map(|lock| lock.reason)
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

    pub fn new(scope: S, note: uuid::Uuid, data: T) -> Self {
        Self {
            owner: SeparationOwner { scope, note },
            data,
        }
    }
}

#[test]
fn separation_undo_waits_for_the_note_or_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Brand.md");
    save(None, &path, None::<String>, "before").unwrap();
    let write = WriteUndo(Arc::new(
        save(None, &path, "before".to_owned(), "after").unwrap(),
    ));
    let note = uuid::Uuid::from_u128(1);
    let other = uuid::Uuid::from_u128(2);
    let result = Separation::new((), note, write);
    let cases = [
        ("ID only", Some(note), "Moved.md", true),
        ("path only", Some(other), "Brand.md", true),
        ("both", Some(note), "Brand.md", true),
        ("case-only rename", Some(note), "brand.md", true),
        ("neither", Some(other), "Other.md", false),
        ("no ID: every separation waits", None, "Alias.md", true),
    ];
    let actual = cases.map(|(case, id, file, _)| {
        let mut lock = FileUndoLock::new(&UNDO_WAITS_FOR_DRAFT);
        lock.add(id, dir.path().join(file));
        (case, result.undo_lock([&lock]).is_some())
    });
    assert_eq!(
        actual,
        cases.map(|(case, _, _, waits)| (case, waits)),
        "Separation Undo waits for a matching ID or path or an unreadable ID"
    );
}

impl<S: Clone + Eq, T: Separated> crate::design::results::Kept for Separation<S, T>
where
    SeparationOwner<S>: crate::design::results::Owner,
{
    type Owner = SeparationOwner<S>;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Self::Owner {
        self.owner.clone()
    }
}

impl<S: Clone + Eq, T: Separated> crate::design::results::FileResult for Separation<S, T>
where
    SeparationOwner<S>: crate::design::results::Owner,
{
    type Before = String;
    type After = String;
    fn act(&self) -> &FileAct<String, String> {
        self.data.write()
    }
}

/// A draft follows its current file. A package note must still resolve inside its
/// root. Ready can include other files in the same batch.
pub enum Restore<'a> {
    Draft(&'a WriteUndo, Option<&'a Path>, &'a Path),
    Entry(&'a WriteUndo, &'a Path, &'a str),
    Ready(&'a FileAct, &'a Path, &'a str),
}

impl Restore<'_> {
    pub fn put_back<E>(self, words: impl FnOnce(Refusal) -> E) -> Result<Option<String>, E> {
        let restore = || {
            let path;
            let (undo, root, target) = match self {
                Self::Draft(undo, root, path) => (undo, root, path),
                Self::Entry(undo, root, relative) => {
                    path = note_path(root, relative).map_err(Refusal::Reason)?;
                    (undo, Some(root), path.as_path())
                }
                Self::Ready(act, root, relative) => {
                    let path = note_path(root, relative).map_err(Refusal::Reason)?;
                    writable(Some(root), &path)?;
                    return act
                        .undo_with(|_, _| Action::CopyInto(root))
                        .map_err(Refusal::Reason);
                }
            };
            writable(root, target)?;
            let result = undo
                .act()
                .restore_at(target)
                .expect("WriteUndo holds one replacement");
            let warning = match &result {
                Written::Unsynced(_, error) => Some(not_saved_for_sure(error)),
                _ => None,
            };
            completed(target, result)?;
            Ok(warning)
        };
        restore().map_err(words)
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "assign a session identity against its original bytes"
)]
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
    let path = note_path(root, relative)?;
    #[allow(
        clippy::disallowed_methods,
        reason = "replace the parsed entry at its checked path"
    )]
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

/// A confirmed change ends the overwrite ticket. Other faults allow another press.
#[derive(Debug)]
pub enum OverwriteRefusal {
    Changed,
    Missing(String),
    Retry(String),
}

impl Refusal {
    pub(crate) fn overwrite(self, path: &Path) -> OverwriteRefusal {
        use file_batch::Refusal::{Changed, Exists};
        match self {
            Self::Disk(Changed | Exists) => OverwriteRefusal::Changed,
            Self::Disk(reason) if reason.missing() => {
                OverwriteRefusal::Missing(reason.explain(path, Action::RestoreSession))
            }
            other => OverwriteRefusal::Retry(other.explain(path, Action::RestoreSession)),
        }
    }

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

    fn explain(self, path: &Path, action: Action<'_>) -> String {
        match self {
            Self::Reason(words) => words,
            Self::Disk(error) => error.explain(path, action),
        }
    }

    pub fn note_words(self, relative: &str) -> String {
        let path = Path::new(relative);
        self.explain(path, Action::Entry)
    }

    pub(crate) fn link_words(self, relative: &str) -> String {
        self.explain(Path::new(relative), Action::UpdateLinks)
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
    completed(
        path,
        FileAct::save(path, expected, after, not_saved_for_sure),
    )
}

fn completed<T>(path: &Path, outcome: Written<T>) -> Result<T, Refusal> {
    let result = match outcome {
        Written::Done(value) | Written::Unsynced(value, _) => value,
        Written::Refused(error) => return Err(Refusal::Disk(error)),
        Written::NotRestored { kept, error } => {
            return Err(Refusal::Reason(file_batch::not_restored_words(
                path, &kept, &error,
            )));
        }
    };
    #[cfg(any(test, feature = "test-support"))]
    crate::note_draft::WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(result)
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
