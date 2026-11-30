//! A note's file while Splat edits its words: the session note's draft and a world entry's text
//! share this core, so both keep the same guarantees.
//!
//! - The file is replaced only while it still holds the bytes Splat read or last wrote
//!   (`baseline`). Other bytes stop the save: the draft is `Conflict` (the file changed) or
//!   `Missing` (the file went), and the DM's words stay in the draft.
//! - Each write is whole: a temporary file, then a rename (`replace_file_io`).
//! - Words the DM types are saved a moment after the DM stops (`SAVE_AFTER`).
//!
//! The file is split in two by its kind (`NoteFile`): a head the editor never shows (the
//! properties, and for a world entry its title line) and the words. `FileDraft` keeps the head as
//! the file has it and the words in a `NoteBody`, whose three writes decide who owns an Undo.
// An act's Undo (`ActUndo`) is `#[must_use]`: no act may drop it with `let _ =`.
#![deny(clippy::let_underscore_must_use)]
#[path = "note_draft/body.rs"]
pub mod body;

pub use body::{ActUndo, NoteBody};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long after the DM's last key the words are saved.
pub const SAVE_AFTER: Duration = Duration::from_secs(2);

/// Where a draft stands against its file.
#[derive(Clone, Debug, PartialEq)]
pub enum DraftState {
    Clean,
    Unsaved,
    Saved,
    /// The file changed outside Splat during an edit. Saving stops until the DM chooses.
    Conflict,
    /// The file is gone from the folder. It may have been moved or renamed.
    Missing,
    Failed(String),
}

/// What kind of note a file is: where its head ends, and which note it is.
pub trait NoteFile: Clone {
    /// The head the editor never shows, and the words. `None` when `text` has no head of this
    /// kind: then all of it is words.
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)>;
    /// The file of `head` and `text`: the one way a file is built from its parts, the inverse
    /// of `split`. A head that ends without a line break (a file that ended at its title or its
    /// closing fence) gets one before words, so the head's bytes stay a whole line.
    fn join(&self, head: &str, text: &str) -> String {
        join_lines(head, text)
    }
    /// The note's identity in `text`, as the folder's reader finds it.
    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid>;
}

/// Why a write from elsewhere (an act) was refused before it changed anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Splat holds unsaved words and the file changed on disk, or the DM has a conflict to
    /// choose first.
    Changed,
    /// The file is gone from the folder.
    Missing,
    /// The file now holds another note.
    OtherNote,
}

/// One file being edited: its head as the file has it, its words, and the bytes the file held
/// when Splat last read or wrote it.
#[derive(Clone)]
pub struct FileDraft<F> {
    pub path: PathBuf,
    /// The head the editor never shows (`NoteFile::split`).
    pub prefix: String,
    /// The note's words, a document of their own, and their history generation: they change
    /// only through `own`, `act` and `loaded`.
    pub body: NoteBody,
    /// The file's bytes when this draft last read or wrote it.
    pub baseline: Option<String>,
    pub state: DraftState,
    pub last_edit: Option<Instant>,
    /// Changes when the words or the file change. No two drafts share one.
    pub revision: u64,
    /// The kind of note (`NoteFile`).
    pub file: F,
    /// While `Conflict`: the exact bytes of the file the draft met, read once when the save
    /// found them. The conflict view shows them, and Overwrite replaces only them.
    pub disk: Option<String>,
    /// A test's failing disk: each write fails with this system error code (28 is a full disk),
    /// before anything is written or the baseline moves.
    #[cfg(any(test, feature = "test-support"))]
    pub failing_write: Option<i32>,
}

/// A revision no draft has had.
pub fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl<F: NoteFile> FileDraft<F> {
    /// The file at `path`, read now.
    pub fn open(path: &Path, file: F) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        Ok(Self::of_text(path, file, text))
    }

    /// A draft of `text`, the bytes the file at `path` holds now.
    pub fn of_text(path: &Path, file: F, text: String) -> Self {
        let (prefix, body) = file.split(&text).unwrap_or(("", &text));
        let (prefix, body) = (prefix.to_owned(), NoteBody::new(body));
        Self {
            path: path.to_owned(),
            prefix,
            body,
            baseline: Some(text),
            state: DraftState::Clean,
            last_edit: None,
            revision: next_revision(),
            file,
            disk: None,
            #[cfg(any(test, feature = "test-support"))]
            failing_write: None,
        }
    }

    /// The file's words as this draft last read or wrote them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn baseline(&self) -> Option<&str> {
        self.baseline.as_deref()
    }

    /// Changes whenever the words or the file change, so a reader can skip an unchanged draft.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words changed. A conflict or a failed save stays in view through more typing, until
    /// it is resolved.
    pub fn edited(&mut self) {
        if !self.needs_attention() {
            self.state = DraftState::Unsaved;
        }
        self.last_edit = Some(Instant::now());
        self.revision = next_revision();
    }

    /// The note's whole text in this draft: its head, then its words.
    pub fn text(&self) -> String {
        self.file.join(&self.prefix, self.body.as_str())
    }

    /// The text this draft was read from or last wrote.
    pub fn file_text(&self) -> Option<&str> {
        self.baseline.as_deref()
    }

    /// The file still holds the text this draft was read from.
    pub fn file_unchanged(&self) -> bool {
        fs::read_to_string(&self.path).ok() == self.baseline
    }

    /// Does this draft hold something the file does not?
    pub fn unsaved(&self) -> bool {
        matches!(
            self.state,
            DraftState::Unsaved
                | DraftState::Conflict
                | DraftState::Missing
                | DraftState::Failed(_)
        )
    }

    pub fn needs_attention(&self) -> bool {
        matches!(
            self.state,
            DraftState::Conflict | DraftState::Missing | DraftState::Failed(_)
        )
    }

    /// Whether the autosave timer saves this draft at `now`: words not yet tried, and the DM
    /// stopped `SAVE_AFTER` ago. Test builds save only when a test asks (`save_pending`).
    pub fn due_at(&self, now: Instant) -> bool {
        self.state == DraftState::Unsaved
            && self
                .last_edit
                .is_none_or(|at| now.duration_since(at) >= SAVE_AFTER)
    }

    /// Whether the autosave timer saves this draft: only words not yet tried. A failed write
    /// waits for the DM's retry (Ctrl+S, Retry, leaving the note).
    pub fn autosaves(&self) -> bool {
        self.state == DraftState::Unsaved
    }

    /// Save the words when the file still holds the baseline; else `Conflict` or `Missing`, and
    /// nothing is written. Only unsaved words or a failed save are tried.
    pub fn save(&mut self) {
        if !matches!(self.state, DraftState::Unsaved | DraftState::Failed(_)) {
            return;
        }
        let current = fs::read_to_string(&self.path).ok();
        if current != self.baseline {
            self.state = if current.is_none() {
                DraftState::Missing
            } else {
                DraftState::Conflict
            };
            self.disk = current;
            return;
        }
        self.write();
    }

    /// Write the head and the words, whole.
    pub fn write(&mut self) {
        // The head's line endings too: a saved file is not mixed.
        let text = crate::note_editor::normalise_line_endings(&self.text()).into_owned();
        let baseline = self.baseline.clone();
        self.write_over(baseline.as_deref(), text);
    }

    /// Write `text` as the whole file over the bytes Splat read (the baseline), through the
    /// one guarded writer: a saved act's Undo writes its exact bytes this way.
    pub fn write_text(&mut self, text: String) {
        let baseline = self.baseline.clone();
        self.write_over(baseline.as_deref(), text);
    }

    /// Write `text` while the file holds `expected`, through the one guarded writer
    /// (`write_guarded`): the draft takes the outcome.
    fn write_over(&mut self, expected: Option<&str>, text: String) {
        #[cfg(any(test, feature = "test-support"))]
        let written = match self.failing_write {
            Some(code) => Err(Refusal::Io(std::io::Error::from_raw_os_error(code))),
            None => write_guarded(&self.path, expected, &text),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let written = write_guarded(&self.path, expected, &text);
        match written {
            Ok(()) => {
                self.baseline = Some(text);
                self.state = DraftState::Saved;
                self.disk = None;
            }
            // Other bytes since: the DM sees them and chooses again.
            Err(Refusal::Changed) => {
                self.disk = fs::read_to_string(&self.path).ok();
                self.state = if self.disk.is_some() {
                    DraftState::Conflict
                } else {
                    DraftState::Missing
                };
            }
            Err(Refusal::ReadOnly(reason)) => self.state = DraftState::Failed(reason.to_owned()),
            Err(Refusal::Io(error) | Refusal::Unreadable(error)) => {
                self.state = DraftState::Failed(not_saved(&error));
            }
            Err(Refusal::Exists) => self.state = DraftState::Conflict,
        }
    }

    /// The DM keeps this version of the words over the file's bytes the conflict view showed
    /// (`disk`). The head of those bytes is kept, as the DM chose only about the words. Only
    /// while the file still holds exactly those bytes: else nothing is written, `disk` takes the
    /// new bytes, and the draft stays in conflict. True when it wrote.
    pub fn overwrite(&mut self) -> bool {
        let Some(shown) = self.disk.clone() else {
            // No conflict: the words go over the bytes Splat read, as a save does.
            if self.state == DraftState::Conflict {
                self.disk = fs::read_to_string(&self.path).ok();
                return false;
            }
            self.write();
            return self.state == DraftState::Saved;
        };
        if let Some((prefix, _)) = self.file.split(&shown) {
            self.prefix = prefix.to_owned();
        }
        let text = crate::note_editor::normalise_line_endings(&self.text()).into_owned();
        self.write_over(Some(&shown), text);
        self.state == DraftState::Saved
    }

    /// Back to the file: its head and its words (`NoteBody::loaded`, so no Undo spans it).
    pub fn reload(&mut self) -> Result<(), String> {
        let text = fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
        let (prefix, words) = self.file.split(&text).unwrap_or(("", &text));
        self.prefix = prefix.to_owned();
        let words = words.to_owned();
        let _ = self.body.loaded(|body| body.replace(words));
        self.baseline = Some(text);
        self.disk = None;
        self.state = DraftState::Clean;
        self.last_edit = None;
        self.revision = next_revision();
        Ok(())
    }

    /// Follow a change made elsewhere when there is no edit to lose. A saved draft is clean
    /// again; any other state stays.
    pub fn follow_disk(&mut self) {
        if self.unsaved() {
            return;
        }
        let current = fs::read_to_string(&self.path).ok();
        if current != self.baseline && current.is_some() {
            let state = self.state.clone();
            if self.reload().is_ok() {
                self.state = if state == DraftState::Saved {
                    DraftState::Clean
                } else {
                    state
                };
            }
        }
    }

    /// Before an act's write: an edit made elsewhere a moment ago is followed, and the file must
    /// be this note, unchanged since Splat read it.
    pub fn check_for_act(&mut self, note: Uuid) -> Result<(), Refused> {
        // An edit made elsewhere a moment ago is in the words that the act changes.
        self.follow_disk();
        match fs::read_to_string(&self.path) {
            Err(_) => Err(Refused::Missing),
            // Unsaved words and a changed file: the conflict view decides first.
            Ok(current)
                if Some(&current) != self.baseline.as_ref()
                    || self.state == DraftState::Conflict =>
            {
                Err(Refused::Changed)
            }
            Ok(_) if self.state == DraftState::Missing => Err(Refused::Missing),
            // Also on a retry: the file holds another note for as long as it does.
            Ok(_) if self.note_id() != Some(note) => Err(Refused::OtherNote),
            Ok(_) => Ok(()),
        }
    }

    /// The note's ID in the words Splat last read from its file.
    pub fn note_id(&self) -> Option<Uuid> {
        self.file.note_id(&self.path, self.baseline.as_deref()?)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's failing disk for the write helpers (`replace_file_io`, a session's
    /// `write_new_io`): each fails with this system error code before anything is written.
    pub static FAILING_WRITES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// How many files `replace_file_io` replaced on this thread (a check counts one write).
    pub static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `head` then `text`, with a line break between them when the head has none at its end and
/// there are words (`NoteFile::join`).
pub fn join_lines(head: &str, text: &str) -> String {
    if head.is_empty() || text.is_empty() || head.ends_with('\n') {
        format!("{head}{text}")
    } else if head.contains("\r\n") {
        format!("{head}\r\n{text}")
    } else {
        format!("{head}\n{text}")
    }
}

/// Why the guarded writer wrote nothing.
#[derive(Debug)]
pub enum Refusal {
    /// The file or its folder is read only: the reason, in the DM's words.
    ReadOnly(&'static str),
    /// The file does not hold the bytes the writer expected (or is gone).
    Changed,
    /// A new note's file is already there.
    Exists,
    /// The file is there and cannot be read: its error.
    Unreadable(std::io::Error),
    /// The system refused: its error, for the DM's words (`not_saved`, `FileFault`).
    Io(std::io::Error),
}

/// The one way Splat puts a note's bytes on disk (a world note, a Library note, the session
/// note, a draft's save): only when the file and its folder can be written, only while the file
/// holds `expected` (`None`: a new file, which must not be there), as a temporary file beside it
/// and then a rename, and the folder synced.
pub fn write_guarded(path: &Path, expected: Option<&str>, text: &str) -> Result<(), Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(Refusal::Io(std::io::Error::from_raw_os_error(code)));
    }
    let parent = path
        .parent()
        .ok_or_else(|| Refusal::Io(std::io::Error::other("Invalid location.")))?;
    // A read-only file says so; a folder that refuses the write fails it, and its error names
    // the cause (`FileFault`).
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(Refusal::ReadOnly(crate::library::ReadOnly::File.reason()));
    }
    let current = match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(Refusal::Unreadable(error)),
    };
    if expected.is_none() && current.is_some() {
        return Err(Refusal::Exists);
    }
    if current.as_deref() != expected {
        return Err(Refusal::Changed);
    }
    if expected.is_none() {
        fs::create_dir_all(parent).map_err(Refusal::Io)?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(Refusal::Io)?;
    temp.write_all(text.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(Refusal::Io)?;
    if expected.is_some() {
        temp.persist(path)
            .map_err(|error| Refusal::Io(error.error))?;
    } else {
        temp.persist_noclobber(path)
            .map_err(|error| Refusal::Io(error.error))?;
    }
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|writes| writes.set(writes.get() + 1));
    splat_campaign::file_batch::sync_folder(parent).map_err(Refusal::Io)
}

/// Replace the file at `path` with `text`, whole: a temporary file beside it, then a rename.
/// The system error is kept, so a note's save can say what happened in plain words
/// (`not_saved`).
pub fn replace_file_io(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Invalid location."))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())
        .and_then(|()| temp.as_file().sync_all())?;
    temp.persist(path).map_err(|e| e.error)?;
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|writes| writes.set(writes.get() + 1));
    splat_campaign::file_batch::sync_folder(parent)
}

/// Round 30 B7d: a note's failed save in plain words from the error's KIND, never the system's
/// words: `Not saved.`, the cause and the recovery of the World page's file faults
/// (`world::file_fault`, the one mapping). Every painter of a note's failed save reads this
/// value: the Sessions banner on every page, the Notes status, an act's `NotSaved` result, a
/// world entry's text.
pub fn not_saved(error: &std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::write("", error);
    format!("Not saved. {}. {}", fault.cause(), fault.recovery())
}
