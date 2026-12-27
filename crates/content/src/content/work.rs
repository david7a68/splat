use std::cell::Cell;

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
}

pub(super) fn walk_folder() {
    FOLDERS.set(FOLDERS.get() + 1);
}

pub fn folders_walked() -> usize {
    FOLDERS.get()
}

pub fn entry_work(work: EntryWork) {
    DONE.with(|done| {
        let mut all = done.get();
        all[work as usize] += 1;
        done.set(all);
    });
}

pub fn entry_work_done() -> [usize; KINDS] {
    DONE.with(Cell::get)
}
