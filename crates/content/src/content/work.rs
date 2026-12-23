use std::cell::Cell;

#[derive(Clone, Copy, Debug)]
pub enum EntryWork {
    Parse,
    Reading,
    Text,
    Resolve,
    Compare,
    /// Whether a note is in the scope of a list.
    Scope,
    /// How well a note answers the words of a search.
    Rank,
}

thread_local! {
    static DONE: Cell<[usize; 7]> = const { Cell::new([0; 7]) };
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

pub fn entry_work_done() -> [usize; 7] {
    DONE.with(Cell::get)
}
