//! A campaign's saved runs, with where they are, worked out once (issue #1041).
//!
//! [`SavedRuns`] holds the rows one list of the run files gave, newest first, and an index of
//! them, made together by [`SavedRuns::new`]; neither changes after. The rows are private: a walk
//! of them goes through [`SavedRuns::iter`], which counts each row (`rows_walked`), and every
//! question a page asks of them (a run by its id, an encounter's runs, the runs of a save that
//! names no encounter) is a look-up in the index. [`RunsNow`] puts the open run, the truth of its
//! own file while it is open, over its own row. The Encounters page, the Session plan and the
//! Timeline all hold this value, so none of them can scan the rows once for each encounter or
//! for each frame.
use crate::encounter_run::{SavedRunInfo, Standing};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The rows of one list of the run files, newest first, with their index.
#[derive(Default)]
pub struct SavedRuns {
    rows: Vec<SavedRunInfo>,
    index: Index,
}

/// Where the rows are, as positions in `SavedRuns::rows`, in its order.
#[derive(Default)]
struct Index {
    /// The unfinished rows.
    unfinished: Vec<usize>,
    /// The unfinished rows by the encounter their save names.
    unfinished_by_source: HashMap<Uuid, Vec<usize>>,
    /// The unfinished rows by their saved name (`saved_name`), whatever their save names: the
    /// rule of the open run's copy label.
    unfinished_by_name: HashMap<String, Vec<usize>>,
    /// The unfinished rows whose save names no encounter, by their saved name: the name
    /// fallback for saves made before a save named its encounter.
    unsourced_by_name: HashMap<String, Vec<usize>>,
    /// The same rows by their encounter's words exactly (issue #1048): an encounter's look-up of
    /// its run by name visits only runs of that exact name.
    unsourced_by_encounter: HashMap<String, Vec<usize>>,
    /// Every row by the encounter its save names, of any standing.
    by_source: HashMap<Uuid, Vec<usize>>,
    /// Every row whose save names no encounter, by its encounter's words in ASCII lower case.
    unsourced_by_words: HashMap<String, Vec<usize>>,
    /// Every row by its run's id: two files can hold one id (a sync conflict's copy).
    by_id: HashMap<Uuid, Vec<usize>>,
    /// Each row by its file: the first row, if two had one file.
    by_path: HashMap<PathBuf, usize>,
    /// The ended rows by the encounter their save names (issue #1048).
    ended_by_source: HashMap<Uuid, Vec<usize>>,
    /// The ended rows whose save names no encounter, by their saved name (`saved_name`).
    ended_unsourced_by_name: HashMap<String, Vec<usize>>,
    /// The unreadable rows by the encounter their save names.
    unreadable_by_source: HashMap<Uuid, Vec<usize>>,
    /// The unreadable rows, whatever their save names, by their encounter's words in ASCII
    /// lower case.
    unreadable_by_words: HashMap<String, Vec<usize>>,
}

/// The encounter's name as a run saved it: a copy saved under another name keeps the
/// encounter's before ` · saved `.
pub fn saved_name(encounter: &str) -> &str {
    encounter
        .split_once(" · saved ")
        .map_or(encounter, |(name, _)| name)
}

impl SavedRuns {
    pub fn new(rows: Vec<SavedRunInfo>) -> Self {
        walked(rows.len());
        let mut index = Index::default();
        for (at, row) in rows.iter().enumerate() {
            index.by_path.entry(row.path.clone()).or_insert(at);
            if let Some(id) = row.id {
                index.by_id.entry(id).or_default().push(at);
            }
            match row.source {
                Some(source) => index.by_source.entry(source).or_default().push(at),
                None => index
                    .unsourced_by_words
                    .entry(row.encounter.to_ascii_lowercase())
                    .or_default()
                    .push(at),
            }
            match row.standing {
                Standing::Unfinished => {}
                Standing::Ended => {
                    match row.source {
                        Some(source) => index.ended_by_source.entry(source).or_default(),
                        None => index
                            .ended_unsourced_by_name
                            .entry(saved_name(&row.encounter).to_owned())
                            .or_default(),
                    }
                    .push(at);
                    continue;
                }
                Standing::Unreadable => {
                    if let Some(source) = row.source {
                        index
                            .unreadable_by_source
                            .entry(source)
                            .or_default()
                            .push(at);
                    }
                    index
                        .unreadable_by_words
                        .entry(row.encounter.to_ascii_lowercase())
                        .or_default()
                        .push(at);
                    continue;
                }
            }
            index.unfinished.push(at);
            let name = saved_name(&row.encounter);
            index
                .unfinished_by_name
                .entry(name.to_owned())
                .or_default()
                .push(at);
            match row.source {
                Some(source) => index
                    .unfinished_by_source
                    .entry(source)
                    .or_default()
                    .push(at),
                None => {
                    index
                        .unsourced_by_name
                        .entry(name.to_owned())
                        .or_default()
                        .push(at);
                    index
                        .unsourced_by_encounter
                        .entry(row.encounter.clone())
                        .or_default()
                        .push(at);
                }
            }
        }
        Self { rows, index }
    }

    /// No runs: what a page holds before the runs are read.
    pub fn none() -> &'static Self {
        static NONE: std::sync::LazyLock<SavedRuns> = std::sync::LazyLock::new(SavedRuns::default);
        &NONE
    }

    /// The list found no run file (a file of any standing, readable or not).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Every row, newest first: a walk, and each row it passes is counted.
    pub fn iter(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.rows.iter().inspect(|_| walked(1))
    }

    /// The row read from the file at `path`, as the list found it: what a delete of that file
    /// checks against.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.index.by_path.get(path).map(|&at| &self.rows[at])
    }

    /// Each row with the run id `id` (more than one: a sync conflict's copy).
    pub fn with_id(&self, id: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.at_each(self.index.by_id.get(&id))
    }

    /// The first unfinished row with the run id `id`.
    pub fn unfinished_with_id(&self, id: Uuid) -> Option<&SavedRunInfo> {
        self.with_id(id)
            .find(|run| run.standing == Standing::Unfinished)
    }

    /// Whether a run with the id `id` keeps its saved HP after a long rest: it is unfinished
    /// and past Setup.
    pub fn keeps_hp(&self, id: Uuid) -> bool {
        self.with_id(id)
            .any(|run| run.standing == Standing::Unfinished && !run.setup)
    }

    fn at_each<'a>(
        &'a self,
        positions: Option<&'a Vec<usize>>,
    ) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        positions
            .into_iter()
            .flatten()
            .inspect(|_| walked(1))
            .map(|&at| &self.rows[at])
    }
}

/// Whether `row` is the open run's own: the row of its file, read as its fight. Another fight
/// that a sync put at its file stays listed until the run replaces it (Replace is news to the
/// list: `changes`), and a second file with the run's id (a conflict copy) stays listed with
/// the listing's words for it.
pub fn covers(open: &SavedRunInfo, row: &SavedRunInfo) -> bool {
    row.path == open.path && row.id.is_some() && row.id == open.id
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The run rows a walk looked at on this thread (a step of `SavedRuns::iter`, a step through
    /// one entry of the index, the index's own build): a test that a quiet frame walks none, and
    /// that a rebuild walks each row a bounded number of times.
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
pub struct RunsNow<'a> {
    open: Option<SavedRunInfo>,
    rows: &'a SavedRuns,
}

impl<'a> RunsNow<'a> {
    /// `open`: the open run as it is now, if one is open and has a file.
    pub fn new(open: Option<SavedRunInfo>, rows: &'a SavedRuns) -> Self {
        Self { open, rows }
    }

    /// The open run as it is now, if one is open and has a file.
    pub fn open(&self) -> Option<&SavedRunInfo> {
        self.open.as_ref()
    }

    /// Every row of the list, newest first, the open run's own among them.
    pub fn rows(&self) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        self.rows.iter()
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

    /// The first row of an entry of the index that the open run does not stand over and that
    /// `keep` takes.
    fn first_beside(
        &self,
        positions: Option<&'a Vec<usize>>,
        keep: impl Fn(&SavedRunInfo) -> bool,
    ) -> Option<&'a SavedRunInfo> {
        let rows: &'a SavedRuns = self.rows;
        rows.at_each(positions)
            .find(|row| self.open.as_ref().is_none_or(|open| !covers(open, row)) && keep(row))
    }

    /// The newest unfinished row the open run does not stand over: the paused run the rail
    /// offers. With no run open, it is the index's first, and no row is walked.
    pub fn paused(&self) -> Option<&'a SavedRunInfo> {
        let index = &self.rows.index;
        if self.open.is_none() {
            return index.unfinished.first().map(|&at| &self.rows.rows[at]);
        }
        self.first_beside(Some(&index.unfinished), |_| true)
    }

    /// How many runs as they stand are unfinished.
    pub fn unfinished_count(&self) -> usize {
        let open = self.open.as_ref();
        let rows = self.rows.index.unfinished.len();
        let covered = open.is_some_and(|open| {
            self.rows
                .at(&open.path)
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
        self.first_beside(self.rows.index.unfinished_by_source.get(&source), |_| true)
    }

    /// The first unfinished run as they stand of the encounter `id` named `name`: one whose save
    /// names it, or, for a save that names none, one saved under its name exactly. The second
    /// look-up visits only saves that name no encounter, under that exact name.
    pub fn unfinished_for(&self, id: Uuid, name: &str) -> Option<&SavedRunInfo> {
        let named = |run: &SavedRunInfo| run.source.is_none() && run.encounter == name;
        if let Some(open) = self.open.as_ref().filter(|open| {
            open.standing == Standing::Unfinished && (open.source == Some(id) || named(open))
        }) {
            return Some(open);
        }
        let index = &self.rows.index;
        let by_source = self.first_beside(index.unfinished_by_source.get(&id), |_| true);
        let by_name = self.first_beside(index.unsourced_by_encounter.get(name), |_| true);
        let at = |run: &SavedRunInfo| self.rows.index.by_path.get(&run.path).copied();
        match (by_source, by_name) {
            (Some(one), Some(other)) => Some(if at(other) < at(one) { other } else { one }),
            (one, other) => one.or(other),
        }
    }

    /// The unfinished run of a save that names no encounter, saved under `name` (before
    /// ` · saved `): the rows first, newest first, then the open run.
    pub fn unsourced_unfinished(&self, name: &str) -> Option<&SavedRunInfo> {
        self.first_beside(self.rows.index.unsourced_by_name.get(name), |_| true)
            .or_else(|| {
                self.open.as_ref().filter(|open| {
                    open.standing == Standing::Unfinished
                        && open.source.is_none()
                        && saved_name(&open.encounter) == name
                })
            })
    }

    /// Whether another unfinished run, beside the open one, is of the open run's encounter:
    /// the one its save names, or, for a save that names none, the one of its saved name.
    pub fn open_has_twin(&self) -> bool {
        let Some(open) = self.open.as_ref() else {
            return false;
        };
        let index = &self.rows.index;
        let twins = match open.source {
            Some(source) => index.unfinished_by_source.get(&source),
            None => index.unfinished_by_name.get(saved_name(&open.encounter)),
        };
        self.first_beside(twins, |_| true).is_some()
    }

    /// Whether any run as it stands, of any standing, came from the encounter `id` named
    /// `name`: its save names `id`, or, for a save that names none, its encounter's words are
    /// `name` in any ASCII case.
    pub fn any_of(&self, id: Uuid, name: &str) -> bool {
        let of = |run: &SavedRunInfo| {
            run.source == Some(id)
                || (run.source.is_none() && run.encounter.eq_ignore_ascii_case(name))
        };
        let index = &self.rows.index;
        self.open.as_ref().is_some_and(of)
            || self
                .first_beside(index.by_source.get(&id), |_| true)
                .is_some()
            || self
                .first_beside(
                    index.unsourced_by_words.get(&name.to_ascii_lowercase()),
                    |_| true,
                )
                .is_some()
    }

    /// Whether an ended run as it stands came from the encounter `source`: its save names it.
    pub fn ended_of(&self, source: Uuid) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.standing == Standing::Ended && open.source == Some(source))
            || self
                .first_beside(self.rows.index.ended_by_source.get(&source), |_| true)
                .is_some()
    }

    /// Whether an ended run as it stands, of a save that names no encounter, was saved under
    /// `name` (before ` · saved `).
    pub fn ended_unsourced(&self, name: &str) -> bool {
        self.open.as_ref().is_some_and(|open| {
            open.standing == Standing::Ended
                && open.source.is_none()
                && saved_name(&open.encounter) == name
        }) || self
            .first_beside(self.rows.index.ended_unsourced_by_name.get(name), |_| true)
            .is_some()
    }

    /// Whether a file that cannot be read names the encounter `id` named `name`: its save names
    /// `id`, or its encounter's words are `name` in any ASCII case.
    pub fn unreadable_of(&self, id: Uuid, name: &str) -> bool {
        let index = &self.rows.index;
        self.first_beside(index.unreadable_by_source.get(&id), |_| true)
            .is_some()
            || self
                .first_beside(
                    index.unreadable_by_words.get(&name.to_ascii_lowercase()),
                    |_| true,
                )
                .is_some()
    }

    /// The run as it stands at `path`: the open run, if it is there, else the row of that file.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.open
            .as_ref()
            .filter(|open| open.path == path)
            .or_else(|| self.rows.at(path))
    }

    /// The runs as they stand, as one list: the other rows, newest first, then the open run.
    /// What the Session plan and the Timeline hold, made again only when the runs change.
    pub fn as_they_stand(&self) -> SavedRuns {
        SavedRuns::new(self.beside().chain(self.open()).cloned().collect())
    }
}
