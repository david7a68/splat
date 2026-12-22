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
}

thread_local! {
    static DONE: Cell<[usize; 6]> = const { Cell::new([0; 6]) };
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

pub fn entry_work_done() -> [usize; 6] {
    DONE.with(Cell::get)
}
