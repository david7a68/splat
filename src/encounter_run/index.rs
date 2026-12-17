//! The run list and Pause share each file's last read. An editor or sync
//! tool can replace any file, so check metadata at the action. Never use
//! this cache to authorize a write, Delete, or Undo.
use super::{RunFile, RunFolder, RunFolderFault, SavedRunInfo, Standing, UnreadRunFile};
use splat_session_records::stamp::Stamp;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct RunIndex {
    campaign: Option<Uuid>,
    rows: HashMap<PathBuf, Row>,
    #[cfg(test)]
    reads: usize,
}

/// Store the undecorated row. Its age, copy and duplicate warnings can
/// change even if no byte of this file changes.
struct Row {
    stamp: Option<Stamp>,
    info: SavedRunInfo,
    closed: u64,
    copy: u64,
    original: Option<Uuid>,
}

pub(super) fn append_age(label: &mut String, saved_at: Option<u64>) {
    if let Some(at) = saved_at {
        let age = crate::party::fetch_age(crate::hermetic::now().saturating_sub(at));
        label.push_str(&format!(" · Saved {age}"));
    }
}

impl RunIndex {
    fn refresh(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        now: SystemTime,
    ) -> Result<Vec<UnreadRunFile>, RunFolderFault> {
        let entries = RunFolderFault::read(directory)?;
        if self.campaign != Some(campaign) {
            self.rows.clear();
            self.campaign = Some(campaign);
        }
        let mut rows = HashMap::with_capacity(self.rows.len());
        let mut unread = Vec::new();
        for file in entries {
            let file = file.map_err(|error| RunFolderFault::unreadable(directory, &error))?;
            let path = file.path();
            if !path.extension().is_some_and(|ext| ext == "json") {
                continue;
            }
            let stamp = std::fs::metadata(&path).ok().map(|meta| Stamp::of(&meta));
            if let Some(row) = self
                .rows
                .remove(&path)
                .filter(|row| stamp.is_some() && row.stamp == stamp)
            {
                rows.insert(path, row);
                continue;
            }
            #[cfg(test)]
            {
                self.reads += 1;
            }
            match RunFile::read(&path, campaign) {
                RunFile::Read(run) => {
                    let mut info = run.info(path.clone(), None, true);
                    info.saved_at = crate::hermetic::file_time(&path);
                    rows.insert(
                        path,
                        Row {
                            stamp: stamp.filter(|stamp| stamp.settled(now)),
                            info,
                            closed: run.recovery.closed_order,
                            copy: run.recovery.number(&run.name),
                            original: run.recovery.copied_from,
                        },
                    );
                }
                RunFile::Unread(file) => unread.push(file),
            }
        }
        self.rows = rows;
        Ok(unread)
    }

    pub(super) fn latest(
        &mut self,
        directory: &Path,
        campaign: Uuid,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
        Ok(self.rows.values().map(|row| row.closed).max().unwrap_or(0))
    }

    pub(super) fn next_copy(
        &mut self,
        directory: &Path,
        campaign: Uuid,
        encounter: &str,
    ) -> Result<u64, RunFolderFault> {
        self.refresh(directory, campaign, SystemTime::now())?;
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
        let mut unread = self.refresh(directory, campaign, SystemTime::now())?;
        let mut runs = Vec::with_capacity(self.rows.len());
        let mut changed_elsewhere = BTreeSet::new();
        for row in self.rows.values() {
            if let Some(original) = row.original {
                changed_elsewhere.insert(original);
            }
            let mut info = row.info.clone();
            append_age(&mut info.label, info.saved_at);
            runs.push(info);
        }
        unread.sort_by(|a: &UnreadRunFile, b| a.path.cmp(&b.path));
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
        let mut identities = BTreeMap::<Uuid, Vec<PathBuf>>::new();
        for run in &runs {
            if let Some(id) = run.id {
                identities.entry(id).or_default().push(run.path.clone());
            }
        }
        for paths in identities.values_mut().filter(|paths| paths.len() > 1) {
            paths.sort();
        }
        for run in &mut runs {
            if let Some(paths) = run
                .id
                .and_then(|id| identities.get(&id))
                .filter(|paths| paths.len() > 1)
            {
                run.label = format!(
                    "Duplicate identity: {} · {}",
                    paths
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    run.label
                );
            }
        }
        // The run closed last owns Resume, including recovery copies. Q-o: the list's heading
        // says the order (`Arranged::in_progress_order`); no row carries an order word.
        runs.sort_by(|a, b| {
            self.rows[&b.path]
                .closed
                .cmp(&self.rows[&a.path].closed)
                .then_with(|| b.saved_at.cmp(&a.saved_at))
                .then_with(|| a.encounter.cmp(&b.encounter))
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.path.cmp(&b.path))
        });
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
        Ok(RunFolder { runs, unread })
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
    // Prime the index one file-system tick after the writes, without sleeping.
    let later = SystemTime::now() + Duration::from_secs(60);
    let index = &mut run.run_index;
    index.refresh(directory, campaign, later).unwrap();
    index.reads = 0;
    saved.recovery.closed_order = 5000;
    outside::write(
        directory.join("2000.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    run.try_close_run().unwrap();
    let listed = run.run_index.list(directory, campaign).unwrap();
    assert_eq!(
        (
            listed.runs.len(),
            run.recovery.closed_order,
            listed.runs[0].id,
            listed.runs[1].id
        ),
        (2001, 5001, Some(run.id), Some(saved.id))
    );
    // The changed file, the one we just closed and possibly a second
    // read of the external edit while its file time is still unsettled.
    assert!(
        run.run_index.reads <= 3,
        "{} file reads",
        run.run_index.reads
    );
}
