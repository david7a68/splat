//! The fight's file, changes waiting for it and the outcome of the conditional write.
use super::*;
use crate::design::results::{Cause, FailedAct, File, Folder, Recovery, Refusal, Step};
use splat_campaign::file_batch::{self, Written};

pub(super) struct Saving {
    state: Save,
    // The last write can still need confirmation after a different write fails.
    warning: Option<String>,
    // The file beside this run still needs comparison, even during a replacement.
    // Keep its name until this destination is written or the run takes a new file.
    displaced: Option<Arc<DisplacedFile>>,
}

/// A refused step may have started from clean memory. A later edit still needs a save
/// even while an outside change blocks polling.
enum Save {
    Saved,
    Dirty,
    Failed(SaveFailure),
    Conflict { pending: bool },
}

pub(super) enum SaveMove {
    Open(Storage),
    Edit,
    Dismiss,
    Replace(Option<Bytes>),
    DismissWarning,
    Written {
        receipt: Receipt,
        pending: bool,
    },
    Refused(WriteFault),
    #[cfg(any(test, feature = "test-support"))]
    Fixture(bool),
    #[cfg(test)]
    Clean,
    #[cfg(test)]
    Read(Vec<u8>),
}

pub(super) struct Receipt {
    pub(super) bytes: Bytes,
    warning: Option<String>,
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
        let displaced = match self {
            Self::NotRestored(file) => Some(file.as_ref()),
            _ => displaced,
        };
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
            warning: None,
            displaced: None,
        }
    }

    pub(super) fn pending(&self) -> bool {
        match &self.state {
            Save::Saved => false,
            Save::Dirty | Save::Failed(_) => true,
            Save::Conflict { pending } => *pending,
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
                self.saving.warning = None;
                self.saving.displaced = None;
                self.plan_join = None;
                self.undo_refused = None;
                if saved { Saved } else { Dirty }
            }
            SaveMove::DismissWarning => {
                self.saving.warning = None;
                return;
            }
            SaveMove::Dismiss => match self.saving.state {
                Failed(_) => Dirty,
                _ => return,
            },
            SaveMove::Edit => match &mut self.saving.state {
                Saved => Dirty,
                Conflict { pending } => {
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
            SaveMove::Written { receipt, pending } => {
                baseline(Some(receipt.bytes));
                if self.saving.displaced.take().is_some() || self.saving.blocked() {
                    self.undo_refused = None;
                }
                self.saving.warning = receipt.warning;
                if pending { Dirty } else { Saved }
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
        self.write_to(None, bytes)
            .map_err(|fault| self.refuse_write(act, fault))
    }

    /// A candidate copy has its own path and no baseline. Its refusal belongs
    /// to the copy action alone, so it cannot change the current file's state.
    pub(super) fn write_copy(
        &mut self,
        copy: &Storage,
        bytes: Result<Bytes, String>,
    ) -> Result<Receipt, String> {
        self.write_to(Some(copy), bytes)
            .map_err(|fault| fault.refusal(FailedAct::SaveRun, None).words().to_string())
    }

    fn write_to(
        &mut self,
        copy: Option<&Storage>,
        bytes: Result<Bytes, String>,
    ) -> Result<Receipt, WriteFault> {
        let storage = copy
            .or(self.storage.as_ref())
            .expect("a write has a destination");
        let bytes = bytes.map_err(WriteFault::failed)?;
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
        let write = || file_batch::write(path, storage.baseline().map(|bytes| &**bytes), &bytes);
        #[cfg(test)]
        let result = self.writes.pop_front().flatten().unwrap_or_else(write);
        #[cfg(not(test))]
        let result = write();
        let warning = Self::check_write(path, result)?;
        Ok(Receipt { bytes, warning })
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
        self.fight.writes.push_back(Some(Written::NotRestored {
            kept: self.path().unwrap().with_file_name("displaced.json"),
            error: std::io::Error::other("restore failed"),
        }));
    }

    /// The file's diagnosis, also used when the footer is behind a close dialog.
    pub fn save_problem(&self) -> Option<String> {
        self.fight
            .saving
            .problem()
            .map(|reason| reason.reason().to_string())
    }

    pub fn folder_warning(&self) -> Option<&str> {
        self.fight.saving.warning.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Columns of the transition table. Split both pending values and the two
    // causes of a retryable failure so that even a change of diagnosis is visible.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Case {
        Saved,
        Dirty,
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

    fn snapshot(case: Case, warning: Option<&str>, kept: Option<Arc<DisplacedFile>>) -> Saving {
        use Case::*;
        let state = match case {
            Saved => Save::Saved,
            Dirty => Save::Dirty,
            Io => Save::Failed(SaveFailure::Other("Write failed.".into())),
            Folder => Save::Failed(SaveFailure::FolderGone("Runs".into())),
            Conflict | PendingConflict => Save::Conflict {
                pending: case == PendingConflict,
            },
        };
        Saving {
            state,
            warning: warning.map(str::to_owned),
            displaced: kept,
        }
    }

    fn footer(case: Case, kept: Option<&DisplacedFile>) -> String {
        use Case::*;
        let (cause, recovery) = match case {
            Saved | Dirty => return String::new(),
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
        let columns = [Saved, Dirty, Io, Folder, Conflict, PendingConflict];
        let [s, d, i, f, c, p] = columns;
        let dir = tempfile::tempdir().unwrap();
        let open = |bytes| {
            SaveMove::Open(Storage::new(
                dir.path().join("Fight.json"),
                dir.path().to_owned(),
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
                for warning in [None, Some("Earlier warning.")] {
                    let keep = old.as_deref();
                    let mut check = |name: &str,
                                     change: Option<SaveMove>,
                                     row: [Case; 6],
                                     kept: Option<&DisplacedFile>,
                                     after: Option<&str>| {
                        let mut run = super::super::tests::run();
                        run.fight.save_step(open(None));
                        run.fight.saving = snapshot(start, warning, old.clone());
                        if let Some(change) = change {
                            run.fight.save_step(change);
                        } else {
                            run.fight
                                .writes
                                .push_back(Some(Written::Refused(file_batch::Refusal::Exists)));
                            if run.write_recovery_copy().is_ok() {
                                failures.push("refused copy published".to_owned());
                            }
                        }
                        let saving = &run.fight.saving;
                        let actual = match &saving.state {
                            Save::Saved => s,
                            Save::Dirty => d,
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
                        let pending = matches!(expected, Dirty | Io | Folder | PendingConflict);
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
                            [Some(footer(expected, kept)), after.map(str::to_owned)]
                                .into_iter()
                                .flatten()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                        if got != want {
                            failures.push(format!(
                                "{start:?} displaced={} warning={warning:?} -> {name}: expected {want:?}, got {got:?}",
                                old.is_some()
                            ));
                        }
                    };
                    check("open saved", Some(open(Some(vec![1]))), [s; 6], None, None);
                    check("open new", Some(open(None)), [d; 6], None, None);
                    check(
                        "dismiss",
                        Some(SaveMove::Dismiss),
                        [s, d, d, d, c, p],
                        keep,
                        warning,
                    );
                    check(
                        "dismiss warning",
                        Some(SaveMove::DismissWarning),
                        columns,
                        keep,
                        None,
                    );
                    check(
                        "edit",
                        Some(SaveMove::Edit),
                        [d, d, i, f, p, p],
                        keep,
                        warning,
                    );
                    for bytes in [None, Some(Bytes::New(vec![1]))] {
                        check(
                            "replace",
                            Some(SaveMove::Replace(bytes)),
                            [d; 6],
                            keep,
                            warning,
                        );
                    }
                    check("refused copy", None, columns, keep, warning);
                    for next in [None, Some("New warning.")] {
                        check(
                            "written",
                            Some(written(false, next.map(str::to_owned))),
                            [s; 6],
                            None,
                            next,
                        );
                        check(
                            "written pending",
                            Some(written(true, next.map(str::to_owned))),
                            [d; 6],
                            None,
                            next,
                        );
                    }
                    let refused = |fault| Some(SaveMove::Refused(fault));
                    check(
                        "changed",
                        refused(WriteFault::Changed),
                        [c, p, p, p, c, p],
                        keep,
                        warning,
                    );
                    check(
                        "not restored",
                        refused(WriteFault::NotRestored(new.clone())),
                        [c, p, p, p, c, p],
                        Some(&new),
                        warning,
                    );
                    check(
                        "I/O",
                        refused(WriteFault::failed("Write failed.".into())),
                        [s, i, i, i, c, p],
                        keep,
                        warning,
                    );
                    check(
                        "missing folder",
                        refused(WriteFault::Failed(SaveFailure::FolderGone("Runs".into()))),
                        [s, f, f, f, c, p],
                        keep,
                        warning,
                    );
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
