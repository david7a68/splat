//! The saved runs of a campaign, read again only where their files changed.
use super::{RunFile, RunFolder, RunFolderFault, UnreadCause, UnreadRunFile};
use crate::file_batch::BytesPrint;
use splat_campaign::encounter_run::party_hp;
use splat_session_records::{saved_runs::Observation, stamp::Stamp};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;
use uuid::Uuid;

#[derive(Default, Clone)]
pub(crate) struct RunIndex(Arc<Mutex<Files>>);

impl RunIndex {
    pub(crate) fn files(&self) -> MutexGuard<'_, Files> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
pub(crate) struct Files {
    changed: bool,
    owner: Option<(Uuid, PathBuf)>,
    listing: RunFolder,
    paths: BTreeSet<PathBuf>,
    rows: BTreeMap<PathBuf, Row>,
}

struct Row {
    id: Uuid,
    source: Uuid,
    copy: u64,
    original: Option<Uuid>,
    /// Its label in the list starts with a warning.
    marked: bool,
}

impl Files {
    pub(crate) fn refresh(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        now: SystemTime,
    ) -> Result<(), RunFolderFault> {
        let entries = RunFolderFault::read(directory)?;
        let owner = Some((campaign, directory.to_owned()));
        if self.owner != owner {
            *self = Self {
                owner,
                changed: true,
                ..Self::default()
            };
        }
        let mut present = BTreeSet::new();
        for file in entries {
            let file = file.map_err(|error| RunFolderFault::unreadable(directory, &error))?;
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                self.update(&path, campaign, now);
                self.paths.insert(path.clone());
                present.insert(path);
            }
        }
        for path in std::mem::replace(&mut self.paths, present) {
            if !self.paths.contains(&path) {
                self.remove(&path);
            }
        }
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.owner.is_none()
    }

    fn remove(&mut self, path: &Path) {
        self.listing.runs.forget(path);
        self.changed |= self.listing.unread.remove(path).is_some();
        self.changed |= self.rows.remove(path).is_some();
    }

    fn update(&mut self, path: &Path, campaign: Uuid, now: SystemTime) {
        let meta = std::fs::symlink_metadata(path);
        let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        if meta.as_ref().is_err_and(gone) {
            return self.remove(path);
        }
        let meta = meta.ok();
        let not_a_file = meta.as_ref().is_some_and(|meta| !meta.is_file());
        let stamp = meta.as_ref().map(Stamp::of).filter(|_| !not_a_file);
        let runs = &self.listing.runs;
        let kept = runs.observed_file(path).and_then(|file| file.stamp);
        let unread = self.listing.unread.get(path).map(|file| file.cause);
        if (stamp.is_some() && kept == stamp)
            || (not_a_file && unread == Some(UnreadCause::NotAFile))
        {
            return;
        }
        self.remove(path);
        self.changed = true;
        let mut seen = Observation {
            campaign,
            stamp: stamp.filter(|stamp| stamp.settled(now)),
            id: None,
            party: Default::default(),
            print: None,
        };
        let file = if not_a_file {
            let detail = "This is not a regular file.";
            RunFile::Unread(UnreadRunFile::new(path, UnreadCause::NotAFile, detail))
        } else {
            RunFile::read(path, campaign)
        };
        match file {
            RunFile::Read(run) => {
                let saved_at = meta.as_ref().and_then(crate::hermetic::modified_time);
                seen.id = Some(run.id);
                seen.party = party_hp(run.state());
                let bytes = run.storage.as_ref().and_then(|file| file.bytes());
                seen.print = bytes.map(|bytes| BytesPrint::of(bytes));
                let row = Row {
                    id: run.id,
                    source: run.source,
                    copy: run.recovery.copy_number,
                    original: run.recovery.copied_from,
                    marked: false,
                };
                self.rows.insert(path.to_owned(), row);
                let info = run.info(path.to_owned(), saved_at, true);
                self.listing.runs.insert(info, run.recovery.closed_order);
            }
            RunFile::Unread(file) => {
                if file.cause == UnreadCause::Open {
                    seen.stamp = None;
                }
                self.listing.unread.insert(path.to_owned(), file);
            }
        }
        self.listing.runs.observe(path.to_owned(), seen);
    }

    pub(super) fn latest(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok(self.listing.runs.latest())
    }

    pub(super) fn next_copy(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        encounter: Uuid,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        let rows = self.rows.values().filter(|row| row.source == encounter);
        Ok(rows.map(|row| row.copy).max().unwrap_or(0) + 1)
    }

    pub(crate) fn list(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<RunFolder, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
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

    /// The list, with a warning on each run that shares its identity or that a copy replaced.
    fn folder(&mut self) -> RunFolder {
        if !std::mem::take(&mut self.changed) {
            return self.listing.clone();
        }
        let mut twins: BTreeMap<Uuid, Vec<&Path>> = BTreeMap::new();
        let mut copied = BTreeSet::new();
        for (path, row) in &self.rows {
            twins.entry(row.id).or_default().push(path);
            copied.extend(row.original);
        }
        let mut marks = Vec::new();
        for (path, row) in &self.rows {
            let duplicate = match twins[&row.id].as_slice() {
                [a, b, ..] => {
                    format!("Duplicate identity: {}, {} · ", a.display(), b.display())
                }
                _ => String::new(),
            };
            let copied = copied.contains(&row.id);
            if row.marked || copied || !duplicate.is_empty() {
                marks.push((path.clone(), duplicate, copied));
            }
        }
        for (path, duplicate, copied) in marks {
            let Some(row) = self.rows.get_mut(&path) else {
                continue;
            };
            row.marked = copied || !duplicate.is_empty();
            let copy = format!("Copy {} · ", row.copy);
            self.listing.runs.relabel(&path, |label| {
                if copied {
                    let changed = crate::design::save_row::SaveWord::ChangedOnDisk.words();
                    let at = if row.copy == 0 { 0 } else { copy.len() };
                    label.insert_str(at, &format!("{changed} · "));
                }
                label.insert_str(0, &duplicate);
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
    let current = rows.with_open(live);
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
