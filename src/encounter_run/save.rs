//! The fight's file, changes waiting for it and the outcome of the conditional write.
use super::*;
use crate::design::results::{Cause, FailedAct, File, Folder, Recovery, Refusal, Step};
use splat_campaign::file_batch::{self, Written};

pub(in crate::encounter_run) struct Saving {
    state: Save,
}

/// A refused step may have started from clean memory. A later edit still needs a save
/// even while an outside change blocks polling.
enum Save {
    Saved,
    Dirty,
    Failed(SaveFailure),
    Conflict { pending: bool },
}

pub(in crate::encounter_run) enum SaveMove {
    Open(Storage),
    Edit,
    Dismiss,
    Replace(Option<Bytes>),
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

/// Only a successful write supplies bytes for a new baseline.
pub(in crate::encounter_run) struct Receipt(Bytes);

impl Receipt {
    /// A move that put back its exact bytes is saved. A new serialization can
    /// already differ if publishing the step also changed the run.
    pub(in crate::encounter_run) fn pending(&self, run: &Run) -> bool {
        !matches!(self.0, Bytes::Kept(_)) && !run.is_held_in(&self.0)
    }
}

#[derive(Clone)]
pub(in crate::encounter_run) enum SaveFailure {
    FolderGone(PathBuf),
    Other(String),
}

#[derive(Clone)]
pub(in crate::encounter_run) enum WriteFault {
    Failed(SaveFailure),
    Changed,
}

impl WriteFault {
    fn failed(words: String) -> Self {
        Self::Failed(SaveFailure::Other(words))
    }

    /// One diagnosis for the file, with the act that the DM tried on each surface.
    fn refusal(&self, act: FailedAct) -> Refusal {
        let (cause, step, detail) = match self {
            Self::Changed => (Cause::Changed(File::RunFile), Step::KeepRun, None),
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
        let refusal = Refusal::new(act, cause, Recovery::First(step));
        match detail.and_then(view::outside_words) {
            Some(words) => refusal.with_file_detail(words),
            None => refusal,
        }
    }
}

impl Saving {
    pub(in crate::encounter_run) fn new() -> Self {
        Self { state: Save::Dirty }
    }

    pub(in crate::encounter_run) fn pending(&self) -> bool {
        match &self.state {
            Save::Saved => false,
            Save::Dirty | Save::Failed(_) => true,
            Save::Conflict { pending } => *pending,
        }
    }

    pub(in crate::encounter_run) fn blocked(&self) -> bool {
        matches!(self.state, Save::Conflict { .. })
    }

    pub(in crate::encounter_run) fn not_saved(&self) -> bool {
        self.blocked() || matches!(self.state, Save::Failed(_))
    }

    pub(in crate::encounter_run) fn problem(&self) -> Option<Refusal> {
        let fault = match &self.state {
            Save::Conflict { .. } => WriteFault::Changed,
            Save::Failed(failure) => WriteFault::Failed(failure.clone()),
            _ => return None,
        };
        Some(fault.refusal(FailedAct::SaveRun))
    }
}

impl Fight {
    /// The only move of the save state. A published write moves the baseline and the
    /// planned group's ticket together, after the step has taken its place in history.
    pub(in crate::encounter_run) fn save_step(&mut self, change: SaveMove) {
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
                self.plan_join = None;
                self.undo_refused = None;
                if saved { Saved } else { Dirty }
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
                baseline(Some(receipt.0));
                if self.saving.blocked() {
                    self.undo_refused = None;
                }
                if pending { Dirty } else { Saved }
            }
            SaveMove::Refused(fault) => match fault {
                WriteFault::Changed => Conflict { pending },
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

    pub(in crate::encounter_run) fn write(
        &mut self,
        act: FailedAct,
        bytes: Result<Bytes, String>,
    ) -> Result<Receipt, Refusal> {
        self.write_to(None, bytes)
            .map_err(|fault| self.refuse_write(act, fault))
    }

    /// A candidate copy has its own path and no baseline. Its refusal belongs
    /// to the copy action alone, so it cannot change the current file's state.
    pub(in crate::encounter_run) fn write_copy(
        &mut self,
        copy: &Storage,
        bytes: Result<Bytes, String>,
    ) -> Result<Receipt, String> {
        self.write_to(Some(copy), bytes)
            .map_err(|fault| fault.refusal(FailedAct::SaveRun).words().to_string())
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
        Self::check_write(path, result)?;
        Ok(Receipt(bytes))
    }

    pub(in crate::encounter_run) fn check_write(
        path: &Path,
        result: Written<()>,
    ) -> Result<(), WriteFault> {
        use file_batch::Refusal as FileRefusal;
        match result {
            Written::Done(()) => Ok(()),
            Written::Refused(FileRefusal::Changed | FileRefusal::Exists) => {
                Err(WriteFault::Changed)
            }
            Written::Refused(refusal) => Err(WriteFault::failed(refusal.words(path))),
        }
    }

    pub(in crate::encounter_run) fn refuse_write(
        &mut self,
        act: FailedAct,
        fault: WriteFault,
    ) -> Refusal {
        self.save_step(SaveMove::Refused(fault.clone()));
        fault.refusal(act)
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

    fn snapshot(case: Case) -> Saving {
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
        Saving { state }
    }

    fn footer(case: Case) -> String {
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
        format!("{cause} {recovery}")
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
        let written = |pending| SaveMove::Written {
            receipt: Receipt(Bytes::New(vec![1])),
            pending,
        };
        let mut failures = Vec::new();
        for (column, start) in columns.into_iter().enumerate() {
            {
                let mut check = |name: &str, change: Option<SaveMove>, row: [Case; 6]| {
                    let mut run = crate::encounter_run::tests::run();
                    run.fight.save_step(open(None));
                    run.fight.saving = snapshot(start);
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
                    let got = (actual, saving.pending(), words);
                    let want = (expected, pending, footer(expected));
                    if got != want {
                        failures.push(format!(
                            "{start:?} -> {name}: expected {want:?}, got {got:?}"
                        ));
                    }
                };
                check("open saved", Some(open(Some(vec![1]))), [s; 6]);
                check("open new", Some(open(None)), [d; 6]);
                check("dismiss", Some(SaveMove::Dismiss), [s, d, d, d, c, p]);
                check("edit", Some(SaveMove::Edit), [d, d, i, f, p, p]);
                for bytes in [None, Some(Bytes::New(vec![1]))] {
                    check("replace", Some(SaveMove::Replace(bytes)), [d; 6]);
                }
                check("refused copy", None, columns);
                check("written", Some(written(false)), [s; 6]);
                check("written pending", Some(written(true)), [d; 6]);
                let refused = |fault| Some(SaveMove::Refused(fault));
                check("changed", refused(WriteFault::Changed), [c, p, p, p, c, p]);
                check(
                    "I/O",
                    refused(WriteFault::failed("Write failed.".into())),
                    [s, i, i, i, c, p],
                );
                check(
                    "missing folder",
                    refused(WriteFault::Failed(SaveFailure::FolderGone("Runs".into()))),
                    [s, f, f, f, c, p],
                );
            }
        }
        assert!(
            failures.is_empty(),
            "save transition failures:\n{}",
            failures.join("\n")
        );
    }
}
