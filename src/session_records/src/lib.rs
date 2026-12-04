//! Saved fights, their plan summaries, and the Timeline book.
extern crate self as splat;
use splat_content::content;
use splat_content_ui::{design, hermetic, library, roll_table, session_notes as sessions};
pub use splat_design::{sentence, state_context};
use splat_execution::execution;
pub mod encounter_run;
pub mod encounters;
pub mod rewards;
pub mod saved_runs;

#[path = "../../difficulty.rs"]
pub mod difficulty;
#[path = "../../timeline.rs"]
pub mod timeline;

/// The count of the Encounters ledger's other rows that a walk looked at: encounter notes
/// (`encounters::Templates`), groups and Timeline events (`timeline::RunEvents`) (issue #1048).
/// The saved runs have their own count (`saved_runs::rows_walked`).
pub mod walks {
    #[cfg(any(test, feature = "test-support"))]
    thread_local! {
        /// The rows walked on this thread: a test that a quiet frame walks none, and that a
        /// ledger build walks each row a bounded number of times.
        static ROWS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Count `rows` rows walked (`rows_walked`).
    pub fn walked(rows: usize) {
        #[cfg(any(test, feature = "test-support"))]
        ROWS_WALKED.with(|walked| walked.set(walked.get() + rows));
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = rows;
    }

    /// The rows walked on this thread so far.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rows_walked() -> usize {
        ROWS_WALKED.with(std::cell::Cell::get)
    }
}
