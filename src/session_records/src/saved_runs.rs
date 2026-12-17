//! A campaign's saved runs, with where they are, worked out once (issue #1041).
//!
//! [`SavedRuns`] holds the rows one list of the run files gave, newest first, and an index of
//! them. The folder updates just the changed paths. Readers retain their snapshot. A walk
//! of them goes through [`SavedRuns::iter`], which counts each row (`rows_walked`), and every
//! question a page asks of them (a run by its id, an encounter's runs, the runs of a save that
//! names no encounter) is a look-up in the index. [`RunsNow`] puts the open run, the truth of its
//! own file while it is open, over its own row. The Encounters page, the Session plan and the
//! Timeline all hold this value, so none of them can scan the rows once for each encounter or
//! for each frame.
use crate::encounter_run::{FindRunFault, RunFolderFault};
use crate::encounter_run::{SavedRunInfo, Standing};
use imbl::{HashMap, OrdMap, OrdSet};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// File facts shared with the plan. An unsettled stamp cannot establish identity.
pub struct Observation {
    pub campaign: Uuid,
    pub stamp: Option<crate::stamp::Stamp>,
    pub id: Option<Uuid>,
    pub party: BTreeMap<Uuid, (i64, i64)>,
    pub print: Option<splat_campaign::file_batch::BytesPrint>,
}
pub type Observations = HashMap<PathBuf, Arc<Observation>>;

/// The rows of one list of the run files, newest first, with their index.
#[derive(Clone, Default)]
pub struct SavedRuns {
    rows: OrdMap<Order, Arc<SavedRunInfo>>,
    index: Index,
    /// An open fight shadows only its own path and ID. Keep the immutable
    /// disk rows and their positions across changes to this one live row.
    live: Option<Arc<SavedRunInfo>>,
    files: Observations,
    fault: Option<RunFolderFault>,
}

/// All indexes share the order of the disk rows. Inserting a newer save never
/// shifts another row's key. The label here precedes warnings and relative age.
type Order = Arc<(Reverse<u64>, Reverse<Option<u64>>, String, String, PathBuf)>;
type Positions = OrdSet<Order>;
type Groups<K> = HashMap<K, Positions>;

#[derive(Clone, Default)]
struct Index {
    unfinished: Positions,
    all: ByEncounter,
    playing: ByEncounter,
    ended: ByEncounter,
    unfinished_by_name: Groups<String>,
    unsourced_by_name: Groups<String>,
    by_id: Groups<Uuid>,
    by_path: HashMap<PathBuf, Order>,
}

#[derive(Clone, Default)]
struct ByEncounter {
    source: Groups<Uuid>,
    unsourced: Groups<String>,
}

/// Insertion and removal must visit exactly the same buckets.
enum Change<'a> {
    Add(&'a Order),
    Remove(&'a Order),
}

impl Change<'_> {
    fn apply(&self, positions: &mut Positions) {
        match *self {
            Self::Add(key) => {
                positions.insert(key.clone());
            }
            Self::Remove(key) => {
                positions.remove(key);
            }
        }
    }

    fn group<K: Clone + Eq + std::hash::Hash>(&self, groups: &mut Groups<K>, key: K) {
        let positions = groups.entry(key.clone()).or_default();
        self.apply(positions);
        if positions.is_empty() {
            groups.remove(&key);
        }
    }

    fn encounter(
        &self,
        groups: &mut ByEncounter,
        source: Option<Uuid>,
        name: impl FnOnce() -> String,
    ) {
        match source {
            Some(id) => self.group(&mut groups.source, id),
            None => self.group(&mut groups.unsourced, name()),
        }
    }
}

impl Index {
    fn update(&mut self, row: &SavedRunInfo, change: Change<'_>) {
        walked(1);
        if let Some(id) = row.id {
            change.group(&mut self.by_id, id);
        }
        let original = || saved_name(&row.encounter).to_owned();
        change.encounter(&mut self.all, row.source, || {
            row.encounter.to_ascii_lowercase()
        });
        match row.standing {
            Standing::Ended => change.encounter(&mut self.ended, row.source, original),
            Standing::Unfinished => {
                change.apply(&mut self.unfinished);
                change.encounter(&mut self.playing, row.source, || row.encounter.clone());
                change.group(&mut self.unfinished_by_name, original());
                if row.source.is_none() {
                    change.group(&mut self.unsourced_by_name, original());
                }
            }
        }
    }
}

/// The encounter's name as a run saved it: a copy saved under another name keeps the
/// encounter's before ` · saved `.
pub fn saved_name(encounter: &str) -> &str {
    encounter
        .split_once(" · saved ")
        .map_or(encounter, |(name, _)| name)
}

impl SavedRuns {
    /// In-memory callers already supply the order, including ties.
    pub fn new(rows: Vec<SavedRunInfo>) -> Self {
        let mut saved = Self::default();
        for (at, row) in rows.into_iter().enumerate() {
            saved.insert(row, u64::MAX - at as u64);
        }
        saved
    }

    /// A newly read file, before relative age and warnings are added.
    pub fn insert(&mut self, row: SavedRunInfo, closed: u64) {
        let key = Arc::new((
            Reverse(closed),
            Reverse(row.saved_at),
            row.encounter.clone(),
            row.label.clone(),
            row.path.clone(),
        ));
        self.index
            .by_path
            .entry(row.path.clone())
            .or_insert_with(|| key.clone());
        self.index.update(&row, Change::Add(&key));
        self.rows.insert(key, Arc::new(row));
    }

    pub fn forget(&mut self, path: &Path) {
        self.files.remove(path);
        if let Some(key) = self.index.by_path.remove(path)
            && let Some(row) = self.rows.remove(&key)
        {
            self.index.update(&row, Change::Remove(&key));
        }
    }

    pub fn observe(&mut self, path: PathBuf, file: Observation) {
        walked(1);
        self.files.insert(path, Arc::new(file));
    }

    /// Restore the base label each time. The display words never change the sort key.
    pub fn relabel(&mut self, path: &Path, edit: impl FnOnce(&mut String)) {
        if let Some(key) = self.index.by_path.get(path)
            && let Some(row) = self.rows.get_mut(key)
        {
            walked(1);
            let label = &mut Arc::make_mut(row).label;
            label.clone_from(&key.3);
            edit(label);
        }
    }

    pub fn latest(&self) -> u64 {
        self.rows.get_min().map_or(0, |(key, _)| key.0.0)
    }

    pub fn unfinished_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.index
            .unfinished
            .iter()
            .inspect(|_| walked(1))
            .map(|key| &key.4)
    }

    pub fn failed(fault: RunFolderFault) -> Self {
        Self {
            fault: Some(fault),
            ..Default::default()
        }
    }

    /// Resolve the last list without touching disk. A duplicate has no winner.
    pub fn resolve(&self, directory: &Path, id: Uuid) -> Result<PathBuf, FindRunFault> {
        if let Some(fault) = &self.fault {
            return Err(FindRunFault::Folder(fault.clone()));
        }
        crate::encounter_run::resolve_run(
            directory,
            id,
            self.with_id(id).map(|row| row.path.clone()).collect(),
        )
    }

    /// Recheck uniqueness at the action. The caller must still check the chosen bytes.
    pub fn recheck(
        &self,
        directory: &Path,
        campaign: Uuid,
        id: Uuid,
    ) -> Result<PathBuf, FindRunFault> {
        crate::encounter_run::check_run(directory, campaign, id, &self.files)
    }

    pub fn observed_file(&self, path: &Path) -> Option<&Observation> {
        self.files.get(path).map(Arc::as_ref)
    }

    pub fn party(&self, id: Uuid) -> Option<&BTreeMap<Uuid, (i64, i64)>> {
        let mut rows = self.with_id(id);
        let row = rows.next()?;
        if rows.next().is_some() {
            return None;
        }
        Some(
            &self
                .files
                .get(&row.path)
                .filter(|file| file.id == Some(id))?
                .party,
        )
    }

    /// No runs: what a page holds before the runs are read.
    pub fn none() -> &'static Self {
        static NONE: std::sync::LazyLock<SavedRuns> = std::sync::LazyLock::new(SavedRuns::default);
        &NONE
    }

    /// The list found no run file (a file of any standing, readable or not).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.live.is_none()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
            + usize::from(self.live.as_ref().is_some_and(|live| {
                self.on_disk(&live.path)
                    .is_none_or(|row| !covers(live, row))
            }))
    }

    /// Every row, newest first: a walk, and each row it passes is counted.
    pub fn iter(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.disk_rows()
            .filter(|row| self.live.as_ref().is_none_or(|live| !covers(live, row)))
            .chain(self.live.as_deref().into_iter().inspect(|_| walked(1)))
    }

    fn disk_rows(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.rows.values().map(Arc::as_ref).inspect(|_| walked(1))
    }

    /// The row read from the file at `path`, as the list found it: what a delete of that file
    /// checks against.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        let live = self.live.as_deref().filter(|live| live.path == path);
        self.on_disk(path)
            .filter(|row| live.is_none_or(|open| !covers(open, row)))
            .or(live)
    }

    fn on_disk(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.index
            .by_path
            .get(path)
            .map(|at| self.rows[at].as_ref())
    }

    /// Each row with the run id `id` (more than one: a sync conflict's copy).
    pub fn with_id(&self, id: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let live = self.live.as_deref().filter(|live| live.id == Some(id));
        self.at_each(self.index.by_id.get(&id))
            .filter(move |row| live.is_none_or(|open| !covers(open, row)))
            .chain(live)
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
        positions: Option<&'a Positions>,
    ) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        positions
            .into_iter()
            .flatten()
            .inspect(|_| walked(1))
            .map(|at| self.rows[at].as_ref())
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
    /// one entry of the index, an insertion, removal, observation or label update): a test that a quiet frame walks none, and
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
    ROWS_WALKED.get()
}

/// The saved runs with the open run over its own row.
pub struct RunsNow<'a> {
    open: Option<SavedRunInfo>,
    rows: &'a SavedRuns,
}

impl<'a> RunsNow<'a> {
    /// `open`: the open run as it is now, if one is open and has a file.
    pub fn new(open: Option<SavedRunInfo>, rows: &'a SavedRuns) -> Self {
        Self {
            open: open.or_else(|| rows.live.as_deref().cloned()),
            rows,
        }
    }

    /// The open run as it is now, if one is open and has a file.
    pub fn open(&self) -> Option<&SavedRunInfo> {
        self.open.as_ref()
    }

    /// Every row of the list, newest first, the open run's own among them.
    pub fn rows(&self) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        self.rows.disk_rows()
    }

    /// The rows the open run does not stand over: the other fights, as their files have them.
    pub fn beside(&self) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        let open: Option<SavedRunInfo> = self.open.clone();
        self.rows
            .disk_rows()
            .filter(move |row| open.as_ref().is_none_or(|open| !covers(open, row)))
    }

    /// Every run as it stands: the open run first, then the others.
    pub fn all(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.open.iter().chain(self.beside())
    }

    /// The first row of an entry of the index that the open run does not stand over.
    fn first_beside(&self, positions: Option<&'a Positions>) -> Option<&'a SavedRunInfo> {
        let rows: &'a SavedRuns = self.rows;
        rows.at_each(positions)
            .find(|row| self.open.as_ref().is_none_or(|open| !covers(open, row)))
    }

    /// The newest unfinished row the open run does not stand over: the paused run the DM
    /// screen offers. With no run open, it is the index's first, and no row is walked.
    pub fn paused(&self) -> Option<&'a SavedRunInfo> {
        let index = &self.rows.index;
        if self.open.is_none() {
            return index
                .unfinished
                .get_min()
                .map(|at| self.rows.rows[at].as_ref());
        }
        self.first_beside(Some(&index.unfinished))
    }

    /// How many runs as they stand are unfinished.
    pub fn unfinished_count(&self) -> usize {
        let open = self.open.as_ref();
        let rows = self.rows.index.unfinished.len();
        let covered = open.is_some_and(|open| {
            self.rows
                .on_disk(&open.path)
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
        self.first_beside(self.rows.index.playing.source.get(&source))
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
        let by_source = self.first_beside(index.playing.source.get(&id));
        let by_name = self.first_beside(index.playing.unsourced.get(name));
        let at = |run: &SavedRunInfo| self.rows.index.by_path.get(&run.path);
        match (by_source, by_name) {
            (Some(one), Some(other)) => Some(if at(other) < at(one) { other } else { one }),
            (one, other) => one.or(other),
        }
    }

    /// The unfinished run of a save that names no encounter, saved under `name` (before
    /// ` · saved `): the rows first, newest first, then the open run.
    pub fn unsourced_unfinished(&self, name: &str) -> Option<&SavedRunInfo> {
        self.first_beside(self.rows.index.unsourced_by_name.get(name))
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
            Some(source) => index.playing.source.get(&source),
            None => index.unfinished_by_name.get(saved_name(&open.encounter)),
        };
        self.first_beside(twins).is_some()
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
            || self.first_beside(index.all.source.get(&id)).is_some()
            || self
                .first_beside(index.all.unsourced.get(&name.to_ascii_lowercase()))
                .is_some()
    }

    /// Whether an ended run as it stands came from the encounter `source`: its save names it.
    pub fn ended_of(&self, source: Uuid) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.standing == Standing::Ended && open.source == Some(source))
            || self
                .first_beside(self.rows.index.ended.source.get(&source))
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
            .first_beside(self.rows.index.ended.unsourced.get(name))
            .is_some()
    }

    /// The run as it stands at `path`: the open run, if it is there, else the row of that file.
    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        self.open
            .as_ref()
            .filter(|open| open.path == path)
            .or_else(|| self.rows.on_disk(path))
    }

    /// The runs as they stand, as one list: the other rows, newest first, then the open run.
    /// What the Session plan and the Timeline hold, made again only when the runs change.
    pub fn as_they_stand(&self) -> SavedRuns {
        SavedRuns {
            live: self.open.clone().map(Arc::new),
            ..self.rows.clone()
        }
    }
}
