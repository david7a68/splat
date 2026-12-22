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
pub mod stamp;

#[path = "../../difficulty.rs"]
pub mod difficulty;
#[path = "../../timeline.rs"]
pub mod timeline;

/// A count of the rows that a list walked, for tests.
pub mod walks {
    thread_local! {
        static ROWS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        static RUNS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub fn walked(rows: usize) {
        ROWS_WALKED.with(|walked| walked.set(walked.get() + rows));
    }

    pub(crate) fn run_walked() {
        RUNS_WALKED.with(|walked| walked.set(walked.get() + 1));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rows_walked() -> usize {
        ROWS_WALKED.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn runs_walked() -> usize {
        RUNS_WALKED.get()
    }
}
