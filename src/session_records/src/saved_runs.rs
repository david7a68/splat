//! A campaign's saved runs: the rows of the run folder with their index, and the open run over
//! its own row.
use crate::encounter_run::{FindRunFault, RunFolderFault, SavedRunInfo, Standing};
use imbl::{HashMap, OrdMap, OrdSet};
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// The HP and temporary HP of the players in a saved run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedParty {
    pub hp: BTreeMap<Uuid, (i64, i64)>,
    /// The lines of its log. None after the end: a line that comes later is no play.
    pub played: Option<usize>,
    /// A setup knows what gave the party HP up to this order.
    pub order: u64,
}

pub struct Observation {
    pub campaign: Uuid,
    pub stamp: Option<crate::stamp::Stamp>,
    pub id: Option<Uuid>,
    pub party: SavedParty,
    pub print: Option<splat_campaign::file_batch::Print>,
}

type Order = Arc<(Reverse<u64>, Reverse<Option<u64>>, String, String, PathBuf)>;

#[derive(Clone, Default)]
pub struct SavedRuns {
    rows: OrdMap<Order, Arc<SavedRunInfo>>,
    unfinished: OrdSet<Order>,
    by_source: HashMap<(Uuid, bool), OrdSet<Order>>,
    by_plan: HashMap<Uuid, OrdSet<Order>>,
    by_id: HashMap<Uuid, OrdSet<Order>>,
    by_path: HashMap<PathBuf, Order>,
    open: Option<Arc<SavedRunInfo>>,
    files: HashMap<PathBuf, Arc<Observation>>,
    root: Arc<PathBuf>,
    fault: Option<RunFolderFault>,
}

fn leave<K: Hash + Eq + Copy>(groups: &mut HashMap<K, OrdSet<Order>>, id: K, key: &Order) {
    if let Some(group) = groups.get_mut(&id) {
        group.remove(key);
        if group.is_empty() {
            groups.remove(&id);
        }
    }
}

impl SavedRuns {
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
        let unfinished = row.standing == Standing::Unfinished;
        let source = self.by_source.entry((row.source, unfinished)).or_default();
        source.insert(key.clone());
        if let Some(id) = row.id {
            self.by_id.entry(id).or_default().insert(key.clone());
        }
        if unfinished {
            self.unfinished.insert(key.clone());
            if let Some(place) = row.planned_line() {
                self.by_plan
                    .entry(place.session)
                    .or_default()
                    .insert(key.clone());
            }
        }
        self.rows.insert(key, Arc::new(row));
    }

    pub fn forget(&mut self, path: &Path) {
        self.files.remove(path);
        if let Some(key) = self.by_path.remove(path)
            && let Some(row) = self.rows.remove(&key)
        {
            let unfinished = row.standing == Standing::Unfinished;
            leave(&mut self.by_source, (row.source, unfinished), &key);
            if let Some(place) = row.planned_line() {
                leave(&mut self.by_plan, place.session, &key);
            }
            if let Some(id) = row.id {
                leave(&mut self.by_id, id, &key);
            }
            self.unfinished.remove(&key);
        }
    }

    pub fn observe(&mut self, path: PathBuf, file: Observation) {
        self.files.insert(path, Arc::new(file));
    }

    pub fn set_root(&mut self, root: &Path) {
        self.root = Arc::new(root.to_owned());
    }

    pub fn display_path(&self, path: &Path) -> String {
        path.strip_prefix(&*self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    pub fn duplicate_on_disk(&self, id: Uuid) -> bool {
        self.by_id.get(&id).is_some_and(|files| files.len() > 1)
    }

    pub fn duplicate_reason(&self, id: Uuid) -> Option<&'static str> {
        self.duplicate_on_disk(id)
            .then_some(crate::encounter_run::KEEP_ONE_SAVE)
    }

    pub fn duplicate_prefix(&self, id: Uuid, path: &Path) -> Option<String> {
        if !self.duplicate_on_disk(id) {
            return None;
        }
        let files = if self.by_id[&id].len() == 2 {
            "Two files"
        } else {
            "Several files"
        };
        Some(format!(
            "{files} have this fight: {} · ",
            self.display_path(path)
        ))
    }

    pub fn relabel(&mut self, path: &Path, edit: impl FnOnce(&mut String)) {
        if let Some(key) = self.by_path.get(path)
            && let Some(row) = self.rows.get_mut(key)
        {
            let label = &mut Arc::make_mut(row).label;
            label.clone_from(&key.3);
            edit(label);
        }
    }

    pub fn party_order(&self) -> u64 {
        let orders = self.files.values().map(|file| file.party.order);
        orders.max().unwrap_or(0)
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

    pub fn resolve(&self, directory: &Path, id: Uuid) -> Result<PathBuf, FindRunFault> {
        if let Some(fault) = &self.fault {
            return Err(FindRunFault::Folder(fault.clone()));
        }
        let found = self.with_id(id).map(|row| row.path.clone()).collect();
        crate::encounter_run::resolve_run(directory, id, found, self)
    }

    pub fn observed_file(&self, path: &Path) -> Option<&Observation> {
        self.files.get(path).map(Arc::as_ref)
    }

    pub fn unique(&self, id: Uuid) -> Option<&SavedRunInfo> {
        let mut rows = self.with_id(id);
        let row = rows.next()?;
        rows.next().is_none().then_some(row)
    }

    pub fn party(&self, id: Uuid) -> Option<&SavedParty> {
        let file = self.files.get(&self.unique(id)?.path)?;
        (file.id == Some(id)).then_some(&file.party)
    }

    pub fn none() -> &'static Self {
        static NONE: std::sync::LazyLock<SavedRuns> = std::sync::LazyLock::new(SavedRuns::default);
        &NONE
    }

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
        self.iter().count()
    }

    pub fn rows(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.rows.values().map(Arc::as_ref)
    }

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

    fn beside<'a>(
        &'a self,
        places: Option<&'a OrdSet<Order>>,
    ) -> impl Iterator<Item = &'a SavedRunInfo> + 'a {
        let rows = places.into_iter().flatten().map(|at| &*self.rows[at]);
        rows.filter(|row| !self.covered(row))
    }

    pub fn with_id(&self, id: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let open = self.open().filter(|open| open.id == Some(id));
        self.beside(self.by_id.get(&id)).chain(open)
    }

    pub fn unfinished_with_id(&self, id: Uuid) -> Option<&SavedRunInfo> {
        self.with_id(id)
            .find(|run| run.standing == Standing::Unfinished)
    }

    pub fn keeps_hp(&self, id: Uuid) -> bool {
        self.with_id(id)
            .any(|run| run.standing == Standing::Unfinished && run.round > 0)
    }

    /// The fights that wait, the latest one first.
    pub fn paused(&self) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        self.beside(Some(&self.unfinished))
    }

    fn of(&self, source: Uuid, unfinished: bool) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let standing = move |open: &&SavedRunInfo| {
            open.source == source && (open.standing == Standing::Unfinished) == unfinished
        };
        let rows = self.beside(self.by_source.get(&(source, unfinished)));
        self.open().filter(standing).into_iter().chain(rows)
    }

    pub fn unfinished_of(&self, source: Uuid) -> Option<&SavedRunInfo> {
        self.of(source, true).next()
    }

    /// Fights and setups still using this plan. The open run comes before the paused ones.
    pub fn unfinished_from_plan(&self, session: Uuid) -> impl Iterator<Item = &SavedRunInfo> + '_ {
        let open = self.open().filter(|run| {
            let owner = run.planned_line().map(|place| place.session);
            run.standing == Standing::Unfinished && owner == Some(session)
        });
        open.into_iter()
            .chain(self.beside(self.by_plan.get(&session)))
    }

    pub fn open_has_twin(&self) -> bool {
        self.open().is_some_and(|open| {
            let runs = self.by_source.get(&(open.source, true));
            self.beside(runs).next().is_some()
        })
    }

    pub fn any_of(&self, source: Uuid) -> bool {
        let mut runs = self.of(source, true).chain(self.of(source, false));
        runs.next().is_some()
    }
}
