//! The app's writes to campaign content, counted where the files are written: the note writer
//! (`write_note`), the batch writer (`file_batch::apply`), the run file (`Run::save`) and the
//! removals of an encounter's, a group's or a run's file. A background read of that content
//! stamps the count when it starts, and its result lands only while the count is unchanged
//! (`Encounters::read_is_current`): a read that began before one of the app's own writes would
//! put older content back. A new writer of campaign content calls `note` once per write.
//!
//! Counted per thread: the app writes its content on its one UI thread, and each test's app
//! runs on its own thread, so tests that run side by side do not count each other's writes.

use std::cell::Cell;

thread_local! {
    static WRITES: Cell<u64> = const { Cell::new(0) };
}

/// One write to campaign content was made (or tried: a failed write may have changed a file).
pub fn note() {
    WRITES.with(|writes| writes.set(writes.get() + 1));
}

/// The writes so far on this thread.
pub fn count() -> u64 {
    WRITES.with(Cell::get)
}
