//! A note's file while the DM edits its words. The file is replaced only while it holds the bytes
//! Splat last read or wrote. Other bytes stop the save, and the DM's words stay in the draft.
#[path = "note_draft/body.rs"]
pub mod body;
#[path = "note_draft/headings.rs"]
pub mod headings;

use crate::file_act::{self, Refusal, WriteUndo, Wrote, write_guarded};
pub use crate::file_batch::not_saved_because;
use crate::note_editor::{history::BodyRevision, normalise_line_endings};
pub use body::NoteBody;
use splat_content::file_fault::FileFault;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

const SAVE_AFTER: Duration = Duration::from_secs(2);
const SAVE_WITHIN: Duration = Duration::from_secs(10);

/// When unsaved words are due: 2 seconds after the last edit, 10 after the first.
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

/// Where a draft stands against its file.
#[derive(Clone, Debug, PartialEq)]
pub enum DraftState {
    Clean,
    Unsaved,
    Saved,
    /// The file changed under unsaved words: the DM chooses.
    Conflict {
        disk: OnDisk,
        /// The file's words, for the comparison.
        words: Arc<str>,
        /// The draft's revision that first saw these bytes.
        seen_at: u64,
    },
    /// The file is gone from its path.
    Missing {
        /// The one file that holds this note now.
        moved_to: Option<PathBuf>,
        /// Why `Save as a new file` could not make the file.
        save_again_error: Option<String>,
    },
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Read(String),
    Write(String),
}

impl DraftState {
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
    /// The head the editor never shows, and the words. `None`: all of it is words.
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)>;

    fn join(&self, head: &str, text: &str) -> String {
        let end = if head.is_empty() || head == "\u{feff}" {
            // A fenced first paragraph would read as properties.
            let fenced = splat_campaign::note::split_note(text).is_some();
            if fenced { "---\n{}\n---\n" } else { "" }
        } else if text.is_empty() || head.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        format!("{head}{end}{text}")
    }

    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid>;
}

/// Why a note's file was not read, or not written by an act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The file changed under unsaved words.
    Changed,
    Missing(String),
    OtherNote,
    Unreadable(String),
    /// The DM's unsaved words, saved first, were not saved.
    NotSaved(String),
}

pub const OTHER_NOTE: &str = "This file now holds another note.";
pub const UNREADABLE: &str =
    "Not saved. This file’s properties cannot be read. Fix them, then save again.";

impl Refused {
    pub fn words(self) -> String {
        match self {
            Self::Changed => crate::library::NOTE_CHANGED.as_str().into(),
            Self::OtherNote => OTHER_NOTE.into(),
            Self::Missing(words) | Self::Unreadable(words) | Self::NotSaved(words) => words,
        }
    }
}

/// The bytes of a note's file, and where its head ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnDisk {
    bytes: String,
    head: usize,
    /// Another note took the path: only the head is kept.
    displaced: bool,
}

impl OnDisk {
    pub fn as_str(&self) -> &str {
        &self.bytes
    }

    fn head(&self) -> &str {
        &self.bytes[..self.head]
    }

    fn words(&self) -> &str {
        &self.bytes[self.head..]
    }

    /// `words` are the words the draft wrote: a title typed in them is not part of the head.
    fn of(
        file: &impl NoteFile,
        path: &Path,
        owner: Option<Uuid>,
        bytes: String,
        words: Option<&str>,
    ) -> Result<Self, Refused> {
        if owner.is_some() {
            let id = file.note_id(path, &bytes);
            if id.is_none() {
                return Err(Refused::Unreadable(UNREADABLE.into()));
            } else if id != owner {
                return Err(Refused::OtherNote);
            }
        }
        let head = match words.and_then(|words| bytes.strip_suffix(words)) {
            Some(head) => head.len(),
            None => file.split(&bytes).map_or(0, |(head, _)| head.len()),
        };
        Ok(Self {
            bytes,
            head,
            displaced: false,
        })
    }

    fn read(file: &impl NoteFile, path: &Path, owner: Option<Uuid>) -> Result<Self, Refused> {
        let bytes = fs::read_to_string(path).map_err(|error| {
            let words = FileFault::read(path, &error);
            if error.kind() == io::ErrorKind::NotFound {
                Refused::Missing(words.message())
            } else {
                Refused::Unreadable(words.message())
            }
        })?;
        Self::of(file, path, owner, bytes, None)
    }
}

/// What a reload or a discard dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadUndo {
    words: String,
    head: String,
    base: OnDisk,
}

/// An act's Undo: the head and the words before it and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActUndo {
    before: (String, String),
    after: (String, String),
}

impl ActUndo {
    /// The words the act left.
    pub fn after(&self) -> &str {
        &self.after.1
    }
}

/// One file being edited. Every read is checked against the note the draft was made for.
#[derive(Clone)]
pub struct FileDraft<F: NoteFile> {
    pub path: PathBuf,
    pub body: NoteBody,
    head: String,
    /// The file as Splat last read or wrote it.
    base: OnDisk,
    pub state: DraftState,
    timer: Option<SaveDeadline<Instant>>,
    /// `None` for a file with no identity (a template).
    owner: Option<Uuid>,
    /// The campaign folder, which can be read only.
    pub root: Option<PathBuf>,
    /// Changes when the words or the file change. No two drafts share one.
    pub revision: u64,
    pub file: F,
    writes: u64,
}

/// A number nothing else in this run of the app has had.
pub fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BackupRevision(BodyRevision, u64, u64);

/// The draft in the recovery file, with the bytes it was based on.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Backup {
    /// The file, or only the head once another note took the path.
    source: String,
    displaced: bool,
    words: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    head_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposed_header: Option<String>,
}

impl<F: NoteFile> FileDraft<F> {
    pub fn backup_revision(&self) -> BackupRevision {
        BackupRevision(self.body.revision(), self.revision, self.writes)
    }

    pub fn backup(&self) -> Backup {
        Backup {
            source: self.base.bytes.clone(),
            displaced: self.base.displaced,
            words: self.body.as_str().to_owned(),
            head_end: Some(self.base.head),
            proposed_header: (self.base.head() != self.head).then(|| self.head.clone()),
        }
    }

    /// The draft of a backup, checked against the file as a save checks it. A crash just after
    /// the write leaves words that the file holds: they are saved.
    pub fn recover(path: &Path, file: F, owner: Option<Uuid>, backup: Backup) -> Self {
        let bytes = backup.source;
        let head = match backup.head_end {
            Some(at) if bytes.is_char_boundary(at) => at,
            _ if backup.displaced => bytes.len(),
            _ => file.split(&bytes).map_or(0, |(head, _)| head.len()),
        };
        let disk = OnDisk {
            bytes,
            head,
            displaced: backup.displaced,
        };
        let mut draft = Self::of_disk(path.to_owned(), file, owner, disk);
        if let Some(head) = backup.proposed_header {
            draft.head = head;
        }
        draft.body.loaded(&backup.words);
        draft.edited();
        draft.meet_file();
        if draft.disk() == Some(&draft.text())
            && let DraftState::Conflict { disk, .. } = draft.state
        {
            return Self::of_disk(draft.path, draft.file, owner, disk);
        }
        draft
    }

    pub fn open(path: &Path, file: F, owner: Option<Uuid>) -> Result<Self, Refused> {
        let disk = OnDisk::read(&file, path, owner)?;
        Ok(Self::of_disk(path.to_owned(), file, owner, disk))
    }

    /// `text` is what the file at `path` holds now.
    pub fn of_text(
        path: &Path,
        file: F,
        owner: Option<Uuid>,
        text: String,
    ) -> Result<Self, String> {
        let disk = OnDisk::of(&file, path, owner, text, None).map_err(Refused::words)?;
        Ok(Self::of_disk(path.to_owned(), file, owner, disk))
    }

    fn of_disk(path: PathBuf, file: F, owner: Option<Uuid>, disk: OnDisk) -> Self {
        Self {
            path,
            body: NoteBody::new(disk.words()),
            head: disk.head().to_owned(),
            base: disk,
            state: DraftState::Clean,
            timer: None,
            owner,
            root: None,
            revision: next_revision(),
            file,
            writes: 0,
        }
    }

    pub fn header(&self) -> &str {
        &self.head
    }

    pub fn propose_header(&mut self, header: String) {
        self.head = header;
        self.revision = next_revision();
    }

    pub fn owner(&self) -> Option<Uuid> {
        self.owner
    }

    /// The note Splat last read from the file. `None` once another note took the path.
    pub fn note_id(&self) -> Option<Uuid> {
        self.owner.filter(|_| !self.base.displaced)
    }

    pub fn file_text(&self) -> Option<&str> {
        (!self.base.displaced).then(|| self.base.as_str())
    }

    /// The file's bytes in a conflict.
    pub fn disk(&self) -> Option<&str> {
        match &self.state {
            DraftState::Conflict { disk, .. } => Some(disk.as_str()),
            _ => None,
        }
    }

    fn conflict(&mut self, disk: OnDisk) {
        if self.disk() == Some(disk.as_str()) {
            return;
        }
        // A choice made against older bytes must not act on these.
        self.revision = next_revision();
        self.state = DraftState::Conflict {
            words: normalise_line_endings(disk.words()).into(),
            disk,
            seen_at: self.revision,
        };
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// How many times this draft wrote its file.
    pub fn writes(&self) -> u64 {
        self.writes
    }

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

    /// The file as a save writes it.
    pub fn text(&self) -> String {
        self.encode(&self.head)
    }

    fn encode(&self, head: &str) -> String {
        self.file
            .join(&normalise_line_endings(head), self.body.as_str())
    }

    fn check_file(&self) -> io::Result<bool> {
        match fs::read(&self.path) {
            Ok(bytes) => Ok(Some(bytes.as_slice()) == self.file_text().map(str::as_bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn file_unchanged(&self) -> bool {
        self.check_file().unwrap_or(false)
    }

    /// Before the file behind a link in this note is deleted: the words are still the ones at
    /// `base`, and the note's own file is as Splat read it.
    pub fn check_link(&self, base: BodyRevision) -> Result<(), crate::world::UnmakeError> {
        use crate::world::UnmakeError;
        match &self.state {
            _ if self.body.revision() != base => return Err(UnmakeError::host_changed()),
            DraftState::Failed(Failure::Read(words)) => {
                return Err(UnmakeError::Retry(words.clone()));
            }
            _ if self.needs_attention() => return Err(UnmakeError::host_changed()),
            _ => {}
        }
        match self.check_file() {
            Ok(true) => Ok(()),
            Ok(false) => Err(UnmakeError::host_changed()),
            Err(error) => Err(UnmakeError::Retry(
                FileFault::read(&self.path, &error).message(),
            )),
        }
    }

    /// The words are not in the file.
    pub fn unsaved(&self) -> bool {
        !matches!(self.state, DraftState::Clean | DraftState::Saved)
    }

    /// The words wait for the DM: a conflict, a missing file or a failed save.
    pub fn needs_attention(&self) -> bool {
        self.unsaved() && !self.autosaves()
    }

    pub fn autosaves(&self) -> bool {
        self.state == DraftState::Unsaved
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.timer.map(|timer| timer.due)
    }

    pub fn due_at(&self, now: Instant) -> bool {
        self.autosaves() && self.deadline().is_none_or(|due| now >= due)
    }

    pub fn can_save(&self) -> bool {
        matches!(self.state, DraftState::Unsaved | DraftState::Failed(_))
    }

    fn read_file(&mut self) -> Result<OnDisk, Refused> {
        let read = OnDisk::read(&self.file, &self.path, self.owner);
        if matches!(read, Err(Refused::OtherNote)) && !self.base.displaced {
            self.base.displaced = true;
            self.base.bytes.truncate(self.base.head);
            self.revision = next_revision();
        }
        read
    }

    /// A conflict stays a choice even when the old bytes come back.
    fn holds_base(&self, disk: &OnDisk) -> bool {
        !self.state.is_conflict() && Some(disk.as_str()) == self.file_text()
    }

    /// Look at the file before a write: whether it still holds the bytes Splat knows. If not,
    /// the state says why.
    pub fn meet_file(&mut self) -> bool {
        match self.read_file() {
            Ok(disk) if self.holds_base(&disk) => {
                if self.waits_for_file() {
                    self.state = DraftState::Unsaved;
                }
                return true;
            }
            Ok(disk) => self.conflict(disk),
            Err(why) => self.read_failed(why),
        }
        false
    }

    fn read_failed(&mut self, why: Refused) {
        match why {
            Refused::Missing(_) | Refused::OtherNote => self.gone(),
            why => {
                let words = why.words();
                let words = match words.strip_prefix("Not saved. ") {
                    Some(_) => words,
                    None => format!("Not saved. {words}"),
                };
                self.state = DraftState::Failed(Failure::Read(words));
            }
        }
    }

    /// The DM chooses between the draft's words and the last bytes of this note Splat read.
    pub fn conflict_with_followed(&mut self) {
        if self.base.displaced {
            self.gone();
        } else {
            self.conflict(self.base.clone());
        }
    }

    pub fn gone(&mut self) {
        if !self.state.is_missing() {
            self.state = DraftState::MISSING;
        }
    }

    pub fn waits_for_file(&self) -> bool {
        self.state.is_missing() || matches!(self.state, DraftState::Failed(Failure::Read(_)))
    }

    /// Whether the words are the file's, line endings aside.
    pub fn holds_file(&self) -> bool {
        self.file_text()
            .is_some_and(|file| normalise_line_endings(file) == self.text())
    }

    /// Why the last save failed.
    pub fn problem(&self) -> Option<String> {
        match &self.state {
            DraftState::Failed(Failure::Read(words) | Failure::Write(words)) => Some(words.clone()),
            _ => None,
        }
    }

    /// Save unsaved words. Without a result, the state says why.
    pub fn save(&mut self) -> Option<Wrote> {
        if !self.can_save() || !self.meet_file() {
            return None;
        }
        self.write(self.base.clone(), self.text())
    }

    fn write(&mut self, expected: OnDisk, text: String) -> Option<Wrote> {
        let words = Some(self.body.as_str());
        let Ok(next) = OnDisk::of(&self.file, &self.path, self.owner, text, words) else {
            self.state = DraftState::Failed(Failure::Write(UNREADABLE.into()));
            return None;
        };
        #[allow(
            clippy::disallowed_methods,
            reason = "save the open draft against its own baseline"
        )]
        let wrote = write_guarded(
            self.root.as_deref(),
            &self.path,
            Some(expected.as_str()),
            next.as_str(),
        );
        match wrote {
            Ok(wrote) => {
                self.published(next);
                Some(wrote)
            }
            Err(error) => {
                match error.save_words() {
                    Some(words) => self.state = DraftState::Failed(Failure::Write(words)),
                    None => {
                        self.meet_file();
                    }
                }
                None
            }
        }
    }

    fn published(&mut self, disk: OnDisk) {
        self.state = DraftState::Saved;
        self.writes += 1;
        self.timer = None;
        self.head = disk.head().to_owned();
        self.base = disk;
    }

    /// The DM keeps these words over the file's bytes in the conflict. The file's head stays.
    pub fn overwrite(&mut self) -> Option<WriteUndo> {
        let DraftState::Conflict { disk, .. } = &self.state else {
            return None;
        };
        let text = self.encode(disk.head());
        WriteUndo::of(&self.write(disk.clone(), text)?)
    }

    /// Put the outside words back in the file. The DM's words stay in the editor, in conflict.
    pub fn undo_overwrite(&mut self, undo: &WriteUndo) -> Result<(), String> {
        if self.unsaved() || self.file_text() != Some(undo.written()) {
            return Err(crate::library::NOTE_CHANGED.as_str().into());
        }
        let bytes = undo.replaced().to_owned();
        let disk =
            OnDisk::of(&self.file, &self.path, self.owner, bytes, None).map_err(Refused::words)?;
        file_act::restore(undo, self.root.as_deref(), &self.path)
            .map_err(|error| error.file_words(&self.path))?;
        self.writes += 1;
        self.edited();
        self.conflict(disk);
        Ok(())
    }

    pub fn reload_keeping_undo(&mut self) -> Result<ReloadUndo, String> {
        let undo = self.dropped();
        self.reload()?;
        Ok(undo)
    }

    fn dropped(&self) -> ReloadUndo {
        ReloadUndo {
            words: self.body.as_str().to_owned(),
            head: self.head.clone(),
            base: self.base.clone(),
        }
    }

    /// Bring back dropped words with the bytes they were based on: a file that changed since is
    /// a conflict.
    pub fn undo_reload(&mut self, undo: ReloadUndo) {
        self.base = undo.base;
        self.head = undo.head;
        self.body.loaded(&undo.words);
        self.edited();
        self.meet_file();
    }

    /// The file is gone and the DM drops the words typed since the last save.
    pub fn discard_missing(&mut self) -> ReloadUndo {
        let undo = self.dropped();
        self.base.head().clone_into(&mut self.head);
        self.body.loaded(self.base.words());
        self.revision = next_revision();
        self.gone();
        undo
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let disk = self.read_file().map_err(|why| {
            self.read_failed(why.clone());
            why.words()
        })?;
        self.load(disk);
        Ok(())
    }

    fn load(&mut self, disk: OnDisk) {
        self.body.loaded(disk.words());
        self.head = disk.head().to_owned();
        self.base = disk;
        self.state = DraftState::Clean;
        self.timer = None;
        self.revision = next_revision();
    }

    /// Follow a change made elsewhere when there is no edit to lose.
    pub fn follow_disk(&mut self) {
        if !self.unsaved()
            && let Ok(disk) = self.read_file()
            && !self.holds_base(&disk)
        {
            self.load(disk);
        }
    }

    /// Before an act writes `note`: an outside edit is followed, and typed words are saved, so
    /// the act's write carries no typing.
    pub fn check_for_act(&mut self, note: Uuid) -> Result<(), Refused> {
        if self.owner != Some(note) {
            return Err(Refused::OtherNote);
        }
        let disk = self.read_file()?;
        if !self.unsaved() {
            self.follow_disk();
        } else if !self.holds_base(&disk) {
            return Err(Refused::Changed);
        } else if self.state.is_missing() {
            return Err(Refused::Missing(String::new()));
        } else if !self.holds_file() && self.save().is_none() {
            return Err(Refused::NotSaved(self.problem().unwrap_or_default()));
        }
        Ok(())
    }

    /// Change the words, and the head when it is given, as an act. `typed`: Ctrl+Z takes it back
    /// too, else the typing history ends.
    pub fn act(&mut self, head: Option<String>, words: &str, typed: bool) -> ActUndo {
        let before = (self.head.clone(), self.body.as_str().to_owned());
        if let Some(head) = head {
            self.head = head;
        }
        if typed {
            self.body.own_words(words, None);
        } else {
            self.body.act(words);
        }
        self.edited();
        ActUndo {
            before,
            after: (self.head.clone(), self.body.as_str().to_owned()),
        }
    }

    /// Whether the note is as the act left it.
    pub fn left_by(&self, act: &ActUndo) -> bool {
        let same_head = || {
            normalise_line_endings(&self.head).trim_end()
                == normalise_line_endings(&act.after.0).trim_end()
        };
        self.body.same_words(&act.after.1) && same_head()
    }

    /// Put back what an act changed, while the note is as the act left it. The Undo of this Undo.
    pub fn undo_act(&mut self, act: &ActUndo) -> Option<ActUndo> {
        self.left_by(act)
            .then(|| self.act(Some(act.before.0.clone()), &act.before.1, false))
    }

    /// Write the words as a new file at the draft's path, for the note `owner`.
    pub fn recreate(&mut self, owner: Option<Uuid>, head: &str) -> Result<(), Refusal> {
        let words = Some(self.body.as_str());
        let disk = OnDisk::of(&self.file, &self.path, owner, self.encode(head), words)
            .map_err(|why| Refusal::Reason(why.words()))?;
        #[allow(
            clippy::disallowed_methods,
            reason = "save a missing draft in a free file"
        )]
        write_guarded(self.root.as_deref(), &self.path, None, disk.as_str())?;
        self.revision = next_revision();
        self.owner = owner;
        self.published(disk);
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's failing disk: each write of a note fails with this system error (28: full).
    pub static FAILING_WRITES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// The same for one file.
    pub static FAILING_FILE: std::cell::RefCell<Option<(PathBuf, i32)>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn failing_write(path: &Path) -> Option<io::Error> {
    let file = FAILING_FILE.with_borrow(|failing| {
        let (file, code) = failing.as_ref()?;
        (file == path).then_some(*code)
    });
    file.or(FAILING_WRITES.get())
        .map(io::Error::from_raw_os_error)
}

/// Replace a file that holds no person's words.
pub fn replace_owned_io(
    file: splat_campaign::file_batch::owned::Owned<'_>,
    text: &str,
) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(error) = failing_write(Path::new("")) {
        return Err(error);
    }
    splat_campaign::file_batch::owned::write(file, text.as_bytes())
}

pub fn not_saved(error: &io::Error) -> String {
    not_saved_because(&FileFault::write("", error))
}
