//! The run list and Pause share each file's last read. An editor or sync
//! tool can replace any file, so check metadata at the action. Never use
//! this cache to authorize a write, Delete, or Undo.
use super::{RunFile, RunFolder, RunFolderFault, SavedRunInfo, Standing, UnreadRunFile};
use splat_session_records::{
    saved_runs::{Observation, Observations},
    stamp::Stamp,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use uuid::Uuid;

type Order = (Reverse<u64>, Reverse<Option<u64>>, String, String, PathBuf);

/// One owner for the loaded campaign. The live fight borrows the same index
/// for close order and recovery copies. Nothing holds the lock during a write.
#[derive(Default, Clone)]
pub(crate) struct RunIndex(Arc<std::sync::Mutex<Files>>);

impl RunIndex {
    pub(crate) fn files(&self) -> std::sync::MutexGuard<'_, Files> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Default)]
pub(crate) struct Files {
    changed: bool,
    owner: Option<(Uuid, PathBuf)>,
    folder_checked: bool,
    rows: HashMap<PathBuf, Row>,
    order: BTreeSet<Order>,
    identities: HashMap<Uuid, BTreeSet<PathBuf>>,
    unread: BTreeMap<PathBuf, (Option<Stamp>, UnreadRunFile)>,
    #[cfg(test)]
    reads: usize,
}

struct Row {
    info: SavedRunInfo,
    order: Order,
    copy: u64,
    original: Option<Uuid>,
    file: Arc<Observation>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static WORK: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
}

/// Folder scans, file stats, body attempts and ordered row insertions on this thread.
#[cfg(any(test, feature = "test-support"))]
pub fn folder_work() -> [usize; 4] {
    WORK.get()
}

fn count(_at: usize) {
    #[cfg(any(test, feature = "test-support"))]
    {
        let mut work = WORK.get();
        work[_at] += 1;
        WORK.set(work);
    }
}

pub(super) fn append_age(label: &mut String, saved_at: Option<u64>) {
    if let Some(at) = saved_at {
        let age = crate::party::fetch_age(crate::hermetic::now().saturating_sub(at));
        label.push_str(&format!(" · Saved {age}"));
    }
}

impl Files {
    fn refresh(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        now: SystemTime,
    ) -> Result<(), RunFolderFault> {
        self.folder_checked = false;
        count(0);
        let entries = RunFolderFault::read(directory)?;
        if !self.owns(directory, campaign) {
            *self = Self {
                owner: Some((campaign, directory.to_owned())),
                changed: true,
                ..Default::default()
            };
        }
        let mut present = std::collections::HashSet::new();
        for file in entries {
            let file = file.map_err(|error| RunFolderFault::unreadable(directory, &error))?;
            let path = file.path();
            if !path.extension().is_some_and(|ext| ext == "json") {
                continue;
            }
            self.update(&path, campaign, now);
            present.insert(path);
        }
        let gone: Vec<_> = self
            .rows
            .keys()
            .filter(|path| !present.contains(*path))
            .cloned()
            .collect();
        for path in gone {
            self.remove(&path);
        }
        let unread = self.unread.len();
        self.unread.retain(|path, _| present.contains(path));
        self.changed |= self.unread.len() != unread;
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.owner.is_none()
    }

    fn owns(&self, directory: &Path, campaign: Uuid) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|(id, path)| *id == campaign && path == directory)
    }

    fn remove(&mut self, path: &Path) {
        self.changed |= self.unread.remove(path).is_some();
        if let Some(row) = self.rows.remove(path) {
            self.changed = true;
            self.order.remove(&row.order);
            if let Some(id) = row.info.id
                && let Some(paths) = self.identities.get_mut(&id)
            {
                paths.remove(path);
                if paths.is_empty() {
                    self.identities.remove(&id);
                }
            }
        }
    }

    fn update(&mut self, path: &Path, campaign: Uuid, now: SystemTime) {
        count(1);
        let meta = std::fs::symlink_metadata(path);
        if meta.as_ref().is_ok_and(|meta| !meta.is_file()) {
            if self
                .unread
                .get(path)
                .is_some_and(|(_, file)| file.cause == super::UnreadCause::NotAFile)
            {
                return;
            }
            self.remove(path);
            let file = UnreadRunFile::new(
                path,
                super::UnreadCause::NotAFile,
                "This is not a regular file.",
            );
            self.unread.insert(path.to_owned(), (None, file));
            self.changed = true;
            return;
        }
        if meta
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            self.remove(path);
            return;
        }
        let meta = meta.ok();
        let stamp = meta.as_ref().map(Stamp::of);
        let kept = self
            .rows
            .get(path)
            .and_then(|row| row.file.stamp)
            .or_else(|| self.unread.get(path).and_then(|(stamp, _)| *stamp));
        if stamp.is_some() && kept == stamp {
            return;
        }
        self.remove(path);
        self.changed = true;
        count(2);
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let stamp = stamp.filter(|stamp| stamp.settled(now));
        match RunFile::read(path, campaign) {
            RunFile::Read(run) => {
                let path = path.to_owned();
                let mut info = run.info(path.clone(), None, true);
                info.saved_at = meta.as_ref().and_then(crate::hermetic::modified_time);
                let order = (
                    Reverse(run.recovery.closed_order),
                    Reverse(info.saved_at),
                    info.encounter.clone(),
                    info.label.clone(),
                    path.clone(),
                );
                let file = Arc::new(Observation {
                    campaign,
                    stamp,
                    id: Some(run.id),
                    party: splat_campaign::encounter_run::party_hp(run.state()),
                    print: run
                        .fight
                        .storage()
                        .and_then(|store| store.baseline())
                        .map(|bytes| crate::file_batch::BytesPrint::of(bytes)),
                });
                self.identities
                    .entry(run.id)
                    .or_default()
                    .insert(path.clone());
                count(3);
                self.order.insert(order.clone());
                self.rows.insert(
                    path,
                    Row {
                        info,
                        order,
                        file,
                        copy: run.recovery.number(&run.name),
                        original: run.recovery.copied_from,
                    },
                );
            }
            RunFile::Unread(file) => {
                let stamp = if file.cause == super::UnreadCause::Open {
                    None
                } else {
                    stamp
                };
                self.unread.insert(path.to_owned(), (stamp, file));
            }
        }
    }

    pub(crate) fn observations(&self) -> Arc<Observations> {
        let mut files: Observations = self
            .rows
            .iter()
            .map(|(path, row)| (path.clone(), row.file.clone()))
            .collect();
        if let Some((campaign, _)) = self.owner {
            files.extend(self.unread.iter().map(|(path, (stamp, _))| {
                (
                    path.clone(),
                    Arc::new(Observation {
                        campaign,
                        stamp: *stamp,
                        id: None,
                        party: Default::default(),
                        print: None,
                    }),
                )
            }));
        }
        Arc::new(files)
    }

    pub(super) fn latest(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        self.folder_checked = true;
        Ok(self.order.first().map_or(0, |key| key.0.0))
    }

    pub(super) fn next_copy(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        encounter: &str,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        self.folder_checked = true;
        Ok(self
            .rows
            .values()
            .filter(|row| row.info.encounter == encounter)
            .map(|row| row.copy)
            .max()
            .unwrap_or(0)
            .saturating_add(1))
    }

    pub(crate) fn list(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<RunFolder, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok(self.folder())
    }

    /// Pause or Copy just checked the folder for the latest order or copy number.
    /// Only its own save stands between that scan and this publication.
    pub(crate) fn after_write(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        path: &Path,
    ) -> Result<RunFolder, RunFolderFault> {
        if !std::mem::take(&mut self.folder_checked)
            || !self.owns(directory, campaign)
            || path.parent() != Some(directory)
        {
            return self.list(directory, campaign);
        }
        self.update(path, campaign, SystemTime::now());
        Ok(self.folder())
    }

    pub(crate) fn changes(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        recover: bool,
    ) -> Result<Option<RunFolder>, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok((recover || self.changed).then(|| self.folder()))
    }

    fn folder(&mut self) -> RunFolder {
        self.changed = false;
        let unread = self.unread.values().map(|(_, file)| file.clone()).collect();
        let mut runs = Vec::with_capacity(self.rows.len());
        let mut changed_elsewhere = BTreeSet::new();
        for key in &self.order {
            let row = &self.rows[&key.4];
            if let Some(original) = row.original {
                changed_elsewhere.insert(original);
            }
            let mut info = row.info.clone();
            append_age(&mut info.label, info.saved_at);
            runs.push(info);
        }
        let after_copy = |run: &SavedRunInfo| {
            self.rows
                .get(&run.path)
                .map(|row| &row.copy)
                .filter(|number| **number > 0)
                .map_or(0, |number| format!("Copy {number} · ").len())
        };
        for run in &mut runs {
            if run.id.is_some_and(|id| changed_elsewhere.contains(&id)) {
                run.label.insert_str(
                    after_copy(run),
                    &format!(
                        "{} · ",
                        crate::design::save_row::SaveWord::ChangedOnDisk.words()
                    ),
                );
            }
        }
        for run in &mut runs {
            if let Some(paths) = run
                .id
                .and_then(|id| self.identities.get(&id))
                .filter(|paths| paths.len() > 1)
            {
                run.label = format!(
                    "Duplicate identity: {} · {}",
                    paths
                        .iter()
                        .take(2)
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    run.label
                );
            }
        }
        let all_recent = runs
            .iter()
            .filter(|run| run.standing == Standing::Unfinished)
            .all(|run| run.label.contains(" · Saved just now"));
        if all_recent {
            for run in &mut runs {
                if run.standing == Standing::Unfinished {
                    run.label = run.label.replace(" · Saved just now", "");
                }
            }
        }
        RunFolder { runs, unread }
    }
}

#[cfg(test)]
#[test]
fn closing_a_fight_rereads_only_new_or_changed_files() {
    use splat_campaign::file_batch::outside;
    use std::time::Duration;

    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let campaign = Uuid::new_v4();
    let mut run = super::tests::started_run_in(directory, campaign);
    let mut saved =
        splat_campaign::encounter_run::read_saved(run.path().unwrap(), campaign).unwrap();
    for n in 1..=2000 {
        saved.id = Uuid::from_u128(n);
        outside::write(
            directory.join(format!("{n}.json")),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
    }
    outside::write(directory.join("unknown.json"), b"{").unwrap();
    // Prime the index one file-system tick after the writes, without sleeping.
    let later = SystemTime::now() + Duration::from_secs(60);
    run.run_index
        .files()
        .refresh(directory, campaign, later)
        .unwrap();
    run.run_index.files().reads = 0;
    saved.recovery.closed_order = 5000;
    outside::write(
        directory.join("2000.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let before = folder_work();
    run.try_close_run().unwrap();
    let path = run.path().unwrap().to_owned();
    let listed = run
        .run_index
        .files()
        .after_write(directory, campaign, &path)
        .unwrap();
    let after = folder_work();
    let work: [usize; 4] = std::array::from_fn(|i| after[i] - before[i]);
    assert_eq!(
        work,
        [1, 2003, 2, 2],
        "Pause scans once and updates two rows"
    );
    assert_eq!(listed.unread.len(), 1, "the malformed file stays visible");
    assert_eq!(
        (
            listed.runs.len(),
            run.recovery.closed_order,
            listed.runs[0].id,
            listed.runs[1].id
        ),
        (2001, 5001, Some(run.id), Some(saved.id))
    );
    // Keep the original upper bound on attempts as well as the work breakdown.
    let reads = run.run_index.files().reads;
    assert!(reads <= 3, "{reads} file reads");

    let rows = splat_session_records::saved_runs::SavedRuns::new(listed.runs)
        .observed(run.run_index.files().observations(), None);
    let live = run.live_info();
    let before = splat_session_records::saved_runs::rows_walked();
    let current = splat_session_records::saved_runs::RunsNow::new(live, &rows).as_they_stand();
    assert_eq!(
        splat_session_records::saved_runs::rows_walked(),
        before,
        "a live row shares the disk index"
    );
    assert_eq!(
        current.with_id(run.id).count(),
        1,
        "the live fight covers only its own save"
    );
    let before = splat_campaign::encounter_run::body_reads();
    for _ in 0..3 {
        for id in [run.id, saved.id, Uuid::from_u128(1)] {
            rows.resolve(directory, id).unwrap();
            rows.party(id).unwrap();
        }
    }
    assert_eq!(
        splat_campaign::encounter_run::body_reads(),
        before,
        "three fights use the index at 2001 saves"
    );
    // A sync can replace a file in the same clock tick with one of the same size.
    let path = directory.join("2000.json");
    saved.id = Uuid::from_u128(1999);
    outside::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert!(
        rows.recheck(directory, campaign, saved.id).is_err(),
        "recheck unsettled bytes before acting"
    );
    // A directory named like a save stays in the warning list without forcing
    // all the fight rows to be published again on each window activation.
    std::fs::create_dir(directory.join("backup.json")).unwrap();
    let mut files = run.run_index.files();
    files.refresh(directory, campaign, later).unwrap();
    files.folder();
    assert!(
        files.changes(directory, campaign, false).unwrap().is_none(),
        "a known directory keeps the same warning and fight list"
    );
}
