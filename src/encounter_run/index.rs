//! The saved runs of a campaign, read again only where their files changed.
use super::{Run, RunFolder, RunFolderFault, UnreadRunFile};
use crate::file_batch::Print;
use splat_combat::encounter_run::party_hp;
use splat_session_records::saved_runs::{Observation, SavedParty};
use splat_session_records::stamp::Stamp;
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
            let state = run.state();
            seen.party = SavedParty {
                hp: party_hp(state),
                played: (!run.ended()).then_some(state.log.len()),
                order: run.party_order(),
            };
            let bytes = run.storage.as_ref().and_then(|file| file.bytes());
            seen.print = bytes.map(|bytes| Print::of(bytes));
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

    #[cfg(test)]
    pub(crate) fn list(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<RunFolder, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok(self.folder(directory))
    }

    pub(crate) fn changes(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        root: &Path,
        recover: bool,
    ) -> Result<Option<RunFolder>, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok((recover || self.changed).then(|| self.folder(root)))
    }

    fn folder(&mut self, root: &Path) -> RunFolder {
        if std::mem::take(&mut self.changed) {
            self.listing.runs.set_root(root);
            self.mark();
        }
        self.listing.clone()
    }

    /// Name the files with one identity, and the runs whose file changed under them.
    fn mark(&mut self) {
        let copied: BTreeSet<Uuid> = self.rows.values().filter_map(|row| row.original).collect();
        for (path, row) in &mut self.rows {
            let twin = self.listing.runs.duplicate_prefix(row.id, path);
            let copied = copied.contains(&row.id);
            if !row.marked && twin.is_none() && !copied {
                continue;
            }
            row.marked = twin.is_some() || copied;
            self.listing.runs.relabel(path, |label| {
                if copied {
                    label.insert_str(0, "Changed on disk · ");
                }
                if let Some(file) = twin {
                    label.insert_str(0, &file);
                }
            });
        }
    }
}

#[cfg(test)]
#[test]
fn closing_a_fight_reads_only_new_or_changed_files() {
    use splat_campaign::file_batch::outside;
    use splat_combat::encounter_run::{body_reads, read_saved};

    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path();
    let campaign = Uuid::new_v4();
    let mut run = super::tests::started_run_in(directory, campaign);
    let mut saved = read_saved(run.path().unwrap(), campaign).unwrap();
    let write = |name: &str, saved: &splat_combat::encounter_run::SavedRun| {
        outside::write(directory.join(name), serde_json::to_vec(saved).unwrap()).unwrap();
    };
    for n in 1..=2000 {
        saved.id = Uuid::from_u128(n);
        write(&format!("{n}.json"), &saved);
    }
    outside::write(directory.join("unknown.json"), b"{").unwrap();
    std::fs::create_dir(directory.join("backup.json")).unwrap();
    let later = SystemTime::now() + std::time::Duration::from_secs(60);
    run.run_index
        .files()
        .refresh(directory, campaign, later)
        .unwrap();
    saved.recovery.closed_order = 5000;
    write("2000.json", &saved);
    let before = body_reads();
    run.close_run().unwrap();
    let listed = run.run_index.files().list(directory, campaign).unwrap();
    assert!(
        body_reads() - before < 10,
        "one changed file, and the run's own"
    );
    let newest: Vec<_> = listed.runs.iter().take(2).map(|run| run.id).collect();
    assert_eq!(newest, [Some(run.id), Some(saved.id)]);
    assert_eq!(
        (listed.runs.len(), listed.unread.len()),
        (2001, 2),
        "a bad file stays named"
    );
    let current = listed.runs.with_open(run.live_info());
    assert_eq!(
        current.with_id(run.id).count(),
        1,
        "the open fight covers only its own save"
    );
    let before = body_reads();
    for id in [run.id, saved.id, Uuid::from_u128(1)] {
        listed.runs.resolve(directory, id).unwrap();
        listed.runs.party(id).unwrap();
    }
    assert_eq!(body_reads(), before, "the index answers");
    // A file that now holds another run's identity is found before an action on it.
    saved.id = Uuid::from_u128(1999);
    write("2000.json", &saved);
    assert!(super::check_run(directory, campaign, saved.id, &listed.runs).is_err());
    let mut files = run.run_index.files();
    files.refresh(directory, campaign, later).unwrap();
    files.folder(directory);
    assert!(
        files
            .changes(directory, campaign, directory, false)
            .unwrap()
            .is_none(),
        "nothing changed"
    );
}
