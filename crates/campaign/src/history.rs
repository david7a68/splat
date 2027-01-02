//! The history: each version of a file or a draft that Splat replaced or removed, for 30 days, on
//! this computer. `file_batch` keeps the old words here before it moves a file over them, so a
//! mistake in Splat takes no words for good.
use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};
use splat_content::{
    content::{claimed_id, is_note_file},
    file_fault::{Act, FileFault, shown},
    recovery,
};
use std::{
    cell::Cell,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, ThreadId},
};

use uuid::Uuid;

mod rules;
mod store;

pub use rules::DAYS;
use store::{Answer, Row, Store};

/// A recording goes to the Trash. The history has no room for one.
pub const LARGEST: usize = 32 << 20;

/// What took the words away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Another version has its place.
    Replaced,
    Deleted,
}

/// A version, and nothing else: a row that the file uses again for other bytes has another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id {
    pub row: i64,
    pub print: [u8; 32],
}

/// One version that the history has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub id: Id,
    /// Milliseconds since 1970.
    pub at: i64,
    pub path: PathBuf,
    /// The key of one draft in a file of drafts, or nothing for a whole file.
    pub draft: String,
    /// The id of a note: another program can rename its file.
    pub note: Option<Uuid>,
    pub why: Why,
    pub size: u64,
    /// One of the lines that went: the first one, or the one that the search found.
    pub line: String,
    /// Where the search found a word in `line`.
    pub mark: Range<usize>,
}

/// Looks for words in a path and in the lines that went. It gives the line to show when the words
/// are there, or no line when only the path has them.
pub type Find<'a> = &'a dyn Fn(&str, &str) -> Option<(Option<String>, Range<usize>)>;

/// One file, and whether its note can have the versions of another path. A copy of a campaign has
/// the same ids, and its notes are other notes.
pub type Of<'a> = (&'a Path, &'a dyn Fn(&Path) -> bool);

/// Which versions to list. A search reads the lost lines of each one.
pub(crate) struct Ask<'a> {
    /// One file, and the id of its note.
    pub file: Option<(Of<'a>, String)>,
    pub find: Option<Find<'a>>,
}

/// A file that a write is about to change. A removal has no `after`.
pub(crate) struct Old<'a> {
    pub path: &'a Path,
    pub before: &'a [u8],
    pub after: Option<&'a [u8]>,
}

#[derive(Clone)]
pub struct History(Arc<Inner>);

struct Inner {
    /// The thread that opened it: the one of the window, which runs each Undo.
    thread: ThreadId,
    folder: PathBuf,
    file: PathBuf,
    /// Milliseconds since 1970.
    clock: fn() -> i64,
    store: Mutex<Store>,
    /// A frame asks for this, and never waits for a search of the store.
    told: Mutex<Told>,
    changes: AtomicU64,
}

#[derive(Default)]
struct Told {
    /// Why the last version was not kept. The next one that is kept ends it.
    fault: Option<FileFault>,
    aside: Option<PathBuf>,
}

static OPEN: Mutex<Vec<(PathBuf, Weak<Inner>)>> = Mutex::new(Vec::new());

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl History {
    /// The history in `folder`, for each file below `root`, until its last owner drops it. The
    /// app's root is the whole disk: a session folder can be outside its campaign.
    pub fn open(folder: &Path, root: &Path, clock: fn() -> i64) -> Self {
        let file = folder.join("history.sqlite");
        let inner = Arc::new(Inner {
            thread: thread::current().id(),
            folder: folder.to_owned(),
            clock,
            store: Mutex::new(Store::at(file.clone())),
            file,
            told: Mutex::default(),
            changes: AtomicU64::new(0),
        });
        let mut open = lock(&OPEN);
        open.retain(|(_, inner)| inner.strong_count() > 0);
        open.push((root.to_owned(), Arc::downgrade(&inner)));
        Self(inner)
    }

    /// The one with the nearest root, and of two the newer one. Only a tool and a test have none.
    fn of(path: &Path) -> Option<Self> {
        let open = lock(&OPEN);
        let near = open.iter().filter(|(root, _)| path.starts_with(root));
        let mut near: Vec<_> = near.collect();
        near.sort_by_key(|(root, _)| root.components().count());
        near.iter()
            .rev()
            .find_map(|(_, inner)| Some(Self(inner.upgrade()?)))
    }

    /// The newest one of this thread.
    fn here() -> Option<Self> {
        let open = lock(&OPEN);
        let mut open = open.iter().rev().filter_map(|(_, inner)| inner.upgrade());
        let here = thread::current().id();
        open.find(|inner| inner.thread == here).map(Self)
    }

    /// Whether it can keep a version now.
    fn ready(&self) -> Result<(), FileFault> {
        let ready = self.run(Act::Keep, |store| store.with(store::ready));
        lock(&self.0.told).fault = ready.clone().err();
        ready
    }

    fn run<T>(&self, act: Act, run: impl FnOnce(&mut Store) -> Answer<T>) -> Result<T, FileFault> {
        let mut store = lock(&self.0.store);
        let done = run(&mut store).map_err(|why| store.fault(act, &why));
        lock(&self.0.told).aside.clone_from(&store.aside);
        done
    }

    /// Each draft in this file has its own versions.
    fn holds_drafts(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(|name| name.to_str());
        path.parent() == Some(&self.0.folder) && name.is_some_and(|name| name.starts_with("drafts"))
    }

    fn keep(&self, rows: &[Row<'_>]) -> Result<(), FileFault> {
        if rows.is_empty() {
            return Ok(());
        }
        let kept = self.run(Act::Keep, |store| store.keep(rows, (self.0.clock)()));
        lock(&self.0.told).fault = kept.clone().err();
        self.0.changes.fetch_add(1, Ordering::Relaxed);
        kept
    }

    /// It goes up with each version that Splat tries to keep.
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Relaxed)
    }

    /// Why the last version was not kept.
    pub fn fault(&self) -> Option<FileFault> {
        lock(&self.0.told).fault.clone()
    }

    /// Where an old history is that Splat could not read in this session.
    pub fn set_aside(&self) -> Option<PathBuf> {
        lock(&self.0.told).aside.clone()
    }

    /// The versions, the newest one first: of one file, and with the words that `find` looks for. A
    /// note has the versions from its earlier file names, too.
    pub fn list(
        &self,
        file: Option<Of<'_>>,
        find: Option<Find<'_>>,
    ) -> Result<Vec<Version>, FileFault> {
        let file = file.map(|of| (of, note_at(of.0)));
        let ask = Ask { file, find };
        let now = (self.0.clock)();
        match self.0.file.try_exists() {
            Ok(false) => Ok(Vec::new()),
            _ => self.read(|db| store::list(db, &ask, now)),
        }
    }

    /// The exact bytes of a version.
    pub fn bytes(&self, id: Id) -> Result<Vec<u8>, FileFault> {
        self.read(|db| store::bytes(db, id))
    }

    /// The store of the saves repairs a fault, or names it.
    fn read<T>(&self, act: impl Fn(&Connection) -> Answer<T>) -> Result<T, FileFault> {
        store::apart(&self.0.file, &act)
            .or_else(|_| self.run(Act::Read, |store| store.with(|db| act(db))))
    }
}

impl Version {
    /// The words as the DM reads them, or nothing for bytes that are not text.
    pub fn words(&self, bytes: &[u8]) -> Option<String> {
        rules::words(bytes, is_json(&self.path))
    }
}

fn is_json(path: &Path) -> bool {
    let end = path.extension();
    end.is_some_and(|end| end == "json" || end == "canvas")
}

/// The id in the words of a note, or nothing.
fn note_in(path: &Path, bytes: &[u8]) -> String {
    let text = is_note_file(path).then(|| std::str::from_utf8(bytes).ok());
    let id = text.flatten().and_then(claimed_id);
    id.map(|id| id.to_string()).unwrap_or_default()
}

/// The note that a version is of. A copied note gets its own id in a write, and the version from
/// before then is the copy's, too.
fn note_of(file: &Old<'_>) -> String {
    let after = file.after.map(|after| note_in(file.path, after));
    let after = after.filter(|note| !note.is_empty());
    after.unwrap_or_else(|| note_in(file.path, file.before))
}

fn note_at(path: &Path) -> String {
    let bytes = is_note_file(path).then(|| std::fs::read(path).ok());
    note_in(path, &bytes.flatten().unwrap_or_default())
}

/// A file has a new name. Its versions go with it: a note from Obsidian and a canvas have no other
/// identity. When the history has a fault, they stay at the old name.
pub(crate) fn moved(from: &Path, to: &Path) {
    if let Some(history) = History::of(to) {
        let note = note_at(to);
        let _ = history.run(Act::Keep, |store| store.moved(from, to, &note));
        history.0.changes.fetch_add(1, Ordering::Relaxed);
    }
}

thread_local! {
    static STOPS: Cell<bool> = const { Cell::new(false) };
}

/// Run an Undo or a Redo. Some only change a draft, and an ordinary save writes that later. So none
/// of them starts while the history can keep nothing.
pub fn undo<T>(act: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    if let Some(history) = History::here() {
        let ready = history.ready();
        ready.map_err(|fault| format!("Nothing changed. {}", fault.message()))?;
    }
    or_stop(act)
}

/// A write in this act stops when the history cannot keep the words that it takes.
pub fn or_stop<T>(act: impl FnOnce() -> T) -> T {
    let outer = STOPS.replace(true);
    let done = act();
    STOPS.set(outer);
    done
}

pub(crate) fn stops() -> bool {
    STOPS.get()
}

/// A larger file has no versions, whatever takes its words.
fn fits(bytes: &[u8]) -> bool {
    bytes.len() <= LARGEST
}

/// Keep the versions that one action is about to take away, all of them or none.
pub(crate) fn keep(files: &[Old<'_>]) -> Result<(), FileFault> {
    let Some(history) = files.iter().find_map(|file| History::of(file.path)) else {
        return Ok(());
    };
    let mut rows = Vec::new();
    for file in files.iter().filter(|file| fits(file.before)) {
        if history.holds_drafts(file.path)
            && let Some(drafts) = recovery::replaced(file.before, file.after)
        {
            rows.extend(
                drafts
                    .into_iter()
                    .filter_map(|draft| of_draft(file.path, draft)),
            );
        } else if let Some(removed) = rules::lost(file.before, file.after, is_json(file.path)) {
            rows.push(Row {
                path: file.path,
                draft: "".into(),
                note: note_of(file),
                why: match file.after {
                    Some(_) => Why::Replaced,
                    None => Why::Deleted,
                },
                bytes: file.before.into(),
                removed,
            });
        }
    }
    history.keep(&rows)
}

fn of_draft(path: &Path, draft: recovery::Replaced) -> Option<Row<'_>> {
    let bytes = |value: &Value| serde_json::to_vec(value).unwrap_or_default();
    let (before, after) = (bytes(&draft.before), draft.after.as_ref().map(bytes));
    Some(Row {
        path,
        draft: draft.key.into(),
        note: String::new(),
        why: match after {
            Some(_) => Why::Replaced,
            None => Why::Deleted,
        },
        removed: rules::lost(&before, after.as_deref(), true)?,
        bytes: before.into(),
    })
}

/// Keep the version at `path` that the DM chose to replace with a draft, or stop: an ordinary save
/// can write the draft later. Each `Overwrite` and each `Keep mine` asks here first.
pub fn keep_first(path: &Path) -> Result<(), String> {
    let Some(history) = History::of(path) else {
        return Ok(());
    };
    // The write compares the file with what the DM saw, and says why when it cannot be read.
    let Some(bytes) = std::fs::read(path).ok().filter(|bytes| fits(bytes)) else {
        return Ok(());
    };
    let row = Row {
        path,
        draft: "".into(),
        note: note_in(path, &bytes),
        why: Why::Replaced,
        removed: rules::lost(&bytes, None, is_json(path)).unwrap_or_default(),
        bytes: bytes.into(),
    };
    let kept = history.keep(&[row]);
    kept.map_err(|fault| not_kept(path, &fault))
}

/// A history that can keep nothing, until the folder at `history.sqlite` goes.
#[cfg(any(test, feature = "test-support"))]
pub fn broken(folder: &Path, root: &Path) -> History {
    std::fs::create_dir_all(folder.join("history.sqlite")).unwrap();
    History::open(folder, root, || 0)
}

pub(crate) fn not_kept(path: &Path, fault: &FileFault) -> String {
    format!("Nothing changed in {}. {}", shown(path), fault.message())
}

fn print_of(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests;
