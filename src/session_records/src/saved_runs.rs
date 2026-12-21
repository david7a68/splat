//! A campaign's saved runs: the rows of the run folder with their index, and the open run over
//! its own row.
use crate::encounter_run::{FindRunFault, RunFolderFault, SavedRunInfo, Standing};
#[cfg(any(test, feature = "test-support"))]
pub use crate::walks::rows_walked;
use imbl::{HashMap, OrdMap, OrdSet};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// What the last read of a run file found.
pub struct Observation {
    pub campaign: Uuid,
    /// `None` while a later write could have the same stamp.
    pub stamp: Option<crate::stamp::Stamp>,
    pub id: Option<Uuid>,
    pub party: BTreeMap<Uuid, (i64, i64)>,
    pub print: Option<splat_campaign::file_batch::BytesPrint>,
}
pub type Observations = HashMap<PathBuf, Arc<Observation>>;

/// The place of a row: when the run closed, when it was saved, its encounter, its first label
/// and its file.
type Order = Arc<(Reverse<u64>, Reverse<Option<u64>>, String, String, PathBuf)>;

/// The rows, newest first. A clone shares them.
#[derive(Clone, Default)]
pub struct SavedRuns {
    rows: OrdMap<Order, Arc<SavedRunInfo>>,
    unfinished: OrdSet<Order>,
    by_source: HashMap<Uuid, OrdSet<Order>>,
    by_id: HashMap<Uuid, OrdSet<Order>>,
    by_path: HashMap<PathBuf, Order>,
    /// The open run, which stands over the row of its own file.
    open: Option<Arc<SavedRunInfo>>,
    files: Observations,
    fault: Option<RunFolderFault>,
}

fn leave(groups: &mut HashMap<Uuid, OrdSet<Order>>, id: Uuid, key: &Order) {
    if let Some(group) = groups.get_mut(&id) {
        group.remove(key);
        if group.is_empty() {
            groups.remove(&id);
        }
    }
}

impl SavedRuns {
    /// Rows that are in their order already.
    pub fn new(rows: Vec<SavedRunInfo>) -> Self {
        let mut saved = Self::default();
        for (at, row) in rows.into_iter().enumerate() {
            saved.insert(row, u64::MAX - at as u64);
        }
        saved
    }

    pub fn insert(&mut self, row: SavedRunInfo, closed: u64) {
        let key = Arc::new((
            Reverse(closed),
            Reverse(row.saved_at),
            row.encounter.clone(),
            row.label.clone(),
            row.path.clone(),
        ));
        self.by_path.insert(row.path.clone(), key.clone());
        let source = self.by_source.entry(row.source).or_default();
        source.insert(key.clone());
        if let Some(id) = row.id {
            self.by_id.entry(id).or_default().insert(key.clone());
        }
        if row.standing == Standing::Unfinished {
            self.unfinished.insert(key.clone());
        }
        self.rows.insert(key, Arc::new(row));
    }

    pub fn forget(&mut self, path: &Path) {
        self.files.remove(path);
        if let Some(key) = self.by_path.remove(path)
            && let Some(row) = self.rows.remove(&key)
        {
            leave(&mut self.by_source, row.source, &key);
            if let Some(id) = row.id {
                leave(&mut self.by_id, id, &key);
            }
            self.unfinished.remove(&key);
        }
    }

    pub fn observe(&mut self, path: PathBuf, file: Observation) {
        self.files.insert(path, Arc::new(file));
    }

    /// Edit the label that the file gave.
    pub fn relabel(&mut self, path: &Path, edit: impl FnOnce(&mut String)) {
        if let Some(key) = self.by_path.get(path)
            && let Some(row) = self.rows.get_mut(key)
        {
            let label = &mut Arc::make_mut(row).label;
            label.clone_from(&key.3);
            edit(label);
        }
    }

    pub fn latest(&self) -> u64 {
        self.rows.get_min().map_or(0, |(key, _)| key.0.0)
    }

    pub fn failed(fault: RunFolderFault) -> Self {
        Self {
            fault: Some(fault),
            ..Default::default()
        }
    }

    /// The one file of run `id` in the last list.
    pub fn resolve(&self, directory: &Path, id: Uuid) -> Result<PathBuf, FindRunFault> {
        if let Some(fault) = &self.fault {
            return Err(FindRunFault::Folder(fault.clone()));
        }
        let found = self.with_id(id).map(|row| row.path.clone()).collect();
        crate::encounter_run::resolve_run(directory, id, found)
    }

    /// The one file of run `id` in the folder now.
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

    /// The run `id`, unless several files hold it.
    pub fn unique(&self, id: Uuid) -> Option<&SavedRunInfo> {
        let mut rows = self.with_id(id);
        let row = rows.next()?;
        rows.next().is_none().then_some(row)
    }

    pub fn party(&self, id: Uuid) -> Option<&BTreeMap<Uuid, (i64, i64)>> {
        let file = self.files.get(&self.unique(id)?.path)?;
        (file.id == Some(id)).then_some(&file.party)
    }

    pub fn none() -> &'static Self {
        static NONE: std::sync::LazyLock<SavedRuns> = std::sync::LazyLock::new(SavedRuns::default);
        &NONE
    }

    /// The same rows with `open` as the open run.
    pub fn with_open(&self, open: Option<SavedRunInfo>) -> Self {
        Self {
            open: open.map(Arc::new).or_else(|| self.open.clone()),
            ..self.clone()
        }
    }

    pub fn open(&self) -> Option<&SavedRunInfo> {
        self.open.as_deref()
    }

    fn covered(&self, row: &SavedRunInfo) -> bool {
        self.open().is_some_and(|open| open.covers(row))
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.open.is_none()
    }

    pub fn len(&self) -> usize {
        let open = self.open();
        let covered = open.is_some_and(|open| self.covers_a_row(open));
        self.rows.len() + usize::from(open.is_some()) - usize::from(covered)
    }

    fn covers_a_row(&self, open: &SavedRunInfo) -> bool {
        self.on_disk(&open.path)
            .is_some_and(|row| self.covered(row))
    }

    /// Every file's row, the open run's own among them.
    pub fn rows(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.rows.values().map(Arc::as_ref)
    }

    /// Every run as it stands.
    pub fn iter(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let rows = self.rows().filter(|row| !self.covered(row));
        rows.chain(self.open())
    }

    pub fn at(&self, path: &Path) -> Option<&SavedRunInfo> {
        let row = self.on_disk(path).filter(|row| !self.covered(row));
        row.or_else(|| self.open().filter(|open| open.path == path))
    }

    fn on_disk(&self, path: &Path) -> Option<&SavedRunInfo> {
        Some(&self.rows[self.by_path.get(path)?])
    }

    /// The rows at `places` that the open run does not cover.
    fn beside<'a>(
        &'a self,
        places: Option<&'a OrdSet<Order>>,
    ) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        let rows = places.into_iter().flatten().map(|at| &*self.rows[at]);
        rows.filter(|row| !self.covered(row))
    }

    /// Each run with this id: a sync conflict can leave two files.
    pub fn with_id(&self, id: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let open = self.open().filter(|open| open.id == Some(id));
        self.beside(self.by_id.get(&id)).chain(open)
    }

    pub fn unfinished_with_id(&self, id: Uuid) -> Option<&SavedRunInfo> {
        self.with_id(id)
            .find(|run| run.standing == Standing::Unfinished)
    }

    /// Whether the run keeps its saved HP after a long rest: it is unfinished and past Setup.
    pub fn keeps_hp(&self, id: Uuid) -> bool {
        self.with_id(id)
            .any(|run| run.standing == Standing::Unfinished && run.round > 0)
    }

    /// The newest unfinished run that is not open.
    pub fn paused(&self) -> Option<&SavedRunInfo> {
        self.beside(Some(&self.unfinished)).next()
    }

    pub fn unfinished_count(&self) -> usize {
        let unfinished = |run: &SavedRunInfo| run.standing == Standing::Unfinished;
        let open = self.open();
        let covered = open.and_then(|open| self.on_disk(&open.path));
        let covered = covered.is_some_and(|row| unfinished(row) && self.covered(row));
        self.unfinished.len() + usize::from(open.is_some_and(unfinished)) - usize::from(covered)
    }

    /// The runs of encounter `source`, the open one first.
    fn of(&self, source: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let open = self.open().filter(|open| open.source == source);
        open.into_iter()
            .chain(self.beside(self.by_source.get(&source)))
    }

    pub fn unfinished_of(&self, source: Uuid) -> Option<&SavedRunInfo> {
        self.of(source)
            .find(|run| run.standing == Standing::Unfinished)
    }

    /// Whether another unfinished run came from the open run's encounter.
    pub fn open_has_twin(&self) -> bool {
        self.open().is_some_and(|open| {
            self.beside(self.by_source.get(&open.source))
                .any(|run| run.standing == Standing::Unfinished)
        })
    }

    pub fn any_of(&self, source: Uuid) -> bool {
        self.of(source).next().is_some()
    }
}
