//! The saved runs as they stand. A read of the run folder finds the rows ([`Rows`]); the open
//! run is the truth of its own file while it is open, so it stands over the row with its id or
//! at its path ([`RunsNow`]). The rows are private here: every reader of them on the page (the
//! ledger, the editor's Resume, the Session plan, the paused count) goes through
//! `Encounters::runs_now`, so none can list a fight that contradicts the one on screen.
use super::history;
use crate::encounter_run::{SavedRunInfo, Standing};
use std::path::Path;

/// The rows one read of the run folder found, newest first.
#[derive(Default)]
pub(super) struct Rows(Vec<SavedRunInfo>);

impl Rows {
    pub fn read(runs: Vec<SavedRunInfo>) -> Self {
        Self(runs)
    }

    /// The read found no run file (a file of any standing, readable or not).
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The row read from the file at `path`, as the read found it: what a delete of that file
    /// checks against.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.0.iter().find(|run| run.path == path)
    }
}

/// Whether `row` is the open run's own: its id, or its file. A file that held another fight
/// when it was read holds the open run now, or will at its next save.
pub(super) fn covers(open: &SavedRunInfo, row: &SavedRunInfo) -> bool {
    (row.id.is_some() && row.id == open.id) || row.path == open.path
}

/// The saved runs with the open run over its own row.
pub(super) struct RunsNow<'a> {
    open: Option<SavedRunInfo>,
    rows: &'a [SavedRunInfo],
}

impl<'a> RunsNow<'a> {
    /// The open run as it is now, if one is open and has a file.
    pub fn open(&self) -> Option<&SavedRunInfo> {
        self.open.as_ref()
    }

    /// The rows the open run does not stand over: the other fights, as their files have them.
    pub fn beside(&self) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        let open: Option<SavedRunInfo> = self.open.clone();
        self.rows
            .iter()
            .filter(move |row| open.as_ref().is_none_or(|open| !covers(open, row)))
    }

    /// Every run as it stands: the open run first, then the others.
    pub fn all(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.open.iter().chain(self.beside())
    }

    /// The unfinished runs as they stand.
    pub fn unfinished(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.all()
            .filter(|run| run.standing == Standing::Unfinished)
    }

    /// The ledger's lists (In progress, Ready to run, History) of these runs.
    pub fn arrange<'b>(
        &'b self,
        templates: &'b [super::Template],
        events: &[crate::timeline::Event],
        sessions: &'b [crate::timeline::SessionLink],
    ) -> history::Arranged<'b> {
        history::arrange(templates, self.rows, self.open.as_ref(), events, sessions)
    }

    /// Test only: the runs `rows` with `open` over them.
    #[cfg(test)]
    pub fn of(rows: &'a [SavedRunInfo], open: Option<SavedRunInfo>) -> Self {
        Self { open, rows }
    }
}

impl super::Encounters {
    /// The saved runs as they stand now: the open run over its own row.
    pub(super) fn runs_now(&self) -> RunsNow<'_> {
        RunsNow {
            open: self
                .run
                .as_ref()
                .and_then(crate::encounter_run::Run::live_info),
            rows: self
                .snapshot
                .as_ref()
                .map_or(&[][..], |snapshot| snapshot.runs.0.as_slice()),
        }
    }
}
