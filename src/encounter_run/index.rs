//! The run list and Pause share each file's last read. An editor or sync
//! tool can replace any file, so check metadata at the action. Never use
//! this cache to authorize a write, Delete, or Undo.
use super::{RunFile, RunFolder, RunFolderFault, Standing, UnreadRunFile};
use splat_session_records::{saved_runs::Observation, stamp::Stamp};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};
use uuid::Uuid;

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
    listing: RunFolder,
    paths: HashSet<PathBuf>,
    rows: HashMap<PathBuf, Row>,
    identities: HashMap<Uuid, Claims>,
    // Several edits in a scan can change the same warning. Publish only
    // the final state of each affected identity and age.
    warnings: HashSet<Uuid>,
    labels: HashSet<PathBuf>,
    older: usize,
    show_recent: bool,
    clock: u64,
    #[cfg(test)]
    reads: usize,
}

#[derive(Default)]
struct Claims {
    paths: BTreeSet<PathBuf>,
    copies: usize,
    duplicate: Option<String>,
    changed_on_disk: bool,
}

impl Claims {
    // A third claimant can change without changing which two paths the
    // warning names. A second recovery copy leaves the same warning too.
    fn update_warning(&mut self) -> bool {
        let mut paths = self.paths.iter();
        let duplicate = paths
            .next()
            .zip(paths.next())
            .map(|(a, b)| format!("Duplicate identity: {}, {} · ", a.display(), b.display()));
        let changed = self.duplicate != duplicate || self.changed_on_disk != (self.copies != 0);
        self.duplicate = duplicate;
        self.changed_on_disk = self.copies != 0;
        changed
    }
}

struct Row {
    id: Uuid,
    copy: u64,
    original: Option<Uuid>,
    saved_at: Option<u64>,
    unfinished: bool,
    next_age: Option<u64>,
}

impl Row {
    fn older(&self) -> bool {
        self.unfinished && self.next_age != Some(60)
    }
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

pub(super) fn append_age(label: &mut String, saved_at: Option<u64>, now: u64) {
    if let Some(at) = saved_at {
        let age = crate::party::fetch_age(now.saturating_sub(at));
        label.push_str(&format!(" · Saved {age}"));
    }
}

impl Files {
    pub(crate) fn refresh(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        now: SystemTime,
    ) -> Result<(), RunFolderFault> {
        self.scan(directory, campaign, now, None).map(|_| ())
    }

    fn scan(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        now: SystemTime,
        copy_for: Option<&str>,
    ) -> Result<u64, RunFolderFault> {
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
        let mut present = HashSet::with_capacity(self.paths.len());
        let mut copy = 0;
        self.clock = crate::hermetic::now();
        for file in entries {
            let path = match file {
                Ok(file) => file.path(),
                Err(error) => {
                    self.paths.extend(present);
                    return Err(RunFolderFault::unreadable(directory, &error));
                }
            };
            if !path.extension().is_some_and(|ext| ext == "json") {
                continue;
            }
            self.update(&path, campaign, now);
            if let Some(row) = self.rows.get_mut(&path) {
                // Check the age bucket during the required metadata pass.
                // Only format a label if its actual words can change.
                let age = row
                    .saved_at
                    .map(|at| super::next_age(self.clock.saturating_sub(at)));
                if row.next_age != age {
                    self.older -= usize::from(row.older());
                    row.next_age = age;
                    self.older += usize::from(row.older());
                    self.labels.insert(path.clone());
                }
                if row.copy > copy
                    && copy_for.is_some_and(|name| {
                        self.listing
                            .runs
                            .at(&path)
                            .is_some_and(|run| run.encounter == name)
                    })
                {
                    copy = row.copy;
                }
            }
            self.paths.remove(&path);
            present.insert(path);
        }
        // Anything left was not seen. A failed scan above keeps both sets.
        for path in std::mem::replace(&mut self.paths, present) {
            self.remove(&path);
        }
        Ok(copy)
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
        self.changed |= self.listing.unread.remove(path).is_some();
        self.listing.runs.forget(path);
        if let Some(row) = self.rows.remove(path) {
            self.changed = true;
            self.older -= usize::from(row.older());
            self.warnings.insert(row.id);
            if let Some(claims) = self.identities.get_mut(&row.id) {
                claims.paths.remove(path);
            }
            if let Some(original) = row.original
                && let Some(claims) = self.identities.get_mut(&original)
            {
                claims.copies -= 1;
                self.warnings.insert(original);
            }
        }
    }

    fn unread(&mut self, campaign: Uuid, stamp: Option<Stamp>, file: UnreadRunFile) {
        let path = file.path.to_path_buf();
        self.listing.runs.observe(
            path.clone(),
            Observation {
                campaign,
                stamp,
                id: None,
                party: Default::default(),
                print: None,
            },
        );
        self.listing.unread.insert(path, file);
        self.changed = true;
    }

    fn update(&mut self, path: &Path, campaign: Uuid, now: SystemTime) {
        count(1);
        let meta = std::fs::symlink_metadata(path);
        if meta.as_ref().is_ok_and(|meta| !meta.is_file()) {
            if self
                .listing
                .unread
                .get(path)
                .is_some_and(|file| file.cause == super::UnreadCause::NotAFile)
            {
                return;
            }
            self.remove(path);
            let file = UnreadRunFile::new(
                path,
                super::UnreadCause::NotAFile,
                "This is not a regular file.",
            );
            self.unread(campaign, None, file);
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
            .listing
            .runs
            .observed_file(path)
            .and_then(|file| file.stamp);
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
                self.listing.runs.observe(
                    path.clone(),
                    Observation {
                        campaign,
                        stamp,
                        id: Some(run.id),
                        party: splat_campaign::encounter_run::party_hp(run.state()),
                        print: run
                            .fight
                            .storage()
                            .and_then(|store| store.baseline())
                            .map(|bytes| crate::file_batch::BytesPrint::of(bytes)),
                    },
                );
                self.labels.insert(path.clone());
                self.identities
                    .entry(run.id)
                    .or_default()
                    .paths
                    .insert(path.clone());
                self.warnings.insert(run.id);
                if let Some(original) = run.recovery.copied_from {
                    self.identities.entry(original).or_default().copies += 1;
                    self.warnings.insert(original);
                }
                let row = Row {
                    id: run.id,
                    copy: run.recovery.number(&run.name),
                    original: run.recovery.copied_from,
                    saved_at: info.saved_at,
                    unfinished: info.standing == Standing::Unfinished,
                    next_age: info
                        .saved_at
                        .map(|at| super::next_age(self.clock.saturating_sub(at))),
                };
                self.older += usize::from(row.older());
                self.rows.insert(path, row);
                count(3);
                self.listing.runs.insert(info, run.recovery.closed_order);
            }
            RunFile::Unread(file) => {
                let stamp = if file.cause == super::UnreadCause::Open {
                    None
                } else {
                    stamp
                };
                self.unread(campaign, stamp, file);
            }
        }
    }

    pub(super) fn latest(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        self.folder_checked = true;
        Ok(self.listing.runs.latest())
    }

    pub(super) fn next_copy(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        encounter: &str,
    ) -> Result<u64, RunFolderFault> {
        let copy = self.scan(directory, campaign, SystemTime::now(), Some(encounter))?;
        self.folder_checked = true;
        Ok(copy.saturating_add(1))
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
        self.paths.insert(path.to_owned());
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
        for id in std::mem::take(&mut self.warnings) {
            let Some(claims) = self.identities.get_mut(&id) else {
                continue;
            };
            if claims.paths.is_empty() && claims.copies == 0 {
                self.identities.remove(&id);
            } else if claims.update_warning() {
                self.labels.extend(claims.paths.iter().cloned());
            }
        }
        if self.show_recent != (self.older > 0) {
            self.show_recent = self.older > 0;
            self.labels
                .extend(self.listing.runs.unfinished_paths().cloned());
        }
        for path in std::mem::take(&mut self.labels) {
            let Some(row) = self.rows.get(&path) else {
                continue;
            };
            let claims = &self.identities[&row.id];
            self.listing.runs.relabel(&path, |label| {
                if !row.unfinished || self.show_recent {
                    append_age(label, row.saved_at, self.clock);
                }
                if claims.changed_on_disk {
                    let offset = if row.copy == 0 {
                        0
                    } else {
                        format!("Copy {} · ", row.copy).len()
                    };
                    label.insert_str(
                        offset,
                        &format!(
                            "{} · ",
                            crate::design::save_row::SaveWord::ChangedOnDisk.words()
                        ),
                    );
                }
                if let Some(duplicate) = &claims.duplicate {
                    label.insert_str(0, duplicate);
                }
            });
        }
        self.listing.clone()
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
    let warm = run.run_index.files().folder();
    run.run_index.files().reads = 0;
    saved.recovery.closed_order = 5000;
    outside::write(
        directory.join("2000.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let before = folder_work();
    let walked = splat_session_records::saved_runs::rows_walked();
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
    assert_eq!(
        splat_session_records::saved_runs::rows_walked() - walked,
        8,
        "Pause updates only two published rows"
    );
    drop(warm);
    assert_eq!(listed.unread.len(), 1, "the malformed file stays visible");
    assert_eq!(
        (
            listed.runs.len(),
            run.recovery.closed_order,
            listed.runs.iter().next().unwrap().id,
            listed.runs.iter().nth(1).unwrap().id
        ),
        (2001, 5001, Some(run.id), Some(saved.id))
    );
    // Keep the original upper bound on attempts as well as the work breakdown.
    let reads = run.run_index.files().reads;
    assert!(reads <= 3, "{reads} file reads");

    let rows = listed.runs;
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
