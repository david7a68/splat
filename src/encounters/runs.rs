//! The saved runs as they stand on the Encounters page. A read of the run folder finds the rows
//! with their index (`saved_runs::SavedRuns`, issue #1041); the open run is the truth of its own
//! file while it is open, so it stands over the row of its file (`saved_runs::RunsNow`). Every
//! reader of them on the page (the ledger, the editor's Resume, the Session plan, the paused
//! count) goes through `Encounters::runs_now`, so none can list a fight that contradicts the one
//! on screen.
#[cfg(any(test, feature = "test-support"))]
pub use splat_session_records::saved_runs::rows_walked;
pub(super) use splat_session_records::saved_runs::{RunsNow, SavedRuns as Rows, covers};
/// The encounters, groups and Timeline events walked (issue #1048).
#[cfg(any(test, feature = "test-support"))]
pub use splat_session_records::walks::rows_walked as ledger_rows_walked;

impl super::Encounters {
    /// The saved runs as they stand now: the open run over its own row.
    pub(super) fn runs_now(&self) -> RunsNow<'_> {
        RunsNow::new(
            self.run
                .as_ref()
                .and_then(crate::encounter_run::Run::live_info),
            self.snapshot
                .as_ref()
                .map_or(Rows::none(), |snapshot| &snapshot.runs),
        )
    }
}
