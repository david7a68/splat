//! The Session page's kept results, each kind in its own `design::Results` store, with its owner
//! and the events that end it (`Kept::ENDS`). The store issues each result's order at the act,
use crate::design::results::{DiskChanged, Ends, Kept, OwnerChanged, Press, result_scope};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Page {
    pub root: PathBuf,
}

result_scope!(Page, root: Path);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct OfSession {
    pub root: PathBuf,
    pub session: Option<Uuid>,
}

result_scope!(OfSession, root: Path);

pub(super) struct DiscardedForm {
    pub owner: OfSession,
    pub form: super::Form,
    pub source: Option<splat_campaign::file_batch::Print>,
}

impl DiscardedForm {
    pub fn check_source(&self) -> Result<bool, splat_content::file_fault::FileFault> {
        let Some(note) = &self.form.editing else {
            return Ok(true);
        };
        match std::fs::read(&note.path) {
            Ok(bytes) => Ok(match self.source {
                Some(print) => splat_campaign::file_batch::Print::of(&bytes) == print,
                None => std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| splat_content_ui::session_notes::parse_note(&note.path, text))
                    .is_some_and(|current| current.id == note.id),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(splat_content::file_fault::FileFault::read(
                &note.path, &error,
            )),
        }
    }
}

impl Kept for DiscardedForm {
    type Owner = OfSession;
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> OfSession {
        self.owner.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FolderLink {
    pub campaign: PathBuf,
}

result_scope!(FolderLink, campaign: Path);

pub(super) struct FolderMoved {
    pub link: FolderLink,
    pub counts: String,
    pub typed: String,
    pub to: PathBuf,
}

impl Kept for FolderMoved {
    type Owner = FolderLink;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Checked,
        press: Press::Nothing,
    };
    fn owner(&self) -> FolderLink {
        self.link.clone()
    }
}

pub(super) struct PageNotice {
    pub page: Page,
    pub tone: crate::design::Tone,
    pub words: String,
    pub session: Option<Uuid>,
    pub arrived: bool,
    pub files: Option<String>,
}

impl Kept for PageNotice {
    type Owner = Page;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Stays,
        press: Press::Use,
    };
    fn owner(&self) -> Page {
        self.page.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DraftFile {
    pub path: PathBuf,
}

result_scope!(DraftFile, path: Path);

pub(super) struct Dropped {
    pub file: DraftFile,
    pub reloaded: bool,
}

impl Kept for Dropped {
    type Owner = DraftFile;
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> DraftFile {
        self.file.clone()
    }
}

pub(super) struct Overwritten {
    pub file: DraftFile,
    pub write: crate::sessions::WriteUndo,
    pub revision: u64,
}

impl Kept for Overwritten {
    type Owner = DraftFile;
    const ENDS: Ends = Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> DraftFile {
        self.file.clone()
    }
}

pub(super) type Separate =
    splat_content_ui::file_act::Separation<PathBuf, crate::sessions::WriteUndo>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Template {
    pub root: PathBuf,
    pub path: PathBuf,
}

result_scope!(Template, root: Path);

pub(super) struct DeletedTemplate {
    pub template: Template,
    pub name: String,
    pub act: splat_campaign::file_batch::FileAct,
}

impl Kept for DeletedTemplate {
    type Owner = Template;
    const ENDS: Ends = Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Template {
        self.template.clone()
    }
}

pub(super) struct DeletedSession {
    pub session: OfSession,
    pub stays: String,
    pub scene: Option<super::plan::DeletedScene>,
    pub label: String,
    pub trashed: Vec<splat_campaign::file_batch::Trashed>,
}

impl Kept for DeletedSession {
    type Owner = OfSession;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Stays,
        press: Press::Undo,
    };
    fn owner(&self) -> OfSession {
        self.session.clone()
    }
}

pub(super) struct MovedRow {
    pub session: OfSession,
    pub name: String,
    pub up: bool,
    pub before: super::plan_order::RowId,
    pub wrote: crate::sessions::NoteUndo,
}

impl Kept for MovedRow {
    type Owner = OfSession;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Stays,
        press: Press::Undo,
    };
    fn owner(&self) -> OfSession {
        self.session.clone()
    }
}

#[derive(Clone, Copy)]
pub(super) enum NoteEdit {
    Scene,
    Reminder,
    Remove,
    Plan,
    Notes,
}

pub(super) struct NoteChange {
    pub edit: NoteEdit,
    pub session: OfSession,
    pub name: String,
    pub undo: crate::sessions::NoteUndo,
    pub revision: u64,
}

impl Kept for NoteChange {
    type Owner = OfSession;
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> OfSession {
        self.session.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct LinkedEvent {
    pub page: Page,
    pub event: String,
}

result_scope!(LinkedEvent, page.root: Path);

pub(super) struct LinkUpdate {
    pub owner: LinkedEvent,
    pub title: String,
    pub state: LinkState,
}

pub(super) enum LinkState {
    Blocked(String),
    Written {
        writes: LinkWrites,
        partial: Option<String>,
    },
}

pub(super) struct LinkWrites {
    notes: Vec<super::LinkWrite>,
}

impl LinkWrites {
    pub fn new(writes: Vec<super::LinkWrite>) -> Option<Self> {
        (!writes.is_empty()).then_some(Self { notes: writes })
    }

    pub fn as_slice(&self) -> &[super::LinkWrite] {
        &self.notes
    }
}

impl LinkUpdate {
    pub fn still_owned(&mut self) -> bool {
        match &mut self.state {
            LinkState::Blocked(_) => true,
            LinkState::Written { writes, .. } => {
                writes.notes.retain(|write| !write.saved.act().superseded());
                !writes.notes.is_empty()
            }
        }
    }

    pub fn writes(&self) -> Option<&LinkWrites> {
        match &self.state {
            LinkState::Written { writes, .. } => Some(writes),
            LinkState::Blocked(_) => None,
        }
    }

    pub fn problem(&self) -> Option<&str> {
        match &self.state {
            LinkState::Blocked(why) => Some(why),
            LinkState::Written { partial, .. } => partial.as_deref(),
        }
    }
}

impl Kept for LinkUpdate {
    type Owner = LinkedEvent;
    const ENDS: Ends = Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> LinkedEvent {
        self.owner.clone()
    }
}

pub(super) struct RefusalFault<'a>(pub &'a crate::design::results::Refusal);

impl crate::design::outcome::Fault for RefusalFault<'_> {
    fn severity(&self) -> crate::design::outcome::Severity {
        match self.0.tone() {
            crate::design::Tone::Error => crate::design::outcome::Severity::CannotRead,
            _ => crate::design::outcome::Severity::NeedsFixing,
        }
    }
    fn cause(&self) -> crate::design::outcome::Sentence {
        self.0.words()
    }
}

pub(super) fn note_cause(
    fault: &crate::sessions::ActFault,
    undo: bool,
) -> (crate::design::results::Cause, crate::design::results::Step) {
    use crate::design::results::{Cause, File, Step};
    use crate::sessions::ActFault;
    let file = File::SessionNote;
    match fault {
        ActFault::LineChanged if undo => (Cause::ChangedAfter(file), Step::Check(file)),
        ActFault::LineChanged => (Cause::LineChanged(file), Step::Check(file)),
        ActFault::Changed => (Cause::Conflict(file), Step::ChooseWords(file)),
        ActFault::Missing => (Cause::Gone(file), Step::Check(file)),
        ActFault::OtherNote => (Cause::Replaced(file), Step::Check(file)),
        ActFault::Unreadable => (Cause::Unreadable(file), Step::Check(file)),
        ActFault::NotSaved(..) | ActFault::KeptInDraft(_) | ActFault::TypingNotSaved(_) => {
            (Cause::NotSaved(file), Step::Check(file))
        }
        ActFault::NotShown(why) if why.in_code => {
            (Cause::CodeNotClosed(file), Step::CloseCode(file))
        }
        ActFault::NotShown(why) => (
            Cause::NotShown {
                file,
                heading: crate::design::results::Name::new(why.section).unwrap_or(
                    crate::design::results::Name::fallback(
                        crate::design::results::Fallback::ThatSession,
                    ),
                ),
            },
            Step::Check(file),
        ),
    }
}
