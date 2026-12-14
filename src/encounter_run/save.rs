//! The fight's file, changes waiting for it and the outcome of the conditional write.
use super::*;
use crate::design::results::{Cause, FailedAct, File, Folder, Recovery, Refusal, Step};
use splat_campaign::file_batch::{self, Written};

#[derive(Clone)]
pub(super) struct Saving {
    state: Save,
    // The file beside this run still needs comparison, even during a replacement.
    // Keep its name until this destination is written or the run takes a new file.
    displaced: Option<Arc<DisplacedFile>>,
}

/// A refused step may have started from clean memory. A later edit still needs a save
/// even while an outside change blocks polling.
#[derive(Clone)]
enum Save {
    Saved,
    Dirty,
    Unconfirmed { pending: bool, warning: String },
    Failed(SaveFailure),
    Conflict { pending: bool },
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
pub(super) enum SaveFailure {
    FolderGone(PathBuf),
    Other(String),
}

#[derive(Clone)]
pub(super) enum WriteFault {
    Failed(SaveFailure),
    Changed,
    NotRestored(Arc<DisplacedFile>),
}

impl WriteFault {
    fn failed(words: String) -> Self {
        Self::Failed(SaveFailure::Other(words))
    }

    /// One diagnosis for the file, with the act that the DM tried on each surface.
    fn refusal(&self, act: FailedAct, displaced: Option<&DisplacedFile>) -> Refusal {
        let (cause, step, detail) = match self {
            Self::Changed | Self::NotRestored(_) => {
                (Cause::Changed(File::RunFile), Step::KeepRun, None)
            }
            Self::Failed(SaveFailure::FolderGone(root)) => (
                Cause::FolderGone(Folder::Runs),
                Step::PutFolderBack(Folder::Runs),
                Some(format!(
                    "Campaign or run folder is gone: {}.",
                    root.display()
                )),
            ),
            Self::Failed(SaveFailure::Other(words)) => (
                Cause::NotChanged(File::RunFile),
                Step::FixOutside(Folder::Runs),
                Some(words.clone()),
            ),
        };
        // File detail replaces the generic cause. Keep the changed-file diagnosis
        // beside its choices even when the recovery path adds a second sentence.
        let detail = detail
            .and_then(view::outside_words)
            .or_else(|| displaced.map(|_| cause.words()));
        let mut refusal = Refusal::new(act, cause, Recovery::First(step));
        if let Some(words) = detail {
            refusal = refusal.with_file_detail(words);
        }
        if let Some(file) = displaced.and_then(|file| view::outside_words(file.words())) {
            refusal = refusal.with_file_detail(file);
        }
        refusal
    }
}

impl Saving {
    pub(super) fn new() -> Self {
        Self {
            state: Save::Dirty,
            displaced: None,
        }
    }

    pub(super) fn pending(&self) -> bool {
        match &self.state {
            Save::Saved => false,
            Save::Dirty | Save::Failed(_) => true,
            Save::Unconfirmed { pending, .. } | Save::Conflict { pending } => *pending,
        }
    }

    pub(super) fn blocked(&self) -> bool {
        matches!(self.state, Save::Conflict { .. })
    }

    pub(super) fn not_saved(&self) -> bool {
        self.blocked() || matches!(self.state, Save::Failed(_))
    }

    pub(super) fn problem(&self) -> Option<Refusal> {
        let fault = match &self.state {
            Save::Conflict { .. } => WriteFault::Changed,
            Save::Failed(failure) => WriteFault::Failed(failure.clone()),
            _ => return None,
        };
        Some(fault.refusal(FailedAct::SaveRun, self.displaced.as_deref()))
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
        self.saving.state = match change {
            SaveMove::Open(storage) => {
                let saved = storage.baseline().is_some();
                self.storage = Some(storage);
                self.saving.displaced = None;
                self.plan_join = None;
                if saved { Saved } else { Dirty }
            }
            SaveMove::Dismiss => match self.saving.state {
                Unconfirmed { .. } | Failed(_) => {
                    if pending {
                        Dirty
                    } else {
                        Saved
                    }
                }
                _ => return,
            },
            SaveMove::Edit => match &mut self.saving.state {
                Saved => Dirty,
                Unconfirmed { pending, .. } | Conflict { pending } => {
                    *pending = true;
                    return;
                }
                Dirty | Failed(_) => return,
            },
            SaveMove::Replace(bytes) => {
                baseline(bytes);
                self.undo_refused = None;
                Dirty
            }
            SaveMove::Copy => {
                baseline(None);
                self.saving.displaced = None;
                self.undo_refused = None;
                Dirty
            }
            SaveMove::Written { receipt, pending } => {
                baseline(Some(receipt.bytes));
                if self.saving.displaced.take().is_some() || self.saving.blocked() {
                    self.undo_refused = None;
                }
                match receipt.warning {
                    Some(warning) => Unconfirmed { pending, warning },
                    None if pending => Dirty,
                    None => Saved,
                }
            }
            SaveMove::Refused(fault) => match fault {
                WriteFault::Changed => Conflict { pending },
                WriteFault::NotRestored(file) => {
                    self.saving.displaced = Some(file);
                    Conflict { pending }
                }
                // A failed attempt cannot settle an earlier file conflict. The
                // attempt keeps its own reason until its caller dismisses it.
                WriteFault::Failed(failure) if pending && !self.saving.blocked() => Failed(failure),
                WriteFault::Failed(_) => return,
            },
            SaveMove::Rollback(before, bytes) => {
                baseline(bytes.map(Bytes::Kept));
                self.saving = before;
                return;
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
            .map_err(WriteFault::failed)
            .and_then(|bytes| {
                let storage = self.storage.as_ref().expect("a write has a destination");
                let parent = storage
                    .path
                    .parent()
                    .ok_or_else(|| WriteFault::failed("Invalid run location".into()))?;
                if !storage.root.is_dir() {
                    return Err(WriteFault::Failed(SaveFailure::FolderGone(
                        storage.root.clone(),
                    )));
                }
                fs::create_dir_all(parent).map_err(|e| {
                    WriteFault::failed(splat_content::file_fault::on_make_folder(parent)(e))
                })?;
                let path = &storage.path;
                let write =
                    || file_batch::write(path, storage.baseline().map(|bytes| &**bytes), &bytes);
                #[cfg(test)]
                let result = self.next_write.take().unwrap_or_else(write);
                #[cfg(not(test))]
                let result = write();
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
            Written::Refused(refusal) => Err(WriteFault::failed(refusal.words(path))),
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
        fault.refusal(act, self.saving.displaced.as_deref())
    }
}

impl Run {
    #[cfg(test)]
    pub(crate) fn fail_next_restore(&mut self) {
        self.fight.next_write = Some(Written::NotRestored {
            kept: self.path().unwrap().with_file_name("displaced.json"),
            error: std::io::Error::other("restore failed"),
        });
    }

    /// The file's diagnosis, also used when the footer is behind a close dialog.
    pub fn save_problem(&self) -> Option<String> {
        self.fight
            .saving
            .problem()
            .map(|reason| reason.reason().to_string())
    }

    pub(super) fn folder_warning(&self) -> Option<&str> {
        match &self.fight.saving.state {
            Save::Unconfirmed { warning, .. } => Some(warning),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Columns of the transition table. Split the two pending bits and the two
    // causes of a retryable failure so that even a change of diagnosis is visible.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Saved,
        Dirty,
        Warning,
        PendingWarning,
        Io,
        Folder,
        Conflict,
        PendingConflict,
    }

    fn file(name: &str) -> Arc<DisplacedFile> {
        Arc::new(DisplacedFile {
            path: "Fight.json".into(),
            kept: name.into(),
            error: std::io::Error::other("restore failed"),
        })
    }

    fn snapshot(case: Case, kept: Option<Arc<DisplacedFile>>) -> Saving {
        use Case::*;
        let state = match case {
            Saved => Save::Saved,
            Dirty => Save::Dirty,
            Warning | PendingWarning => Save::Unconfirmed {
                pending: case == PendingWarning,
                warning: "Folder unconfirmed.".into(),
            },
            Io => Save::Failed(SaveFailure::Other("Write failed.".into())),
            Folder => Save::Failed(SaveFailure::FolderGone("Runs".into())),
            Conflict | PendingConflict => Save::Conflict {
                pending: case == PendingConflict,
            },
        };
        Saving {
            state,
            displaced: kept,
        }
    }

    fn footer(case: Case, kept: Option<&DisplacedFile>) -> String {
        use Case::*;
        let (cause, recovery) = match case {
            Saved | Dirty => return String::new(),
            Warning | PendingWarning => return "Folder unconfirmed.".into(),
            Io => ("Write failed.", "Fix the run folder outside Splat first."),
            Folder => (
                "Campaign or run folder is gone: Runs.",
                "Put the run folder back first.",
            ),
            Conflict | PendingConflict => (
                "The run file changed on disk.",
                "Choose how to keep this run first.",
            ),
        };
        let detail = kept.map_or_else(String::new, |file| format!(" {}", file.words()));
        format!("{cause}{detail} {recovery}")
    }

    #[test]
    fn every_save_move_keeps_the_state_and_footer_together() {
        use Case::*;
        let columns = [
            Saved,
            Dirty,
            Warning,
            PendingWarning,
            Io,
            Folder,
            Conflict,
            PendingConflict,
        ];
        let [s, d, u, v, i, f, c, p] = columns;
        let open = |bytes| {
            SaveMove::Open(Storage::new(
                "Fight.json".into(),
                "Runs".into(),
                Uuid::nil(),
                bytes,
            ))
        };
        let written = |pending, warning| SaveMove::Written {
            receipt: Receipt {
                bytes: Bytes::New(vec![1]),
                warning,
            },
            pending,
        };
        let new = file("New.json");
        let mut failures = Vec::new();
        for (column, start) in columns.into_iter().enumerate() {
            for old in [None, Some(file("Old.json"))] {
                let keep = old.as_deref();
                let mut check =
                    |name: &str, change: SaveMove, row: [Case; 8], kept: Option<&DisplacedFile>| {
                        let mut run = super::super::tests::run();
                        run.fight.save_step(open(None));
                        run.fight
                            .save_step(SaveMove::Rollback(snapshot(start, old.clone()), None));
                        run.fight.save_step(change);
                        let saving = &run.fight.saving;
                        let actual = match &saving.state {
                            Save::Saved => s,
                            Save::Dirty => d,
                            Save::Unconfirmed { pending: false, .. } => u,
                            Save::Unconfirmed { pending: true, .. } => v,
                            Save::Failed(SaveFailure::Other(_)) => i,
                            Save::Failed(SaveFailure::FolderGone(_)) => f,
                            Save::Conflict { pending: false } => c,
                            Save::Conflict { pending: true } => p,
                        };
                        let frame = crate::design::outcome::PaneFrame::new();
                        let words = run
                            .run_messages(&frame, false)
                            .into_plain()
                            .into_iter()
                            .map(|line| line.words)
                            .collect::<Vec<_>>()
                            .join(" ");
                        let expected = row[column];
                        let pending = matches!(
                            expected,
                            Dirty | PendingWarning | Io | Folder | PendingConflict
                        );
                        let got = (
                            actual,
                            saving.pending(),
                            saving.displaced.as_ref().map(|file| &file.kept),
                            words,
                        );
                        let want = (
                            expected,
                            pending,
                            kept.map(|file| &file.kept),
                            footer(expected, kept),
                        );
                        if got != want {
                            failures.push(format!(
                                "{start:?} displaced={} -> {name}: expected {want:?}, got {got:?}",
                                old.is_some()
                            ));
                        }
                    };
                check("open saved", open(Some(vec![1])), [s; 8], None);
                check("open new", open(None), [d; 8], None);
                check("dismiss", SaveMove::Dismiss, [s, d, s, d, d, d, c, p], keep);
                check("edit", SaveMove::Edit, [d, d, v, v, i, f, p, p], keep);
                for bytes in [None, Some(Bytes::New(vec![1]))] {
                    check("replace", SaveMove::Replace(bytes), [d; 8], keep);
                }
                check("copy", SaveMove::Copy, [d; 8], None);
                check("written", written(false, None), [s; 8], None);
                check("written pending", written(true, None), [d; 8], None);
                let warning = || Some("Folder unconfirmed.".into());
                check("unconfirmed", written(false, warning()), [u; 8], None);
                check(
                    "unconfirmed pending",
                    written(true, warning()),
                    [v; 8],
                    None,
                );
                let refused = SaveMove::Refused;
                check(
                    "changed",
                    refused(WriteFault::Changed),
                    [c, p, c, p, p, p, c, p],
                    keep,
                );
                check(
                    "not restored",
                    refused(WriteFault::NotRestored(new.clone())),
                    [c, p, c, p, p, p, c, p],
                    Some(&new),
                );
                check(
                    "I/O",
                    refused(WriteFault::failed("Write failed.".into())),
                    [s, i, u, i, i, i, c, p],
                    keep,
                );
                check(
                    "missing folder",
                    refused(WriteFault::Failed(SaveFailure::FolderGone("Runs".into()))),
                    [s, f, u, f, f, f, c, p],
                    keep,
                );
                for prior in columns {
                    for restored in [None, Some(file("Prior.json"))] {
                        check(
                            "rollback",
                            SaveMove::Rollback(snapshot(prior, restored.clone()), None),
                            [prior; 8],
                            restored.as_deref(),
                        );
                    }
                }
            }
        }
        assert!(
            failures.is_empty(),
            "save transition failures:\n{}",
            failures.join("\n")
        );
    }
}
