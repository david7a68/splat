//! The saved runs as they stand. A read of the run folder finds the rows ([`Rows`]), and with
//! them, once for that read, where their unfinished runs are ([`Index`]); the open run is the
//! truth of its own file while it is open, so it stands over the row of its file ([`RunsNow`]).
//! The rows are private here: every reader of them on the page (the ledger, the editor's
//! Resume, the Session plan, the paused count) goes through `Encounters::runs_now`, so none can
//! list a fight that contradicts the one on screen. A frame and a plan's rebuild look the runs
//! up in the index and walk no list (issue #1041).
use super::history;
use crate::encounter_run::{SavedRunInfo, Standing};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The rows one read of the run folder found, newest first, with their index. `read` makes
/// both from one list and nothing changes either after, so the index always describes these
/// rows.
#[derive(Default)]
pub(super) struct Rows {
    rows: Vec<SavedRunInfo>,
    index: Index,
}

/// Where the rows' runs are, as positions in `Rows::rows` in its order: worked out once for
/// each read (`Rows::read`).
#[derive(Default)]
struct Index {
    /// The unfinished rows.
    unfinished: Vec<usize>,
    /// The unfinished rows by the encounter their save names.
    by_source: HashMap<Uuid, Vec<usize>>,
    /// The unfinished rows by their encounter's name as saved (`saved_name`).
    by_name: HashMap<String, Vec<usize>>,
    /// Each row by its file: the first row, if two had one file.
    by_path: HashMap<PathBuf, usize>,
}

impl Rows {
    pub fn read(rows: Vec<SavedRunInfo>) -> Self {
        walked(rows.len());
        let mut index = Index::default();
        for (at, row) in rows.iter().enumerate() {
            index.by_path.entry(row.path.clone()).or_insert(at);
            if row.standing == Standing::Unfinished {
                index.unfinished.push(at);
                if let Some(source) = row.source {
                    index.by_source.entry(source).or_default().push(at);
                }
                index
                    .by_name
                    .entry(saved_name(&row.encounter).to_owned())
                    .or_default()
                    .push(at);
            }
        }
        Self { rows, index }
    }

    /// The read found no run file (a file of any standing, readable or not).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row read from the file at `path`, as the read found it: what a delete of that file
    /// checks against.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.index.by_path.get(path).map(|&at| &self.rows[at])
    }
}

/// The encounter's name as a run saved it: a copy saved under another name keeps the
/// encounter's before ` · saved `.
fn saved_name(encounter: &str) -> &str {
    encounter
        .split_once(" · saved ")
        .map_or(encounter, |(name, _)| name)
}

/// Whether `row` is the open run's own: the row of its file, read as its fight. Another fight
/// that a sync put at its file stays listed until the run replaces it (Replace is news to the
/// list: `changes`), and a second file with the run's id (a conflict copy) stays listed with
/// the listing's words for it.
pub(super) fn covers(open: &SavedRunInfo, row: &SavedRunInfo) -> bool {
    row.path == open.path && row.id.is_some() && row.id == open.id
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The run rows a walk looked at on this thread (a scan of the list, a step through one
    /// entry of the index, the index's own build): a test that a quiet frame walks none, and
    /// that a plan's rebuild walks each row a bounded number of times.
    static ROWS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Count `rows` run rows walked (`rows_walked`).
fn walked(rows: usize) {
    #[cfg(any(test, feature = "test-support"))]
    ROWS_WALKED.with(|walked| walked.set(walked.get() + rows));
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = rows;
}

/// The run rows walked on this thread so far.
#[cfg(any(test, feature = "test-support"))]
pub fn rows_walked() -> usize {
    ROWS_WALKED.with(std::cell::Cell::get)
}

/// The saved runs with the open run over its own row.
pub(super) struct RunsNow<'a> {
    open: Option<SavedRunInfo>,
    rows: Option<&'a Rows>,
}

impl<'a> RunsNow<'a> {
    /// The open run as it is now, if one is open and has a file.
    pub fn open(&self) -> Option<&SavedRunInfo> {
        self.open.as_ref()
    }

    fn list(&self) -> &'a [SavedRunInfo] {
        self.rows.map_or(&[][..], |rows| rows.rows.as_slice())
    }

    /// The rows the open run does not stand over: the other fights, as their files have them.
    pub fn beside(&self) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        let open: Option<SavedRunInfo> = self.open.clone();
        self.list()
            .iter()
            .inspect(|_| walked(1))
            .filter(move |row| open.as_ref().is_none_or(|open| !covers(open, row)))
    }

    /// Every run as it stands: the open run first, then the others.
    pub fn all(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.open.iter().chain(self.beside())
    }

    /// The first of the rows at `positions` (an entry of the index) that the open run does not
    /// stand over and that `keep` takes, as its position.
    fn first_beside(
        &self,
        positions: Option<&Vec<usize>>,
        keep: impl Fn(&SavedRunInfo) -> bool,
    ) -> Option<usize> {
        let list = self.list();
        positions?.iter().copied().find(|&at| {
            walked(1);
            let row = &list[at];
            self.open.as_ref().is_none_or(|open| !covers(open, row)) && keep(row)
        })
    }

    fn index(&self) -> Option<&'a Index> {
        self.rows.map(|rows| &rows.index)
    }

    /// The newest unfinished row the open run does not stand over: the paused run the rail
    /// offers. With no run open, it is the index's first, and no row is walked.
    pub fn paused(&self) -> Option<&'a SavedRunInfo> {
        let index = self.index()?;
        let at = if self.open.is_none() {
            index.unfinished.first().copied()
        } else {
            self.first_beside(Some(&index.unfinished), |_| true)
        }?;
        Some(&self.list()[at])
    }

    /// How many runs as they stand are unfinished.
    pub fn unfinished_count(&self) -> usize {
        let open = self.open.as_ref();
        let rows = self.index().map_or(0, |index| index.unfinished.len());
        let covered = open.is_some_and(|open| {
            self.rows
                .and_then(|rows| rows.at(&open.path))
                .is_some_and(|row| row.standing == Standing::Unfinished && covers(open, row))
        });
        let open = open.is_some_and(|open| open.standing == Standing::Unfinished);
        rows - usize::from(covered) + usize::from(open)
    }

    /// The first unfinished run as they stand that came from the encounter `source`.
    pub fn unfinished_of(&self, source: Uuid) -> Option<&SavedRunInfo> {
        if let Some(open) = self
            .open
            .as_ref()
            .filter(|open| open.standing == Standing::Unfinished && open.source == Some(source))
        {
            return Some(open);
        }
        let at = self.first_beside(self.index()?.by_source.get(&source), |_| true)?;
        Some(&self.list()[at])
    }

    /// The first unfinished run as they stand of the encounter `id` named `name`: one whose save
    /// names it, or, for a save that names no encounter, one saved under its name.
    pub fn unfinished_for(&self, id: Uuid, name: &str) -> Option<&SavedRunInfo> {
        let named = |run: &SavedRunInfo| run.source.is_none() && run.encounter == name;
        if let Some(open) = self.open.as_ref().filter(|open| {
            open.standing == Standing::Unfinished && (open.source == Some(id) || named(open))
        }) {
            return Some(open);
        }
        let index = self.index()?;
        let by_source = self.first_beside(index.by_source.get(&id), |_| true);
        let by_name = self.first_beside(index.by_name.get(saved_name(name)), named);
        let at = by_source.into_iter().chain(by_name).min()?;
        Some(&self.list()[at])
    }

    /// Whether another unfinished run, beside the open one, is of the open run's encounter:
    /// the one its save names, or, for a save that names none, the one of its saved name.
    pub fn open_has_twin(&self) -> bool {
        let (Some(open), Some(index)) = (self.open.as_ref(), self.index()) else {
            return false;
        };
        let twins = match open.source {
            Some(source) => index.by_source.get(&source),
            None => index.by_name.get(saved_name(&open.encounter)),
        };
        self.first_beside(twins, |_| true).is_some()
    }

    /// The run as it stands at `path`: the open run, if it is there, else the row of that file.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.open
            .as_ref()
            .filter(|open| open.path == path)
            .or_else(|| self.rows?.at(path))
    }

    /// The ledger's lists (In progress, Ready to run, History) of these runs.
    pub fn arrange<'b>(
        &'b self,
        templates: &'b [super::Template],
        events: &[crate::timeline::Event],
        sessions: &'b [crate::timeline::SessionLink],
    ) -> history::Arranged<'b> {
        walked(self.list().len());
        history::arrange(templates, self.list(), self.open.as_ref(), events, sessions)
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
            rows: self.snapshot.as_ref().map(|snapshot| &snapshot.runs),
        }
    }
}
