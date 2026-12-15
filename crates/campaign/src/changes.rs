//! How many changes Splat made in the files under a folder that concern a reader: one count per
//! watch. A watch is a folder and a rule ([`Concern`]) that says whether a change concerns the
//! reader (the Encounters list reads encounters, groups and creatures, not session notes). The
//! one write path (`file_batch`) hands each change to [`changed`] with its path and its bytes
//! before and after, on whatever thread the write runs, when the path may hold other bytes than
//! before (a file replaced, made or removed, or a restore that did not finish). Nothing else
//! moves a count, so a refused or failed write, which leaves the file as it was, moves nothing.
//!
//! A read of a folder's files notes the counts before it reads ([`Seen`]). Its result still
//! stands while no count has moved ([`Seen::holds`]): a change Splat made after the read began
//! may be missing from it, or not.
//!
//! **A live file.** While an object in memory is the truth of a file (the open run of a window:
//! its state on screen is newer than its file, which it saves as it goes), it holds the file
//! ([`Live`]). A hold is a token, not a path: it ends only its own entry. While it holds the file,
//! the holder's own next write (one that replaces the bytes the holder last wrote) is no news to a
//! reader, so it moves no count then; when the hold ends, the counts it held back move once. Any
//! other change of a held file is news at once: a file made where none was (a run saved to a new
//! file), and a write over bytes the holder did not write (Replace over a version a sync put
//! there). A holder that changed nothing counts nothing.
//!
//! **Not counted:** a change by another program (an editor, a sync tool). The app's own check of
//! the files finds those and reads again.
//!
//! The counts are keyed by folder and rule, not by thread or window: a worker's write counts for
//! a read the frame logic began, and two tests in two temporary folders never count each other's
//! writes.
use crate::file_batch::Print;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// One side of a change: the bytes at the path before or after it.
#[derive(Clone, Copy, Debug)]
pub enum Side<'a> {
    /// No file was there.
    Absent,
    Bytes(&'a [u8]),
    /// The write does not know (a restore that did not finish): any rule must take it as news.
    Unknown,
}

/// One change at one path, as the write path saw it.
#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    pub path: &'a Path,
    pub before: Side<'a>,
    pub after: Side<'a>,
}

/// Which changes under a watched folder concern a reader. Two watches of one folder with the
/// same rule name share a count.
pub struct Concern {
    pub name: &'static str,
    pub test: fn(&Change<'_>) -> bool,
}

/// Every change concerns the reader (a run folder, a package's folder).
pub static ANY: Concern = Concern {
    name: "any change",
    test: |_| true,
};

/// One watch and the changes that concerned it while any read held it.
struct Folder {
    root: PathBuf,
    concern: &'static Concern,
    count: AtomicU64,
}

/// One watch per path with a live whole-file receipt. Folder readers must hear
/// about intermediate writes too. These watches end only on completed actions.
static RECEIPTS: Mutex<std::collections::BTreeMap<PathBuf, Weak<Receipt>>> =
    Mutex::new(std::collections::BTreeMap::new());
static ENDED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub struct Receipt {
    path: PathBuf,
    ended: std::sync::atomic::AtomicBool,
}

impl Receipt {
    /// Watch a file after a successful action, including a move without a text edit.
    pub fn watch(path: &Path) -> Arc<Self> {
        let mut receipts = RECEIPTS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(current) = receipts.get(path).and_then(Weak::upgrade) {
            return current;
        }
        let receipt = Arc::new(Self {
            path: path.to_owned(),
            ended: false.into(),
        });
        receipts.insert(path.to_owned(), Arc::downgrade(&receipt));
        receipt
    }

    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
}

impl Drop for Receipt {
    fn drop(&mut self) {
        if !self.ended() {
            let mut receipts = RECEIPTS.lock().unwrap_or_else(PoisonError::into_inner);
            if receipts
                .get(&self.path)
                .is_some_and(|current| current.strong_count() == 0)
            {
                receipts.remove(&self.path);
            }
        }
    }
}

/// End the old receipt even if the action wrote the same bytes. The next
/// receipt for the path gets a fresh watch before the window next draws.
pub(crate) fn completed(path: &Path) {
    let old = RECEIPTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(path);
    if let Some(receipt) = old.and_then(|watch| watch.upgrade()) {
        receipt.ended.store(true, Ordering::Release);
        ENDED.fetch_add(1, Ordering::Release);
    }
}

/// Each window follows completed writes independently. An idle frame reads one counter.
#[derive(Default)]
pub struct FileWrites(u64);

impl FileWrites {
    pub fn changed(&mut self) -> bool {
        let now = ENDED.load(Ordering::Acquire);
        std::mem::replace(&mut self.0, now) != now
    }
}

/// One file a live object holds.
struct Held {
    token: u64,
    path: PathBuf,
    /// The print of the bytes the holder last wrote or read: a write over exactly these is the
    /// holder's own next write.
    last: Option<Print>,
    /// The watches its own writes concerned, which count when the hold ends.
    folders: Vec<Weak<Folder>>,
}

/// The watches a read holds now. An entry goes when no read holds it any more.
static FOLDERS: Mutex<Vec<Weak<Folder>>> = Mutex::new(Vec::new());
/// The files live objects hold now.
static LIVE: Mutex<Vec<Held>> = Mutex::new(Vec::new());
/// The next hold's token.
static TOKENS: AtomicU64 = AtomicU64::new(0);

fn watched(root: &Path, concern: &'static Concern) -> Arc<Folder> {
    let mut folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    folders.retain(|folder| folder.strong_count() > 0);
    if let Some(folder) = folders
        .iter()
        .filter_map(Weak::upgrade)
        .find(|folder| folder.root == root && folder.concern.name == concern.name)
    {
        return folder;
    }
    let folder = Arc::new(Folder {
        root: root.to_path_buf(),
        concern,
        count: AtomicU64::new(0),
    });
    folders.push(Arc::downgrade(&folder));
    folder
}

/// The watches that hold the changed path and whose rule it concerns.
fn concerned(change: &Change<'_>) -> Vec<Arc<Folder>> {
    let folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
    let holding: Vec<Arc<Folder>> = folders
        .iter()
        .filter_map(Weak::upgrade)
        .filter(|folder| change.path.starts_with(&folder.root))
        .collect();
    drop(folders);
    holding
        .into_iter()
        .filter(|folder| (folder.concern.test)(change))
        .collect()
}

/// A change landed on disk: each watch that holds its path and whose rule it concerns counts it,
/// now or, for a holder's own next write, when the hold ends. Only the one write path calls this.
pub(crate) fn changed(change: &Change<'_>) {
    let folders = concerned(change);
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut news = true;
    for held in live.iter_mut().filter(|held| held.path == change.path) {
        // Only a write over the bytes the holder last wrote is its own: a file made where none
        // was (`Absent` before) and a write over other bytes are news.
        let own = matches!(change.before, Side::Bytes(before)
                if held.last == Some(Print::of(before)));
        held.last = match change.after {
            Side::Bytes(after) => Some(Print::of(after)),
            Side::Absent | Side::Unknown => None,
        };
        if own {
            news = false;
            for folder in &folders {
                if !held.folders.iter().filter_map(Weak::upgrade).any(|kept| {
                    kept.root == folder.root && kept.concern.name == folder.concern.name
                }) {
                    held.folders.push(Arc::downgrade(folder));
                }
            }
        }
    }
    drop(live);
    if news {
        for folder in folders {
            folder.count.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// What one read saw: each watch it reads under, with the watch's count before the read of its
/// files began. Only `begin` and `also` make one, so a read that holds one noted the counts
/// first.
#[derive(Clone)]
pub struct Seen {
    folders: Vec<(Arc<Folder>, u64)>,
}

impl Seen {
    /// Note the counts of these watches now, before a read of their files begins.
    pub fn begin<'a>(watches: impl IntoIterator<Item = (&'a Path, &'static Concern)>) -> Self {
        let mut seen = Self {
            folders: Vec::new(),
        };
        for (root, concern) in watches {
            seen.also(root, concern);
        }
        seen
    }

    /// Note the count of one more watch now, before the same read reads its files (a folder the
    /// read finds on its way, as the run folder its settings name).
    pub fn also(&mut self, root: &Path, concern: &'static Concern) {
        let folder = watched(root, concern);
        let now = folder.count.load(Ordering::SeqCst);
        self.folders.push((folder, now));
    }

    /// No change that concerns the read landed under its folders since it noted them: the read
    /// is as new as Splat's own writes. O(watches), with no file read.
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

/// A file that a live object holds: while it lives, the holder's own next writes move no count;
/// when it goes, the counts they concerned move once. Not `Clone`: one holder, one end, by token.
pub struct Live {
    token: u64,
}

impl Live {
    /// Hold the file at `path`, whose bytes the holder last wrote or read are `last` (`None`: no
    /// file yet).
    pub fn hold(path: PathBuf, last: Option<&[u8]>) -> Self {
        let token = TOKENS.fetch_add(1, Ordering::SeqCst);
        LIVE.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Held {
                token,
                path,
                last: last.map(Print::of),
                folders: Vec::new(),
            });
        Self { token }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        let held = live
            .iter()
            .position(|held| held.token == self.token)
            .map(|at| live.swap_remove(at));
        drop(live);
        // The file is the truth again: a read that began before a held-back change may hold an
        // older state.
        for folder in held
            .into_iter()
            .flat_map(|held| held.folders)
            .filter_map(|folder| folder.upgrade())
        {
            folder.count.fetch_add(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, before: Option<&[u8]>, after: &[u8]) {
        changed(&Change {
            path,
            before: before.map_or(Side::Absent, Side::Bytes),
            after: Side::Bytes(after),
        });
    }

    #[test]
    fn a_change_under_a_watched_folder_moves_its_count_and_a_live_file_waits_for_its_end() {
        static NOTES: Concern = Concern {
            name: "notes",
            test: |change| change.path.extension().is_some_and(|ext| ext == "md"),
        };
        let dir = tempfile::tempdir().unwrap();
        let (campaign, runs) = (dir.path().join("campaign"), dir.path().join("runs"));
        let seen = Seen::begin([(campaign.as_path(), &NOTES)]);
        assert!(seen.holds(), "nothing changed yet");
        write(&dir.path().join("elsewhere.md"), None, b"a");
        write(&runs.join("a.json"), None, b"a");
        write(&campaign.join("Recording.wav"), None, b"a");
        assert!(
            seen.holds(),
            "a change outside the folder, or one the rule leaves out, is not the read's"
        );
        write(&campaign.join("Encounters/Ambush.md"), None, b"a");
        assert!(
            !seen.holds(),
            "a change under the folder after the read began"
        );

        let mut seen = Seen::begin([(campaign.as_path(), &NOTES)]);
        seen.also(&runs, &ANY);
        let open = runs.join("a.json");
        let window = Live::hold(open.clone(), Some(b"a"));
        drop(Live::hold(open.clone(), Some(b"a")));
        assert!(seen.holds(), "a run read only to list it changed nothing");
        write(&open, Some(b"a"), b"b");
        assert!(seen.holds(), "the live run's own save is no news");
        drop(Live::hold(open.clone(), Some(b"b")));
        write(&open, Some(b"b"), b"c");
        assert!(
            seen.holds(),
            "another hold of the file ends only its own entry: the window's still holds"
        );
        drop(window);
        assert!(
            !seen.holds(),
            "the run let its file go: the file is the truth again"
        );

        let seen = Seen::begin([(runs.as_path(), &ANY)]);
        let open = Live::hold(open, Some(b"c"));
        write(&runs.join("a.json"), Some(b"synced"), b"d");
        assert!(
            !seen.holds(),
            "a write over bytes the holder did not write is news"
        );
        let seen = Seen::begin([(runs.as_path(), &ANY)]);
        let copy = Live::hold(runs.join("copy.json"), None);
        write(&runs.join("copy.json"), None, b"e");
        assert!(!seen.holds(), "a file made where none was is news");
        drop((open, copy));
    }
}
