use super::campaign_package::PackageOwner;
use splat_campaign::file_batch::{self, Change, Refusal, Written};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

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
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Writes {
    files: BTreeMap<PathBuf, Change>,
    packages: BTreeMap<PathBuf, Arc<PackageOwner>>,
    archives: BTreeMap<PathBuf, Vec<u8>>,
    unknown: Option<(PathBuf, NotKnown)>,
}
pub(super) struct Saving {
    _guard: MutexGuard<'static, ()>,
    pub writes: Writes,
    #[cfg(test)]
    pub fail_at: Option<PathBuf>,
}
pub(super) fn saving() -> Saving {
    static LOCK: Mutex<()> = Mutex::new(());
    Saving {
        _guard: LOCK.lock().unwrap_or_else(|e| e.into_inner()),
        writes: Writes::default(),
        #[cfg(test)]
        fail_at: None,
    }
}
impl Saving {
    pub(super) fn write_shared(
        &mut self,
        owner: &Arc<PackageOwner>,
        path: &Path,
        before: Option<&[u8]>,
        after: &[u8],
    ) -> Result<Written, String> {
        owner.check(path)?;
        let result = self.write(path, before, after);
        if result.is_ok() {
            self.writes.packages.insert(path.into(), owner.clone());
        }
        Ok(result)
    }

    pub fn write(&mut self, path: &Path, before: Option<&[u8]>, after: &[u8]) -> Written {
        self.change(path, before, Some(after))
    }
    pub fn remove(&mut self, path: &Path, expected: &[u8], archive: &Path) -> Written {
        if !std::fs::read(archive).is_ok_and(|bytes| bytes == expected) {
            return Err(Refusal::Changed);
        }
        self.change(path, Some(expected), None)
    }
    fn change(&mut self, path: &Path, before: Option<&[u8]>, after: Option<&[u8]>) -> Written {
        #[cfg(test)]
        if self.fail_at.as_deref() == Some(path) {
            let e = io::Error::other("Write failed");
            return Err(Refusal::Io(file_batch::Failed::new(file_batch::Act::Save)(
                e,
            )));
        }
        let result = match after {
            Some(bytes) => file_batch::write(path, before, bytes),
            None => file_batch::remove_read(path, before.unwrap()).map(drop),
        };
        if result.is_ok() {
            self.writes.note(path, before, after);
        }
        result
    }
    pub fn create(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        file_batch::create(path, bytes)?;
        self.writes.archives.insert(path.into(), bytes.into());
        Ok(())
    }
    pub fn owned(&mut self, file: file_batch::owned::Owned<'_>, bytes: &[u8]) -> io::Result<()> {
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
        let changes = match self.look() {
            Ok(changes) => changes,
            Err(changed) => return changed,
        };
        let shared = changes.iter().filter_map(|change| {
            let owner = self.packages.get(&change.path)?;
            Some((owner.as_ref(), change.path.as_path()))
        });
        if let Err(why) = PackageOwner::check_files(shared) {
            return Undone::Refused(why);
        }
        if let Some(refused) = needed(&changes) {
            return refused;
        }
        let mut faults = Vec::new();
        if let Err(words) = file_batch::apply(&changes) {
            return self.look().err().unwrap_or(Undone::Refused(words));
        }
        let mut kept = Vec::new();
        for (path, made) in &self.archives {
            if !path.exists() {
                continue;
            }
            match file_batch::remove_read(path, made) {
                Ok(_) => {}
                Err(Refusal::Changed | Refusal::Exists) => kept.push(path.clone()),
                Err(why) => faults.push(why.words(path)),
            }
        }
        Undone::Done { kept, faults }
    }

    /// The changes back, each from the bytes that its file holds now.
    fn look(&self) -> Result<Vec<Change>, Undone> {
        let changed = |path: &Path, refusal| {
            Err(Undone::Changed {
                path: path.to_owned(),
                refusal,
            })
        };
        let mut changes = Vec::new();
        for (path, net) in &self.files {
            if net.before.is_none()
                && let Some(parent) = path.parent()
            {
                match std::fs::metadata(parent) {
                    Ok(folder) if folder.is_dir() => {}
                    Ok(_) => return changed(path, Refusal::Changed),
                    Err(error) => return changed(path, Refusal::Unreadable(error)),
                }
            }
            match file_batch::held(path, net.before.as_deref()) {
                Ok(before) => changes.push(Change {
                    before,
                    ..net.clone()
                }),
                Err(reason) => return changed(path, reason),
            }
        }
        Ok(changes)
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
        assert!(matches!(s.write(&p, None, b"a\n"), Ok(())));
        file_batch::write(&p, Some(b"a\n"), b"a\r\n").unwrap();
        assert!(matches!(s.writes.undo(|_| None), Undone::Done { .. }));
        assert!(!p.exists(), "other line endings are no change");
        drop(s);
        let mut s = saving();
        assert!(matches!(s.write(&p, None, b"a"), Ok(())));
        assert!(matches!(s.write(&p, Some(b"a"), b"b"), Ok(())));
        assert!(matches!(
            file_batch::write(&p, Some(b"b"), b"outside"),
            Ok(())
        ));
        assert!(matches!(s.writes.undo(|_| None), Undone::Changed { .. }));
        assert!(matches!(s.write(&p, Some(b"outside"), b"c"), Ok(())));
        assert!(matches!(s.writes.undo(|_| None), Undone::NotKnown { .. }));
    }
}
