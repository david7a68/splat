use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A finished fixture can leave a Linux watch in each cached campaign.
/// Keep any reader still in use and close the others outside the cache lock.
pub fn release_fixture(root: &Path) {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let retired: Vec<_> = super::FOLDER_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extract_if(.., |((path, _), slot)| {
            path.starts_with(&root) && Arc::strong_count(slot) == 1
        })
        .collect();
    drop(retired);
}

#[derive(Clone, Copy, Debug)]
pub enum EntryWork {
    Parse,
    Reading,
    Text,
    Compare,
    /// Whether a note is in the scope of a list.
    Scope,
    /// How well a note answers the words of a search.
    Rank,
    /// One result row built by a search.
    SearchRow,
    /// What a list of choices needs, from the start.
    Closure,
    /// The name of an entry that needs another one.
    User,
    /// One directory listed to compare a campaign's file stamps.
    OwnershipFolder,
    /// One note read while walking a content folder, including a cached note.
    FolderNote,
}

const KINDS: usize = EntryWork::FolderNote as usize + 1;

thread_local! {
    static DONE: Cell<[usize; KINDS]> = const { Cell::new([0; KINDS]) };
    static FOLDERS: Cell<usize> = const { Cell::new(0) };
    #[cfg(test)]
    pub(super) static COMPARE_FILES: Cell<bool> = const { Cell::new(false) };
    #[cfg(test)]
    pub(super) static BEFORE_NOTE: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
}

/// Count background work under one test's temporary folder, including its packages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    pub folders: usize,
    pub notes: usize,
    pub catalogues: usize,
}

static READS: Mutex<BTreeMap<PathBuf, Reads>> = Mutex::new(BTreeMap::new());

pub fn reads_in(root: &Path, run: impl FnOnce()) -> Reads {
    READS.lock().unwrap().insert(root.into(), Reads::default());
    run();
    READS.lock().unwrap().remove(root).unwrap()
}

fn record(root: &Path, add: impl FnOnce(&mut Reads)) {
    let mut reads = READS.lock().unwrap();
    if let Some((_, work)) = reads.iter_mut().find(|(path, _)| root.starts_with(path)) {
        add(work);
    }
}

pub fn build_catalogue(root: &Path) {
    record(root, |reads| reads.catalogues += 1);
}

pub(super) fn walk_folder(root: &Path) -> impl FnOnce() + '_ {
    FOLDERS.set(FOLDERS.get() + 1);
    let notes = || DONE.get()[EntryWork::FolderNote as usize];
    let before = notes();
    move || {
        record(root, |reads| {
            reads.folders += 1;
            reads.notes += notes() - before;
        });
    }
}

pub fn folders_walked() -> usize {
    FOLDERS.get()
}

pub fn entry_work(work: EntryWork) {
    #[cfg(test)]
    if matches!(work, EntryWork::FolderNote)
        && let Some(pause) = BEFORE_NOTE.take()
    {
        pause();
    }
    DONE.with(|done| {
        let mut all = done.get();
        all[work as usize] += 1;
        done.set(all);
    });
}

pub fn entry_work_done() -> [usize; KINDS] {
    DONE.with(Cell::get)
}
