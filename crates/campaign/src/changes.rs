//! How many changes Splat made in the files under a folder: one count per watched folder. The one
//! write path (`file_batch`) moves it after each change that may have left other bytes at a path
//! (a file replaced, made or removed, or a restore that did not finish), on whatever thread the
//! write runs. Nothing else moves it, so a refused or failed write, which leaves the file as it
//! was, moves nothing.
//!
//! A read of a folder's files notes the count before it reads ([`Seen`]). Its result still
//! stands while the count has not moved ([`Seen::holds`]): a change Splat made after the read
//! began may be missing from it, or not.
//!
//! **A live file.** While an object in memory is the truth of a file (the open run: its state on
//! screen is newer than its file, which it saves as it goes), it holds the file ([`Live`]): its
//! own writes are no news to a reader, so they move no count while it holds the file. When it
//! lets the file go (the run closes, or saves to another file), the file is the truth again: the
//! changes it held back count once. A holder that changed nothing (a run read only to list it)
//! counts nothing.
//!
//! **Not counted:** a change by another program (an editor, a sync tool). The app's own check of
//! the files finds those and reads again.
//!
//! The counts are keyed by folder, not by thread or window: a worker's write counts for a read
//! the frame logic began, and two tests in two temporary folders never count each other's
//! writes.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// One watched folder and the changes Splat made under it while any read watched it.
struct Folder {
    root: PathBuf,
    count: AtomicU64,
}

/// The folders a read watches now. An entry goes when no read holds it any more.
static FOLDERS: Mutex<Vec<Weak<Folder>>> = Mutex::new(Vec::new());
/// The files a live object holds now (`Live`), each with whether a change of it was held back.
static LIVE: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());

fn watched(root: &Path) -> Arc<Folder> {
    let mut folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    folders.retain(|folder| folder.strong_count() > 0);
    if let Some(folder) = folders
        .iter()
        .filter_map(Weak::upgrade)
        .find(|folder| folder.root == root)
    {
        return folder;
    }
    let folder = Arc::new(Folder {
        root: root.to_path_buf(),
        count: AtomicU64::new(0),
    });
    folders.push(Arc::downgrade(&folder));
    folder
}

/// A change to the file at `path` landed on disk: each watched folder that holds it counts it. A live object's file holds the count back until
/// the object lets it go. Only the one write path calls this.
pub(crate) fn changed(path: &Path) {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut held = false;
    for (_, held_back) in live.iter_mut().filter(|(file, _)| file == path) {
        *held_back = true;
        held = true;
    }
    drop(live);
    if !held {
        count(path);
    }
}

fn count(path: &Path) {
    let folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    for folder in folders.iter().filter_map(Weak::upgrade) {
        if path.starts_with(&folder.root) {
            folder.count.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// What one read saw: each folder it reads, with the folder's count before the read of its
/// files began. Only `begin` and `also` make one, so a read that holds one noted the count
/// first.
#[derive(Clone)]
pub struct Seen {
    folders: Vec<(Arc<Folder>, u64)>,
}

impl Seen {
    /// Note the counts of `roots` now, before a read of their files begins.
    pub fn begin<'a>(roots: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut seen = Self {
            folders: Vec::new(),
        };
        for root in roots {
            seen.also(root);
        }
        seen
    }

    /// Note the count of one more folder now, before the same read reads its files (a folder
    /// the read finds on its way, as the run folder its settings name).
    pub fn also(&mut self, root: &Path) {
        let folder = watched(root);
        let now = folder.count.load(Ordering::SeqCst);
        self.folders.push((folder, now));
    }

    /// No change Splat made under any of these folders landed since the read noted them: the
    /// read is as new as Splat's own writes. O(folders), with no file read.
    pub fn holds(&self) -> bool {
        self.folders
            .iter()
            .all(|(folder, seen)| folder.count.load(Ordering::SeqCst) == *seen)
    }

    /// Whether this read watched `root`.
    pub fn watches(&self, root: &Path) -> bool {
        self.folders.iter().any(|(folder, _)| folder.root == root)
    }
}

/// A file that a live object holds: while it lives, changes of the file move no count; when it
/// goes, the count moves once if any was held back. Not `Clone`: one holder, one end.
pub struct Live {
    path: PathBuf,
}

impl Live {
    pub fn hold(path: PathBuf) -> Self {
        LIVE.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path.clone(), false));
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl std::ops::Deref for Live {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for Live {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        let held_back = live
            .iter()
            .position(|(file, _)| *file == self.path)
            .is_some_and(|at| live.swap_remove(at).1);
        drop(live);
        // The file is the truth again: a read that began before a held-back change may hold an
        // older state.
        if held_back {
            count(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_under_a_watched_folder_moves_its_count_and_a_live_file_waits_for_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let (campaign, runs) = (dir.path().join("campaign"), dir.path().join("runs"));
        let seen = Seen::begin([campaign.as_path()]);
        assert!(seen.holds(), "nothing changed yet");
        changed(&dir.path().join("elsewhere.md"));
        changed(&runs.join("a.json"));
        assert!(
            seen.holds(),
            "a change outside the folder is not the read's"
        );
        changed(&campaign.join("Encounters/Ambush.md"));
        assert!(
            !seen.holds(),
            "a change under the folder after the read began"
        );

        let mut seen = Seen::begin([campaign.as_path()]);
        seen.also(&runs);
        drop(Live::hold(runs.join("listed.json")));
        assert!(seen.holds(), "a run read only to list it changed nothing");
        let open = Live::hold(runs.join("a.json"));
        changed(open.path());
        assert!(seen.holds(), "the live run's own save is no news");
        drop(open);
        assert!(
            !seen.holds(),
            "the run let its file go: the file is the truth again"
        );
    }
}
