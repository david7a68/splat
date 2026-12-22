//! The saved runs of a campaign, read again only where their files changed.
use super::{Run, RunFolder, RunFolderFault, UnreadRunFile};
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
        let meta = meta.ok().filter(std::fs::Metadata::is_file);
        let stamp = meta.as_ref().map(Stamp::of);
        let kept = self.listing.runs.observed_file(path);
        if stamp.is_some() && kept.and_then(|file| file.stamp) == stamp {
            return;
        }
        let read = match &meta {
            Some(_) => Run::open(path, campaign),
            None => Err("This is not a file that Splat can read.".to_owned()),
        };
        let unread = read.as_ref().err().map(|why| UnreadRunFile::new(path, why));
        if unread.is_some() && self.listing.unread.get(path) == unread.as_ref() {
            return;
        }
        self.remove(path);
        self.changed = true;
        if let Some(file) = unread {
            self.listing.unread.insert(path.to_owned(), file);
        }
        let mut seen = Observation {
            campaign,
            stamp: stamp.filter(|stamp| stamp.settled(now)),
            id: None,
            party: Default::default(),
            print: None,
        };
        if let Ok(run) = read {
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
            let saved_at = meta.as_ref().and_then(crate::hermetic::modified_time);
            let info = run.info(path.to_owned(), saved_at, true);
            self.listing.runs.insert(info, run.recovery.closed_order);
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

    fn folder(&mut self) -> RunFolder {
        if std::mem::take(&mut self.changed) {
            self.mark();
        }
        self.listing.clone()
    }

    /// Name the files with one identity, and the runs whose file changed under them.
    fn mark(&mut self) {
        let mut twins: BTreeMap<Uuid, Vec<String>> = BTreeMap::new();
        for (path, row) in &self.rows {
            let files = twins.entry(row.id).or_default();
            files.push(path.display().to_string());
        }
        let copied: BTreeSet<Uuid> = self.rows.values().filter_map(|row| row.original).collect();
        for (path, row) in &mut self.rows {
            let twins = &twins[&row.id];
            let (twin, copied) = (twins.len() > 1, copied.contains(&row.id));
            if !row.marked && !twin && !copied {
                continue;
            }
            row.marked = twin || copied;
            self.listing.runs.relabel(path, |label| {
                if copied {
                    let changed = crate::design::save_row::SaveWord::ChangedOnDisk.words();
                    label.insert_str(0, &format!("{changed} · "));
                }
                if twin {
                    let files = twins.join(", ");
                    label.insert_str(0, &format!("Duplicate identity: {files} · "));
                }
            });
        }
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
    let later = SystemTime::now() + Duration::from_secs(60);
    run.run_index
        .files()
        .refresh(directory, campaign, later)
        .unwrap();
    saved.recovery.closed_order = 5000;
    outside::write(
        directory.join("2000.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    run.try_close_run().unwrap();
    let listed = run.run_index.files().list(directory, campaign).unwrap();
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
    let path = directory.join("2000.json");
    saved.id = Uuid::from_u128(1999);
    outside::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    assert!(
        rows.recheck(directory, campaign, saved.id).is_err(),
        "recheck unsettled bytes before acting"
    );
    std::fs::create_dir(directory.join("backup.json")).unwrap();
    let mut files = run.run_index.files();
    files.refresh(directory, campaign, later).unwrap();
    files.folder();
    assert!(
        files.changes(directory, campaign, false).unwrap().is_none(),
        "a known directory keeps the same warning and fight list"
    );
}
