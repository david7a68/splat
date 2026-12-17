use crate::{
    design::{
        self,
        results::{Ends, FooterIndex, Kept, Ticket},
    },
    saved_runs::SavedRuns,
};
pub use splat_campaign::encounter_run::{FightRow, FightSummary, fight_summary};
use splat_campaign::encounter_run::{read_saved, read_saved_bytes};
pub use splat_content_ui::roster::{RunGroup, grouped_number};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub fn find_run(directory: &Path, campaign: Uuid, id: Uuid) -> Result<PathBuf, String> {
    find_run_typed(directory, campaign, id).map_err(|fault| match fault {
        FindRunFault::Folder(folder) => folder.message(),
        FindRunFault::File(words) => words,
    })
}

/// Why a run's file was not found: its folder (R41: missing or unreadable), or the folder
/// holds no single file for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindRunFault {
    Folder(RunFolderFault),
    File(String),
}

/// `find_run`, keeping the folder's cause typed, so a page says it as Encounters does.
pub fn find_run_typed(directory: &Path, campaign: Uuid, id: Uuid) -> Result<PathBuf, FindRunFault> {
    crate::saved_runs::SavedRuns::none().recheck(directory, campaign, id)
}

pub(crate) fn check_run(
    directory: &Path,
    campaign: Uuid,
    id: Uuid,
    known: &crate::saved_runs::Observations,
) -> Result<PathBuf, FindRunFault> {
    let folder = |fault| FindRunFault::Folder(fault);
    let unreadable = |error: std::io::Error| folder(RunFolderFault::unreadable(directory, &error));
    let mut found = Vec::new();
    for file in RunFolderFault::read(directory).map_err(folder)? {
        let path = file.map_err(unreadable)?.path();
        if !path.extension().is_some_and(|ext| ext == "json") {
            continue;
        }
        let meta = fs::symlink_metadata(&path);
        if meta.as_ref().is_ok_and(|file| !file.is_file()) {
            continue;
        }
        if known
            .get(&path)
            .filter(|seen| {
                seen.campaign == campaign
                    && seen.stamp.is_some()
                    && meta
                        .as_ref()
                        .is_ok_and(|m| Some(crate::stamp::Stamp::of(m)) == seen.stamp)
            })
            .map_or_else(
                || read_saved(&path, campaign).is_ok_and(|run| run.id == id),
                |seen| seen.id == Some(id),
            )
        {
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
    match found.as_slice() {
        [path] => Ok(path.clone()),
        [] => Err(FindRunFault::File(format!(
            "Run {id} was not found in {}.",
            directory.display()
        ))),
        _ => Err(FindRunFault::File(format!(
            "Several files use run {id}: {}. Keep one file for this fight.",
            found
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Where a saved run stands, as the Encounters page sorts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Unfinished,
    Ended,
}

/// R41: why the campaign's run folder cannot be listed. This one value gives the footer
/// sentence, its tone, and what In progress and History say in place of their rows. The
/// Encounters snapshot holds it; the next list read that succeeds ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunFolderFault {
    /// The folder is not there: it may have been moved or renamed. A warning.
    Missing(PathBuf),
    /// The folder is there, and Splat cannot list it. An error. `cause` is plain words.
    Unreadable {
        folder: PathBuf,
        cause: &'static str,
    },
    /// The run folder setting names no folder Splat can use: its own complete sentence.
    Setting(String),
}

impl RunFolderFault {
    /// The one read of a run folder's files: a folder that is not there is `Missing`, any
    /// other failure `Unreadable`. `Run::list` and `find_run` both read through it.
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
        // The cause's words have one owner, shared with every file fault.
        Self::Unreadable {
            folder: folder.to_path_buf(),
            cause: splat_content::file_fault::FileFault::read(folder, error).cause(),
        }
    }

    /// The footer's sentence: what is wrong, with the folder, and what the DM can do. The
    /// footer offers Edit run folder beside it.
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

    /// The tone of `message`: a folder that is not there, or a setting, is a warning; a folder
    /// that cannot be read is an error.
    pub fn severity(&self) -> crate::design::outcome::Severity {
        match self {
            Self::Missing(_) | Self::Setting(_) => crate::design::outcome::Severity::NeedsFixing,
            Self::Unreadable { .. } => crate::design::outcome::Severity::CannotRead,
        }
    }

    /// The tone of `message` where a page paints it as a message: the tone of `severity`.
    pub fn tone(&self) -> crate::design::Tone {
        match self.severity() {
            crate::design::outcome::Severity::NeedsFixing => crate::design::Tone::Warning,
            crate::design::outcome::Severity::CannotRead
            | crate::design::outcome::Severity::NotSaved => crate::design::Tone::Error,
        }
    }

    /// What In progress (`ended` false) or History (`ended` true) says in place of its rows.
    pub fn list_words(&self, ended: bool) -> &'static str {
        match (self, ended) {
            (Self::Missing(_), false) => {
                "Splat cannot find the run folder, so it cannot show unfinished runs."
            }
            (Self::Missing(_), true) => {
                "Splat cannot find the run folder, so it cannot show ended fights."
            }
            (Self::Unreadable { .. }, false) => {
                "Splat cannot read the run folder, so it cannot show unfinished runs."
            }
            (Self::Unreadable { .. }, true) => {
                "Splat cannot read the run folder, so it cannot show ended fights."
            }
            (Self::Setting(_), false) => {
                "Splat has no run folder to read, so it cannot show unfinished runs."
            }
            (Self::Setting(_), true) => {
                "Splat has no run folder to read, so it cannot show ended fights."
            }
        }
    }
}

/// One saved run, as the Encounters page lists it.
#[derive(Clone, PartialEq, Eq)]
pub struct SavedRunInfo {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    /// The encounter it came from, if the save says.
    pub source: Option<Uuid>,
    pub encounter: String,
    pub label: String,
    pub standing: Standing,
    /// The run is still in Setup: combat has not begun. A typed fact, so no decision reads
    /// the label's words (`Copy 2 · ` and `Changed on disk · ` come before the state).
    pub setup: bool,
    pub saved_at: Option<u64>,
    /// Who holds values not sent to D&D Beyond.
    pub unsent: Vec<String>,
    /// The print of the bytes the row was drawn from (`None`: the list could not read them). A
    /// delete from the row removes only that file (`DeletedRun::delete`).
    pub seen: Option<splat_campaign::file_batch::Print>,
}

#[cfg(any(test, feature = "test-support"))]
impl SavedRunInfo {
    /// A listed run with no saved metadata beyond its encounter and standing.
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
            source: None,
            label: String::new(),
            setup: false,
            saved_at: None,
            unsent: Vec::new(),
            seen: None,
        }
    }
}

/// What a saved-fight action saw. A later list refresh cannot retarget a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunTarget {
    pub path: PathBuf,
    pub id: Option<Uuid>,
    pub seen: Option<splat_campaign::file_batch::Print>,
}

impl SavedRunInfo {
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
        self.path == path
            && self.id == Some(run)
            && self.seen == Some(splat_campaign::file_batch::Print::of(bytes))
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
        let path = runs
            .recheck(directory, campaign, id)
            .map_err(|why| match why {
                FindRunFault::Folder(folder) => folder.message(),
                FindRunFault::File(words) => words,
            })?;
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
    /// The file is gone, but the system did not confirm it: the DM's words.
    unsynced: Option<String>,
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
        if let Some(why) = &self.unsynced {
            words = words.then(crate::sentence!(
                "Check the file. {}.",
                why.trim_end_matches('.')
            ));
        }
        words
    }
}

impl DeletedRun {
    pub fn outcome<A>(&self, action: A) -> design::outcome::KeptOutcome<A> {
        use design::outcome::{Fault, FaultMessage, KeptOutcome, Said, UndoStep, Verb};
        let undo =
            UndoStep::of(Verb::Delete, format!("run “{}”", self.encounter)).pressed_as(action);
        if self.unsent.is_empty() && self.unsynced.is_none() {
            Said::new(self.cause()).undo(undo).into()
        } else {
            KeptOutcome::Fault(FaultMessage::new(self), undo)
        }
    }

    /// One deletion warning on every page, including the way to keep unsent changes.
    pub fn message(&self) -> String {
        design::outcome::Fault::cause(self).as_str().to_owned()
    }

    /// Remove the run's file: only the file the row was drawn from (`info.seen`). The Undo keeps
    /// the exact bytes the remove took; nothing here reads the file to make its own baseline.
    pub fn delete(info: &SavedRunInfo) -> Result<Self, String> {
        use splat_campaign::file_batch::Action;
        let seen = info
            .seen
            .as_ref()
            .ok_or_else(|| Refusal::Changed.explain(&info.path, Action::DeleteRun))?;
        let saved_at = fs::metadata(&info.path)
            .and_then(|metadata| metadata.modified())
            .ok();
        use splat_campaign::file_batch::{Refusal, Written, remove_seen, unsynced_words};
        let (bytes, unsynced) = match remove_seen(&info.path, seen) {
            Written::Done(removed) => (removed.into_undo(), None),
            // Gone: the Undo is made, and the fault shows in the deletion's message.
            Written::Unsynced(removed, error) => (
                removed.into_undo(),
                Some(unsynced_words(&info.path, &error)),
            ),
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
            unsynced,
        })
    }
    /// Put the file back as it was. A file that has since appeared there stays.
    pub fn restore(&self) -> Result<(), String> {
        // A first creation, with the time the run was saved, so it keeps its place in the lists
        // (they sort by that time). The time is set on the new bytes before they get the name,
        // so a file that a sync put at the path since keeps its bytes and its own time.
        match splat_campaign::file_batch::create_dated(&self.path, &self.bytes, self.saved_at) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(splat_campaign::file_batch::Refusal::Exists.words(&self.path))
            }
            Err(error) => Err(splat_content::file_fault::on_write(&self.path)(error)),
        }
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

/// The active campaign's deletion results. Encounters and the plan share the
/// tickets and the bytes. Re-reading either page leaves the other fights alone.
#[derive(Clone, Default)]
pub struct RunDeletions(std::rc::Rc<std::cell::RefCell<Deletions>>);

#[derive(Default)]
struct Deletions {
    files: design::Results<RunFile, DeletedRun>,
    rows: FooterIndex<()>,
    replaced: FooterIndex<(), std::collections::HashSet<u64>>,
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
            .undo_by(ticket, DeletedRun::restore)
            .map(drop)
    }

    pub fn revision(&self) -> design::memo::Revision {
        self.0.borrow().files.revision()
    }

    pub fn replaces(&self, action: u64) -> bool {
        let held = self.0.borrow();
        held.replaced
            .get(held.files.revision(), (), || {
                held.files
                    .newest_first(&())
                    .filter_map(|row| row.value().replaces)
                    .collect()
            })
            .contains(&action)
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
    if ended {
        format!("Ended · Round {}", round.max(1))
    } else {
        let state = if round == 0 {
            "Setup".to_owned()
        } else {
            format!("Round {round}")
        };
        if paused {
            format!("{state} · Paused")
        } else {
            state
        }
    }
}

/// Where a run's own text ends. Saved runs hold both parts in one string.
pub const SETUP_HEADING: &str = "## Setup (DM reference)";
