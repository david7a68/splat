use super::*;
use crate::stamp::Stamp;

// A discovered campaign has no checked stamp yet. Keep its path even if
// sync has removed the file since the walk read it.
type Stamps = HashMap<PathBuf, Option<crate::stamp::Stamp>>;

// A save can follow an outside edit before the window or its index hears about it.
// The writer has its own queue. Draining it must not consume Lookup's events.
enum Changes {
    NeedRead,
    Watched {
        watch: crate::watch::Watch,
        written: Stamps,
    },
    Compare(HashMap<PathBuf, Stamps>),
}

pub(super) struct CampaignPaths {
    pub(super) root: PathBuf,
    changes: Changes,
    pub(super) other: Arc<OtherCampaigns>,
}

/// One reader's settled subfolders with no Markdown. A directory stamp
/// cannot detect an edit to an existing note, even one with an ordinary name.
#[derive(Default)]
pub struct FoldersWithoutNotes(HashMap<PathBuf, Stamp>);

impl FoldersWithoutNotes {
    /// The caller checked the common parent in this scan. Only the fallback
    /// listing can give us proof that no note can claim the child folder.
    pub fn owns_child(
        &mut self,
        previous: &Self,
        root: &Path,
        owner: Uuid,
        path: PathBuf,
        now: std::time::SystemTime,
    ) -> bool {
        let Ok(folder) = path.strip_prefix(root) else {
            return false;
        };
        let stamp = std::cell::LazyCell::new(|| {
            let meta = std::fs::symlink_metadata(&path).ok()?;
            let stamp = Stamp::of(&meta);
            (meta.is_dir() && stamp.settled(now)).then_some(stamp)
        });
        if let Some(&old) = previous.0.get(&path)
            && *stamp == Some(old)
        {
            self.0.insert(path, old);
            return true;
        }
        let mut empty = None;
        let owned = with_paths(root, Some(owner), |current| {
            // Take the stamp before listing. A working watch needs neither.
            let before = match current.changes {
                Changes::Compare(_) => *stamp,
                _ => None,
            };
            let claims = current.refresh(Some(owner), std::iter::once(folder), false)?;
            if let Changes::Compare(folders) = &current.changes
                && folders.get(&path).is_some_and(HashMap::is_empty)
            {
                empty = before;
            }
            Ok(claims)
        })
        .is_ok_and(|other| other.check_destination(folder).is_ok());
        if owned && let Some(stamp) = empty {
            self.0.insert(path, stamp);
        }
        owned
    }
}

impl CampaignPaths {
    /// Until a full read starts the watch, check just the ancestors of
    /// each requested note. An absent directory has no known stamps.
    pub(super) fn cold(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            changes: Changes::Compare(HashMap::new()),
            other: Arc::default(),
        }
    }

    pub(super) fn start(root: &Path, slot: &Mutex<Option<Self>>) -> Self {
        // While the loader owns the watch, saves can compare just their
        // ancestors. Keep the known manifests even if the walk fails.
        let previous = {
            let mut live = slot.lock().unwrap_or_else(|e| e.into_inner());
            let current = live.as_mut().expect("an owned folder has a reader");
            let mut saving = Self::cold(root);
            saving.other = current.other.clone();
            // An unchecked stamp also catches a manifest removed before the first save.
            for path in current.other.manifests.keys() {
                saving.record(&root.join(path), None);
            }
            std::mem::replace(current, saving)
        };
        let watch = if previous.root == root
            && let Changes::Watched { mut watch, .. } = previous.changes
        {
            // The full read covers all earlier events. Keep the same queue
            // for changes during the read, or re-arm it if coverage was lost.
            let _ = watch.paths(root);
            watch
        } else {
            crate::watch::Watch::start(root)
        };
        let mut paths = Self::cold(root);
        paths.other = previous.other;
        #[cfg(test)]
        if work::COMPARE_FILES.take() {
            return paths;
        }
        if watch.covered() {
            paths.changes = Changes::Watched {
                watch,
                written: Stamps::new(),
            };
        }
        paths
    }

    /// Install this scan only if no save learned something new in the meantime.
    /// A save takes the same short lock, never the lock on the full parse.
    pub(super) fn publish(
        &mut self,
        slot: &Mutex<Option<Self>>,
        since: &Arc<OtherCampaigns>,
        result: &Arc<OtherCampaigns>,
    ) -> Result<(), Arc<OtherCampaigns>> {
        let mut live = slot.lock().unwrap_or_else(|e| e.into_inner());
        let saving = live.as_mut().expect("an owned folder has a reader");
        if !Arc::ptr_eq(since, &saving.other) {
            return Err(saving.other.clone());
        }
        self.other = result.clone();
        std::mem::swap(self, saving);
        Ok(())
    }

    pub(super) fn require_read(&mut self) {
        // Only a watch can lose events. A failed comparison keeps its old stamps.
        if matches!(self.changes, Changes::Watched { .. }) {
            self.changes = Changes::NeedRead;
        }
    }

    pub(super) fn observe(&mut self, path: &Path) {
        if matches!(self.changes, Changes::Compare(_)) {
            // A recheck replaces the walk's stamp even if the file just moved.
            self.record(path, crate::stamp::Stamp::at(path));
        }
    }

    pub(super) fn remember(&mut self, path: &Path) {
        if let Some(stamp) = crate::stamp::Stamp::at(path) {
            self.record(path, Some(stamp));
        }
    }

    fn record(&mut self, path: &Path, stamp: Option<crate::stamp::Stamp>) {
        if let Some(parent) = path.parent() {
            let files = match &mut self.changes {
                Changes::NeedRead => return,
                Changes::Watched { written, .. } => written,
                Changes::Compare(folders) => folders.entry(parent.to_owned()).or_default(),
            };
            files.insert(path.to_owned(), stamp);
        }
    }

    /// Discovery can add claims. Only a checked file change releases one.
    pub(super) fn discovered(&mut self, found: BTreeMap<PathBuf, Manifest>) {
        let mut known = self.other.manifests.clone();
        for (path, claim) in found {
            // A stamp taken now could belong to a later version of the file.
            if known.insert(path.clone(), claim) != Some(claim) {
                self.record(&self.root.join(&path), None);
            }
        }
        if known != self.other.manifests {
            self.other = Arc::new(OtherCampaigns::from_manifests(known, None));
        }
    }

    /// Only a file directly in one of these directories can claim a note.
    /// Check all the files there before a destructive action, once per directory.
    pub(super) fn refresh<'a>(
        &mut self,
        owner: Option<Uuid>,
        parents: impl Iterator<Item = &'a Path>,
        fresh: bool,
    ) -> Result<Option<Arc<OtherCampaigns>>, String> {
        use std::collections::HashSet;
        let root = &self.root;
        let mut changed = HashSet::new();
        let compare = match &mut self.changes {
            Changes::NeedRead => return Ok(None),
            Changes::Watched { watch, written } => {
                let Some(paths) = watch.paths(root) else {
                    // Coverage was lost. Start again before reading the campaign.
                    return Ok(None);
                };
                for path in paths {
                    if is_note_file(&path)
                        && written
                            .get(&path)
                            .is_none_or(|stamp| crate::stamp::Stamp::at(&path) != *stamp)
                    {
                        changed.insert(path);
                    }
                }
                written.clear();
                false
            }
            Changes::Compare(_) => true,
        };
        // Publish new stamps with the matching claims. A failed read must
        // compare all these paths again against the last successful check.
        let mut checked = Vec::new();
        if fresh || compare {
            let parents: BTreeSet<_> = parents.collect();
            if fresh {
                // Removed manifest files won't appear in the directory listing.
                for path in self.other.manifests.keys() {
                    if path.parent().is_some_and(|parent| parents.contains(parent)) {
                        changed.insert(root.join(path));
                    }
                }
            }
            for parent in parents {
                let folder = root.join(parent);
                let now = note_stamps(root, &folder)?;
                let before = match &self.changes {
                    Changes::Compare(folders) if !fresh => folders.get(&folder),
                    _ => None,
                };
                if let Some(before) = before {
                    changed.extend(before.keys().filter(|p| !now.contains_key(*p)).cloned());
                }
                for (path, stamp) in &now {
                    if before.and_then(|old| old.get(path)) != Some(stamp) {
                        changed.insert(path.clone());
                    }
                }
                if compare {
                    checked.push((folder, now));
                }
            }
        }
        if !changed.is_empty() {
            let mut manifests = self.other.manifests.clone();
            for path in changed {
                let relative = path.strip_prefix(root).expect("a path from this campaign");
                let last = manifests.remove(relative);
                if let Some(claim) = checked_manifest(&path, relative, last)? {
                    manifests.insert(relative.to_owned(), claim);
                }
            }
            if manifests != self.other.manifests {
                self.other = Arc::new(OtherCampaigns::from_manifests(manifests, owner));
            }
        }
        if let Changes::Compare(folders) = &mut self.changes {
            folders.extend(checked);
        }
        Ok(Some(self.other.clone()))
    }
}

impl OtherCampaigns {
    /// Recheck only claims a save changed during the walk. The file can
    /// already have changed again or a sync may have left it empty.
    pub(super) fn after_saves(
        &self,
        reader: &mut CampaignPaths,
        owner: Uuid,
        before: &Self,
        now: &Self,
    ) -> Result<Arc<Self>, String> {
        let mut manifests = self.manifests.clone();
        let paths = before.manifests.keys().chain(now.manifests.keys());
        for path in paths.collect::<BTreeSet<_>>() {
            if before.manifests.get(path) != now.manifests.get(path) {
                let last = manifests.remove(path);
                let latest = now.manifests.get(path).copied().or(last);
                let file = reader.root.join(path);
                reader.observe(&file);
                if let Some(claim) = checked_manifest(&file, path, latest)? {
                    manifests.insert(path.clone(), claim);
                }
            }
        }
        Ok(Arc::new(Self::from_manifests(manifests, Some(owner))))
    }
}

fn checked_manifest(
    path: &Path,
    relative: &Path,
    last: Option<Manifest>,
) -> Result<Option<Manifest>, String> {
    if !crate::file_fault::if_there(std::fs::symlink_metadata(path))
        .map_err(crate::file_fault::on_read(path))?
        .is_some_and(|meta| meta.is_file())
    {
        return Ok(None);
    }
    #[cfg(any(test, feature = "test-support"))]
    work::entry_work(work::EntryWork::FolderNote);
    Ok(match std::fs::read_to_string(path) {
        Ok(text) => Manifest::read(&relative.to_string_lossy(), &text, last),
        Err(_) => last,
    })
}

fn note_stamps(root: &Path, folder: &Path) -> Result<Stamps, String> {
    use crate::file_fault::{if_there, on_read};
    #[cfg(any(test, feature = "test-support"))]
    work::entry_work(work::EntryWork::OwnershipFolder);
    let mut now = Stamps::new();
    if let Some(entries) = if_there(std::fs::read_dir(folder)).map_err(on_read(folder))? {
        for file in entries {
            let path = file.map_err(on_read(folder))?.path();
            if is_note_file(&path)
                && !hidden(&path)
                && let Some(meta) =
                    if_there(std::fs::symlink_metadata(&path)).map_err(on_read(&path))?
                && meta.is_file()
            {
                now.insert(path, Some(crate::stamp::Stamp::of(&meta)));
            }
        }
    } else if folder == root {
        return Err(on_read(root)(io::ErrorKind::NotFound.into()));
    }
    Ok(now)
}
