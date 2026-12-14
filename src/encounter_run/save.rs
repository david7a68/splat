//! The fight's file, changes waiting for it and the outcome of the conditional write.
use super::*;
use crate::design::results::{Cause, FailedAct, File, Folder, Recovery, Refusal, Step};
use splat_campaign::file_batch::{self, Written};

#[derive(Clone)]
pub(super) struct Saving(Save);

/// A refused step may have started from clean memory. A later edit still needs a save
/// even while an outside change blocks polling.
#[derive(Clone)]
enum Save {
    Saved,
    Dirty,
    Unconfirmed {
        pending: bool,
        warning: String,
    },
    Failed(Refusal),
    Conflict {
        pending: bool,
    },
    RestoreFailed {
        pending: bool,
        displaced: Arc<DisplacedFile>,
    },
}

pub(super) enum SaveMove {
    Open(Storage),
    Edit,
    Dismiss,
    Replace(Option<Bytes>),
    Copy,
    Written {
        receipt: Receipt,
        pending: bool,
    },
    Refused(WriteFault),
    Rollback(Saving, Option<FileBytes>),
    #[cfg(any(test, feature = "test-support"))]
    Fixture(bool),
    #[cfg(test)]
    Clean,
    #[cfg(test)]
    Read(Vec<u8>),
}

pub(super) struct Receipt {
    pub(super) bytes: Bytes,
    pub(super) warning: Option<String>,
}

pub(super) struct DisplacedFile {
    path: PathBuf,
    kept: PathBuf,
    error: std::io::Error,
}

impl DisplacedFile {
    fn words(&self) -> String {
        file_batch::not_restored_words(&self.path, &self.kept, &self.error)
    }
}

#[derive(Clone)]
pub(super) enum WriteFault {
    FolderGone(PathBuf),
    Changed,
    Failed(String),
    NotRestored(Arc<DisplacedFile>),
}

impl WriteFault {
    /// One diagnosis for the file, with the act that the DM tried on each surface.
    fn refusal(&self, act: FailedAct) -> Refusal {
        let (cause, step, detail) = match self {
            Self::Changed => (Cause::Changed(File::RunFile), Step::KeepRun, None),
            Self::NotRestored(file) => (
                Cause::Changed(File::RunFile),
                Step::KeepRun,
                Some(file.words()),
            ),
            Self::FolderGone(root) => (
                Cause::FolderGone(Folder::Runs),
                Step::PutFolderBack(Folder::Runs),
                Some(format!(
                    "Campaign or run folder is gone: {}.",
                    root.display()
                )),
            ),
            Self::Failed(words) => (
                Cause::NotChanged(File::RunFile),
                Step::FixOutside(Folder::Runs),
                Some(words.clone()),
            ),
        };
        let refusal = Refusal::new(act, cause, Recovery::First(step));
        match detail.and_then(view::outside_words) {
            Some(words) => refusal.with_file_detail(words),
            None => refusal,
        }
    }
}

impl Saving {
    pub(super) fn new() -> Self {
        Self(Save::Dirty)
    }

    pub(super) fn pending(&self) -> bool {
        match &self.0 {
            Save::Saved => false,
            Save::Dirty | Save::Failed(_) => true,
            Save::Unconfirmed { pending, .. }
            | Save::Conflict { pending }
            | Save::RestoreFailed { pending, .. } => *pending,
        }
    }

    pub(super) fn blocked(&self) -> bool {
        matches!(self.0, Save::Conflict { .. } | Save::RestoreFailed { .. })
    }

    pub(super) fn not_saved(&self) -> bool {
        self.blocked() || matches!(self.0, Save::Failed(_))
    }

    pub(super) fn problem(&self) -> Option<Refusal> {
        match &self.0 {
            Save::Conflict { .. } => Some(WriteFault::Changed.refusal(FailedAct::SaveRun)),
            Save::RestoreFailed { displaced, .. } => {
                Some(WriteFault::NotRestored(displaced.clone()).refusal(FailedAct::SaveRun))
            }
            Save::Failed(reason) => Some(reason.clone()),
            _ => None,
        }
    }
}

impl Fight {
    /// The only move of the save state. A published write moves the baseline and the
    /// planned group's ticket together, after the step has taken its place in history.
    pub(super) fn save_step(&mut self, change: SaveMove) {
        use Save::*;
        let pending = self.saving.pending();
        let mut baseline = |bytes| {
            if let Some(storage) = self.storage.as_mut() {
                storage.set_baseline(
                    bytes,
                    &mut self.plan_join,
                    self.history.last().map(|step| step.id),
                );
            }
        };
        self.saving.0 = match change {
            SaveMove::Open(storage) => {
                let saved = storage.baseline().is_some();
                self.storage = Some(storage);
                self.plan_join = None;
                if saved { Saved } else { Dirty }
            }
            SaveMove::Dismiss => match self.saving.0 {
                Unconfirmed { .. } | Failed(_) => {
                    if pending {
                        Dirty
                    } else {
                        Saved
                    }
                }
                _ => return,
            },
            SaveMove::Edit => match &mut self.saving.0 {
                Saved => Dirty,
                Unconfirmed { pending, .. }
                | Conflict { pending }
                | RestoreFailed { pending, .. } => {
                    *pending = true;
                    return;
                }
                Dirty | Failed(_) => return,
            },
            SaveMove::Replace(bytes) => {
                baseline(bytes);
                if let RestoreFailed { pending, .. } = &mut self.saving.0 {
                    *pending = true;
                    return;
                }
                self.undo_refused = None;
                Dirty
            }
            SaveMove::Copy => {
                baseline(None);
                self.undo_refused = None;
                Dirty
            }
            SaveMove::Written { receipt, pending } => {
                baseline(Some(receipt.bytes));
                if self.saving.blocked() {
                    self.undo_refused = None;
                }
                match receipt.warning {
                    Some(warning) => Unconfirmed { pending, warning },
                    None if pending => Dirty,
                    None => Saved,
                }
            }
            SaveMove::Refused(fault) => match fault {
                WriteFault::NotRestored(displaced) => RestoreFailed { pending, displaced },
                _ if self.saving.blocked() => return,
                WriteFault::Changed => Conflict { pending },
                _ if pending => Failed(fault.refusal(FailedAct::SaveRun)),
                _ => return,
            },
            SaveMove::Rollback(before, bytes) => {
                baseline(bytes.map(Bytes::Kept));
                before.0
            }
            #[cfg(any(test, feature = "test-support"))]
            SaveMove::Fixture(true) => Conflict { pending },
            #[cfg(any(test, feature = "test-support"))]
            SaveMove::Fixture(false) => {
                if pending {
                    Dirty
                } else {
                    Saved
                }
            }
            #[cfg(test)]
            SaveMove::Clean => Saved,
            #[cfg(test)]
            SaveMove::Read(bytes) => {
                baseline(Some(Bytes::New(bytes)));
                Saved
            }
        };
    }

    pub(super) fn write(
        &mut self,
        act: FailedAct,
        bytes: Result<Bytes, String>,
    ) -> Result<Receipt, Refusal> {
        bytes
            .map_err(WriteFault::Failed)
            .and_then(|bytes| {
                let storage = self.storage.as_ref().expect("a write has a destination");
                let parent = storage
                    .path
                    .parent()
                    .ok_or_else(|| WriteFault::Failed("Invalid run location".into()))?;
                if !storage.root.is_dir() {
                    return Err(WriteFault::FolderGone(storage.root.clone()));
                }
                fs::create_dir_all(parent).map_err(|e| {
                    WriteFault::Failed(splat_content::file_fault::on_make_folder(parent)(e))
                })?;
                let path = &storage.path;
                let result =
                    file_batch::write(path, storage.baseline().map(|bytes| &**bytes), &bytes);
                let warning = Self::check_write(path, result)?;
                Ok(Receipt { bytes, warning })
            })
            .map_err(|fault| self.refuse_write(act, fault))
    }

    pub(super) fn check_write(
        path: &Path,
        result: Written<()>,
    ) -> Result<Option<String>, WriteFault> {
        use file_batch::Refusal as FileRefusal;
        match result {
            Written::Done(()) => Ok(None),
            outcome @ Written::Unsynced(..) => Ok(outcome.words(path)),
            Written::Refused(FileRefusal::Changed | FileRefusal::Exists) => {
                Err(WriteFault::Changed)
            }
            Written::Refused(refusal) => Err(WriteFault::Failed(refusal.words(path))),
            Written::NotRestored { kept, error } => {
                Err(WriteFault::NotRestored(Arc::new(DisplacedFile {
                    path: path.to_owned(),
                    kept,
                    error,
                })))
            }
        }
    }

    pub(super) fn refuse_write(&mut self, act: FailedAct, fault: WriteFault) -> Refusal {
        self.save_step(SaveMove::Refused(fault.clone()));
        let mut refusal = fault.refusal(act);
        if let Save::RestoreFailed { displaced, .. } = &self.saving.0
            && !matches!(fault, WriteFault::NotRestored(_))
        {
            let detail = displaced.words();
            if let Some(words) = view::outside_words(detail) {
                refusal = refusal.with_file_detail(words);
            }
        }
        refusal
    }
}

impl Run {
    /// The file's diagnosis, also used when the footer is behind a close dialog.
    pub fn save_problem(&self) -> Option<String> {
        self.fight
            .saving
            .problem()
            .map(|reason| reason.reason().to_string())
    }

    pub(super) fn folder_warning(&self) -> Option<&str> {
        match &self.fight.saving.0 {
            Save::Unconfirmed { warning, .. } => Some(warning),
            _ => None,
        }
    }
}
