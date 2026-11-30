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

/// What kind of note a file is: how Splat reads its bytes, where its head ends, and which note
/// it is.
pub trait NoteFile: Clone {
    /// The text Splat reads from the file's bytes, before it splits it. The byte guard always
    /// compares the raw bytes (`baseline`); this is what the head and the words are made of.
    fn read<'a>(&self, bytes: &'a str) -> std::borrow::Cow<'a, str> {
        std::borrow::Cow::Borrowed(bytes)
    }
    /// The head the editor never shows, and the words. `None` when `text` has no head of this
    /// kind: then all of it is words.
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)>;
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
        let read = file.read(&text);
        let (prefix, body) = file.split(&read).unwrap_or(("", &read));
        let (prefix, body) = (prefix.to_owned(), NoteBody::new(body));
        drop(read);
        Self {
            path: path.to_owned(),
            prefix,
            body,
            baseline: Some(text),
            state: DraftState::Clean,
            last_edit: None,
            revision: next_revision(),
            file,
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
        format!("{}{}", self.prefix, self.body.as_str())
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
            return;
        }
        self.write();
    }

    /// Write the head and the words, whole.
    pub fn write(&mut self) {
        let text = format!("{}{}", self.prefix, self.body);
        #[cfg(any(test, feature = "test-support"))]
        let written = match self.failing_write {
            Some(code) => Err(std::io::Error::from_raw_os_error(code)),
            None => replace_file_io(&self.path, &text),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let written = replace_file_io(&self.path, &text);
        match written {
            Ok(()) => {
                self.baseline = Some(text);
                self.state = DraftState::Saved;
            }
            Err(error) => {
                self.state = DraftState::Failed(not_saved(&error));
            }
        }
    }

    /// The DM keeps this version of the words over the one on disk. The head on disk can be
    /// newer, and the DM chose only about the words, so the disk's head is kept.
    pub fn overwrite(&mut self) {
        if let Ok(current) = fs::read_to_string(&self.path)
            && let Some((prefix, _)) = self.file.split(&self.file.read(&current))
        {
            self.prefix = prefix.to_owned();
        }
        self.write();
    }

    /// Back to the file: its head and its words (`NoteBody::loaded`, so no Undo spans it).
    pub fn reload(&mut self) -> Result<(), String> {
        let text = fs::read_to_string(&self.path).map_err(|e| e.to_string())?;
        let read = self.file.read(&text);
        let (prefix, words) = self.file.split(&read).unwrap_or(("", &read));
        self.prefix = prefix.to_owned();
        let words = words.to_owned();
        drop(read);
        let _ = self.body.loaded(|body| body.replace(words));
        self.baseline = Some(text);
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
