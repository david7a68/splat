//! The session folder as Splat last read it: the one owner of that read (`SessionFolder`).
//!
//! A scan lists the folder and takes each file's stamp (its length and times). It reads only a
//! new file, a file whose stamp changed, and a file read within a tick of its last change; it
//! drops a file that left. A quiet scan of 1,500 notes reads no file. The Sessions page takes
//! its list, the names of the notes it cannot read and each note's links from here only.

use splat_campaign::file_batch::owned::Owned;
use splat_content_ui::session_notes::{
    NOTE_PATHS, Note, note_paths, order_notes, parse_note, unreadable_note,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

/// The coarsest file time a folder may keep (some file systems keep two seconds). A file read
/// less than this after its last change is read again at the next scan, so a change in the
/// same tick as that read, with the same length, is never kept as the older read.
const TICK: Duration = Duration::from_secs(2);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The files `SessionFolder` read on this thread: notes and the note paths file.
    static FILE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    /// A session note, and the ids its words link to.
    Note { note: Note, mentions: Vec<String> },
    /// A file that cannot be read as a session note: its bytes are not text (`mentions` is
    /// `None`), or its words claim a session whose properties do not parse (`named`). `last`
    /// is the note this file held at its last good read: it keeps its place in the list until
    /// the file reads again or goes, so one broken file stops only itself.
    Unread {
        named: bool,
        mentions: Option<Vec<String>>,
        last: Option<Note>,
    },
    /// Another Markdown file: not a session.
    Other,
}

struct Kept {
    stamp: Stamp,
    settled: bool,
    found: Found,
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
    folder: Option<PathBuf>,
    files: HashMap<PathBuf, Kept>,
    known: Known,
    /// The time of the last scan: a write of Splat's own is settled against it.
    now: Option<SystemTime>,
    notes: Vec<Note>,
    unreadable: Vec<String>,
}

impl SessionFolder {
    /// Follow `folder` at `now`: list it, take each file's stamp, and read only what changed.
    /// Another folder than the last starts afresh. Whether the list, the unreadable names or
    /// a note's links may have changed (`false`: nothing was read anew or left).
    pub fn scan(&mut self, folder: &Path, now: SystemTime) -> bool {
        if self.folder.as_deref() != Some(folder) {
            *self = Self {
                folder: Some(folder.to_owned()),
                ..Self::default()
            };
        }
        self.now = Some(now);
        let mut changed = false;
        let mut seen = HashSet::new();
        for path in note_paths(folder) {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let stamp = Stamp::of(&meta);
            seen.insert(path.clone());
            if self
                .files
                .get(&path)
                .is_some_and(|kept| kept.stamp == stamp && kept.settled)
            {
                continue;
            }
            let before = self.files.remove(&path).map(|kept| kept.found);
            let found = found_in(&path, before.as_ref());
            changed |= before.as_ref() != Some(&found);
            let settled = stamp.settled(now);
            self.files.insert(
                path,
                Kept {
                    stamp,
                    settled,
                    found,
                },
            );
        }
        let count = self.files.len();
        self.files.retain(|path, _| seen.contains(path));
        changed |= self.files.len() != count;
        changed |= self.follow_known(folder, now);
        if changed {
            self.list(folder);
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
        unreadable.sort();
        self.unreadable = unreadable;
    }

    /// The session notes, in the list's order (`order_notes`).
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The folder's own files that claim a session whose properties cannot be read, by name.
    pub fn unreadable(&self) -> &[String] {
        &self.unreadable
    }

    /// The ids each listed note's words link to, as its file was last read as text.
    pub fn mentions(&self) -> BTreeMap<Uuid, Vec<String>> {
        self.notes
            .iter()
            .filter_map(|note| match &self.files.get(&note.path)?.found {
                Found::Note { mentions, .. } => Some((note.id, mentions.clone())),
                Found::Unread { mentions, .. } => Some((note.id, mentions.clone()?)),
                Found::Other => None,
            })
            .collect()
    }

    /// Keep each listed note's path in the note paths file, so its plainest name stays known.
    /// It writes only when a path is new, and then keeps what it wrote.
    pub fn remember(&mut self) -> Result<(), String> {
        let Some(folder) = self.folder.clone() else {
            return Ok(());
        };
        let mut paths = self.known.paths.clone();
        for note in &self.notes {
            let relative = note
                .path
                .strip_prefix(&folder)
                .map_err(|error| error.to_string())?;
            paths.insert(note.id, relative.into());
        }
        if paths == self.known.paths {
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
        Ok(())
    }
}

/// What the file at `path` holds now. A note that was listed (`before`) and cannot be read now
/// keeps its last read.
fn found_in(path: &Path, before: Option<&Found>) -> Found {
    let last = match before {
        Some(Found::Note { note, .. }) => Some(Note {
            also: Vec::new(),
            ..note.clone()
        }),
        Some(Found::Unread { last, .. }) => last.clone(),
        _ => None,
    };
    let Some(text) = read(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return Found::Unread {
            named: false,
            mentions: None,
            last,
        };
    };
    let mentions = crate::timeline::referenced_ids(&text);
    if let Some(note) = parse_note(path, &text) {
        return Found::Note { note, mentions };
    }
    if unreadable_note(path, &text) {
        return Found::Unread {
            named: true,
            mentions: Some(mentions),
            last,
        };
    }
    Found::Other
}
