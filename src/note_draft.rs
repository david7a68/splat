//! A note's file while Splat edits its words: the session note's draft and a world entry's text
//! share this core, so both keep the same guarantees.
//!
//! - The file is replaced only while it still holds the bytes Splat read or last wrote
//!   (`baseline`). Other bytes stop the save: the draft is `Conflict` (the file changed) or
//!   `Missing` (the file went), and the DM's words stay in the draft.
//! - Each write is whole: a temporary file, then a rename (`file_batch`).
//! - Words the DM types are saved a moment after the DM stops (`SAVE_AFTER`).
//!
//! The file is split in two by its kind (`NoteFile`): a head the editor never shows (the
//! properties, and for a world entry its title line) and the words. `FileDraft` keeps the head as
//! the file has it and the words in a `NoteBody`, whose three writes decide who owns an Undo.
// An act's Undo (`ActUndo`) is `#[must_use]`: no act may drop it with `let _ =`.
#![deny(clippy::let_underscore_must_use)]
#[path = "note_draft/body.rs"]
pub mod body;
#[path = "note_draft/headings.rs"]
pub mod headings;

pub use body::{ActUndo, NoteBody};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// How long after the DM's last key the words are saved.
const SAVE_AFTER: Duration = Duration::from_secs(2);
/// The longest unsaved words wait, however the DM keeps typing (AGENTS.md: a minute at most).
const SAVE_WITHIN: Duration = Duration::from_secs(10);

/// One deadline for notes and Timeline. An edit moves the idle time but keeps
/// the first edit's limit. The clocks are an Instant and the frame's Duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveDeadline<T> {
    limit: T,
    pub due: T,
}

impl<T: Copy + Ord + std::ops::Add<Duration, Output = T>> SaveDeadline<T> {
    pub fn edited(previous: Option<Self>, now: T) -> Self {
        let limit = previous.map_or(now + SAVE_WITHIN, |pending| pending.limit);
        Self {
            limit,
            due: limit.min(now + SAVE_AFTER),
        }
    }
}

/// Where a draft stands against its file. A state's data is in its variant, so it lives exactly
/// as long as the state: the bytes a conflict met go when the conflict ends, and a gone file's
/// new place goes when the file is back.
///
/// A conflict is never made without the bytes it met, and a gone file's state is never one with
/// no place for what the DM can do next:
///
/// ```compile_fail,E0533
/// # use splat_content_ui::note_draft::DraftState;
/// let _ = DraftState::Conflict; // <- a conflict with no bytes for its view
/// ```
///
/// ```compile_fail,E0533
/// # use splat_content_ui::note_draft::DraftState;
/// let _ = DraftState::Missing; // <- a gone file made by hand, beside loose fields
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum DraftState {
    Clean,
    Unsaved,
    Saved,
    /// The file changed outside Splat during an edit. Saving stops until the DM chooses.
    Conflict {
        /// The bytes of this note's file the draft met (`read_own`) or last followed
        /// (`conflict_with_followed`): the conflict view shows them, and Overwrite replaces only
        /// them.
        disk: Own,
        /// The same file without the head, prepared once when the conflict starts.
        words: Arc<str>,
        /// The revision that first saw these bytes. Local typing leaves it alone.
        seen_at: u64,
    },
    /// The file is gone from the folder. It may have been moved or renamed.
    Missing {
        /// The one file in the folder that holds this note now (a session note's save finds
        /// it), offered as the place to save to.
        moved_to: Option<PathBuf>,
        /// Why `Save as a new file` could not make the file: the draft stays `Missing`, so no
        /// save writes anywhere until the DM chooses again.
        save_again_error: Option<String>,
    },
    Failed(String),
}

impl DraftState {
    /// A file that went, with no new place found and no failed `Save as a new file`.
    pub const MISSING: Self = Self::Missing {
        moved_to: None,
        save_again_error: None,
    };

    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Conflict { .. })
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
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
    /// The record a recorded act's write leaves (`Writer::Record`): the session note's rewards
    /// record. `()` for a kind of note with none.
    type Record: Clone + std::fmt::Debug;
}

/// Who writes the file, which decides what the write leaves behind.
#[derive(Clone, Debug)]
pub enum Writer<R> {
    /// A save of the DM's words, an Overwrite, a reload's file: no act's write.
    Other,
    /// A recorded act (an act, its Undo): a failed write waits with its exact bytes and its
    /// writer, and the next save of these words writes it as that act (`Waiting`).
    Act,
    /// A recorded act that leaves its record once written (the rewards record, F7).
    Record(Box<R>),
}

/// The write of an act, as the act's Undo knows it: unset while the act waits in its draft;
/// then set once, by the draft's next write that succeeds (`write_over`, the one place a write
/// of the draft succeeds, by every path): the Undo of THAT write when it wrote exactly the act's
/// words, `None` when it wrote other words with them. A draft that ends first (another session
/// opened, the note saved again as a new file) leaves it unset: no later write is the act's.
/// Its number (`next_revision`) is the act's: copies of it are the same act's write.
#[derive(Clone, Debug)]
pub struct ActWrite {
    act: u64,
    write: std::sync::Arc<std::sync::OnceLock<Option<WriteUndo>>>,
}

impl ActWrite {
    fn new() -> Self {
        Self {
            act: next_revision(),
            write: std::sync::Arc::default(),
        }
    }

    /// The write that wrote the act: `None` while it waits; `Some(None)` when the write that wrote
    /// it wrote other words too.
    pub fn written(&self) -> Option<Option<&WriteUndo>> {
        self.write.get().map(Option::as_ref)
    }
}

impl PartialEq for ActWrite {
    /// One act's write: the same act.
    fn eq(&self, other: &Self) -> bool {
        self.act == other.act
    }
}

/// An act's write not made yet (it failed, or the file changed first): its exact bytes and its
/// writer. Each later save writes them, as that act, while the words are still theirs, until
/// one succeeds. Overwrite and a read of the file drop it.
#[derive(Clone, Debug)]
pub struct Waiting<R> {
    pub bytes: String,
    pub writer: Writer<R>,
}

/// Why a write from elsewhere (an act) was refused before it changed anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Splat holds unsaved words and the file changed on disk, or the DM has a conflict to
    /// choose first.
    Changed,
    /// The file is gone from the folder.
    Missing,
    /// The file now holds another note.
    OtherNote,
    /// The file at the path cannot be read as a note: its id cannot be read.
    Unreadable,
    /// The DM's unsaved words, saved first, were not saved: why (empty when the file changed
    /// or went before the write). The act did not run.
    NotSaved(String),
}

/// What a draft says when the file at its path holds another note.
pub const OTHER_NOTE: &str = "This file now holds another note.";

/// Why a draft's words wait while its file's properties cannot be read: the file cannot be
/// shown to be this note, so nothing is written over it.
pub const UNREADABLE: &str =
    "Not saved. This file’s properties cannot be read. Fix them, then save again.";

/// Bytes of this draft's note as its file held them. Only an identity-checked read
/// (`FileDraft::read_own`, the draft's first read too) and the draft's own write make one, so a
/// write's "the file still holds this" (the baseline, and the bytes the conflict view showed,
/// which Overwrite replaces) can never be bytes that no identity check passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own(String);

/// The draft before Reload. Its words belong to the file they were based on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadUndo {
    words: String,
    baseline: Option<Own>,
}

impl Own {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a read of the draft's file found. Of the bytes, only this note's give an `Own`.
enum Read {
    /// No file, or one the system cannot read.
    Gone,
    /// This note's bytes: their id is the draft's note's (or the file kind has no identity, a
    /// session template).
    Own(Own),
    /// Another note's bytes: this note is gone from this path.
    Other,
    /// Bytes whose id cannot be read (properties that do not parse). An ordinary state: the
    /// draft's words wait and nothing is written over them, until the file is readable again.
    Unreadable,
}

/// One file being edited: its head as the file has it, its words, and the bytes the file held
/// when Splat last read or wrote it. A draft is made FOR one note (`open`, `of_text`): no
/// constructor takes the note's identity from the bytes, and every read, the first too, is
/// compared with it.
#[derive(Clone)]
pub struct FileDraft<F: NoteFile> {
    pub path: PathBuf,
    /// The head the editor never shows (`NoteFile::split`).
    pub prefix: String,
    /// The note's words, a document of their own, and their history generation: they change
    /// only through `own`, `act` and `loaded`.
    pub body: NoteBody,
    /// The file's bytes when this draft last read or wrote them. `None` once the path holds
    /// another note (`displaced`): no bytes of the file are this note's then.
    baseline: Option<Own>,
    pub state: DraftState,
    timer: Option<SaveDeadline<Instant>>,
    /// The note this draft is for, given when it was made: a read that finds another note's
    /// bytes at the path is "this note is gone from this path" (`read_own`). `None` only for a
    /// file with no identity of its own (a session template).
    owner: Option<Uuid>,
    /// The folder whose read-only state refuses a save as `write_note` does (the campaign's), when
    /// the kind of note has one.
    pub root: Option<PathBuf>,
    /// Changes when the words or the file change. No two drafts share one.
    pub revision: u64,
    /// The kind of note (`NoteFile`).
    pub file: F,
    /// What the guarded writer did in this draft's last write (`write_guarded`): an act's Undo
    /// is made from it (`last_write`), never from the draft's words.
    wrote: Option<Wrote>,
    /// The record the last write left (`Writer::Record`), while the file holds what it wrote:
    /// every other write, and every read of the file, ends it.
    record: Option<F::Record>,
    /// How many writes this draft made: a reader of the file's folder follows the draft's
    /// writes by it (`writes`), with no read of the disk.
    writes: u64,
    /// An act's write not made yet (`Waiting`).
    waiting: Option<Waiting<F::Record>>,
    /// The acts whose own save failed, each with the words it left, waiting for the write that
    /// writes them (`ActWrite`).
    acts_waiting: Vec<(ActWrite, String)>,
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

/// A draft keeps its original file, even when the DM edits over a conflict.
/// A displaced note retains only the header that proves its identity.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Backup {
    source: String,
    displaced: bool,
    words: String,
}

impl<F: NoteFile> FileDraft<F> {
    pub fn backup(&self) -> Backup {
        Backup {
            source: self.file_text().unwrap_or(&self.prefix).to_owned(),
            displaced: self.baseline.is_none(),
            words: self.body.as_str().to_owned(),
        }
    }

    /// Read the disk using the same identity and conflict checks as a live
    /// edit. A crash just after the write can leave a completed backup.
    pub fn recover(
        path: &Path,
        file: F,
        owner: Option<Uuid>,
        backup: Backup,
    ) -> Result<Self, String> {
        let mut draft = Self::of_text(path, file, owner, backup.source)?;
        let baseline = draft.baseline.take().filter(|_| !backup.displaced);
        draft.take_back(backup.words, baseline);
        if let DraftState::Conflict { disk, .. } = &draft.state
            && disk.as_str() == crate::note_editor::normalise_line_endings(&draft.text())
        {
            return Ok(Self::of_own(
                path.to_owned(),
                draft.file,
                owner,
                disk.clone(),
            ));
        }
        Ok(draft)
    }

    /// A draft for the note `owner` of the file at `path`, read now (`of_text`).
    pub fn open(path: &Path, file: F, owner: Option<Uuid>) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(splat_content::file_fault::on_read(path))?;
        Self::of_text(path, file, owner, text)
    }

    /// A draft for the note `owner` of `text`, the bytes the file at `path` holds now: refused
    /// when they are another note's. The draft is for the note the DM opened, whatever its path
    /// holds.
    pub fn of_text(
        path: &Path,
        file: F,
        owner: Option<Uuid>,
        text: String,
    ) -> Result<Self, String> {
        match Self::check(&file, path, owner, Some(text)) {
            Read::Own(text) => Ok(Self::of_own(path.to_owned(), file, owner, text)),
            Read::Gone | Read::Other => Err(OTHER_NOTE.to_owned()),
            Read::Unreadable => Err(UNREADABLE.to_owned()),
        }
    }

    /// A draft of bytes that are the note's own.
    fn of_own(path: PathBuf, file: F, owner: Option<Uuid>, text: Own) -> Self {
        let (prefix, body) = file.split(&text.0).unwrap_or(("", &text.0));
        let (prefix, body) = (prefix.to_owned(), NoteBody::new(body));
        Self {
            path,
            prefix,
            body,
            baseline: Some(text),
            state: DraftState::Clean,
            timer: None,
            owner,
            root: None,
            revision: next_revision(),
            file,
            wrote: None,
            writes: 0,
            record: None,
            waiting: None,
            acts_waiting: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            failing_write: None,
        }
    }

    /// What `bytes` (`None`: no file) at `path` are for the note `owner`.
    fn check(file: &F, path: &Path, owner: Option<Uuid>, bytes: Option<String>) -> Read {
        let Some(bytes) = bytes else {
            return Read::Gone;
        };
        match (owner, file.note_id(path, &bytes)) {
            (None, _) => Read::Own(Own(bytes)),
            (Some(owner), Some(id)) if id == owner => Read::Own(Own(bytes)),
            (Some(_), Some(_)) => Read::Other,
            (Some(_), None) => Read::Unreadable,
        }
    }

    /// The file's bytes as this draft last read or wrote them (a test's check).
    #[cfg(any(test, feature = "test-support"))]
    pub fn baseline(&self) -> Option<&str> {
        self.file_text()
    }

    /// The note this draft is for.
    pub fn owner(&self) -> Option<Uuid> {
        self.owner
    }

    /// The bytes this draft's words are based on: what it last read or wrote.
    pub fn based_on(&self) -> Option<&Own> {
        self.baseline.as_ref()
    }

    /// While `Conflict`: the file's bytes the draft met or last followed, which the conflict view
    /// shows.
    pub fn disk(&self) -> Option<&str> {
        match &self.state {
            DraftState::Conflict { disk, .. } => Some(disk.as_str()),
            _ => None,
        }
    }

    /// The words of the file's bytes the save met (`disk`), as the conflict view shows them:
    /// the head left out, and `\r\n` read as `\n`, so a `\r\n` file differs only where its words
    /// do.
    pub fn disk_words(&self) -> Option<Arc<str>> {
        match &self.state {
            DraftState::Conflict { words, .. } => Some(words.clone()),
            _ => None,
        }
    }

    fn conflict(&mut self, disk: Own) {
        if self.disk() == Some(disk.as_str()) {
            return;
        }
        // A choice made against an older comparison must not act on the new one.
        self.revision = next_revision();
        let text = crate::note_editor::normalise_line_endings(disk.as_str());
        let words = self
            .file
            .split(&text)
            .map_or(text.as_ref(), |(_, body)| body)
            .into();
        self.state = DraftState::Conflict {
            disk,
            words,
            seen_at: self.revision,
        };
    }

    /// Changes whenever the words or the file change, so a reader can skip an unchanged draft.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The words changed. A conflict or a failed save stays in view through more typing, until
    /// it is resolved.
    pub fn edited(&mut self) {
        self.edited_at(Instant::now());
    }

    pub fn edited_at(&mut self, now: Instant) {
        if !self.needs_attention() {
            self.state = DraftState::Unsaved;
        }
        self.timer = Some(SaveDeadline::edited(self.timer, now));
        self.revision = next_revision();
    }

    /// The note's whole text in this draft: its head, then its words.
    pub fn text(&self) -> String {
        self.file.join(&self.prefix, self.body.as_str())
    }

    /// The text this draft was read from or last wrote.
    pub fn file_text(&self) -> Option<&str> {
        self.baseline.as_ref().map(Own::as_str)
    }

    /// The file still holds the text this draft was read from.
    pub fn file_unchanged(&self) -> bool {
        fs::read_to_string(&self.path).ok().as_deref() == self.file_text()
    }

    /// The editor checked its link at `base`. Before deleting the linked file, check the
    /// owning draft and its file too. Pending typing is safe, a failed save is not.
    pub fn can_undo_link(&self, base: crate::note_editor::history::BodyRevision) -> bool {
        self.body.revision() == base
            && !self.needs_attention()
            && self.baseline.is_some()
            && self.file_unchanged()
    }

    /// Does this draft hold something the file does not?
    pub fn unsaved(&self) -> bool {
        matches!(
            self.state,
            DraftState::Unsaved
                | DraftState::Conflict { .. }
                | DraftState::Missing { .. }
                | DraftState::Failed(_)
        )
    }

    pub fn needs_attention(&self) -> bool {
        matches!(
            self.state,
            DraftState::Conflict { .. } | DraftState::Missing { .. } | DraftState::Failed(_)
        )
    }

    /// Only untried words autosave. A failed write needs an explicit retry.
    pub fn due_at(&self, now: Instant) -> bool {
        self.autosaves() && self.deadline().is_none_or(|due| now >= due)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.timer.map(|timer| timer.due)
    }

    /// A read of the file, against the note this draft is for. Another note's bytes are met
    /// here (`displaced`), whichever read finds them.
    fn read_file(&mut self) -> Read {
        let bytes = fs::read_to_string(&self.path).ok();
        let read = Self::check(&self.file, &self.path, self.owner, bytes);
        if matches!(read, Read::Other) {
            self.displaced();
        }
        read
    }

    /// The file's bytes while they are this note's: bytes with another note's id at the path are
    /// no bytes of this draft, so no follow, save, reload or Overwrite takes them.
    pub fn read_own(&mut self) -> Option<Own> {
        match self.read_file() {
            Read::Own(bytes) => Some(bytes),
            Read::Gone | Read::Other | Read::Unreadable => None,
        }
    }

    /// The one place that meets another note at this draft's path: this note is gone from it.
    /// No bytes of the file are this note's, so the baseline goes (and with it a session act's
    /// Undo, `NoteUndo::live`), and so do the last write's Undo source, its record and an act's
    /// write that waits. The DM's words stay; a save finds the note `Missing`.
    fn displaced(&mut self) {
        self.baseline = None;
        self.wrote = None;
        self.record = None;
        self.waiting = None;
    }

    /// Whether the autosave timer saves this draft: only words not yet tried. A failed write
    /// waits for the DM's retry (Ctrl+S, Retry, leaving the note).
    pub fn autosaves(&self) -> bool {
        self.state == DraftState::Unsaved
    }

    /// Save can try these words now. A conflict or a missing file needs the DM's choice.
    pub fn can_save(&self) -> bool {
        matches!(self.state, DraftState::Unsaved | DraftState::Failed(_))
    }

    /// Save the words when the file still holds the baseline; else `Conflict` or `Missing`, and
    /// nothing is written. Only unsaved words or a failed save are tried.
    pub fn save(&mut self) {
        self.save_as(Writer::Other);
    }

    /// `save`, by a recorded act (`Writer::Act`, `Writer::Record`) or any other writer.
    pub fn save_as(&mut self, writer: Writer<F::Record>) {
        if !self.can_save() {
            return;
        }
        if self.meet_file() {
            self.write_as(writer);
        }
    }

    /// Words that are not saved meet the file as a save meets it, with nothing written: bytes
    /// other than the baseline are a conflict with them (`disk`), no bytes of this note are
    /// `Missing`, and a missing file that is back with the baseline's bytes lets the words save
    /// again. An open conflict always shows the latest file, even when sync put the
    /// original bytes back. True when the file holds the baseline and no choice waits.
    pub fn meet_file(&mut self) -> bool {
        match self.read_file() {
            Read::Gone | Read::Other => {
                self.gone();
                false
            }
            Read::Unreadable => {
                self.state = DraftState::Failed(UNREADABLE.to_owned());
                false
            }
            Read::Own(bytes)
                if !self.state.is_conflict() && Some(&bytes) == self.baseline.as_ref() =>
            {
                if self.waits_for_file() {
                    self.state = DraftState::Unsaved;
                }
                true
            }
            Read::Own(disk) => {
                self.conflict(disk);
                false
            }
        }
    }

    /// The DM chooses between the draft's words and the file the draft followed (words a drop
    /// took come back over a file the draft followed since): a conflict whose witness is the
    /// last bytes of this note Splat followed, the baseline. No read happens here, so no state
    /// of the file now (unreadable, gone, mid-sync) turns the choice into a state that a later
    /// save retries; Overwrite checks the file still holds the witness (`write_over`). With no
    /// bytes of this note followed (another note took the path) the note is `Missing`.
    pub fn conflict_with_followed(&mut self) {
        match self.baseline.clone() {
            Some(disk) => self.conflict(disk),
            None => self.gone(),
        }
    }

    /// The file is gone from its path. A draft already `Missing` keeps what that state holds
    /// (the file's new place, a failed `Save as a new file`): it is the same loss.
    pub fn gone(&mut self) {
        if !self.state.is_missing() {
            self.state = DraftState::MISSING;
        }
    }

    /// Whether the words wait for the file to be this note's again: it went, or its properties
    /// could not be read.
    pub fn waits_for_file(&self) -> bool {
        match &self.state {
            DraftState::Missing { .. } => true,
            DraftState::Failed(reason) => reason == UNREADABLE,
            _ => false,
        }
    }

    /// Words a choice dropped (a reload, a discard) come back as unsaved words over `baseline`,
    /// the bytes they were based on, and meet the file as a save does (`meet_file`): a file that
    /// holds other bytes is the ordinary conflict choice. No Undo of the typing spans it.
    pub fn take_back(&mut self, words: String, baseline: Option<Own>) {
        self.restore_words(words, baseline);
        self.meet_file();
    }

    /// Undo discard after following a move. Keep the last file seen for comparison,
    /// even if a sync has made the file unreadable in the meantime.
    pub fn undo_discard(&mut self, words: String, baseline: Option<Own>) {
        if self.baseline != baseline && !self.needs_attention() {
            self.conflict_with_followed();
        }
        self.restore_words(words, baseline);
    }

    fn restore_words(&mut self, words: String, baseline: Option<Own>) {
        self.body.loaded(&words);
        if let Some(text) = &baseline {
            self.prefix = self
                .file
                .split(text.as_str())
                .map_or("", |(head, _)| head)
                .to_owned();
        }
        self.baseline = baseline;
        self.edited();
    }

    /// Write the head and the words, whole.
    pub fn write(&mut self) {
        self.write_as(Writer::Other);
    }

    /// `write`, by `writer`. An act's write that waits (`Waiting`) goes instead, with its exact
    /// bytes and as that act, while they are still these words; other words drop it.
    fn write_as(&mut self, writer: Writer<F::Record>) {
        // The head's line endings too: a saved file is not mixed.
        let text = crate::note_editor::normalise_line_endings(&self.text()).into_owned();
        let (text, writer) = match self.waiting.take() {
            Some(waiting)
                if *crate::note_editor::normalise_line_endings(&waiting.bytes) == *text =>
            {
                (waiting.bytes, waiting.writer)
            }
            _ => (text, writer),
        };
        let Some(baseline) = self.baseline.clone() else {
            // No bytes of the file are this note's: nothing is written over them.
            self.gone();
            return;
        };
        self.write_over(&baseline, text, writer);
    }

    /// An act whose own save failed, with the words it left: its `ActWrite`, which the draft's
    /// next write that succeeds sets.
    pub fn act_waits(&mut self, after: &str) -> ActWrite {
        let write = ActWrite::new();
        self.acts_waiting.push((write.clone(), after.to_owned()));
        write
    }

    /// Whether `write` is an act that still waits in this draft (not written yet, and this is
    /// the draft it waits in).
    pub fn holds_act(&self, write: &ActWrite) -> bool {
        self.acts_waiting
            .iter()
            .any(|(waiting, _)| waiting == write)
    }

    /// An act's write that waits for the next save (`Waiting`): its exact bytes and its writer.
    /// The act's own save follows (`save_as`).
    pub fn wait(&mut self, bytes: String, writer: Writer<F::Record>) {
        self.waiting = Some(Waiting { bytes, writer });
    }

    /// The record the next recorded act continues: the one whose write waits, while the draft
    /// holds exactly its words; else the one written last, while the draft holds the file's
    /// words. Any other write or a read of the file ended it.
    pub fn record_now(&self) -> Option<&F::Record> {
        if let Some(Waiting {
            bytes,
            writer: Writer::Record(record),
        }) = &self.waiting
        {
            let words = crate::note_editor::normalise_line_endings(bytes.as_str());
            return (*words == *crate::note_editor::normalise_line_endings(&self.text()))
                .then_some(&**record);
        }
        self.record.as_ref().filter(|_| self.holds_file())
    }

    /// Whether an act's write waits for the next save.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Whether the draft's words are exactly the words of an act's write that waits.
    fn holds_waiting(&self) -> bool {
        self.waiting.as_ref().is_some_and(|waiting| {
            crate::note_editor::normalise_line_endings(&waiting.bytes)
                == crate::note_editor::normalise_line_endings(&self.text())
        })
    }

    /// Whether the draft's words are the file's as Splat last read or wrote it, line endings
    /// aside: compared, not taken from the state, which stays `Unsaved` after typing that was
    /// undone.
    pub fn holds_file(&self) -> bool {
        self.file_text().is_some_and(|file| {
            crate::note_editor::normalise_line_endings(file)
                == crate::note_editor::normalise_line_endings(&self.text())
        })
    }

    /// After a save: `None` when it wrote the file, else why not (empty when the file changed
    /// or went before the write).
    pub fn save_failure(&self) -> Option<String> {
        match &self.state {
            DraftState::Saved => None,
            DraftState::Failed(error) => Some(error.clone()),
            _ => Some(String::new()),
        }
    }

    /// Write `text` while the file holds `expected`, this note's bytes, through the one guarded
    /// writer (`write_guarded`): the draft takes the outcome. A written record stays (`record`);
    /// any other write ends it. A recorded act's write that fails waits with its exact bytes.
    fn write_over(&mut self, expected: &Own, text: String, writer: Writer<F::Record>) {
        #[cfg(any(test, feature = "test-support"))]
        let written = match self.failing_write {
            Some(code) => Err(Refusal::Io(splat_campaign::file_batch::Failed::new(
                splat_campaign::file_batch::Act::Save,
            )(
                std::io::Error::from_raw_os_error(code)
            ))),
            None => write_guarded(self.root.as_deref(), &self.path, Some(&expected.0), &text),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let written = write_guarded(self.root.as_deref(), &self.path, Some(&expected.0), &text);
        match written {
            Ok(wrote) => {
                // Each act that waited is written by this write: its Undo is this write's, when
                // the words written are exactly the act's.
                for (write, after) in self.acts_waiting.drain(..) {
                    let exact = self.body.same_words(&after);
                    // Set once: a copy of this draft that wrote first wrote the act.
                    drop(
                        write
                            .write
                            .set(exact.then(|| WriteUndo::of(&wrote)).flatten()),
                    );
                }
                // On disk: the baseline moves. A folder the system did not confirm says so in
                // the draft's status, and the next save writes the same bytes again.
                self.state = match wrote.unsynced() {
                    Some(words) => DraftState::Failed(words.to_owned()),
                    None => DraftState::Saved,
                };
                self.wrote = Some(wrote);
                self.writes += 1;
                self.baseline = Some(Own(text));
                self.timer = None;
                self.waiting = None;
                self.record = match writer {
                    Writer::Record(record) => Some(*record),
                    Writer::Act | Writer::Other => None,
                };
                return;
            }
            // Other bytes since: the DM sees them and chooses again (another note's bytes are
            // this note gone from its path).
            // (A file where the write expected none is the same: the DM sees its bytes.)
            Err(Refusal::Changed | Refusal::Exists) => {
                self.meet_file();
            }
            Err(Refusal::ReadOnly(reason)) => self.state = DraftState::Failed(reason.to_owned()),
            Err(refusal @ (Refusal::Io(_) | Refusal::Unreadable(_))) => {
                self.state = DraftState::Failed(refusal.not_saved().unwrap_or_default());
            }
            // The next write meets the file as it is now (`Changed`) and shows it.
            Err(Refusal::NotRestored(words)) => self.state = DraftState::Failed(words),
        }
        // Not written: a recorded act's write waits with its exact bytes, as that act (not
        // after another note took the path: nothing of this note's waits then).
        if !matches!(writer, Writer::Other) && self.baseline.is_some() {
            self.waiting = Some(Waiting {
                bytes: text,
                writer,
            });
        }
    }

    /// The DM keeps this version of the words over the file's bytes the conflict view showed
    /// (`disk`). The head of those bytes is kept, as the DM chose only about the words. Only
    /// while the file still holds exactly those bytes: else nothing is written, the conflict
    /// takes the new bytes, and the draft stays in conflict. True when it wrote.
    pub fn overwrite(&mut self) -> bool {
        // The DM's choice writes the draft's words; it is no act's write.
        let before = self.writes;
        self.waiting = None;
        let DraftState::Conflict { disk, .. } = &self.state else {
            // No conflict: the words go over the bytes Splat read, as a save does.
            self.write();
            return self.writes != before;
        };
        let shown = disk.clone();
        if let Some((prefix, _)) = self.file.split(&shown.0) {
            self.prefix = prefix.to_owned();
        }
        let text = crate::note_editor::normalise_line_endings(&self.text()).into_owned();
        self.write_over(&shown, text, Writer::Other);
        // A folder sync error still leaves the new file on disk. Keep its Undo.
        self.writes != before
    }

    /// An unconfirmed folder sync leaves a warning, but the written bytes are
    /// already on disk. Undo is safe only while the draft still holds those words.
    fn unsaved_for_undo(&self) -> bool {
        self.unsaved()
            && !(matches!(self.state, DraftState::Failed(_))
                && self
                    .last_write()
                    .is_some_and(|wrote| wrote.unsynced().is_some())
                && self.holds_file())
    }

    /// Restore the outside file while keeping the DM's words in the editor. The draft
    /// remains based on what Overwrite wrote, so the restored file is a conflict even
    /// after a restart. A failed write leaves the draft and its history untouched.
    pub fn undo_overwrite(&mut self, undo: &WriteUndo) -> Result<Wrote, Refusal> {
        if self.unsaved_for_undo() || self.file_text() != Some(undo.written()) {
            return Err(Refusal::Changed);
        }
        let Read::Own(disk) = Self::check(
            &self.file,
            &self.path,
            self.owner,
            Some(undo.replaced.clone()),
        ) else {
            return Err(Refusal::Changed);
        };
        let wrote = undo.write_back(self.root.as_deref(), &self.path)?;
        self.writes += 1;
        self.wrote = None;
        self.record = None;
        self.edited();
        self.conflict(disk);
        Ok(wrote)
    }

    /// Keep the draft's original baseline. Undo must ask again before it can replace
    /// the outside edit, including after a restart.
    pub fn reload_keeping_undo(&mut self) -> Result<ReloadUndo, String> {
        let words = self.body.as_str().to_owned();
        let baseline = self.based_on().cloned();
        self.reload()?;
        Ok(ReloadUndo { words, baseline })
    }

    pub fn undo_reload(&mut self, undo: ReloadUndo) {
        self.take_back(undo.words, undo.baseline);
    }

    /// Back to the file: its head and its words (`NoteBody::loaded`, so no Undo spans it).
    pub fn reload(&mut self) -> Result<(), String> {
        let text = self
            .read_own()
            .ok_or("This note is gone from its file. Nothing was reloaded.")?;
        let (prefix, words) = self.file.split(&text.0).unwrap_or(("", &text.0));
        self.prefix = prefix.to_owned();
        let words = words.to_owned();
        self.body.loaded(&words);
        self.baseline = Some(text);
        self.state = DraftState::Clean;
        self.timer = None;
        // A read of the file ends a waiting act's write and the last write's record.
        self.waiting = None;
        self.acts_waiting.clear();
        self.wrote = None;
        self.record = None;
        self.revision = next_revision();
        Ok(())
    }

    /// Follow a change made elsewhere when there is no edit to lose. A saved draft is clean
    /// again; any other state stays.
    pub fn follow_disk(&mut self) {
        if self.unsaved() {
            return;
        }
        let current = self.read_own();
        if current.is_some() && current != self.baseline {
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

    /// Before an act's write: an edit made elsewhere a moment ago is followed, the file must be
    /// this note (`note`), unchanged since Splat read it, and then the DM's unsaved words are
    /// saved first (`save_first`).
    pub fn check_for_act(&mut self, note: Uuid) -> Result<(), Refused> {
        // An edit made elsewhere a moment ago is in the words that the act changes.
        self.follow_disk();
        // The act is for another note than this draft's.
        if self.owner != Some(note) {
            return Err(Refused::OtherNote);
        }
        match self.read_file() {
            Read::Gone => Err(Refused::Missing),
            // Another note's bytes at the path: not this note.
            Read::Other => Err(Refused::OtherNote),
            Read::Unreadable => Err(Refused::Unreadable),
            // Unsaved words and a changed file: the conflict view decides first.
            Read::Own(current)
                if Some(&current) != self.baseline.as_ref() || self.state.is_conflict() =>
            {
                Err(Refused::Changed)
            }
            Read::Own(_) if self.state.is_missing() => Err(Refused::Missing),
            Read::Own(_) => self.save_first(),
        }
    }

    /// Before an act writes: the DM's unsaved words are saved first, as an ordinary save by this
    /// draft. The act then writes over what that save wrote, so Splat makes no conflict with
    /// itself, and the act's write never carries typing: the bytes its Undo puts back hold the
    /// DM's words. A failed save stops the act, with the save's words.
    fn save_first(&mut self) -> Result<(), Refused> {
        // Words that are the file's (typing undone), or exactly an act's write that waits, are
        // no typing: nothing to save first, and a write of them would end that act's record.
        if !self.unsaved() || self.holds_file() || self.holds_waiting() {
            return Ok(());
        }
        self.save();
        match &self.state {
            DraftState::Saved => Ok(()),
            DraftState::Failed(error) => Err(Refused::NotSaved(error.clone())),
            _ => Err(Refused::NotSaved(String::new())),
        }
    }

    /// The note's ID in the words Splat last read from its file (`None` once another note took
    /// the path).
    pub fn note_id(&self) -> Option<Uuid> {
        self.file.note_id(&self.path, self.file_text()?)
    }

    /// How many writes this draft made. A count, not the bytes: a reader of the folder that
    /// keeps the count it followed knows, with no read, that a save wrote the file since.
    pub fn writes(&self) -> u64 {
        self.writes
    }

    /// What the guarded writer did in the write that left the file as this draft knows it: the
    /// one source of an act's Undo (`WriteUndo::of`). `None` when the draft last read the file
    /// rather than wrote it.
    pub fn last_write(&self) -> Option<&Wrote> {
        self.wrote
            .as_ref()
            .filter(|wrote| Some(wrote.written.as_str()) == self.file_text())
    }

    /// The one Undo of a write (`WriteUndo`), with this note's draft. It looks at the file, never
    /// at the draft: only while the file holds exactly the bytes the write wrote, and only while
    /// the draft holds no unsaved words (typed after the write, or waiting for a choice), the
    /// file gets back exactly the bytes the write replaced, through the guarded writer, and the
    /// draft holds them. An act's write never carried unsaved words (`save_first`), so those
    /// bytes hold the DM's words from before the act. The words come back as an act's write
    /// (`NoteBody::act`), whose record is returned. A failed write leaves the words in the draft
    /// and says why in its state.
    pub fn undo_write(&mut self, undo: &WriteUndo) -> Result<ActUndo, UndoRefused> {
        let current = self.read_own().ok_or(UndoRefused::Missing)?;
        if current.0 != undo.written {
            return Err(UndoRefused::Changed);
        }
        if self.unsaved_for_undo() {
            return Err(UndoRefused::Unsaved);
        }
        let (prefix, words) = self.file.split(&undo.replaced).map_or_else(
            || (String::new(), undo.replaced.clone()),
            |(head, words)| (head.to_owned(), words.to_owned()),
        );
        let back = self.body.act(|body| {
            let _ = body.replace(words);
        });
        self.prefix = prefix;
        self.edited();
        // An act's Undo is a recorded act's write: a failed one waits with its exact bytes.
        self.write_over(&current, undo.replaced.clone(), Writer::Act);
        Ok(back)
    }

    /// The draft's words as a new file at its path, for the note `owner`, with the head
    /// `prefix`: a note saved again after its file went, under a new identity. On success the
    /// draft is made anew for that note (`of_own`), its words and their history kept, and nothing
    /// of the old note's draft stays (no Undo source, record or waiting write). The one place a
    /// draft's note changes. A refusal changes nothing.
    pub fn recreate(&mut self, owner: Option<Uuid>, prefix: &str) -> Result<(), Refusal> {
        let text =
            crate::note_editor::normalise_line_endings(&self.file.join(prefix, self.body.as_str()))
                .into_owned();
        let wrote = write_guarded(self.root.as_deref(), &self.path, None, &text)?;
        let mut made = Self::of_own(self.path.clone(), self.file.clone(), owner, Own(text));
        std::mem::swap(&mut made.body, &mut self.body);
        made.root = self.root.take();
        made.state = DraftState::Saved;
        made.wrote = Some(wrote);
        made.writes = self.writes + 1;
        #[cfg(any(test, feature = "test-support"))]
        {
            made.failing_write = self.failing_write;
        }
        *self = made;
        Ok(())
    }
}

/// What the one guarded writer did (`write_guarded`, its only maker): the exact bytes it replaced
/// (`None`: it made the file) and the exact bytes it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrote {
    replaced: Option<String>,
    written: String,
    /// The write is on disk, but the system did not confirm its folder: the DM's words.
    unsynced: Option<String>,
}

impl Wrote {
    /// The write is on disk, but the system did not confirm it: what to tell the DM.
    pub fn unsynced(&self) -> Option<&str> {
        self.unsynced.as_deref()
    }

    /// The bytes the write replaced; `None` when it made the file.
    pub fn replaced(&self) -> Option<&str> {
        self.replaced.as_deref()
    }

    /// The bytes the write left in the file.
    pub fn written(&self) -> &str {
        &self.written
    }
}

/// The Undo of one write: the one record of a saved act, for every World action and the session
/// note's acts. Only `WriteUndo::of` makes one, from what the guarded writer did, so its bytes
/// are the file's and never a draft's. Its Undo is `FileDraft::undo_write` with a draft, or
/// `write_back` with none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteUndo {
    replaced: String,
    written: String,
}

impl WriteUndo {
    /// The Undo of `wrote`. `None` for a write that made its file (nothing to put back).
    pub fn of(wrote: &Wrote) -> Option<Self> {
        Some(Self {
            replaced: wrote.replaced.clone()?,
            written: wrote.written.clone(),
        })
    }

    /// The bytes the write replaced, which its Undo puts back.
    pub fn replaced(&self) -> &str {
        &self.replaced
    }

    /// The bytes the write left, which the file must hold for the Undo.
    pub fn written(&self) -> &str {
        &self.written
    }

    /// The Undo of a note with no draft: exactly the replaced bytes, only while the file holds
    /// exactly the written bytes (the guarded writer compares).
    pub fn write_back(&self, root: Option<&Path>, path: &Path) -> Result<Wrote, Refusal> {
        write_guarded(root, path, Some(&self.written), &self.replaced)
    }
}

/// Why a write's Undo did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoRefused {
    /// The file is gone, or holds another note.
    Missing,
    /// The file holds other bytes than the write left.
    Changed,
    /// The note holds words that are not saved: they are not taken back.
    Unsaved,
}

impl UndoRefused {
    /// The reason, in the DM's words.
    pub fn words(self) -> &'static str {
        match self {
            Self::Missing => "This note is gone from its file. Nothing was changed.",
            Self::Changed => "This note changed on disk since. Nothing was changed.",
            Self::Unsaved => "This note has words that are not saved. Save them first, then undo.",
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's failing disk for the write helpers (`replace_owned_io`, a session's
    /// `write_new_io`): each fails with this system error code before anything is written.
    pub static FAILING_WRITES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// How many files `replace_owned_io` and `write_guarded` wrote on this thread (a check counts one write).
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
    /// The system refused: its error and the act that failed, for the DM's words
    /// (`Refusal::not_saved`).
    Io(splat_campaign::file_batch::Failed),
    /// The file changed while Splat wrote it, and the other file could not go back: it is kept
    /// beside, and these words name both files. Read the file again before the next write.
    NotRestored(String),
}

/// The one way Splat puts a note's bytes on disk (a world note, a Library note, the session
/// note, a draft's save): only when the file and its folder can be written, only while the file
/// holds `expected` (`None`: a new file, which must not be there), through the one conditional
/// write (`splat_campaign::file_batch::write`): a temporary file beside it, swapped in, and the
/// file it displaced checked.
pub fn write_guarded(
    root: Option<&Path>,
    path: &Path,
    expected: Option<&str>,
    text: &str,
) -> Result<Wrote, Refusal> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(Refusal::Io(splat_campaign::file_batch::Failed::new(
            splat_campaign::file_batch::Act::Save,
        )(std::io::Error::from_raw_os_error(
            code,
        ))));
    }
    // A read-only file says so; a folder that refuses the write fails it, and its error names
    // the cause (`FileFault`).
    if fs::metadata(path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(Refusal::ReadOnly(crate::library::ReadOnly::File.reason()));
    }
    // The campaign folder, by `write_note`'s own rule (`ReadOnly::of`).
    if let Some(read_only) = root.and_then(|root| crate::library::ReadOnly::of(root, path)) {
        return Err(Refusal::ReadOnly(read_only.reason()));
    }
    // The one conditional write: it checks the very file it replaces (`file_batch`).
    use splat_campaign::file_batch::{self, Written};
    let outcome = file_batch::write(path, expected.map(str::as_bytes), text.as_bytes());
    let unsynced = match outcome {
        Written::Done(()) => None,
        // The bytes are on disk: the write is done, and its fault rides with it.
        Written::Unsynced((), error) => Some(not_saved_for_sure(&error)),
        Written::Refused(refusal) => {
            return Err(match refusal {
                file_batch::Refusal::Changed => Refusal::Changed,
                file_batch::Refusal::Exists => Refusal::Exists,
                file_batch::Refusal::Unreadable(error) => Refusal::Unreadable(error),
                file_batch::Refusal::Io(error) => Refusal::Io(error),
            });
        }
        Written::NotRestored { kept, error } => {
            return Err(Refusal::NotRestored(file_batch::not_restored_words(
                path, &kept, &error,
            )));
        }
    };
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(Wrote {
        replaced: expected.map(str::to_owned),
        written: text.to_owned(),
        unsynced,
    })
}

/// Replace a file that holds no person's words (`file_batch::owned`) with `text`, whole: a
/// temporary file beside it, then a rename. The system error is kept, so a save can say what
/// happened in plain words (`not_saved`).
pub fn replace_owned_io(
    file: splat_campaign::file_batch::owned::Owned<'_>,
    text: &str,
) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(code) = FAILING_WRITES.with(std::cell::Cell::get) {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    splat_campaign::file_batch::owned::write(file, text.as_bytes())?;
    #[cfg(any(test, feature = "test-support"))]
    WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(())
}

/// A write that is on disk but whose folder the system did not confirm, in the DM's words.
pub fn not_saved_for_sure(error: &std::io::Error) -> String {
    let fault = crate::world::file_fault::FileFault::write("", error);
    format!(
        "Saved, but the system did not confirm it. {}. {}",
        fault.cause(),
        fault.recovery()
    )
}

/// Round 30 B7d: a note's failed save in plain words from the error's KIND, never the system's
/// words: `Not saved.`, the cause and the recovery of the World page's file faults
/// (`world::file_fault`, the one mapping). Every painter of a note's failed save reads this
/// value: the Sessions banner on every page, the Notes status, an act's `NotSaved` result, a
/// world entry's text.
pub fn not_saved(error: &std::io::Error) -> String {
    not_saved_because(&crate::world::file_fault::FileFault::write("", error))
}

/// The same words for a fault whose act is known (a read of the file before the write).
pub fn not_saved_because(fault: &crate::world::file_fault::FileFault) -> String {
    format!("Not saved. {}. {}", fault.cause(), fault.recovery())
}

impl Refusal {
    /// A system fault's words, with the act that failed; `None` for the other refusals.
    pub fn not_saved(&self) -> Option<String> {
        use crate::world::file_fault::FileFault;
        match self {
            Self::Unreadable(error) => Some(not_saved_because(&FileFault::read("", error))),
            Self::Io(failed) => Some(not_saved_because(&failed.fault(""))),
            Self::ReadOnly(_) | Self::Changed | Self::Exists | Self::NotRestored(_) => None,
        }
    }
}
