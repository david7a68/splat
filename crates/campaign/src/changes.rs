//! What Splat wrote to disk in this session, for lists and results that follow those files.
use crate::file_batch::Print;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering::SeqCst},
    },
};

#[derive(Clone, Copy, Debug)]
pub enum Side<'a> {
    Absent,
    Bytes(&'a [u8]),
    /// A single file written in the background. Only its fingerprint is still in memory.
    Print(Print),
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Change<'a> {
    pub path: &'a Path,
    pub before: Side<'a>,
    pub after: Side<'a>,
}

pub type Concern = fn(&Change<'_>) -> bool;

pub const ANY: Concern = |_| true;

struct Folder {
    root: PathBuf,
    concern: Concern,
    count: AtomicU64,
}

/// A file that a live window saves by itself: its own saves are news only when it lets go.
struct Held {
    token: u64,
    path: PathBuf,
    last: Option<Print>,
    own: Vec<Weak<Folder>>,
}

struct Log {
    count: u64,
    last: BTreeMap<PathBuf, u64>,
    folders: Vec<Weak<Folder>>,
    live: Vec<Held>,
}

static LOG: Mutex<Log> = Mutex::new(Log {
    count: 0,
    last: BTreeMap::new(),
    folders: Vec::new(),
    live: Vec::new(),
});

fn log() -> MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug)]
pub struct Receipt {
    path: PathBuf,
    at: u64,
}

impl Receipt {
    pub fn watch(path: &Path) -> Self {
        let (mut log, path) = (log(), path.to_owned());
        let at = log.count;
        log.last.entry(path.clone()).or_insert(at);
        Self { path, at }
    }

    pub fn ended(&self) -> bool {
        log().last.get(&self.path).is_some_and(|at| *at > self.at)
    }
}

#[derive(Default)]
pub struct FileWrites(u64);

impl FileWrites {
    pub fn changed(&mut self) -> bool {
        let now = log().count;
        std::mem::replace(&mut self.0, now) != now
    }
}

/// A whole action wrote `path`: an older result of the file ends. A file without one is no news.
pub(crate) fn completed(path: &Path) {
    let log = &mut *log();
    if let Some(last) = log.last.get_mut(path) {
        log.count += 1;
        *last = log.count;
    }
}

pub(crate) fn changed(change: &Change<'_>) {
    let mut log = log();
    log.folders.retain(|folder| folder.strong_count() > 0);
    let folders: Vec<_> = log
        .folders
        .iter()
        .filter_map(Weak::upgrade)
        .filter(|folder| change.path.starts_with(&folder.root) && (folder.concern)(change))
        .collect();
    let mut news = true;
    for held in log.live.iter_mut().filter(|held| held.path == change.path) {
        if matches!(change.before, Side::Bytes(before) if held.last == Some(Print::of(before))) {
            news = false;
            held.own.extend(folders.iter().map(Arc::downgrade));
        }
        held.last = match change.after {
            Side::Bytes(after) => Some(Print::of(after)),
            Side::Print(print) => Some(print),
            Side::Absent | Side::Unknown => None,
        };
    }
    if news {
        for folder in folders {
            folder.count.fetch_add(1, SeqCst);
        }
    }
}

/// A list's read of some folders, which holds until Splat changes what the list reads there.
#[derive(Clone)]
pub struct Seen(Vec<(Arc<Folder>, u64)>);

impl Seen {
    pub fn begin<'a>(watches: impl IntoIterator<Item = (&'a Path, Concern)>) -> Self {
        let folders = watches.into_iter().map(|(root, concern)| {
            let folder = Arc::new(Folder {
                root: root.to_path_buf(),
                concern,
                count: AtomicU64::new(0),
            });
            log().folders.push(Arc::downgrade(&folder));
            (folder, 0)
        });
        Self(folders.collect())
    }

    pub fn holds(&self) -> bool {
        self.0
            .iter()
            .all(|(folder, seen)| folder.count.load(SeqCst) == *seen)
    }
}

pub struct Live(u64);

impl Live {
    pub fn hold(path: PathBuf, last: Option<&[u8]>) -> Self {
        static TOKENS: AtomicU64 = AtomicU64::new(0);
        let token = TOKENS.fetch_add(1, SeqCst);
        log().live.push(Held {
            token,
            path,
            last: last.map(Print::of),
            own: Vec::new(),
        });
        Self(token)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let mut log = log();
        if let Some(at) = log.live.iter().position(|held| held.token == self.0) {
            for folder in log.live.remove(at).own.iter().filter_map(Weak::upgrade) {
                folder.count.fetch_add(1, SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_batch::owned::{self, Owned};

    fn write(path: &Path, before: Option<&[u8]>, after: &[u8]) {
        changed(&Change {
            path,
            before: before.map_or(Side::Absent, Side::Bytes),
            after: Side::Bytes(after),
        });
    }

    #[test]
    fn a_change_under_a_watched_folder_moves_its_count_and_a_live_file_waits_for_its_end() {
        const NOTES: Concern = |change| change.path.extension().is_some_and(|ext| ext == "md");
        let dir = tempfile::tempdir().unwrap();
        let (campaign, runs) = (dir.path().join("campaign"), dir.path().join("runs"));
        let seen = Seen::begin([(campaign.as_path(), NOTES)]);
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

        let seen = Seen::begin([(campaign.as_path(), NOTES), (&runs, ANY)]);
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

        let seen = Seen::begin([(runs.as_path(), ANY)]);
        let _open = Live::hold(open, Some(b"c"));
        write(&runs.join("a.json"), Some(b"synced"), b"d");
        assert!(
            !seen.holds(),
            "a write over bytes the holder did not write is news"
        );
        let seen = Seen::begin([(campaign.as_path(), ANY)]);
        let (campaign, sheet) = (campaign.as_path(), uuid::Uuid::nil());
        let record = Owned::PathRecord { campaign, sheet };
        owned::write(record, b"Ash.md").unwrap();
        owned::remove(record).unwrap();
        assert!(
            seen.holds(),
            "no list reads the files that only Splat reads"
        );
        let seen = Seen::begin([(runs.as_path(), ANY)]);
        let _copy = Live::hold(runs.join("copy.json"), None);
        write(&runs.join("copy.json"), None, b"e");
        assert!(!seen.holds(), "a file made where none was is news");
    }
}
