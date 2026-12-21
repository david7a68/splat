use splat_campaign::file_batch::{self, Change, Refusal, Written};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotKnown {
    Unreadable,
    Changed,
}
#[must_use]
#[derive(Debug)]
pub enum Undone {
    Done {
        kept: Vec<PathBuf>,
        faults: Vec<String>,
    },
    Changed {
        path: PathBuf,
        refusal: Refusal,
    },
    NotKnown {
        path: PathBuf,
        why: NotKnown,
    },
    Needed {
        note: PathBuf,
        user: String,
    },
    Refused(String),
    NeedsRepair(String),
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Writes {
    files: BTreeMap<PathBuf, Change>,
    archives: BTreeMap<PathBuf, Vec<u8>>,
    unknown: Option<(PathBuf, NotKnown)>,
}
pub(super) struct Saving {
    _guard: MutexGuard<'static, ()>,
    pub writes: Writes,
}
pub(super) fn saving() -> Saving {
    static LOCK: Mutex<()> = Mutex::new(());
    Saving {
        _guard: LOCK.lock().unwrap_or_else(|e| e.into_inner()),
        writes: Writes::default(),
    }
}
impl Saving {
    pub fn write(&mut self, path: &Path, before: Option<&[u8]>, after: &[u8]) -> Written {
        self.change(path, before, Some(after))
    }
    pub fn remove(&mut self, path: &Path, expected: &[u8], archive: &Path) -> Written {
        if !std::fs::read(archive).is_ok_and(|bytes| bytes == expected) {
            return Written::Refused(Refusal::Changed);
        }
        self.change(path, Some(expected), None)
    }
    fn change(&mut self, path: &Path, before: Option<&[u8]>, after: Option<&[u8]>) -> Written {
        if let Err(e) = point() {
            return Written::Refused(Refusal::Io(file_batch::Failed::new(file_batch::Act::Save)(
                e,
            )));
        }
        let result = match after {
            Some(bytes) => file_batch::write(path, before, bytes),
            None => file_batch::remove_read(path, before.unwrap())
                .forget_own(file_batch::OwnFile::Archived),
        };
        match result {
            Written::Done(()) => self.writes.note(path, before, after),
            Written::NotRestored { .. } => self.writes.mark_not_known(path, NotKnown::Changed),
            _ => (),
        }
        result
    }
    pub fn create(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        point()?;
        file_batch::create(path, bytes)?;
        self.writes.archives.insert(path.into(), bytes.into());
        Ok(())
    }
    pub fn owned(&mut self, file: file_batch::owned::Owned<'_>, bytes: &[u8]) -> io::Result<()> {
        point()?;
        let path = file.path();
        let before = std::fs::read(&path);
        file_batch::owned::write(file, bytes)?;
        if before
            .as_ref()
            .is_err_and(|e| e.kind() != io::ErrorKind::NotFound)
        {
            self.writes.mark_not_known(&path, NotKnown::Unreadable)
        }
        self.writes.note(&path, before.ok().as_deref(), Some(bytes));
        Ok(())
    }
}
impl Writes {
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files
            .keys()
            .chain(self.archives.keys())
            .map(PathBuf::as_path)
    }
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.archives.is_empty() && self.unknown.is_none()
    }
    pub fn not_known(&self) -> Option<(&Path, NotKnown)> {
        self.unknown.as_ref().map(|(p, e)| (p.as_path(), *e))
    }
    pub(super) fn mark_not_known(&mut self, path: &Path, why: NotKnown) {
        self.unknown.get_or_insert((path.into(), why));
    }
    // Keep one reverse change from the last write to the first read.
    fn note(&mut self, path: &Path, before: Option<&[u8]>, after: Option<&[u8]>) {
        let original = if let Some(last) = self.files.remove(path) {
            if last.before.as_deref() != before {
                self.mark_not_known(path, NotKnown::Changed)
            }
            last.after
        } else {
            before.map(Vec::from)
        };
        if original.as_deref() != after {
            self.files.insert(
                path.into(),
                Change {
                    path: path.into(),
                    before: after.map(Vec::from),
                    after: original,
                },
            );
        }
    }
    pub(super) fn undo(&self, needed: impl FnOnce(&[Change]) -> Option<Undone>) -> Undone {
        if let Some((path, why)) = &self.unknown {
            return Undone::NotKnown {
                path: path.clone(),
                why: *why,
            };
        }
        if let Some(changed) = self.look() {
            return changed;
        }
        let changes: Vec<_> = self.files.values().cloned().collect();
        if let Some(refused) = needed(&changes) {
            return refused;
        }
        let mut faults = Vec::new();
        match file_batch::apply(&changes) {
            file_batch::Applied::Done => {}
            file_batch::Applied::Refused(words) => {
                return self.look().unwrap_or(Undone::Refused(words));
            }
            file_batch::Applied::NeedsRepair(words) => return Undone::NeedsRepair(words),
        }
        let mut kept = Vec::new();
        for (path, made) in &self.archives {
            if !path.exists() {
                continue;
            }
            match file_batch::remove_read(path, made).forget_own(file_batch::OwnFile::Undone) {
                Written::Done(()) => {}
                Written::Refused(Refusal::Changed | Refusal::Exists) => kept.push(path.clone()),
                outcome => faults.extend(outcome.words(path)),
            }
        }
        Undone::Done { kept, faults }
    }

    fn look(&self) -> Option<Undone> {
        let changed = |path: &Path, refusal| {
            Some(Undone::Changed {
                path: path.to_owned(),
                refusal,
            })
        };
        for (path, net) in &self.files {
            use file_batch::FileState;
            if net.before.is_none()
                && let Some(parent) = path.parent()
            {
                match std::fs::metadata(parent) {
                    Ok(folder) if folder.is_dir() => {}
                    Ok(_) => return changed(path, Refusal::Changed),
                    Err(error) => return changed(path, Refusal::Unreadable(error)),
                }
            }
            match FileState::read(path, net.before.as_deref()) {
                FileState::Holds => {}
                FileState::Changed(_, reason) | FileState::Unknown(_, reason) => {
                    return changed(path, reason);
                }
            }
        }
        None
    }
}

#[cfg(not(test))]
fn point() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn point() -> io::Result<()> {
    faults::point()
}

#[cfg(test)]
pub(super) mod faults {
    use std::cell::Cell;

    thread_local! {
        static AT: Cell<Option<usize>> = const { Cell::new(None) };
    }
    pub fn arm(at: usize) {
        AT.set(Some(at));
    }
    pub fn disarm() {
        AT.set(None);
    }
    pub(super) fn point() -> std::io::Result<()> {
        match AT.take() {
            Some(0) => return Err(std::io::Error::other("Write failed")),
            Some(n) => AT.set(Some(n - 1)),
            None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn undo_keeps_outside_changes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("note.md");
        let mut s = saving();
        assert!(matches!(s.write(&p, None, b"a"), Written::Done(())));
        assert!(matches!(s.write(&p, Some(b"a"), b"b"), Written::Done(())));
        assert!(matches!(
            file_batch::write(&p, Some(b"b"), b"outside"),
            Written::Done(())
        ));
        assert!(matches!(s.writes.undo(|_| None), Undone::Changed { .. }));
        assert!(matches!(
            s.write(&p, Some(b"outside"), b"c"),
            Written::Done(())
        ));
        assert!(matches!(s.writes.undo(|_| None), Undone::NotKnown { .. }));
    }
}
