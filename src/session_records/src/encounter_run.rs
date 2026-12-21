//! The files of a campaign's runs: find one, list them, delete one and put it back.
use crate::design::{
    self,
    results::{Ends, FooterIndex, Kept, Ticket},
};
use crate::saved_runs::{Observations, SavedRuns};
use splat_campaign::encounter_run::{read_saved, read_saved_bytes};
use splat_campaign::file_batch::{self, Action, Print, Refusal, Written};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub use splat_campaign::encounter_run::{FightRow, FightSummary, fight_summary};
pub use splat_content_ui::roster::{RunGroup, grouped_number};

/// Where a run's own text ends. Saved runs hold both parts in one string.
pub const SETUP_HEADING: &str = "## Setup (DM reference)";

pub fn find_run(directory: &Path, campaign: Uuid, id: Uuid) -> Result<PathBuf, String> {
    let known = Observations::default();
    check_run(directory, campaign, id, &known).map_err(FindRunFault::message)
}

/// Why a run's file was not found: its folder, or no single file holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindRunFault {
    Folder(RunFolderFault),
    File(String),
}

impl FindRunFault {
    fn message(self) -> String {
        match self {
            Self::Folder(folder) => folder.message(),
            Self::File(words) => words,
        }
    }
}

/// The one file of run `id` in the folder now. A file that did not change since `known` is not
/// read again.
pub(crate) fn check_run(
    directory: &Path,
    campaign: Uuid,
    id: Uuid,
    known: &Observations,
) -> Result<PathBuf, FindRunFault> {
    let mut found = Vec::new();
    for file in RunFolderFault::read(directory).map_err(FindRunFault::Folder)? {
        let file = file.map_err(|error| RunFolderFault::unreadable(directory, &error));
        let path = file.map_err(FindRunFault::Folder)?.path();
        let meta = fs::symlink_metadata(&path).ok();
        let other = meta.as_ref().is_some_and(|file| !file.is_file());
        if path.extension().is_none_or(|ext| ext != "json") || other {
            continue;
        }
        let stamp = meta.as_ref().map(crate::stamp::Stamp::of);
        let same = |seen: &&std::sync::Arc<crate::saved_runs::Observation>| {
            seen.campaign == campaign && seen.stamp.is_some() && seen.stamp == stamp
        };
        let holds = match known.get(&path).filter(same) {
            Some(seen) => seen.id == Some(id),
            None => read_saved(&path, campaign).is_ok_and(|run| run.id == id),
        };
        if holds {
            found.push(path);
        }
    }
    resolve_run(directory, id, found)
}

pub(crate) fn resolve_run(
    directory: &Path,
    id: Uuid,
    found: Vec<PathBuf>,
) -> Result<PathBuf, FindRunFault> {
    let files: Vec<_> = found
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    match found.as_slice() {
        [path] => Ok(path.clone()),
        [] => Err(FindRunFault::File(format!(
            "Run {id} was not found in {}.",
            directory.display()
        ))),
        _ => Err(FindRunFault::File(format!(
            "Several files use run {id}: {}. Keep one file for this fight.",
            files.join(", ")
        ))),
    }
}

/// Where a saved run stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Unfinished,
    Ended,
}

/// Why the campaign's run folder cannot be listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunFolderFault {
    Missing(PathBuf),
    Unreadable {
        folder: PathBuf,
        cause: &'static str,
    },
    /// The setting names no folder that Splat can use: a complete sentence.
    Setting(String),
}

impl RunFolderFault {
    pub fn read(folder: &Path) -> Result<fs::ReadDir, Self> {
        match fs::metadata(folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(Self::Missing(folder.to_path_buf()))
            }
            Err(error) => Err(Self::unreadable(folder, &error)),
            Ok(_) => fs::read_dir(folder).map_err(|error| Self::unreadable(folder, &error)),
        }
    }

    pub fn unreadable(folder: &Path, error: &std::io::Error) -> Self {
        Self::Unreadable {
            folder: folder.to_path_buf(),
            cause: splat_content::file_fault::FileFault::read(folder, error).cause(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Missing(folder) => format!(
                "Splat cannot find the run folder {}. It may have been moved or renamed. Choose its new place, or put it back.",
                folder.display()
            ),
            Self::Unreadable { folder, cause } => format!(
                "Splat cannot read the run folder {}: {cause}. Fix it outside Splat, or choose another folder.",
                folder.display()
            ),
            Self::Setting(words) => words.clone(),
        }
    }

    pub fn severity(&self) -> design::outcome::Severity {
        match self {
            Self::Missing(_) | Self::Setting(_) => design::outcome::Severity::NeedsFixing,
            Self::Unreadable { .. } => design::outcome::Severity::CannotRead,
        }
    }

    pub fn tone(&self) -> design::Tone {
        match self {
            Self::Missing(_) | Self::Setting(_) => design::Tone::Warning,
            Self::Unreadable { .. } => design::Tone::Error,
        }
    }

    /// What the list of unfinished runs, or of ended fights, says in place of its rows.
    pub fn list_words(&self, ended: bool) -> String {
        let cause = match self {
            Self::Missing(_) => "Splat cannot find the run folder",
            Self::Unreadable { .. } => "Splat cannot read the run folder",
            Self::Setting(_) => "Splat has no run folder to read",
        };
        let rows = if ended {
            "ended fights"
        } else {
            "unfinished runs"
        };
        format!("{cause}, so it cannot show {rows}.")
    }
}

/// One saved run, as a list shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedRunInfo {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    /// The encounter it came from.
    pub source: Uuid,
    pub encounter: String,
    pub label: String,
    pub standing: Standing,
    /// Zero in Setup.
    pub round: u64,
    pub outcome: String,
    pub saved_at: Option<u64>,
    /// Who holds values not sent to D&D Beyond.
    pub unsent: Vec<String>,
    /// The bytes the row was drawn from, when the list could read them.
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
            label: String::new(),
            round: 1,
            outcome: String::new(),
            saved_at: None,
            unsent: Vec::new(),
            seen: None,
        }
    }
}

/// The run that a press saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunTarget {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    pub seen: Option<Print>,
}

impl SavedRunInfo {
    /// Whether this open run stands over `row`. Another fight that a sync put at its file, and a
    /// second file with its id, stay in the list.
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
        let path = runs.recheck(directory, campaign, id);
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

/// A run file the DM deleted, kept in memory for one step of undo.
pub struct DeletedRun {
    path: PathBuf,
    bytes: Vec<u8>,
    saved_at: Option<std::time::SystemTime>,
    replaces: Option<u64>,
    pub encounter: String,
    pub unsent: Vec<String>,
}

impl design::outcome::Fault for DeletedRun {
    fn severity(&self) -> design::outcome::Severity {
        design::outcome::Severity::NeedsFixing
    }

    fn cause(&self) -> design::outcome::Sentence {
        let mut words = crate::sentence!("Deleted the saved run of “{}”.", self.encounter);
        if !self.unsent.is_empty() {
            words = words.then(crate::sentence!(
                "It held changes for {} that D&D Beyond does not have. Undo to keep them.",
                self.unsent.join(", ")
            ));
        }
        words
    }
}

impl DeletedRun {
    pub fn outcome<A>(&self, action: A) -> design::outcome::KeptOutcome<A> {
        use design::outcome::{Fault, FaultMessage, KeptOutcome, Said, UndoStep, Verb};
        let undo = UndoStep::of(Verb::Delete, format!("run “{}”", self.encounter));
        let undo = undo.pressed_as(action);
        if self.unsent.is_empty() {
            Said::new(self.cause()).undo(undo).into()
        } else {
            KeptOutcome::Fault(FaultMessage::new(self), undo)
        }
    }

    pub fn message(&self) -> String {
        design::outcome::Fault::cause(self).as_str().to_owned()
    }

    /// Remove the file that the row was drawn from, and no other bytes.
    pub fn delete(info: &SavedRunInfo) -> Result<Self, String> {
        let changed = || Refusal::Changed.explain(&info.path, Action::DeleteRun);
        let seen = info.seen.as_ref().ok_or_else(changed)?;
        let meta = fs::metadata(&info.path);
        let saved_at = meta.and_then(|meta| meta.modified()).ok();
        let bytes = match file_batch::remove_seen(&info.path, seen) {
            Written::Done(removed) => removed.into_undo(),
            Written::Refused(reason) => return Err(reason.explain(&info.path, Action::DeleteRun)),
            outcome => return Err(outcome.words(&info.path).unwrap_or_default()),
        };
        Ok(Self {
            path: info.path.clone(),
            bytes,
            saved_at,
            replaces: None,
            encounter: info.encounter.clone(),
            unsent: info.unsent.clone(),
        })
    }

    /// Put the file back with its time, which sorts the lists. A file that is there now stays.
    pub fn restore(&self) -> Result<(), String> {
        let made = file_batch::create_dated(&self.path, &self.bytes, self.saved_at);
        made.map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => Refusal::Exists.words(&self.path),
            _ => splat_content::file_fault::on_write(&self.path)(error),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RunFile(PathBuf);
design::results::result_scope!(RunFile, ());

impl Kept for DeletedRun {
    type Owner = RunFile;
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> RunFile {
        RunFile(self.path.clone())
    }
}

/// The campaign's deleted runs, which Encounters and the Session plan share.
#[derive(Clone, Default)]
pub struct RunDeletions(std::rc::Rc<std::cell::RefCell<Deletions>>);

#[derive(Default)]
struct Deletions {
    files: design::Results<RunFile, DeletedRun>,
    rows: FooterIndex<()>,
}

impl RunDeletions {
    pub fn record(&self, mut deleted: DeletedRun, replaces: Option<u64>) {
        deleted.replaces = replaces;
        self.0.borrow_mut().files.record(deleted);
    }

    pub fn undo(&self, ticket: Ticket) -> Result<(), design::results::ByTicket<String>> {
        self.0
            .borrow_mut()
            .files
            .undo(&ticket, &())
            .apply(DeletedRun::restore)
            .map(drop)
    }

    pub fn revision(&self) -> design::memo::Revision {
        self.0.borrow().files.revision()
    }

    pub fn replaces(&self, action: u64) -> bool {
        let held = self.0.borrow();
        let mut rows = held.files.newest_first(&());
        rows.any(|row| row.value().replaces == Some(action))
    }

    pub fn visible(
        &self,
        frame: &design::outcome::PaneFrame,
        mut add: impl FnMut(design::results::Shown<'_, DeletedRun>),
    ) {
        let held = self.0.borrow();
        let rows = held.rows.positions(&held.files, ());
        for shown in held.files.visible(frame, &rows) {
            add(shown);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ticket(&self, file: &Path) -> Option<Ticket> {
        self.0
            .borrow()
            .files
            .get(&RunFile(file.to_owned()))
            .map(|row| row.ticket_for_caller_test())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().files.is_empty()
    }
}

/// A run's read-aloud text and notes, and its setup's technical details, if it has them.
pub fn prep_parts(setup_details: &str) -> (&str, Option<&str>) {
    match setup_details.split_once(SETUP_HEADING) {
        Some((prep, technical)) => (prep.trim(), Some(technical.trim())),
        None => (setup_details.trim(), None),
    }
}

/// One vocabulary for every place a run's state is shown. Round zero means setup.
pub fn state_words(round: u64, paused: bool, ended: bool) -> String {
    let state = match round {
        _ if ended => return format!("Ended · Round {}", round.max(1)),
        0 => "Setup".to_owned(),
        _ => format!("Round {round}"),
    };
    let paused = if paused { " · Paused" } else { "" };
    format!("{state}{paused}")
}
