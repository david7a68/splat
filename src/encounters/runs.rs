//! The saved runs as they stand on the Encounters page: every reader goes through
//! `Encounters::runs_now`.
pub(super) use splat_session_records::saved_runs::SavedRuns as Rows;
#[cfg(any(test, feature = "test-support"))]
pub use splat_session_records::saved_runs::rows_walked;
#[cfg(any(test, feature = "test-support"))]
pub use splat_session_records::walks::rows_walked as ledger_rows_walked;

impl super::Encounters {
    /// The saved runs, with the open run over its own row.
    pub(super) fn runs_now(&self) -> Rows {
        let open = self.run.as_ref();
        let runs = self.snapshot.as_ref().map(|snapshot| &snapshot.runs);
        runs.unwrap_or(Rows::none())
            .with_open(open.and_then(crate::encounter_run::Run::live_info))
    }
}
