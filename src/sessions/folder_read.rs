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
use splat_session_records::stamp::Stamp;
use std::sync::Arc;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

fn changed(any: bool) -> Changed {
    if any { Changed::Yes } else { Changed::No }
}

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
    FILE_READS.get()
}

/// The one place `SessionFolder` reads a file.
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    #[cfg(any(test, feature = "test-support"))]
    FILE_READS.with(|reads| reads.set(reads.get() + 1));
    fs::read(path)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a read of the folder on this thread parsed a file's words (`found_in`): a test
/// reads it.
#[cfg(any(test, feature = "test-support"))]
pub fn files_parsed() -> usize {
    PARSED.with(std::cell::Cell::get)
}

/// What the last read of one Markdown file of the folder found.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    /// A session note, the ids its words link to, and its plan's lines that can plan a fight
    /// (`PlanForm::may_plan`).
    Note {
        note: Note,
        mentions: Vec<String>,
        labels: Vec<(String, String)>,
        listed: super::ListedLoot,
        awards: Vec<(String, bool)>,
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

struct Kept {
    stamp: Stamp,
    settled: bool,
    found: Found,
    /// Original words for the session list and Lookup, from this same read.
    body: Option<String>,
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

type PriorAwards = (crate::design::memo::Revision, HashMap<Uuid, bool>);

/// The session folder as Splat last read it. See the module's words.
#[derive(Default)]
pub struct SessionFolder {
    /// The folder this owner follows. `None` until its first scan, which always reports a
    /// change: no folder's list outlives a change of folder.
    folder: Option<PathBuf>,
    files: HashMap<PathBuf, Kept>,
    /// Existing session files with new bytes since Lookup last took the changes. A save and
    /// a scan of the same bytes count once, even if the note's label and links stayed put.
    changed_notes: HashSet<PathBuf>,
    lookup_edits: HashSet<Uuid>,
    /// Scans so far: a file this scan did not list has an older `Kept::seen`.
    scans: u64,
    known: Known,
    /// The time of the last scan: a write of Splat's own is settled against it.
    now: Option<SystemTime>,
    notes: Vec<Note>,
    /// Each listed note's file: the row for its id.
    rows: HashMap<Uuid, usize>,
    prior: std::cell::RefCell<Option<PriorAwards>>,
    unreadable: Vec<String>,
    /// Which sessions plan each fight, kept for each listed note (`follow_plans`).
    planned: Revised<PlannedIn>,
    /// The list changed since `remember` last kept its paths.
    remember_due: bool,
    /// Each file's searched words, in an index that follows each read (`Words`).
    words: Words,
}

/// The words of each file of the folder as last read, for the list's search: a session's label,
/// date and the words of its note, in lower case, in a word index (`LiteralIndex`). A read of one
/// file changes only that file's words (`LiteralIndex::replace`), and a file that leaves gives its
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
    /// The normalized words avoid work when a file's punctuation or word order alone changes.
    held: Vec<Box<str>>,
    index: splat_content::matching::LiteralIndex,
    pending: HashSet<usize>,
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
        self.held[place] = held;
        self.pending.insert(place);
        self.revision += 1;
    }

    /// The file at `path` left: its words leave the index and its place is free.
    fn remove(&mut self, path: &Path) {
        let Some(place) = self.places.remove(path) else {
            return;
        };
        self.held[place] = Box::default();
        self.pending.insert(place);
        self.paths[place] = None;
        self.free.push(place);
        self.revision += 1;
    }

    /// The index follows the changed places, one by one: each costs its own words
    /// (`LiteralIndex::replace`), whatever the folder's size.
    fn settle(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        INDEX_WORK.with(|work| work.set(work.get() + self.pending.len()));
        for place in self.pending.drain() {
            let new = &self.held[place];
            self.index.replace(place, |add| add(new));
        }
    }

    /// The places whose words hold every run of letters and digits of `search` (each run inside
    /// one word), sorted. `None` when `search` has no letters or digits: it holds nothing to look
    /// for.
    fn holding(&self, search: &str) -> Option<Vec<usize>> {
        let lower = search.to_lowercase();
        self.index
            .containing(splat_content::matching::words(&lower), usize::MAX)
            .map(|docs| docs.into_iter().map(|doc| doc as usize).collect())
    }
}

pub(super) fn body_term<'a>(note: &Note, query: &'a str) -> Option<&'a str> {
    let label = format!("{} {}", note.label(), note.date).to_lowercase();
    splat_content::matching::words(query).find(|word| !label.contains(word))
}

/// Use the line's original byte position. Lowercasing can change a word's
/// byte length, so an offset in the folded text is not a caret position.
pub(super) fn matching_line(body: &str, needle: &str) -> Option<(usize, String)> {
    matching_passage(body, needle, 16)
}

/// Keep the match near the left edge even in a narrow event row.
pub fn matching_passage(body: &str, needle: &str, context: usize) -> Option<(usize, String)> {
    let mut start = 0;
    for line in body.split_inclusive('\n') {
        let lower = line.to_lowercase();
        if let Some(hit) = lower.find(needle) {
            let mut offset = 0;
            let at = line
                .char_indices()
                .find_map(|(at, ch)| {
                    offset += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                    (offset > hit).then_some(at)
                })
                .unwrap_or(0);
            let from = line[..at]
                .char_indices()
                .rev()
                .nth(context.saturating_sub(1))
                .map_or(0, |(at, _)| at);
            let prefix = if from > 0 { "…" } else { "" };
            let fragment: String = line[from..].trim().chars().take(120).collect();
            return Some((start + at, format!("{prefix}{fragment}")));
        }
        start += line.len();
    }
    None
}

impl SessionFolder {
    /// Retry a failed open on the next scan, never on each redraw.
    pub(super) fn scans(&self) -> u64 {
        self.scans
    }

    /// Follow `folder` at `now`: list it, take each file's stamp, and read only what changed.
    /// Another folder than the last starts afresh. Whether the list, the unreadable names or
    /// a note's links may have changed (`false`: nothing was read anew or left).
    pub fn scan(&mut self, folder: &Path, now: SystemTime) -> bool {
        // The one way an owner comes to follow a folder: afresh, and the list changed.
        let fresh = self.folder.as_deref() != Some(folder);
        if fresh {
            *self = Self {
                folder: Some(folder.to_owned()),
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
            let words = &mut self.words;
            self.files.retain(|path, kept| {
                let stays = kept.seen == scan;
                if !stays {
                    words.remove(path);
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
        let before = self.files.remove(&path).map(|kept| kept.found);
        // A note's last read is kept only for the file that was its row: a second copy that
        // breaks must not bring back its older words when the row's file goes.
        let last = match &before {
            Some(Found::Note { note, .. }) if self.row_path(note.id) == Some(&path) => Some(Note {
                also: Vec::new(),
                ..note.clone()
            }),
            Some(Found::Unread { last, .. } | Found::Unopened { last }) => last.clone(),
            _ => None,
        };
        let (found, text) = found_in(&path, bytes, last);
        for state in [before.as_ref(), Some(&found)] {
            if let Some(Found::Note { note, .. }) = state {
                self.lookup_edits.insert(note.id);
            }
        }
        match (&found, &text) {
            (Found::Note { note, .. }, Some(body)) => {
                if before.is_some() {
                    self.changed_notes.insert(path.clone());
                }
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
        // A reordering or punctuation change can leave every indexed word
        // intact while moving the matching sentence to another line.
        if text.is_some() {
            self.words.revision += 1;
        }
        let changed = before.as_ref() != Some(&found);
        // A file that did not open is tried again at every scan.
        let settled = stamp.settled(now) && !matches!(found, Found::Unopened { .. });
        self.files.insert(
            path,
            Kept {
                stamp,
                settled,
                found,
                body: text,
                print,
                seen: self.scans,
            },
        );
        changed
    }

    pub(super) fn lookup_body(&self, path: &Path) -> Option<&str> {
        self.files.get(path)?.body.as_deref()
    }

    pub(super) fn take_lookup_edits(&mut self) -> HashSet<Uuid> {
        std::mem::take(&mut self.lookup_edits)
    }

    pub fn take_changed_notes(&mut self) -> HashSet<PathBuf> {
        std::mem::take(&mut self.changed_notes)
    }

    /// The print of the file at `path` as the read that listed it as a session note found it
    /// (`None`: it is not listed as a note now).
    pub fn note_print(&self, path: &Path) -> Option<splat_campaign::file_batch::Print> {
        self.files
            .get(path)
            .filter(|kept| matches!(kept.found, Found::Note { .. }))
            .and_then(|kept| kept.print)
    }

    /// Read the listed files again after Splat wrote them. Even a link update
    /// across many notes makes the list only once.
    pub fn read_again<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a Path>,
        now: SystemTime,
    ) -> bool {
        let Some(folder) = self.folder.clone() else {
            return false;
        };
        let mut changed = false;
        for path in paths {
            let Ok(meta) = fs::metadata(path) else {
                continue;
            };
            let stamp = Stamp::of(&meta);
            if self
                .files
                .get(path)
                .is_none_or(|kept| kept.stamp == stamp && kept.settled)
            {
                continue;
            }
            changed |= self.take(path.to_owned(), stamp, now);
        }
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
            .enumerate()
            .map(|(at, note)| (note.id, at))
            .collect();
        *self.prior.get_mut() = None;
        unreadable.sort();
        self.unreadable = unreadable;
        self.remember_due = true;
        self.follow_plans(folder);
    }

    /// The session notes, in the list's order (`order_notes`).
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    fn row_path(&self, id: Uuid) -> Option<&PathBuf> {
        Some(&self.notes[*self.rows.get(&id)?].path)
    }

    pub(super) fn unique(&self, id: Uuid) -> Option<&Note> {
        let note = self.notes.get(*self.rows.get(&id)?)?;
        (note.also.is_empty() && matches!(self.files.get(&note.path)?.found, Found::Note { .. }))
            .then_some(note)
    }

    /// Previous award in play order within each note, then newest earlier note.
    /// An unreadable note without a position could be the most recent one.
    pub(super) fn prior_xp(&self, id: Uuid, book: &crate::timeline::Book) -> Option<bool> {
        let mut prior = self.prior.borrow_mut();
        if prior
            .as_ref()
            .is_none_or(|(rev, _)| *rev != book.revision())
        {
            let mut values = HashMap::new();
            if !self.files.values().any(|file| {
                matches!(
                    file.found,
                    Found::Unopened { .. }
                        | Found::Unread { named: true, .. }
                        | Found::Unread { mentions: None, .. }
                )
            }) {
                let mut latest = None;
                for note in self.notes.iter().rev() {
                    if let Some(include) = latest {
                        values.insert(note.id, include);
                    }
                    let Found::Note { awards, .. } = &self.files[&note.path].found else {
                        latest = None;
                        continue;
                    };
                    if let Some((_, xp)) = awards.iter().rev().find(|(event, _)| {
                        book.position(event)
                            .is_some_and(|at| book.events()[at].run.is_some())
                    }) {
                        latest = Some(*xp);
                    }
                }
            }
            *prior = Some((book.revision(), values));
        }
        prior.as_ref()?.1.get(&id).copied()
    }

    /// For naming a missing note after a scan has removed its row.
    pub(super) fn last_path(&self, id: Uuid) -> Option<&Path> {
        self.known.paths.get(&id).map(PathBuf::as_path)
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

    /// An excerpt is needed only for a hit outside the session's label and date.
    /// A duplicate's words belong to its file, not to the main draft.
    pub(super) fn excerpt(&self, note: &Note, query: &str) -> Option<String> {
        let needle = body_term(note, query)?;
        for path in std::iter::once(&note.path).chain(&note.also) {
            let Some(body) = self.lookup_body(path) else {
                continue;
            };
            if let Some((_, line)) = matching_line(body, needle) {
                if path == &note.path {
                    return Some(line);
                }
                return Some(format!("{} · {line}", path.file_name()?.to_string_lossy()));
            }
        }
        None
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

    /// Follow plan lines and file moves. Only changed lines or numbers need a recount.
    fn follow_plans(&mut self, folder: &Path) {
        let (notes, rows, files) = (&self.notes, &self.rows, &self.files);
        self.planned.revise(|planned| {
            let mut any = false;
            for note in notes {
                let found = files.get(&note.path);
                if let Some(Kept {
                    found: Found::Note { plans, .. },
                    ..
                }) = found
                {
                    let file = note.path.strip_prefix(folder).unwrap_or(&note.path);
                    any |= planned.put(note.id, note.number, file, plans.clone());
                }
            }
            any |= planned.keep_only(|id| {
                rows.get(id)
                    .and_then(|at| files.get(&notes[*at].path))
                    .is_some_and(|kept| matches!(kept.found, Found::Note { .. }))
            });
            changed(any)
        });
    }

    /// The ids the listed note `id`'s words link to, as its file was last read as text.
    pub fn mentions_of(&self, id: Uuid) -> &[String] {
        let found = self
            .row_path(id)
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

    /// Only a list item that starts with the event counts as recorded rewards.
    pub fn lists_event(&self, id: Uuid, event: &str) -> Option<bool> {
        Some(
            self.event_loot(id)?
                .get(event)
                .is_some_and(|record| !record.review),
        )
    }

    pub(super) fn body_of(&self, note: Uuid) -> Option<&str> {
        self.lookup_body(self.row_path(note)?)
    }

    pub(super) fn event_loot(&self, id: Uuid) -> Option<&super::ListedLoot> {
        let Found::Note { listed, .. } = &self.files.get(self.row_path(id)?)?.found else {
            return None;
        };
        Some(listed)
    }

    /// The editable Timeline links as last read. A change of alias alone also
    /// changes `Found`, so the offer follows even when the event ids stay the same.
    pub fn labels_of(&self, id: Uuid) -> &[(String, String)] {
        match self.row_path(id).and_then(|path| self.files.get(path)) {
            Some(Kept {
                found: Found::Note { labels, .. },
                ..
            }) => labels,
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
    crate::sessions::plan_entries_in(&crate::sessions::headings(body))
        .iter()
        .map(crate::sessions::PlanEntry::form)
        .filter(PlanForm::may_plan)
        .collect()
}

/// The links whose words can follow an event's title, including repetitions.
pub fn timeline_labels(body: &str) -> Vec<(String, String)> {
    let mut labels = Vec::new();
    crate::timeline::each_reference(body, |_, _, id, label| {
        if let Some(label) = label {
            labels.push((id.to_owned(), label.to_owned()));
        }
    });
    labels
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
    #[cfg(any(test, feature = "test-support"))]
    PARSED.with(|parsed| parsed.set(parsed.get() + 1));
    if let Some(note) = parse_note(path, &text) {
        let mentions = crate::timeline::referenced_ids(&text);
        let body = super::body_of(&text).to_owned();
        let blocks = super::outline(&body).blocks;
        return (
            Found::Note {
                note,
                mentions,
                labels: timeline_labels(&body),
                awards: blocks
                    .iter()
                    .filter(|block| !block.review)
                    .map(|block| (block.id.to_owned(), block.xp.is_some()))
                    .collect(),
                listed: super::listed_blocks(blocks),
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
