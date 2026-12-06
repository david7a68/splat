//! The session folder as Splat last read it: the one owner of that read (`SessionFolder`).
//!
//! A scan lists the folder and takes each file's stamp (its length and times). It reads only a
//! new file, a file whose stamp changed, a file read within a tick of its last change, and a
//! file it could not open; it drops a file that left. A quiet scan of 1,500 notes reads no
//! file. The Sessions page takes its list, the names of the notes it cannot read, each note's
//! links on disk and the list's search (`search`) from here only. An owner is of one folder: its
//! first scan of a folder always says the list changed.

use crate::design::memo::{Changed, Revised};
use splat_campaign::file_batch::owned::Owned;
use splat_content_ui::session_notes::{
    NOTE_PATHS, Note, note_paths, order_notes, parse_note, unreadable_note,
};
use splat_session_records::encounters::{PlanForm, PlannedIn};
use std::sync::Arc;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

fn changed(any: bool) -> Changed {
    if any { Changed::Yes } else { Changed::No }
}

/// The coarsest file time a folder may keep (some file systems keep two seconds). A file read
/// less than this after its last change is read again at the next scan, so a change in the
/// same tick as that read, with the same length, is never kept as the older read.
const TICK: Duration = Duration::from_secs(2);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The files `SessionFolder` read on this thread: notes and the note paths file.
    static FILE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The search index's work on this thread: how many files' words it followed.
    static INDEX_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The search index's work on this thread so far: the files whose words it followed.
#[cfg(any(test, feature = "test-support"))]
pub fn index_work() -> usize {
    INDEX_WORK.with(std::cell::Cell::get)
}

/// The files `SessionFolder` read on this thread so far.
#[cfg(any(test, feature = "test-support"))]
pub fn file_reads() -> usize {
    FILE_READS.with(std::cell::Cell::get)
}

/// The one place `SessionFolder` reads a file.
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    #[cfg(any(test, feature = "test-support"))]
    FILE_READS.with(|reads| reads.set(reads.get() + 1));
    fs::read(path)
}

/// What a stat of a file says. Its length, its modification time, and (where the system keeps
/// it) the time its inode changed, which a sync tool that sets the modification time back
/// cannot set: a write changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    changed: Option<SystemTime>,
}

impl Stamp {
    fn of(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        let changed = {
            use std::os::unix::fs::MetadataExt;
            u64::try_from(meta.ctime()).ok().map(|seconds| {
                SystemTime::UNIX_EPOCH
                    + Duration::new(seconds, u32::try_from(meta.ctime_nsec()).unwrap_or(0))
            })
        };
        #[cfg(not(unix))]
        let changed = None;
        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            changed,
        }
    }

    /// Whether a read at `now` is past the file's last change by a tick: the stamp then names
    /// those bytes.
    fn settled(&self, now: SystemTime) -> bool {
        [self.modified, self.changed]
            .into_iter()
            .flatten()
            .max()
            .is_some_and(|newest| newest + TICK <= now)
    }
}

/// What the last read of one Markdown file of the folder found.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// A session note, the ids its words link to, and its plan's lines that can plan a fight
    /// (`PlanForm::may_plan`).
    Note {
        note: Note,
        mentions: Vec<String>,
        plans: Arc<[PlanForm]>,
    },
    /// A file that cannot be read as a session note: its bytes are not text (`mentions` is
    /// `None`), or its words claim a session whose properties do not parse (`named`). `last`
    /// is the note this file held at its last good read, when this file was its row: it keeps
    /// its place in the list until the file reads again or goes, so one broken file stops only
    /// itself.
    Unread {
        named: bool,
        mentions: Option<Vec<String>>,
        last: Option<Note>,
    },
    /// A file the system did not let Splat open (an I/O error). Every scan tries it again until
    /// it reads; `last` as for `Unread`.
    Unopened { last: Option<Note> },
    /// Another Markdown file: not a session.
    Other,
}

impl Found {
    /// A session note's file, read or not: its words are a note's that a reader may show.
    fn is_a_note(&self) -> bool {
        match self {
            Self::Note { .. } | Self::Unread { .. } => true,
            Self::Unopened { last } => last.is_some(),
            Self::Other => false,
        }
    }
}

struct Kept {
    stamp: Stamp,
    settled: bool,
    found: Found,
    /// The print of the bytes this read found (`None`: they did not open): a delete of the
    /// file's session removes the file only while it holds them.
    print: Option<splat_campaign::file_batch::Print>,
    /// The scan that last listed this file (`SessionFolder::scans`).
    seen: u64,
}

/// The note paths file (`NOTE_PATHS`) as last read or written: each session's plainest name.
#[derive(Default)]
struct Known {
    stamp: Option<Stamp>,
    settled: bool,
    paths: BTreeMap<Uuid, PathBuf>,
}

/// The session folder as Splat last read it. See the module's words.
#[derive(Default)]
pub struct SessionFolder {
    /// The folder this owner follows. `None` until its first scan, which always reports a
    /// change: no folder's list outlives a change of folder.
    folder: Option<PathBuf>,
    files: HashMap<PathBuf, Kept>,
    /// Scans so far: a file this scan did not list has an older `Kept::seen`.
    scans: u64,
    known: Known,
    /// The time of the last scan: a write of Splat's own is settled against it.
    now: Option<SystemTime>,
    notes: Vec<Note>,
    /// Each listed note's file: the row for its id.
    rows: HashMap<Uuid, PathBuf>,
    unreadable: Vec<String>,
    /// Which sessions plan each fight, kept for each listed note (`follow_plans`).
    planned: Revised<PlannedIn>,
    /// The list changed since `remember` last kept its paths.
    remember_due: bool,
    /// Each file's searched words, in an index that follows each read (`Words`).
    words: Words,
    /// Changes when a read finds other bytes in a file that is or was a session note, or such a
    /// file comes or goes (`notes_revision`): what a reader of the notes' words follows.
    notes_bytes: u64,
}

/// The words of each file of the folder as last read, for the list's search: a session's label,
/// date and the words of its note, in lower case, in a word index (`WordIndex`). A read of one
/// file changes only that file's words (`WordIndex::apply`), and a file that leaves gives its
/// place to the next new one, so the index follows a change in O(changed files) and a search
/// reads the index, never a note.
#[derive(Default)]
struct Words {
    /// Each file's place in the index.
    places: HashMap<PathBuf, usize>,
    /// Each place's file (`None`: free).
    paths: Vec<Option<PathBuf>>,
    /// The places of files that left, for the next new file.
    free: Vec<usize>,
    /// Each place's words as the index holds them: its different words, sorted, one space
    /// between (what `apply` takes out when the file changes).
    held: Vec<Box<str>>,
    index: splat_content::matching::WordIndex,
    /// The places whose words changed since the index last followed them, with the words the
    /// index holds for each (`settle`).
    pending: HashMap<usize, Box<str>>,
    /// Changes with each change of the words: the list's search is kept until it does.
    revision: u64,
}

impl Words {
    /// The file at `path` now has `text` (a label, a date and words; any case).
    fn set(&mut self, path: &Path, text: &str) {
        let lower = text.to_lowercase();
        let mut words: Vec<&str> = splat_content::matching::words(&lower).collect();
        words.sort_unstable();
        words.dedup();
        let held: Box<str> = words.join(" ").into();
        let place = match self.places.get(path) {
            Some(&place) => place,
            None => {
                let place = self.free.pop().unwrap_or(self.held.len());
                if place == self.held.len() {
                    self.held.push(Box::default());
                    self.paths.push(None);
                }
                self.places.insert(path.to_owned(), place);
                self.paths[place] = Some(path.to_owned());
                place
            }
        };
        if self.held[place] == held {
            return;
        }
        let old = std::mem::replace(&mut self.held[place], held);
        self.pending.entry(place).or_insert(old);
        self.revision += 1;
    }

    /// The file at `path` left: its words leave the index and its place is free.
    fn remove(&mut self, path: &Path) {
        let Some(place) = self.places.remove(path) else {
            return;
        };
        let old = std::mem::take(&mut self.held[place]);
        self.pending.entry(place).or_insert(old);
        self.paths[place] = None;
        self.free.push(place);
        self.revision += 1;
    }

    /// The index follows the changed places, one by one: each costs its own words
    /// (`WordIndex::apply`), whatever the folder's size.
    fn settle(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        INDEX_WORK.with(|work| work.set(work.get() + self.pending.len()));
        for (place, old) in self.pending.drain() {
            let new = &self.held[place];
            self.index.apply(place, |add| add(&old), |add| add(new));
        }
    }

    /// The places whose words hold every run of letters and digits of `search` (each run inside
    /// one word), sorted. `None` when `search` has no letters or digits: it holds nothing to look
    /// for.
    fn holding(&self, search: &str) -> Option<Vec<usize>> {
        let lower = search.to_lowercase();
        let mut found: Option<Vec<usize>> = None;
        for run in splat_content::matching::words(&lower) {
            let places = self.index.holding_phrase(run);
            found = Some(match found {
                None => places,
                Some(before) => before
                    .into_iter()
                    .filter(|place| places.binary_search(place).is_ok())
                    .collect(),
            });
        }
        found
    }
}

impl SessionFolder {
    /// Follow `folder` at `now`: list it, take each file's stamp, and read only what changed.
    /// Another folder than the last starts afresh. Whether the list, the unreadable names or
    /// a note's links may have changed (`false`: nothing was read anew or left).
    pub fn scan(&mut self, folder: &Path, now: SystemTime) -> bool {
        // The one way an owner comes to follow a folder: afresh, and the list changed.
        let fresh = self.folder.as_deref() != Some(folder);
        if fresh {
            *self = Self {
                folder: Some(folder.to_owned()),
                notes_bytes: self.notes_bytes + 1,
                ..Self::default()
            };
        }
        self.now = Some(now);
        self.scans += 1;
        let scan = self.scans;
        let mut changed = fresh;
        let mut listed = 0;
        for path in note_paths(folder) {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let stamp = Stamp::of(&meta);
            listed += 1;
            if let Some(kept) = self.files.get_mut(&path) {
                kept.seen = scan;
                if kept.stamp == stamp && kept.settled {
                    continue;
                }
            }
            changed |= self.take(path, stamp, now);
        }
        // A file left only when fewer were listed than are kept.
        if listed != self.files.len() {
            let (words, notes_bytes) = (&mut self.words, &mut self.notes_bytes);
            self.files.retain(|path, kept| {
                let stays = kept.seen == scan;
                if !stays {
                    words.remove(path);
                    if kept.found.is_a_note() {
                        *notes_bytes += 1;
                    }
                }
                stays
            });
            changed = true;
        }
        changed |= self.follow_known(folder, now);
        self.words.settle();
        if changed {
            self.list(folder);
        }
        changed
    }

    /// Read the file at `path` (stamp `stamp`) now and keep what it holds. Whether that differs
    /// from its last read.
    fn take(&mut self, path: PathBuf, stamp: Stamp, now: SystemTime) -> bool {
        let bytes = read(&path);
        let print = bytes
            .as_ref()
            .ok()
            .map(|bytes| splat_campaign::file_batch::Print::of(bytes));
        // The bytes of the last read again (a read within a tick of a write, a stamp that moved
        // with no new words): what that read found stands, and nothing is parsed again.
        if let Some(kept) = self.files.get_mut(&path)
            && print.is_some()
            && kept.print == print
        {
            kept.stamp = stamp;
            kept.settled = stamp.settled(now);
            kept.seen = self.scans;
            return false;
        }
        let (before, before_print) = self
            .files
            .remove(&path)
            .map_or((None, None), |kept| (Some(kept.found), kept.print));
        // A note's last read is kept only for the file that was its row: a second copy that
        // breaks must not bring back its older words when the row's file goes.
        let last = match &before {
            Some(Found::Note { note, .. }) if self.rows.get(&note.id) == Some(&path) => {
                Some(Note {
                    also: Vec::new(),
                    ..note.clone()
                })
            }
            Some(Found::Unread { last, .. } | Found::Unopened { last }) => last.clone(),
            _ => None,
        };
        let (found, text) = found_in(&path, bytes, last);
        match (&found, text) {
            (Found::Note { note, .. }, Some(body)) => {
                self.words
                    .set(&path, &format!("{}\n{}\n{body}", note.label(), note.date));
            }
            (
                Found::Note { note, .. }
                | Found::Unread {
                    last: Some(note), ..
                }
                | Found::Unopened { last: Some(note) },
                _,
            ) => self
                .words
                .set(&path, &format!("{}\n{}", note.label(), note.date)),
            _ => self.words.remove(&path),
        }
        let changed = before.as_ref() != Some(&found);
        if (changed || before_print != print)
            && (before.as_ref().is_some_and(Found::is_a_note) || found.is_a_note())
        {
            self.notes_bytes += 1;
        }
        // A file that did not open is tried again at every scan.
        let settled = stamp.settled(now) && !matches!(found, Found::Unopened { .. });
        self.files.insert(
            path,
            Kept {
                stamp,
                settled,
                found,
                print,
                seen: self.scans,
            },
        );
        changed
    }

    /// The print of the file at `path` as the read that listed it as a session note found it
    /// (`None`: it is not listed as a note now).
    pub fn note_print(&self, path: &Path) -> Option<splat_campaign::file_batch::Print> {
        self.files
            .get(path)
            .filter(|kept| matches!(kept.found, Found::Note { .. }))
            .and_then(|kept| kept.print)
    }

    /// A count that changes when a read finds other bytes in a file that is or was a session
    /// note, or such a file comes or goes; a scan that finds the same bytes leaves it. Read's
    /// prepared words and the Last time recap read notes from the disk, and follow it.
    pub fn notes_revision(&self) -> u64 {
        self.notes_bytes
    }

    /// Read one listed file again at `now`, after Splat wrote it, so its row and links follow
    /// the write before the next scan. Whether the list or a note's links may have changed.
    pub fn read_again(&mut self, path: &Path, now: SystemTime) -> bool {
        let Some(folder) = self.folder.clone() else {
            return false;
        };
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        let stamp = Stamp::of(&meta);
        if self
            .files
            .get(path)
            .is_none_or(|kept| kept.stamp == stamp && kept.settled)
        {
            return false;
        }
        let changed = self.take(path.to_owned(), stamp, now);
        self.words.settle();
        if changed {
            self.list(&folder);
        }
        changed
    }

    /// Read the note paths file again when its stamp changed. Whether its words changed.
    fn follow_known(&mut self, folder: &Path, now: SystemTime) -> bool {
        let stamp = fs::metadata(folder.join(NOTE_PATHS))
            .ok()
            .map(|meta| Stamp::of(&meta));
        if stamp == self.known.stamp && (stamp.is_none() || self.known.settled) {
            return false;
        }
        let paths: BTreeMap<Uuid, PathBuf> = stamp
            .and_then(|_| read(&folder.join(NOTE_PATHS)).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let changed = paths != self.known.paths;
        self.known = Known {
            stamp,
            settled: stamp.is_some_and(|stamp| stamp.settled(now)),
            paths,
        };
        changed
    }

    /// The list, and the unreadable names, from the files as read.
    fn list(&mut self, folder: &Path) {
        let mut notes: Vec<Note> = Vec::with_capacity(self.files.len());
        let mut kept = Vec::new();
        let mut unreadable = Vec::new();
        for (path, file) in &self.files {
            match &file.found {
                Found::Note { note, .. } => notes.push(note.clone()),
                Found::Unopened { last } => kept.extend(last.clone()),
                Found::Unread { named, last, .. } => {
                    kept.extend(last.clone());
                    // Only the folder's own files are named, as the folder's notice says.
                    if *named && path.parent() == Some(folder) {
                        unreadable.extend(
                            path.file_name()
                                .map(|name| name.to_string_lossy().into_owned()),
                        );
                    }
                }
                Found::Other => {}
            }
        }
        // A note kept from its last read stands only while no file that reads claims its id.
        let ids: HashSet<Uuid> = notes.iter().map(|note| note.id).collect();
        notes.extend(kept.into_iter().filter(|note| !ids.contains(&note.id)));
        self.notes = order_notes(folder, notes, &self.known.paths);
        self.rows = self
            .notes
            .iter()
            .map(|note| (note.id, note.path.clone()))
            .collect();
        unreadable.sort();
        self.unreadable = unreadable;
        self.remember_due = true;
        self.follow_plans();
    }

    /// The session notes, in the list's order (`order_notes`).
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The listed sessions whose label, date or note words hold every run of letters and digits
    /// of `search` (each inside one word), as a set of ids; any file of a session counts. `None`
    /// when `search` has no letters or digits. It reads the index, not the notes: its cost
    /// follows the matches, not the folder.
    pub fn search(&self, search: &str) -> Option<HashSet<Uuid>> {
        let places = self.words.holding(search)?;
        Some(
            places
                .into_iter()
                .filter_map(|place| self.words.paths.get(place)?.as_ref())
                .filter_map(|path| match &self.files.get(path)?.found {
                    Found::Note { note, .. }
                    | Found::Unread {
                        last: Some(note), ..
                    }
                    | Found::Unopened { last: Some(note) } => Some(note.id),
                    _ => None,
                })
                .filter(|id| self.rows.contains_key(id))
                .collect(),
        )
    }

    /// Changes with each change of the searched words.
    pub fn words_revision(&self) -> u64 {
        self.words.revision
    }

    /// The folder's own files that claim a session whose properties cannot be read, by name.
    pub fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    /// Which sessions plan each fight, from the listed notes as their files were last read
    /// (`PlannedIn`). The owner calls it after a scan that changed something, never per frame.
    pub fn planned(&self) -> &Revised<PlannedIn> {
        &self.planned
    }

    /// The folder is gone: no session plans a fight now.
    pub fn forget_plans(&mut self) {
        self.planned.revise(|planned| changed(planned.clear()));
    }

    /// Each listed note's plan lines, from its row's file: a note whose lines are the same
    /// (the same read) changes nothing, and only a changed or gone note is counted again.
    fn follow_plans(&mut self) {
        let (notes, rows, files) = (&self.notes, &self.rows, &self.files);
        self.planned.revise(|planned| {
            let mut any = false;
            for note in notes {
                let found = rows.get(&note.id).and_then(|path| files.get(path));
                if let Some(Kept {
                    found: Found::Note { plans, .. },
                    ..
                }) = found
                {
                    any |= planned.put(note.id, note.number, plans.clone());
                }
            }
            any |= planned.keep_only(|id| {
                rows.get(id)
                    .and_then(|path| files.get(path))
                    .is_some_and(|kept| matches!(kept.found, Found::Note { .. }))
            });
            changed(any)
        });
    }

    /// The ids the listed note `id`'s words link to, as its file was last read as text.
    pub fn mentions_of(&self, id: Uuid) -> &[String] {
        let found = self
            .rows
            .get(&id)
            .and_then(|path| self.files.get(path))
            .map(|kept| &kept.found);
        match found {
            Some(
                Found::Note { mentions, .. }
                | Found::Unread {
                    mentions: Some(mentions),
                    ..
                },
            ) => mentions,
            _ => &[],
        }
    }

    /// Keep each listed note's path in the note paths file, so its plainest name stays known.
    /// It runs only after the list changed, writes only when a path is new, and then keeps what
    /// it wrote.
    pub fn remember(&mut self) -> Result<(), String> {
        let Some(folder) = self.folder.clone() else {
            return Ok(());
        };
        if !self.remember_due {
            return Ok(());
        }
        let mut paths = self.known.paths.clone();
        for note in &self.notes {
            let relative = note
                .path
                .strip_prefix(&folder)
                .map_err(|error| error.to_string())?;
            paths.insert(note.id, relative.into());
        }
        if paths == self.known.paths {
            self.remember_due = false;
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&paths).map_err(|error| error.to_string())?;
        super::replace_owned_io(Owned::NotePaths { sessions: &folder }, &text)
            .map_err(|error| super::not_saved(&error))?;
        let stamp = fs::metadata(folder.join(NOTE_PATHS))
            .ok()
            .map(|meta| Stamp::of(&meta));
        self.known = Known {
            stamp,
            settled: stamp
                .zip(self.now)
                .is_some_and(|(stamp, now)| stamp.settled(now)),
            paths,
        };
        self.remember_due = false;
        Ok(())
    }
}

/// A session note's plan lines that can plan a fight (`PlanForm::may_plan`), in their order.
fn plan_forms(text: &str) -> Arc<[PlanForm]> {
    let body = crate::sessions::body_of(text);
    crate::sessions::plan_entries_in(body, &crate::sessions::headings(body))
        .iter()
        .map(crate::sessions::PlanEntry::form)
        .filter(PlanForm::may_plan)
        .collect()
}

/// What the file at `path` holds now, and a session note's words (its body). A file that cannot
/// be read now keeps `last`, the note it was the row of. Links are found only in a session's
/// words.
fn found_in(
    path: &Path,
    bytes: std::io::Result<Vec<u8>>,
    last: Option<Note>,
) -> (Found, Option<String>) {
    let Ok(bytes) = bytes else {
        return (Found::Unopened { last }, None);
    };
    let Ok(text) = String::from_utf8(bytes) else {
        let found = Found::Unread {
            named: false,
            mentions: None,
            last,
        };
        return (found, None);
    };
    if let Some(note) = parse_note(path, &text) {
        let mentions = crate::timeline::referenced_ids(&text);
        let body = super::body_of(&text).to_owned();
        return (
            Found::Note {
                note,
                mentions,
                plans: plan_forms(&text),
            },
            Some(body),
        );
    }
    if unreadable_note(path, &text) {
        let found = Found::Unread {
            named: true,
            mentions: Some(crate::timeline::referenced_ids(&text)),
            last,
        };
        return (found, None);
    }
    (Found::Other, None)
}
