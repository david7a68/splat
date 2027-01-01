//! The files of a campaign's runs: find one, list them, delete one and put it back.
use crate::saved_runs::{Observation, SavedRuns};
use splat_campaign::file_batch::{self, DeletedNote, NoteDeletion, Print, Refusal};
use splat_combat::encounter_run::{read_saved, read_saved_bytes};
use splat_content::file_fault::{FileFault, Kind};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub use splat_combat::encounter_run::{FightRow, FightSummary, PlanPlace};
pub use splat_content_ui::roster::{RunGroup, grouped_number};

pub const KEEP_ONE_SAVE: &str = "Keep one file for this fight.";
pub const SETUP_HEADING: &str = "## Setup (DM reference)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindRunFault {
    Folder(RunFolderFault),
    File(String),
}

impl FindRunFault {
    pub fn message(self) -> String {
        match self {
            Self::Folder(folder) => folder.message(),
            Self::File(words) => words,
        }
    }
}

/// Only regular JSON files can hold fights. A link itself stays visible for folder changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFile {
    Regular,
    Link,
    Other,
}

impl RunFile {
    pub fn classify(entry: &fs::DirEntry) -> std::io::Result<Option<Self>> {
        if entry.path().extension().is_none_or(|ext| ext != "json") {
            return Ok(None);
        }
        let kind = entry.file_type()?;
        Ok(Some(if kind.is_file() {
            Self::Regular
        } else if kind.is_symlink() {
            Self::Link
        } else {
            Self::Other
        }))
    }
}

pub fn check_run(
    directory: &Path,
    campaign: Uuid,
    id: Uuid,
    known: &SavedRuns,
) -> Result<PathBuf, FindRunFault> {
    let mut found = Vec::new();
    for file in RunFolderFault::read(directory).map_err(FindRunFault::Folder)? {
        let failed = |error| FindRunFault::Folder(RunFolderFault::unreadable(directory, &error));
        let file = file.map_err(failed)?;
        if RunFile::classify(&file).map_err(failed)? != Some(RunFile::Regular) {
            continue;
        }
        let path = file.path();
        let meta = file.metadata().ok();
        let stamp = meta.as_ref().map(crate::stamp::Stamp::of);
        let same = |seen: &&Observation| {
            seen.campaign == campaign && seen.stamp.is_some() && seen.stamp == stamp
        };
        let holds = match known.observed_file(&path).filter(same) {
            Some(seen) => seen.id == Some(id),
            None => read_saved(&path, campaign).is_ok_and(|run| run.id == id),
        };
        if holds {
            found.push(path);
        }
    }
    resolve_run(directory, id, found, known)
}

pub(crate) fn resolve_run(
    directory: &Path,
    id: Uuid,
    found: Vec<PathBuf>,
    known: &SavedRuns,
) -> Result<PathBuf, FindRunFault> {
    match found.as_slice() {
        [path] => Ok(path.clone()),
        [] => Err(FindRunFault::File(format!(
            "Splat found no readable file for fight {id} in {}. Put the file back, repair it or restore it from a backup. Then press F5.",
            directory.display()
        ))),
        _ => Err(FindRunFault::File(format!(
            "Several files use fight ID {id}: {}. {KEEP_ONE_SAVE}",
            found
                .iter()
                .map(|path| known.display_path(path))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Unfinished,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunFolderFault {
    Missing(PathBuf),
    Unreadable { folder: PathBuf, fault: FileFault },
    Setting(String),
}

impl RunFolderFault {
    pub fn read(folder: &Path) -> Result<fs::ReadDir, Self> {
        fs::read_dir(folder).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => Self::Missing(folder.to_path_buf()),
            _ => Self::unreadable(folder, &error),
        })
    }

    pub fn unreadable(folder: &Path, error: &std::io::Error) -> Self {
        Self::Unreadable {
            folder: folder.to_path_buf(),
            fault: FileFault::read(folder, error),
        }
    }

    pub fn message(&self) -> String {
        self.with_advice(
            "It may have been moved or renamed. Choose its new place, or put it back.",
            |kind| match kind {
                Kind::ReadDenied => "Restore permission to list this folder, then press F5.",
                Kind::FolderIsFile => "Move the file out of the folder’s path, then press F5.",
                _ => "Restore access to this folder, then press F5.",
            },
        )
    }

    /// The open fight always writes to its original path, even if the setting changes.
    pub fn open_fight_message(&self) -> String {
        self.with_advice(
            "If you moved or renamed it, put it back.",
            |_| "Restore access to this folder.",
        )
    }

    fn with_advice(&self, missing: &str, unreadable: fn(Kind) -> &'static str) -> String {
        match self {
            Self::Missing(folder) => format!(
                "Splat cannot find the run folder {}. {missing}",
                folder.display()
            ),
            Self::Unreadable { folder, fault } => format!(
                "Splat cannot read the run folder {}: {}. {}",
                folder.display(),
                fault.cause(),
                unreadable(fault.kind)
            ),
            Self::Setting(words) => words.clone(),
        }
    }

    pub fn list_words(&self) -> String {
        let cause = match self {
            Self::Missing(_) => "Splat cannot find the run folder",
            Self::Unreadable { .. } => "Splat cannot read the run folder",
            Self::Setting(_) => "Splat has no run folder to read",
        };
        format!("{cause}, so it cannot show unfinished runs.")
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SavedRunInfo {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    pub source: Uuid,
    pub plan: Option<PlanPlace>,
    pub encounter: String,
    /// Who fought in it, also when the encounter has other creatures now.
    pub creatures: String,
    pub label: String,
    pub standing: Standing,
    pub round: u64,
    pub outcome: String,
    pub saved_at: Option<u64>,
    pub unsent: Vec<String>,
    pub seen: Option<Print>,
}

#[cfg(any(test, feature = "test-support"))]
impl SavedRunInfo {
    pub fn fixture(
        path: impl Into<PathBuf>,
        encounter: impl Into<String>,
        standing: Standing,
    ) -> Self {
        Self {
            path: path.into(),
            encounter: encounter.into(),
            standing,
            id: None,
            source: Uuid::new_v4(),
            plan: None,
            creatures: String::new(),
            label: String::new(),
            round: 1,
            outcome: String::new(),
            saved_at: None,
            unsent: Vec::new(),
            seen: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunTarget {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    pub seen: Option<Print>,
}

impl SavedRunInfo {
    /// Only a real link can hold a setup or be copied to another session.
    pub fn planned_line(&self) -> Option<&PlanPlace> {
        self.plan.as_ref().filter(|place| place.has_line())
    }

    pub fn covers(&self, row: &Self) -> bool {
        row.path == self.path && row.id.is_some() && row.id == self.id
    }

    pub fn state_words(&self, paused: bool) -> String {
        state_words(self.round, paused, self.standing == Standing::Ended)
    }

    pub fn target(&self) -> RunTarget {
        RunTarget {
            path: self.path.clone(),
            id: self.id,
            seen: self.seen,
        }
    }
}

impl RunTarget {
    /// A known conflict can stop the action before a press. Verify the file again on disk.
    pub fn duplicate_reason(&self, runs: &SavedRuns) -> Option<&'static str> {
        runs.duplicate_reason(self.id?)
    }

    pub fn matches(&self, path: &Path, run: Uuid, bytes: &[u8]) -> bool {
        self.path == path && self.id == Some(run) && self.seen == Some(Print::of(bytes))
    }

    pub fn verify<'a>(
        &self,
        runs: &'a SavedRuns,
        directory: Option<&Path>,
        campaign: Uuid,
    ) -> Result<&'a SavedRunInfo, String> {
        let changed = || {
            format!(
                "Check {}. The saved fight changed. Reload the list.",
                self.path.display()
            )
        };
        let id = self.id.ok_or_else(changed)?;
        let directory = directory.ok_or_else(changed)?;
        let bytes = read_saved_bytes(&self.path)?;
        let path = check_run(directory, campaign, id, runs);
        let path = path.map_err(FindRunFault::message)?;
        let row = runs.at(&self.path).ok_or_else(changed)?;
        if row.target() != *self
            || runs.with_id(id).nth(1).is_some()
            || !self.matches(&path, id, &bytes)
        {
            return Err(changed());
        }
        Ok(row)
    }
}

pub struct DeletedRun {
    file: DeletedNote,
    saved_at: Option<std::time::SystemTime>,
    pub encounter: String,
    pub unsent: Vec<String>,
}

impl DeletedRun {
    pub fn message(&self) -> String {
        let unsent = match self.unsent.join(", ") {
            who if who.is_empty() => who,
            who => format!(
                " It held changes for {who} that D&D Beyond does not have. Undo to keep them."
            ),
        };
        format!("Deleted the saved fight of “{}”.{unsent}", self.encounter)
    }

    /// The name of the Undo, the same on each page that deletes a fight.
    pub fn undo(&self) -> String {
        format!("Undo delete fight “{}”", self.encounter)
    }

    pub fn plan(info: &SavedRunInfo) -> Result<NoteDeletion, String> {
        Ok(NoteDeletion::new(&info.path, Self::seen(info)?))
    }

    fn seen(info: &SavedRunInfo) -> Result<Print, String> {
        info.seen.ok_or_else(|| Refusal::Changed.words(&info.path))
    }

    pub fn delete(info: &SavedRunInfo, plan: &NoteDeletion) -> Result<Self, String> {
        let seen = Self::seen(info)?;
        let meta = fs::metadata(&info.path);
        let saved_at = meta.and_then(|meta| meta.modified()).ok();
        Ok(Self {
            file: plan.delete(&info.path, &seen)?,
            saved_at,
            encounter: info.encounter.clone(),
            unsent: info.unsent.clone(),
        })
    }

    pub fn restore(&self) -> Result<(), String> {
        let path = self.file.path();
        let made = self
            .file
            .undo_by(|bytes| file_batch::create_dated(path, bytes, self.saved_at));
        made.map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => Refusal::Exists.words(path),
            _ => splat_content::file_fault::on_write(path)(error),
        })
    }
}

pub fn prep_parts(setup_details: &str) -> (&str, Option<&str>) {
    match setup_details.split_once(SETUP_HEADING) {
        Some((prep, technical)) => (prep.trim(), Some(technical.trim())),
        None => (setup_details.trim(), None),
    }
}

pub fn state_words(round: u64, paused: bool, ended: bool) -> String {
    let state = match round {
        _ if ended => return format!("Ended · Round {}", round.max(1)),
        0 => "Setup".to_owned(),
        _ => format!("Round {round}"),
    };
    let paused = if paused { " · Paused" } else { "" };
    format!("{state}{paused}")
}
