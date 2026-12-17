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

use crate::note_editor::normalise_line_endings;
pub use body::{ActUndo, NoteBody};
use splat_content::file_fault::FileFault;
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
        /// The bytes of this note's file the draft met (`read_file`) or last followed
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
    /// The bytes reached disk, but confirming the folder needs an explicit retry.
    Unconfirmed {
        edited: bool,
    },
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Properties,
    Read(FileFault),
    Write(String),
}

impl Failure {
    fn words(&self) -> String {
        match self {
            Self::Properties => UNREADABLE.into(),
            Self::Read(error) => not_saved_because(error),
            Self::Write(reason) => reason.clone(),
        }
    }
}

/// Only a publication has a receipt, even when confirming the folder failed.
#[must_use]
pub enum Save {
    Skipped,
    Refused(Refused),
    Published(Wrote),
}

impl Save {
    pub fn published(self) -> Option<Wrote> {
        match self {
            Self::Published(wrote) => Some(wrote),
            Self::Skipped | Self::Refused(_) => None,
        }
    }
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
        // A byte order mark alone leaves the first line free for properties.
        // Keep a fenced first paragraph in the body with an empty YAML mapping.
        if head.is_empty() || head == "\u{feff}" {
            if splat_campaign::note::split_note(text).is_some() {
                return format!("{head}---\n{{}}\n---\n{text}");
            }
            return format!("{head}{text}");
        }
        if text.is_empty() || head.ends_with('\n') {
            format!("{head}{text}")
        } else if head.contains("\r\n") {
            format!("{head}\r\n{text}")
        } else {
            format!("{head}\n{text}")
        }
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

/// A checked revision. Only the note reader and encoder can pair bytes with
/// their identity and the boundary between the header and the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    bytes: String,
    id: Option<Uuid>,
    head_end: usize,
}

/// Displacement ends the right to write over a file. Its original header still
/// identifies the note, independently of any proposed change to its properties.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DraftSource {
    Checked(Own),
    Displaced(String),
}

impl DraftSource {
    fn checked(&self) -> Option<&Own> {
        match self {
            Self::Checked(file) => Some(file),
            Self::Displaced(_) => None,
        }
    }

    fn header(&self) -> &str {
        match self {
            Self::Checked(file) => file.header(),
            Self::Displaced(header) => header,
        }
    }
}

/// Reload and Discard drop the proposed properties together with the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadUndo {
    words: String,
    source: DraftSource,
    proposed_header: Option<String>,
}

#[cfg(any(test, feature = "test-support"))]
impl ReloadUndo {
    pub fn parts(&self) -> (&str, Option<&Own>, Option<&str>) {
        (
            &self.words,
            self.source.checked(),
            self.proposed_header.as_deref(),
        )
    }
}

impl Own {
    pub fn as_str(&self) -> &str {
        &self.bytes
    }

    fn header(&self) -> &str {
        &self.bytes[..self.head_end]
    }

    fn body(&self) -> &str {
        &self.bytes[self.head_end..]
    }

    fn parse(
        file: &impl NoteFile,
        path: &Path,
        owner: Option<Uuid>,
        bytes: String,
        editor: Option<&str>,
    ) -> Result<Self, ReadError> {
        if let Some(owner) = owner {
            let id = file.note_id(path, &bytes).ok_or(ReadError::Properties)?;
            if owner != id {
                return Err(ReadError::Other);
            }
        }
        // The encoder knows which blank lines and matching World title the
        // DM typed. A fresh read and a byte-exact Undo with different line
        // endings need the file's own boundary.
        let head_end = editor
            .and_then(|body| bytes.strip_suffix(body))
            .map_or_else(
                || file.split(&bytes).map_or(0, |(head, _)| head.len()),
                str::len,
            );
        Ok(Self {
            bytes,
            id: owner,
            head_end,
        })
    }

    fn read(file: &impl NoteFile, path: &Path, owner: Option<Uuid>) -> Result<Self, ReadError> {
        let bytes = fs::read_to_string(path).map_err(|e| {
            let fault = FileFault::read(path, &e);
            if e.kind() == std::io::ErrorKind::NotFound {
                ReadError::Missing(fault)
            } else {
                ReadError::Inaccessible(fault)
            }
        })?;
        Self::parse(file, path, owner, bytes, None)
    }
}

#[derive(Debug)]
pub enum ReadError {
    Missing(FileFault),
    Inaccessible(FileFault),
    Other,
    Properties,
}

impl ReadError {
    pub fn words(&self) -> String {
        match self {
            Self::Missing(error) | Self::Inaccessible(error) => error.message(),
            Self::Other => OTHER_NOTE.into(),
            Self::Properties => UNREADABLE.into(),
        }
    }
}

/// One file being edited: its head as the file has it, its words, and the bytes the file held
/// when Splat last read or wrote it. A draft is made FOR one note (`open`, `of_text`): no
/// constructor takes the note's identity from the bytes, and every read, the first too, is
/// compared with it.
#[derive(Clone)]
pub struct FileDraft<F: NoteFile> {
    pub path: PathBuf,
    /// A properties edit awaiting publication.
    proposed_header: Option<String>,
    /// The note's words, a document of their own, and their history generation: they change
    /// only through `own`, `act` and `loaded`.
    pub body: NoteBody,
    source: DraftSource,
    pub state: DraftState,
    timer: Option<SaveDeadline<Instant>>,
    /// The note this draft is for, given when it was made: a read that finds another note's
    /// bytes at the path is "this note is gone from this path" (`read_file`). `None` only for a
    /// file with no identity of its own (a session template).
    owner: Option<Uuid>,
    /// The folder whose read-only state refuses a save as `save_entry` does (the campaign's), when
    /// the kind of note has one.
    pub root: Option<PathBuf>,
    /// Changes when the words or the file change. No two drafts share one.
    pub revision: u64,
    /// The kind of note (`NoteFile`).
    pub file: F,
    /// The last publication's receipt. Its warning survives a refused retry.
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BackupRevision(crate::note_editor::history::BodyRevision, u64, u64, bool);

/// A draft keeps its original file, even when the DM edits over a conflict.
/// A displaced note retains only the header that proves its identity.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Backup {
    source: String,
    displaced: bool,
    words: String,
    // Older drafts have only the original file and the edited words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head_end: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proposed_header: Option<String>,
}

impl<F: NoteFile> FileDraft<F> {
    /// Body writes have their own revision. A publication or displacement
    /// can change the original bytes without editing the body.
    pub fn backup_revision(&self) -> BackupRevision {
        BackupRevision(
            self.body.revision(),
            self.revision,
            self.writes,
            self.based_on().is_none(),
        )
    }

    pub fn backup(&self) -> Backup {
        Backup {
            source: self
                .file_text()
                .unwrap_or_else(|| self.source.header())
                .to_owned(),
            displaced: self.based_on().is_none(),
            words: self.body.as_str().to_owned(),
            head_end: self.based_on().map(|source| source.head_end),
            proposed_header: self.proposed_header.clone(),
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
        let mut source =
            Own::parse(&file, path, owner, backup.source, None).map_err(|error| error.words())?;
        // A World title typed into the body can look like part of the
        // header on a fresh read. Keep the boundary from the original save.
        if let Some(end) = backup.head_end
            && source.bytes.is_char_boundary(end)
        {
            source.head_end = end;
        }
        let mut draft = Self::of_own(path.to_owned(), file, source);
        if backup.displaced {
            draft.displaced();
        }
        draft.restore_words(&backup.words, backup.proposed_header);
        drop(draft.meet_file());
        if let DraftState::Conflict { disk, .. } = &draft.state
            && disk.as_str() == normalise_line_endings(&draft.text())
        {
            return Ok(Self::of_own(path.to_owned(), draft.file, disk.clone()));
        }
        Ok(draft)
    }

    /// A draft for the note `owner` of the file at `path`, read now (`of_text`).
    pub fn open(path: &Path, file: F, owner: Option<Uuid>) -> Result<Self, ReadError> {
        let text = Own::read(&file, path, owner)?;
        Ok(Self::of_own(path.to_owned(), file, text))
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
        let text = Own::parse(&file, path, owner, text, None).map_err(|error| error.words())?;
        Ok(Self::of_own(path.to_owned(), file, text))
    }

    fn of_own(path: PathBuf, file: F, text: Own) -> Self {
        let body = NoteBody::new(text.body());
        let owner = text.id;
        Self {
            path,
            proposed_header: None,
            body,
            source: DraftSource::Checked(text),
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

    pub fn header(&self) -> &str {
        self.proposed_header
            .as_deref()
            .unwrap_or_else(|| self.source.header())
    }

    pub fn propose_header(&mut self, header: String) {
        self.proposed_header = Some(header);
        self.revision = next_revision();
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
        self.source.checked()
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
        let words = Arc::from(normalise_line_endings(disk.body()).as_ref());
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
        if let DraftState::Unconfirmed { edited } = &mut self.state {
            *edited = true;
        } else if !self.needs_attention() {
            self.state = DraftState::Unsaved;
        }
        self.timer = Some(SaveDeadline::edited(self.timer, now));
        self.revision = next_revision();
    }

    /// The note's whole text in this draft: its head, then its words.
    pub fn text(&self) -> String {
        self.file.join(self.header(), self.body.as_str())
    }

    /// The text this draft was read from or last wrote.
    pub fn file_text(&self) -> Option<&str> {
        self.based_on().map(Own::as_str)
    }

    /// A missing file or different bytes prove a change. An I/O error does not.
    fn check_file(&self) -> std::io::Result<bool> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes.as_slice()) == self.file_text().map(str::as_bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The file still holds the text this draft was read from.
    pub fn file_unchanged(&self) -> bool {
        self.check_file().unwrap_or(false)
    }

    /// The editor checked its link at `base`. Before deleting the linked file, check the
    /// owning draft and its file too. Pending typing is safe, a failed save is not.
    pub fn check_link(
        &self,
        base: crate::note_editor::history::BodyRevision,
    ) -> Result<(), crate::world::UnmakeError> {
        use crate::world::UnmakeError;
        if self.body.revision() != base {
            return Err(UnmakeError::host_changed());
        }
        if let DraftState::Failed(Failure::Read(fault)) = &self.state {
            return Err(UnmakeError::Retry(fault.message()));
        }
        if self.needs_attention() {
            return Err(UnmakeError::host_changed());
        }
        match self.check_file() {
            Ok(true) => Ok(()),
            Ok(false) => Err(UnmakeError::host_changed()),
            Err(error) => Err(UnmakeError::Retry(
                FileFault::read(&self.path, &error).message(),
            )),
        }
    }

    /// Does this draft need to stay open for a save, a retry or a choice?
    pub fn unsaved(&self) -> bool {
        !matches!(self.state, DraftState::Clean | DraftState::Saved)
    }

    pub fn needs_attention(&self) -> bool {
        self.unsaved() && !self.autosaves()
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
    fn read_file(&mut self) -> Result<Own, ReadError> {
        let read = Own::read(&self.file, &self.path, self.owner);
        if matches!(read, Err(ReadError::Other)) {
            self.displaced();
        }
        read
    }

    /// The one place that meets another note at this draft's path: this note is gone from it.
    /// No bytes of the file are this note's, so the baseline goes (and with it a session act's
    /// Undo, `NoteUndo::live`), its record and an act's waiting write. The DM's
    /// words and any folder warning stay. A save finds the note `Missing`.
    fn displaced(&mut self) {
        self.source = DraftSource::Displaced(self.source.header().to_owned());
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
        matches!(
            self.state,
            DraftState::Unsaved | DraftState::Unconfirmed { .. } | DraftState::Failed(_)
        )
    }

    /// Save the words when the file still holds the baseline; else `Conflict` or `Missing`, and
    /// nothing is written. Only unsaved words or a failed save are tried.
    pub fn save(&mut self) -> Save {
        self.save_as(Writer::Other)
    }

    pub fn save_as(&mut self, writer: Writer<F::Record>) -> Save {
        if !self.can_save() {
            return Save::Skipped;
        }
        match self.meet_file() {
            Ok(expected) => self.write_as(&expected, writer),
            Err(cause) => Save::Refused(cause),
        }
    }

    /// Return only a baseline verified against the current file. A conflict
    /// remains a choice even when sync puts the original bytes back.
    pub fn meet_file(&mut self) -> Result<Own, Refused> {
        match self.read_file() {
            Err(error) => Err(self.read_failed(error)),
            Ok(bytes) if !self.state.is_conflict() && Some(bytes.as_str()) == self.file_text() => {
                if self.waits_for_file() {
                    self.state = DraftState::Unsaved;
                }
                Ok(bytes)
            }
            Ok(disk) => {
                self.conflict(disk);
                Err(Refused::Changed)
            }
        }
    }

    fn read_failed(&mut self, error: ReadError) -> Refused {
        match error {
            ReadError::Missing(_) => {
                self.gone();
                Refused::Missing
            }
            ReadError::Other => {
                self.gone();
                Refused::OtherNote
            }
            ReadError::Properties => {
                self.state = DraftState::Failed(Failure::Properties);
                Refused::Unreadable
            }
            ReadError::Inaccessible(error) => {
                self.state = DraftState::Failed(Failure::Read(error));
                Refused::Unreadable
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
        match self.based_on().cloned() {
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
        matches!(
            self.state,
            DraftState::Missing { .. } | DraftState::Failed(Failure::Properties | Failure::Read(_))
        )
    }

    pub fn before_drop(&self) -> ReloadUndo {
        ReloadUndo {
            words: self.body.as_str().to_owned(),
            source: self.source.clone(),
            proposed_header: self.proposed_header.clone(),
        }
    }

    /// No moved file was found. Keep only what was last saved.
    pub fn discard_missing(&mut self) {
        self.proposed_header = None;
        self.body
            .loaded(self.source.checked().map_or("", Own::body));
        self.revision = next_revision();
        self.gone();
    }

    /// Undo discard after following a move. Keep the last file seen for comparison,
    /// even if a sync has made the file unreadable in the meantime.
    pub fn undo_discard(&mut self, undo: ReloadUndo) {
        if self.source != undo.source && !self.needs_attention() {
            self.conflict_with_followed();
        }
        self.restore_drop(undo);
    }

    fn restore_drop(&mut self, undo: ReloadUndo) {
        self.source = undo.source;
        self.restore_words(&undo.words, undo.proposed_header);
    }

    fn restore_words(&mut self, words: &str, proposed_header: Option<String>) {
        self.body.loaded(words);
        self.proposed_header = proposed_header;
        self.edited();
    }

    fn encode(&self, header: &str) -> String {
        normalise_line_endings(&self.file.join(header, self.body.as_str())).into_owned()
    }

    fn write_as(&mut self, expected: &Own, writer: Writer<F::Record>) -> Save {
        let text = self.encode(self.header());
        let (text, writer) = match self.waiting.take() {
            Some(waiting) if normalise_line_endings(&waiting.bytes) == text => {
                (waiting.bytes, waiting.writer)
            }
            _ => (text, writer),
        };
        self.write_over(expected, text, writer)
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
            let words = normalise_line_endings(bytes.as_str());
            return (*words == *normalise_line_endings(&self.text())).then_some(&**record);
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
            normalise_line_endings(&waiting.bytes) == normalise_line_endings(&self.text())
        })
    }

    /// Whether the draft's words are the file's as Splat last read or wrote it, line endings
    /// aside: compared, not taken from the state, which stays `Unsaved` after typing that was
    /// undone.
    pub fn holds_file(&self) -> bool {
        self.file_text().is_some_and(|file| {
            normalise_line_endings(file) == normalise_line_endings(&self.text())
        })
    }

    /// Keep the last publication's warning through a refused retry. It
    /// belongs to that receipt until a write or a reload replaces it.
    pub fn problem(&self) -> Option<String> {
        let warning = self.wrote.as_ref().and_then(Wrote::unsynced);
        let current = match &self.state {
            DraftState::Failed(reason) => reason.words(),
            DraftState::Unconfirmed { edited: true } => "New edits are not saved.".into(),
            _ => return warning.map(str::to_owned),
        };
        Some(match warning {
            Some(previous) => format!("{current}\nThe previous save had a warning. {previous}"),
            None => current,
        })
    }

    /// Keep a pending folder warning alongside a choice about the current file.
    pub fn choice_warning(&self) -> Option<String> {
        if self.state.is_conflict() || self.state.is_missing() {
            return self
                .problem()
                .map(|previous| format!("The previous save had a warning. {previous}"));
        }
        None
    }

    /// A recorded act reports a warning even when the editor is closed.
    pub fn save_notice(&self) -> Option<String> {
        match self.state {
            DraftState::Saved => None,
            _ => Some(self.problem().unwrap_or_default()),
        }
    }

    fn published(&mut self, revision: Own, wrote: Wrote) -> Save {
        self.state = if wrote.unsynced().is_some() {
            DraftState::Unconfirmed { edited: false }
        } else {
            DraftState::Saved
        };
        self.wrote = Some(wrote.clone());
        self.writes += 1;
        self.owner = revision.id;
        self.source = DraftSource::Checked(revision);
        self.proposed_header = None;
        self.timer = None;
        self.waiting = None;
        Save::Published(wrote)
    }

    /// Write `text` while the file holds `expected`, this note's bytes, through the one guarded
    /// writer (`write_guarded`): the draft takes the outcome. A written record stays (`record`);
    /// any other write ends it. A recorded act's write that fails waits with its exact bytes.
    fn write_over(&mut self, expected: &Own, text: String, writer: Writer<F::Record>) -> Save {
        let proposed = match Own::parse(
            &self.file,
            &self.path,
            self.owner,
            text,
            Some(self.body.as_str()),
        ) {
            Ok(revision) => revision,
            Err(_) => {
                self.state = DraftState::Failed(Failure::Write(UNREADABLE.into()));
                return Save::Refused(Refused::Unreadable);
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        #[allow(
            clippy::disallowed_methods,
            reason = "save the open draft with its test fault hook"
        )]
        let written = match self.failing_write {
            Some(code) => Err(Refusal::failed(code)),
            None => write_guarded(
                self.root.as_deref(),
                &self.path,
                Some(expected.as_str()),
                proposed.as_str(),
            ),
        };
        #[cfg(not(any(test, feature = "test-support")))]
        #[allow(
            clippy::disallowed_methods,
            reason = "save the open draft against its own baseline"
        )]
        let written = write_guarded(
            self.root.as_deref(),
            &self.path,
            Some(expected.as_str()),
            proposed.as_str(),
        );
        let cause = match written {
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
                self.record = match writer {
                    Writer::Record(record) => Some(*record),
                    Writer::Act | Writer::Other => None,
                };
                return self.published(proposed, wrote);
            }
            Err(error) => match error.save_words() {
                Some(words) => {
                    self.state = DraftState::Failed(Failure::Write(words.clone()));
                    Refused::NotSaved(words)
                }
                None => self.meet_file().err().unwrap_or(Refused::Changed),
            },
        };
        // Not written: a recorded act's write waits with its exact bytes, as that act (not
        // after another note took the path: nothing of this note's waits then).
        if !matches!(writer, Writer::Other) && self.based_on().is_some() {
            self.waiting = Some(Waiting {
                bytes: proposed.bytes,
                writer,
            });
        }
        Save::Refused(cause)
    }

    /// The DM keeps this version of the words over the file's bytes the conflict view showed
    /// (`disk`). The head of those bytes is kept, as the DM chose only about the words. Only
    /// while the file still holds exactly those bytes: else nothing is written, the conflict
    /// takes the new bytes, and the draft stays in conflict.
    pub fn overwrite(&mut self) -> Save {
        let DraftState::Conflict { disk, .. } = &self.state else {
            return Save::Skipped;
        };
        self.waiting = None;
        let text = self.encode(disk.header());
        self.write_over(&disk.clone(), text, Writer::Other)
    }

    /// A folder retry alone does not put the words ahead of the file.
    pub fn has_unwritten_changes(&self) -> bool {
        self.unsaved()
            && !(matches!(
                self.state,
                DraftState::Failed(_) | DraftState::Unconfirmed { .. }
            ) && self
                .last_write()
                .is_some_and(|wrote| wrote.unsynced().is_some())
                && self.holds_file())
    }

    /// Restore the outside file while keeping the DM's words in the editor. The draft
    /// remains based on what Overwrite wrote, so the restored file is a conflict even
    /// after a restart. A failed write leaves the draft and its history untouched.
    pub fn undo_overwrite(&mut self, undo: &WriteUndo) -> Result<Option<String>, OverwriteRefusal> {
        if self.has_unwritten_changes() || self.file_text() != Some(undo.written()) {
            return Err(OverwriteRefusal::Changed);
        }
        let Ok(disk) = Own::parse(
            &self.file,
            &self.path,
            self.owner,
            undo.replaced().to_owned(),
            None,
        ) else {
            return Err(OverwriteRefusal::Changed);
        };
        let warning = crate::file_act::Restore::Draft(undo, self.root.as_deref(), &self.path)
            .put_back(|reason| reason.overwrite(&self.path))?;
        self.writes += 1;
        self.wrote = None;
        self.record = None;
        self.edited();
        self.conflict(disk);
        Ok(warning)
    }

    /// Keep the draft's original baseline. Undo must ask again before it can replace
    /// the outside edit, including after a restart.
    pub fn reload_keeping_undo(&mut self) -> Result<ReloadUndo, String> {
        let undo = self.before_drop();
        self.reload()?;
        Ok(undo)
    }

    pub fn undo_reload(&mut self, undo: ReloadUndo) {
        self.restore_drop(undo);
        drop(self.meet_file());
    }

    /// Back to the file: its head and its words (`NoteBody::loaded`, so no Undo spans it).
    pub fn reload(&mut self) -> Result<(), String> {
        let text = self.read_file().map_err(|error| {
            let words = error.words();
            self.read_failed(error);
            words
        })?;
        self.load(text);
        Ok(())
    }

    fn load(&mut self, text: Own) {
        self.proposed_header = None;
        self.body.loaded(text.body());
        self.source = DraftSource::Checked(text);
        self.state = DraftState::Clean;
        self.timer = None;
        // A read of the file ends a waiting act's write and the last write's record.
        self.waiting = None;
        self.acts_waiting.clear();
        self.wrote = None;
        self.record = None;
        self.revision = next_revision();
    }

    /// Follow a change made elsewhere when there is no edit to lose.
    pub fn follow_disk(&mut self) {
        if !self.unsaved()
            && let Ok(current) = self.read_file()
            && Some(current.as_str()) != self.file_text()
        {
            self.load(current);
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
            Err(ReadError::Missing(_)) => Err(Refused::Missing),
            // Another note's bytes at the path: not this note.
            Err(ReadError::Other) => Err(Refused::OtherNote),
            Err(ReadError::Properties | ReadError::Inaccessible(_)) => Err(Refused::Unreadable),
            // Unsaved words and a changed file: the conflict view decides first.
            Ok(current)
                if Some(current.as_str()) != self.file_text() || self.state.is_conflict() =>
            {
                Err(Refused::Changed)
            }
            Ok(_) if self.state.is_missing() => Err(Refused::Missing),
            Ok(_) => self.save_first(),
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
        match self.save() {
            Save::Published(_) => Ok(()),
            Save::Refused(reason) => Err(reason),
            Save::Skipped => Err(Refused::Changed),
        }
    }

    /// The note's ID in the words Splat last read from its file (`None` once another note took
    /// the path).
    pub fn note_id(&self) -> Option<Uuid> {
        self.based_on()?.id
    }

    /// How many writes this draft made. A count, not the bytes: a reader of the folder that
    /// keeps the count it followed knows, with no read, that a save wrote the file since.
    pub fn writes(&self) -> u64 {
        self.writes
    }

    /// Only a receipt for this baseline can show that the draft's words reached disk.
    fn last_write(&self) -> Option<&Wrote> {
        self.wrote
            .as_ref()
            .filter(|wrote| Some(wrote.written()) == self.file_text())
    }

    /// The one Undo of a write (`WriteUndo`), with this note's draft. It looks at the file, never
    /// at the draft: only while the file holds exactly the bytes the write wrote, and only while
    /// the draft holds no unsaved words (typed after the write, or waiting for a choice), the
    /// file gets back exactly the bytes the write replaced, through the guarded writer, and the
    /// draft holds them. An act's write never carried unsaved words (`save_first`), so those
    /// bytes hold the DM's words from before the act. The words come back as an act's write
    /// (`NoteBody::act`), whose record is returned. A failed write leaves the words in the draft
    /// and says why in its state.
    pub fn undo_write(&mut self, undo: &WriteUndo) -> Result<(ActUndo, Save), UndoRefused> {
        let current = self.read_file().map_err(|error| match error {
            ReadError::Missing(_) | ReadError::Other => UndoRefused::Missing,
            ReadError::Properties | ReadError::Inaccessible(_) => UndoRefused::Unreadable,
        })?;
        if current.as_str() != undo.written() {
            return Err(UndoRefused::Changed);
        }
        if self.has_unwritten_changes() {
            return Err(UndoRefused::Unsaved);
        }
        let (prefix, words) = self.file.split(undo.replaced()).map_or_else(
            || (String::new(), undo.replaced().to_owned()),
            |(head, words)| (head.to_owned(), words.to_owned()),
        );
        let back = self.body.act(|body| {
            let _ = body.replace(words);
        });
        self.propose_header(prefix);
        self.edited();
        // An act's Undo is a recorded act's write: a failed one waits with its exact bytes.
        let save = self.write_over(&current, undo.replaced().to_owned(), Writer::Act);
        Ok((back, save))
    }

    /// The draft's words as a new file at its path, for the note `owner`, with the head
    /// `prefix`: a note saved again after its file went, under a new identity. On success the
    /// draft belongs to that note, its words and their history kept, and nothing
    /// of the old note's draft stays (no Undo source, record or waiting write). The one place a
    /// draft's note changes. A refusal changes nothing.
    pub fn recreate(&mut self, owner: Option<Uuid>, prefix: &str) -> Result<(), Refusal> {
        let revision = Own::parse(
            &self.file,
            &self.path,
            owner,
            self.encode(prefix),
            Some(self.body.as_str()),
        )
        .map_err(|error| Refusal::Reason(error.words()))?;
        #[allow(
            clippy::disallowed_methods,
            reason = "save a missing draft in a free file"
        )]
        let wrote = write_guarded(self.root.as_deref(), &self.path, None, revision.as_str())?;
        self.revision = next_revision();
        self.acts_waiting.clear();
        self.record = None;
        drop(self.published(revision, wrote));
        Ok(())
    }
}

use crate::file_act::{OverwriteRefusal, Refusal, WriteUndo, Wrote, write_guarded};

/// Why a write's Undo did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoRefused {
    Unreadable,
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
            Self::Unreadable => "This note cannot be read. Nothing was changed.",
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

/// Round 30 B7d: a note's failed save in plain words from the error's KIND, never the system's
/// words: `Not saved.`, the cause and the recovery of the World page's file faults
/// (`world::file_fault`, the one mapping). Every painter of a note's failed save reads this
/// value: the Sessions banner on every page, the Notes status, an act's `NotSaved` result, a
/// world entry's text.
pub fn not_saved(error: &std::io::Error) -> String {
    not_saved_because(&crate::world::file_fault::FileFault::write("", error))
}

/// The same words for a fault whose act is known (a read of the file before the write).
pub use crate::file_batch::not_saved_because;
