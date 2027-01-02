//! A note's file while the DM edits its words. The file is replaced only while it holds the bytes
//! Splat last read or wrote. Other bytes stop the save, and the DM's words stay in the draft.
#[path = "note_draft/body.rs"]
pub mod body;
#[path = "note_draft/headings.rs"]
pub mod headings;

use crate::file_act::{self, WriteUndo, Wrote, write_guarded};
use crate::file_batch::Print;
pub use crate::file_batch::not_saved_because;
use crate::note_editor::{floor_boundary, history::BodyRevision, normalise_line_endings};
pub use body::NoteBody;
use splat_campaign::{
    campaign::{CampaignFiles, NoteAccessError},
    history,
};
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

impl SaveDeadline<Duration> {
    fn now() -> Duration {
        Duration::from_secs_f64(splat_design::frame_clock::now().max(0.0))
    }

    pub fn edited_now(previous: Option<Self>) -> Self {
        Self::edited(previous, Self::now())
    }

    pub fn remaining(self) -> Duration {
        self.due.saturating_sub(Self::now())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DraftState {
    Clean,
    Unsaved,
    Saved,
    Conflict {
        disk: OnDisk,
        words: Arc<str>,
        seen_at: u64,
    },
    Missing {
        moved_to: Option<PathBuf>,
        problem: Option<Failure>,
    },
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Read(String),
    FolderGone(String),
    Write(String),
}

impl DraftState {
    pub const MISSING: Self = Self::Missing {
        moved_to: None,
        problem: None,
    };

    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Conflict { .. })
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { .. })
    }
}

pub trait NoteFile: Clone {
    /// The editor offers to save a missing draft as a new file or discard it.
    const CAN_RECREATE: bool = false;

    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)>;

    fn join(&self, head: &str, text: &str) -> String {
        let end = if head.is_empty() || head == "\u{feff}" {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Changed,
    Missing(String),
    OtherNote,
    Unreadable(String),
    FolderRead(String),
    NotSaved(String),
}

pub const OTHER_NOTE: &str = "This file now holds another note.";
pub const CHANGED_AGAIN: &str =
    "The file changed again. Nothing was written. Compare both versions, then choose.";
pub const UNREADABLE: &str =
    "Not saved. This file’s properties cannot be read. Fix them, then save again.";

impl Refused {
    pub fn words(self) -> String {
        match self {
            Self::Changed => crate::library::NOTE_CHANGED.into(),
            Self::OtherNote => OTHER_NOTE.into(),
            Self::Missing(words)
            | Self::Unreadable(words)
            | Self::FolderRead(words)
            | Self::NotSaved(words) => words,
        }
    }
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReloadUndo {
    words: String,
    head: String,
    base: OnDisk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActUndo {
    before: (String, String),
    after: (String, String),
}

#[derive(Clone)]
pub struct FileDraft<F: NoteFile> {
    pub path: PathBuf,
    pub body: NoteBody,
    head: String,
    base: OnDisk,
    pub state: DraftState,
    timer: Option<SaveDeadline<Instant>>,
    owner: Option<Uuid>,
    pub campaign: Option<CampaignFiles>,
    pub revision: u64,
    pub file: F,
    writes: u64,
}

pub fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BackupRevision(BodyRevision, u64, u64);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Backup {
    source: String,
    displaced: bool,
    words: String,
    head_end: usize,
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
            head_end: self.base.head,
            proposed_header: (self.base.head() != self.head).then(|| self.head.clone()),
        }
    }

    /// The draft of a backup, checked against the file as a save checks it. A crash just after
    /// the write leaves words that the file holds: they are saved.
    pub fn recover(
        campaign: Option<CampaignFiles>,
        path: &Path,
        file: F,
        owner: Option<Uuid>,
        backup: Backup,
    ) -> Self {
        let bytes = backup.source;
        let disk = OnDisk {
            head: floor_boundary(&bytes, backup.head_end),
            bytes,
            displaced: backup.displaced,
        };
        let mut draft = Self::of_disk(path.to_owned(), file, owner, disk);
        // An identical copy in another campaign cannot confirm this save.
        draft.campaign = campaign;
        if let Some(head) = backup.proposed_header {
            draft.head = head;
        }
        draft.body.loaded(&backup.words);
        draft.edited();
        draft.meet_file();
        if let DraftState::Conflict { disk, .. } = &draft.state
            && disk.as_str() == draft.text()
        {
            draft.load(disk.clone());
        }
        draft
    }

    pub fn open(path: &Path, file: F, owner: Option<Uuid>) -> Result<Self, Refused> {
        let disk = OnDisk::read(&file, path, owner)?;
        Ok(Self::of_disk(path.to_owned(), file, owner, disk))
    }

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
            campaign: None,
            revision: next_revision(),
            file,
            writes: 0,
        }
    }

    pub fn header(&self) -> &str {
        &self.head
    }

    pub fn owner(&self) -> Option<Uuid> {
        self.owner
    }

    pub fn note_id(&self) -> Option<Uuid> {
        self.owner.filter(|_| !self.base.displaced)
    }

    pub fn file_text(&self) -> Option<&str> {
        (!self.base.displaced).then(|| self.base.as_str())
    }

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

    pub fn check_link(&self, base: BodyRevision) -> Result<(), crate::world::UnmakeError> {
        use crate::world::UnmakeError::{self, Retry};
        let same = self.body.revision() == base;
        match &self.state {
            DraftState::Failed(Failure::Read(words)) if same => return Err(Retry(words.clone())),
            _ if !same || self.needs_attention() => return Err(UnmakeError::host_changed()),
            _ => {}
        }
        self.check_owner().map_err(Retry)?;
        let unchanged = self.check_file();
        let unchanged =
            unchanged.map_err(|error| Retry(FileFault::read(&self.path, &error).message()))?;
        unchanged
            .then_some(())
            .ok_or_else(UnmakeError::host_changed)
    }

    pub fn unsaved(&self) -> bool {
        !matches!(self.state, DraftState::Clean | DraftState::Saved)
    }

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
        // A fresh check replaces a read error. The owner can accept a path even
        // while a nested folder is gone. Only another write can clear a write error.
        let rechecked = |failure: &Failure| match failure {
            Failure::Read(_) => true,
            Failure::FolderGone(_) => self
                .path
                .parent()
                .is_some_and(|dir| fs::read_dir(dir).is_ok()),
            Failure::Write(_) => false,
        };
        if let Some(campaign) = &self.campaign
            && let Err(error) = campaign.note_access(&self.path)
        {
            // Keep Discard while the file is still missing, even under a new
            // owner. A pending save can wait for the folder to be readable.
            let check = match error {
                _ if self.state.is_missing() => &self.path,
                NoteAccessError::Read(_) if self.autosaves() || self.waits_for_file() => {
                    &campaign.root
                }
                _ => return Err(Refused::NotSaved(error.words())),
            };
            if matches!(check.try_exists(), Ok(false)) {
                let why = error.words();
                if let DraftState::Missing {
                    problem: Some(problem),
                    ..
                } = &mut self.state
                    && rechecked(problem)
                {
                    *problem = Failure::Read(why.clone());
                }
                return Err(Refused::Missing(why));
            }
            return Err(match error {
                NoteAccessError::Read(why) => Refused::FolderRead(why),
                NoteAccessError::Refused(why) => Refused::NotSaved(why),
            });
        }
        if let DraftState::Missing { problem, .. } = &mut self.state {
            problem.take_if(|failure| rechecked(failure));
        }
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
            // A refused reload leaves the same comparison and both sets of words.
            Refused::NotSaved(_) if self.state.is_conflict() => {}
            // The first save can see the replacement folder before it sees a gap.
            Refused::NotSaved(why)
                if F::CAN_RECREATE
                    && self.can_save()
                    && matches!(self.path.try_exists(), Ok(false)) =>
            {
                self.state = DraftState::Missing {
                    moved_to: None,
                    problem: Some(Failure::Read(why)),
                };
            }
            Refused::NotSaved(why) => self.state = DraftState::Failed(Failure::Write(why)),
            Refused::FolderRead(why) => self.state = DraftState::Failed(Failure::Read(why)),
            why => {
                let mut words = why.words();
                if !words.starts_with("Not saved. ") {
                    words.insert_str(0, "Not saved. ");
                }
                self.state = DraftState::Failed(Failure::Read(words));
            }
        }
    }

    fn gone(&mut self) {
        if !self.state.is_missing() {
            self.state = DraftState::MISSING;
        }
    }

    pub fn waits_for_file(&self) -> bool {
        self.state.is_missing() || matches!(self.state, DraftState::Failed(Failure::Read(_)))
    }

    pub fn holds_file(&self) -> bool {
        self.file_text()
            .is_some_and(|file| normalise_line_endings(file) == self.text())
    }

    pub fn problem(&self) -> Option<String> {
        let failure = match &self.state {
            DraftState::Failed(failure) => failure,
            DraftState::Missing { problem, .. } => problem.as_ref()?,
            _ => return None,
        };
        let (Failure::Read(words) | Failure::FolderGone(words) | Failure::Write(words)) = failure;
        Some(words.clone())
    }

    fn root(&self) -> Option<&Path> {
        self.campaign
            .as_ref()
            .map(|campaign| campaign.root.as_path())
    }

    pub fn check_owner(&self) -> Result<(), String> {
        if let Some(campaign) = &self.campaign {
            campaign.check_note(&self.path)?;
        }
        Ok(())
    }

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
            self.root(),
            &self.path,
            Some(expected.as_str()),
            next.as_str(),
        );
        match wrote {
            Ok(wrote) => {
                self.published(next);
                return Some(wrote);
            }
            Err(error) => match error.save_words() {
                Some(words) => self.state = DraftState::Failed(Failure::Write(words)),
                None => _ = self.meet_file(),
            },
        }
        None
    }

    fn wrote_file(&mut self) {
        if let Some(campaign) = &self.campaign {
            campaign.note_written(&self.path);
        }
        self.writes += 1;
    }

    fn published(&mut self, disk: OnDisk) {
        self.wrote_file();
        self.state = DraftState::Saved;
        self.timer = None;
        self.head = disk.head().to_owned();
        self.base = disk;
    }

    pub fn overwrite(&mut self) -> Result<WriteUndo, String> {
        let DraftState::Conflict { disk, .. } = &self.state else {
            return Err("Look at the file’s words first.".into());
        };
        self.check_owner()?;
        history::keep_first(&self.path)?;
        let text = self.encode(disk.head());
        self.write(disk.clone(), text)
            .as_ref()
            .and_then(WriteUndo::of)
            .ok_or_else(|| self.problem().unwrap_or(CHANGED_AGAIN.into()))
    }

    /// Whether the file still has the words that this overwrite left, and the draft no others. The
    /// Undo lives while this holds. The write itself compares the bytes.
    pub fn as_left_by(&self, undo: &WriteUndo) -> bool {
        let print = |text: &str| Print::of(text.as_bytes());
        !self.unsaved() && self.file_text().map(print) == Some(print(undo.written()))
    }

    pub fn undo_overwrite(&mut self, undo: &WriteUndo) -> Result<(), String> {
        if !self.as_left_by(undo) {
            return Err(crate::library::NOTE_CHANGED.into());
        }
        let bytes = undo.replaced().to_owned();
        let disk =
            OnDisk::of(&self.file, &self.path, self.owner, bytes, None).map_err(Refused::words)?;
        if let Some(campaign) = &self.campaign {
            campaign.check_files([self.path.as_path()])?;
        }
        file_act::restore(undo, self.root(), &self.path)
            .map_err(|error| error.words(&self.path))?;
        self.wrote_file();
        self.edited();
        self.conflict(disk);
        Ok(())
    }

    /// A choice covers only the file in the comparison. Load the bytes we checked.
    pub fn reload_keeping_undo(&mut self) -> Result<ReloadUndo, String> {
        let disk = self.read_for_reload()?;
        if self.disk() != Some(disk.as_str()) {
            self.conflict(disk);
            return Err(CHANGED_AGAIN.into());
        }
        let undo = self.dropped();
        self.load(disk);
        Ok(undo)
    }

    fn dropped(&self) -> ReloadUndo {
        ReloadUndo {
            words: self.body.as_str().to_owned(),
            head: self.head.clone(),
            base: self.base.clone(),
        }
    }

    pub fn undo_reload(&mut self, undo: ReloadUndo) {
        self.base = undo.base;
        self.head = undo.head;
        self.body.loaded(&undo.words);
        self.edited();
        self.meet_file();
    }

    pub fn discard_missing(&mut self) -> Option<ReloadUndo> {
        if !self.state.is_missing() {
            return None;
        }
        match self.read_file() {
            Err(Refused::Missing(_) | Refused::OtherNote) => {}
            Ok(disk) => {
                self.conflict(disk);
                return None;
            }
            Err(why) => {
                self.read_failed(why);
                return None;
            }
        }
        let undo = self.dropped();
        self.base.head().clone_into(&mut self.head);
        self.body.loaded(self.base.words());
        self.revision = next_revision();
        self.gone();
        Some(undo)
    }

    fn read_for_reload(&mut self) -> Result<OnDisk, String> {
        self.read_file().map_err(|why| {
            self.read_failed(why.clone());
            why.words()
        })
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let disk = self.read_for_reload()?;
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

    pub fn follow_disk(&mut self) {
        self.follow(false);
    }

    /// After a checked write, the body may already hold the saved words.
    /// A new header alone must not reset the editor or its history.
    pub fn follow_write(&mut self) {
        self.follow(true);
    }

    fn follow(&mut self, written: bool) {
        let back = self.waits_for_file() && self.holds_file();
        if self.waits_for_file() && !back {
            self.meet_file();
        } else if (back || !self.unsaved())
            && let Ok(disk) = self.read_file()
            && (back || !self.holds_base(&disk))
        {
            if written && !back && disk.words() == self.body.as_str() {
                self.head = disk.head().to_owned();
                self.base = disk;
                self.revision = next_revision();
            } else {
                self.load(disk);
            }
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

    /// Put back just this act. The returned act can put it forward again.
    pub fn undo_act(&mut self, act: &ActUndo) -> Result<ActUndo, String> {
        let (head, words) = file_act::put_back_parts([
            (&act.before.0, &act.before.1),
            (&act.after.0, &act.after.1),
            (&self.head, self.body.as_str()),
        ])?;
        if let Some(owner) = self.owner
            && self
                .file
                .note_id(&self.path, &self.file.join(&head, &words))
                != Some(owner)
        {
            return Err(OTHER_NOTE.into());
        }
        Ok(self.act(Some(head), &words, false))
    }

    pub fn recreate(&mut self, owner: Option<Uuid>, head: &str) -> Result<(), Failure> {
        self.check_owner().map_err(Failure::Read)?;
        let words = Some(self.body.as_str());
        let disk = OnDisk::of(&self.file, &self.path, owner, self.encode(head), words)
            .map_err(|why| Failure::Write(why.words()))?;
        #[allow(
            clippy::disallowed_methods,
            reason = "save a missing draft in a free file"
        )]
        write_guarded(self.root(), &self.path, None, disk.as_str()).map_err(|refusal| {
            Failure::Write(
                refusal
                    .save_words()
                    .unwrap_or_else(|| not_saved(&io::Error::from(io::ErrorKind::AlreadyExists))),
            )
        })?;
        self.revision = next_revision();
        self.owner = owner;
        self.published(disk);
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FAILING_WRITES: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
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

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "the tests change files as another program does"
)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Plain;

    impl NoteFile for Plain {
        fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
            splat_campaign::note::split_note(text)
        }

        fn note_id(&self, _: &Path, _: &str) -> Option<Uuid> {
            None
        }
    }

    type Draft = FileDraft<Plain>;

    fn typed(draft: &mut Draft, words: &str) {
        draft.body.own_words(words, None);
        draft.edited();
    }

    /// The draft that a crash now would bring back.
    fn after_a_crash(draft: &Draft) -> Draft {
        Draft::recover(None, &draft.path, Plain, None, draft.backup())
    }

    #[test]
    fn a_draft_is_due_after_a_pause_and_within_ten_seconds() {
        let start = Instant::now();
        let at = |tenths: u64| start + Duration::from_millis(tenths * 100);
        let mut draft = Draft::of_text(Path::new("Road.md"), Plain, None, "Road.".into()).unwrap();
        assert!(!draft.due_at(at(999)));
        draft.edited_at(start);
        assert!(!draft.due_at(at(19)) && draft.due_at(at(20)));
        for second in 1..=9 {
            draft.edited_at(at(second * 10));
        }
        assert!(!draft.due_at(at(99)) && draft.due_at(at(100)));
    }

    #[test]
    fn a_draft_keeps_its_words_and_the_files() {
        const HEAD: &str = "---\ntags: [coast]\n---\n";
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Road.md");
        let on_disk = || fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{HEAD}Road.\n")).unwrap();
        let mut draft = Draft::open(&path, Plain, None).unwrap();
        // The file went: no save makes it again, and the words wait for it.
        typed(&mut draft, "Mine.\n");
        fs::remove_file(&path).unwrap();
        assert!(draft.save().is_none() && !path.exists());
        for mut draft in [after_a_crash(&draft), draft.clone()] {
            assert!(draft.state.is_missing() && draft.unsaved());
            fs::write(&path, format!("{HEAD}Road.\n")).unwrap();
            assert!(draft.meet_file() && draft.save().is_some());
            assert_eq!(on_disk(), format!("{HEAD}Mine.\n"));
            fs::remove_file(&path).unwrap();
        }
        // The file changed: both versions stay until the DM chooses.
        let theirs = format!("{HEAD}Theirs.\n");
        fs::write(&path, &theirs).unwrap();
        assert!(!draft.meet_file() && draft.save().is_none());
        for mut draft in [after_a_crash(&draft), draft.clone()] {
            assert_eq!(draft.disk(), Some(&*theirs));
            assert!(draft.body.as_str() == "Mine.\n" && on_disk() == theirs);
            let dropped = draft.reload_keeping_undo().unwrap();
            assert_eq!(draft.body.as_str(), "Theirs.\n");
            draft.undo_reload(dropped);
            assert_eq!(draft.body.as_str(), "Mine.\n");
            let undo = draft.overwrite().unwrap();
            assert_eq!(on_disk(), format!("{HEAD}Mine.\n"));
            draft.undo_overwrite(&undo).unwrap();
            assert!(draft.disk() == Some(&*theirs) && on_disk() == theirs);
        }
        // A choice acts only on the bytes that the DM saw.
        let newer = format!("{HEAD}Newer.\n");
        fs::write(&path, &newer).unwrap();
        let mut reload = draft.clone();
        assert!(
            reload.reload_keeping_undo().is_err(),
            "Reload must not take an unseen edit"
        );
        assert_eq!(reload.disk(), Some(&*newer));
        assert_eq!(reload.body.as_str(), "Mine.\n");
        let different_head = newer.replace("coast", "river");
        fs::write(&path, &different_head).unwrap();
        assert!(reload.reload_keeping_undo().is_err());
        assert_eq!(reload.disk(), Some(&*different_head));
        fs::remove_file(&path).unwrap();
        assert!(reload.reload_keeping_undo().is_err());
        assert!(reload.state.is_missing());
        assert_eq!(reload.body.as_str(), "Mine.\n");
        fs::write(&path, &newer).unwrap();
        assert!(draft.overwrite().is_err());
        assert!(draft.disk() == Some(&*newer) && on_disk() == newer);
        let undo = draft.overwrite().unwrap();
        fs::write(&path, &theirs).unwrap();
        assert!(draft.undo_overwrite(&undo).is_err());
        assert_eq!((draft.state, on_disk()), (DraftState::Saved, theirs));
    }

    #[test]
    fn an_undo_of_an_act_waits_for_the_undo_of_the_next() {
        let mut draft = Draft::of_text(Path::new("Road.md"), Plain, None, "One".into()).unwrap();
        let first = draft.act(None, "Two", false);
        let second = draft.act(None, "Three", false);
        assert!(draft.undo_act(&first).is_err());
        assert_eq!(draft.body.as_str(), "Three");
        assert!(draft.undo_act(&second).is_ok() && draft.undo_act(&first).is_ok());
        assert_eq!(draft.body.as_str(), "One");
        // The act left two sections of one name, and the DM kept one of them.
        draft.act(None, "## Log\n- A\n\n## Log\n- C\n", false);
        let act = draft.act(None, "## Log\n- A\n- B\n\n## Log\n- C\n", false);
        draft.act(None, "## Log\n- A\n- B\n", false);
        let refused = draft.undo_act(&act).err();
        let why = "Cannot find a single section for “## Log”.";
        assert_eq!(refused.as_deref(), Some(why));
        assert_eq!(draft.body.as_str(), "## Log\n- A\n- B\n");
        for (before, left, now) in [
            ("Meet Bram", "Meet [[Bram]]", "Seek [[Bram]]\nToday."),
            ("A\n\nB", "A\n\n", "C\n\n"),
            ("## Log", "## Log\n- A", "## Log\n- A\n## Log"),
            ("- A", "- A\n- A", "- A"),
            ("- A\n- B", "- A", "- A\n- A"),
            (
                "## Log\n- Arrived.",
                "## Log\n- Arrived.\n- Paid 5 gp.",
                "## Log\n- Arrived.\n- Paid 10 gp.\n- Paid 5 gp.",
            ),
            ("- A\n- B\n- C", "- B\n- C\n- A", "- B\n- C\n- A\n#urgent"),
            (
                "## Plan\n- A\n- B",
                "## Plan\n- B\n- A",
                "## Plan for tonight\n- B\n- A",
            ),
            // A section that the act added has other words, or has a section below it now.
            (
                "Rain.",
                "Rain.\n\n## Log\n\n- A\n",
                "Rain.\n\n## Log\n\n- A\n- B\n",
            ),
            (
                "Rain.",
                "Rain.\n\n## Log\n\n- A\n",
                "Rain.\n\n## Log\n\n- A\n\n### Bram\n",
            ),
            ("Rain.", "Rain.\n\n## Log\n\n- A\n", "Rain.\n"),
            ("Rain.\n\n## Log\n\n- A\n", "Rain.", "Rain.\n\n## Log\n"),
        ] {
            assert!(file_act::put_back(before, left, now).is_err(), "{now}");
        }
        for (before, left, now, expected) in [
            // The sections that an act added go away, and come back, around the DM's later words.
            (
                "Rain.",
                "Rain.\n\n## Log\n\n- A\n\n## People\n\n- Bram\n",
                "Rain all night.\n\n## Log\n\n- A\n\n## People\n\n- Bram\n",
                "Rain all night.",
            ),
            (
                "Rain.\n\n## Log\n\n- A\n\n## People\n\n- Bram\n",
                "Rain.",
                "Rain all night.\n",
                "Rain all night.\n\n## Log\n\n- A\n\n## People\n\n- Bram\n",
            ),
            (
                "Rain.\n\n## Log\n\n- A\n",
                "Rain.",
                "Rain.\n\n## Rest\n",
                "Rain.\n\n## Log\n\n- A\n\n## Rest\n",
            ),
            (
                "## Plan\n- A\n\n## Loot\nGold\n",
                "## Plan\n- A\n- B\n\n## Loot\nGold\n\n## Log\n\n- C\n",
                "## Plan\n- A\n- B\n\n## Loot\nGold\nSilver\n\n## Log\n\n- C\n\n## Rest\n",
                "## Plan\n- A\n\n## Loot\nGold\nSilver\n\n## Rest\n",
            ),
            (
                "- A\n\nTalk.\n\nLater.",
                "- A\n\nLater.",
                "- A",
                "- A\n\nTalk.\n",
            ),
            (
                "Met [[Bram]].\n\nMet Bram.",
                "Met Bram.\n\nMet Bram.",
                "Met Bram.\n\nMet Bram.\n\nAt dawn.",
                "Met [[Bram]].\n\nMet Bram.\n\nAt dawn.",
            ),
            (
                "Met Bram.",
                "Met [[Bram]].",
                "Met [[Bram]].\n\nMet Bram.",
                "Met Bram.\n\nMet Bram.",
            ),
            (
                "## Plan\n- A\n- B",
                "## Plan\n- B",
                "## Plan\nBring silver.\n- B",
                "## Plan\n- A\n\nBring silver.\n- B",
            ),
            ("- Arrived.\n\nMet Bram.", "Met Bram.", "", "- Arrived.\n"),
            (
                "- A\n  - One\n- B\n\nMet Bram.",
                "- B\n\nMet Bram.",
                "Met Bram.",
                "- A\n  - One\n\nMet Bram.",
            ),
            (
                "- A\n- B\n- A",
                "- B\n- A\n- A",
                "- B\n- A\n- A",
                "- A\n- B\n- A",
            ),
            (
                "## Plan\n- A\n- B",
                "## Plan\n- B\n- A",
                "## Plan\n- B\n- A\n## Plan for tonight\n- B\n- A",
                "## Plan\n- A\n- B\n## Plan for tonight\n- B\n- A",
            ),
            (
                "---\na: A\nb: B\n---",
                "---\nb: B\n---",
                "---\nb: B\nc: C\n---",
                "---\na: A\nb: B\nc: C\n---",
            ),
            (
                "---\na: A\nb: B\nc: C\nd: D\n---",
                "---\na: A\nb: B\nd: D\n---",
                "---\na: A\nd: D\n---",
                "---\na: A\nc: C\nd: D\n---",
            ),
        ] {
            let back = file_act::put_back(before, left, now).unwrap();
            assert_eq!(back, expected);
            assert_eq!(file_act::put_back(now, &back, &back).unwrap(), now);
        }
    }
}
