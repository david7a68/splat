//! Tests: work over an entry's whole words, or the whole of one of its fields, counted where it
//! is done. A frame where nothing changed does none (issue 1017); a reader's quiet-frame check
//! reads every count (`assert_quiet_frame` in the entry reader).

use std::cell::Cell;

/// One kind of work over an entry.
#[derive(Clone, Copy, Debug)]
pub enum EntryWork {
    /// A note's text read into an entry (`Entry::parse`).
    Parse,
    /// An entry's `splat_reading` read from its fields (`Entry::reading`).
    Reading,
    /// The reader's text of an entry, or of a plain note's sections.
    Text,
    /// An entry's Spellcasting resolved through its links.
    Resolve,
    /// An entry's words compared with the words a cache keeps.
    Compare,
}

thread_local! {
    static DONE: Cell<[usize; 5]> = const { Cell::new([0; 5]) };
    static FOLDERS: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn walk_folder() {
    FOLDERS.set(FOLDERS.get() + 1);
}

/// Count even a cache hit. It still reads the files to compare their bytes.
pub fn folders_walked() -> usize {
    FOLDERS.get()
}

/// Count one piece of `work` on this thread.
pub fn entry_work(work: EntryWork) {
    DONE.with(|done| {
        let mut all = done.get();
        all[work as usize] += 1;
        done.set(all);
    });
}

/// Each kind's count on this thread, in the order of `EntryWork`.
pub fn entry_work_done() -> [usize; 5] {
    DONE.with(Cell::get)
}
