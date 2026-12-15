//! The Session page's kept results, each kind in its own `design::Results` store, with its owner
//! and the events that end it (`Kept::ENDS`). The store issues each result's order at the act,
//! and a footer press reaches its own entry by the press's ticket.
use crate::design::results::{DiskChanged, Ends, Kept, OwnerChanged, Press, result_scope};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The Session page of one campaign's session folder: a result of the page that one later act
/// of the same kind replaces. A campaign switch hides it (another folder), and coming back
/// shows it again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Page {
    pub root: PathBuf,
}

result_scope!(Page, root: Path);

/// One session of a campaign's session folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct OfSession {
    pub root: PathBuf,
    pub session: Option<Uuid>,
}

result_scope!(OfSession, root: Path);

/// Cancel of a changed details form, or of New session for this folder.
/// Reopening the same form or changing its source ends the result.
pub(super) struct DiscardedForm {
    pub owner: OfSession,
    pub form: super::Form,
    pub source: Option<splat_campaign::file_batch::Print>,
}

impl DiscardedForm {
    /// Check the same print the session list read, including when a partial scan lost its row.
    pub fn check_source(&self) -> Result<bool, splat_content::file_fault::FileFault> {
        let Some(note) = &self.form.editing else {
            return Ok(true);
        };
        match std::fs::read(&note.path) {
            Ok(bytes) => Ok(match self.source {
                Some(print) => splat_campaign::file_batch::Print::of(&bytes) == print,
                // The list could already be incomplete at Cancel. The details form
                // still knows the session it opened and Save checks its fields.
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

/// One campaign's session folder setting: the Session folder form (Campaign's Link and folder
/// page). It is the campaign's folder, not the session folder, because a move changes the
/// session folder. Another campaign hides its results, and coming back shows them again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FolderLink {
    pub campaign: PathBuf,
}

result_scope!(FolderLink, campaign: Path);

/// `Moved <counts> to <folder>.`: Move files and save moved the session files of one campaign.
pub(super) struct FolderMoved {
    pub link: FolderLink,
    /// What moved, in words: `1 note, 4 events and 2 templates`.
    pub counts: String,
    /// The folder as the DM typed it.
    pub typed: String,
    /// The folder the files are in now.
    pub to: PathBuf,
}

impl Kept for FolderMoved {
    type Owner = FolderLink;
    const ENDS: Ends = Ends {
        // The DM's next edit of the folder field, and the next save or failed save of the
        // folder (`folder_view`).
        owner_changed: OwnerChanged::Ends,
        // A disk scan (`refresh`) ends it when the folder it moved to is gone.
        disk_changed: DiskChanged::Checked,
        press: Press::Nothing,
    };
    fn owner(&self) -> FolderLink {
        self.link.clone()
    }
}

/// The Sessions page's one notice (#597): what the last act or a job said, in its tone, for one
/// session or for whichever is open (`session: None`), and whether it arrived by itself (a
/// recording processed while the DM was elsewhere), which places it in the bottom banner. The
/// page holds one: a new one replaces it (`record`), and a press of its close icon, an act that
/// answers it or a change of what it was about ends it (`Sessions::end_notice`). A success is a
/// kept line by the store's order and ticket; the other tones are notices with no order.
pub(super) struct PageNotice {
    pub page: Page,
    pub tone: crate::design::Tone,
    pub words: String,
    pub session: Option<Uuid>,
    pub arrived: bool,
    /// The full recording deletion report for the expanded view.
    pub files: Option<String>,
}

impl Kept for PageNotice {
    type Owner = Page;
    const ENDS: Ends = Ends {
        // The page ends it where its rules say (`end_notice`).
        owner_changed: OwnerChanged::Ends,
        disk_changed: DiskChanged::Stays,
        // Its close icon uses it up.
        press: Press::Use,
    };
    fn owner(&self) -> Page {
        self.page.clone()
    }
}

/// A draft's file: the session note or the template a draft edits. A result of that draft is
/// its file's; another draft's file hides it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DraftFile {
    pub path: PathBuf,
}

result_scope!(DraftFile, path: Path);

/// `Reloaded from disk. …` with `Undo reload`, or `Draft discarded.` with `Undo discard`: the
/// words a draft's warning dropped (M0437). The words stay with the draft (`Draft::dropped`),
/// which lets them go at an edit, at its Undo or at another change of its file; this entry is
/// their result, recorded at the act, and ends with them (`Sessions::end_dropped`).
pub(super) struct Dropped {
    pub file: DraftFile,
    pub reloaded: bool,
}

impl Kept for Dropped {
    type Owner = DraftFile;
    // The draft letting the words go ends it (`end_dropped`).
    // Its Undo puts the words back as the draft holds them; a file change ends the words.
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> DraftFile {
        self.file.clone()
    }
}

/// An overwrite belongs to the file even after its editor closes. Opening it again
/// checks the saved bytes once. Each later edit or disk change ends this Undo.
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

/// `<file> is now a separate session.` and its Undo. The copy's file holds the new identity
/// until the Undo writes the old one back.
pub(super) type Separate =
    splat_content_ui::file_act::Separation<PathBuf, crate::sessions::WriteUndo>;

/// Where to show the book's Move it here result. This page holds only its ticket and
/// the context that ends the offer. Only the book can put the fight back.
pub(super) struct Moved {
    pub ticket: crate::design::results::Ticket,
    /// The session the run moved to: its footer shows the result.
    pub session: Uuid,
    pub run: Uuid,
    /// The note's words when the run moved, with their revision (layout PR 9b-C).
    pub body: crate::design::memo::Revised<String>,
    pub shape: std::sync::Arc<crate::timeline::Shape>,
    pub revision: crate::design::memo::Revision,
    /// The fight's name and the session's number, for `<fight> moved to Session <n>.`
    pub name: String,
    pub number: u32,
}

/// One campaign template, by its file: the object of a template's delete and its Undo. A delete
/// of one template keeps the Undo of another; the scope is the session folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Template {
    pub root: PathBuf,
    pub path: PathBuf,
}

result_scope!(Template, root: Path);

/// A deleted template and the guarded removal that can restore it.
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

impl crate::design::results::FileResult for DeletedTemplate {
    type Before = Option<Vec<u8>>;
    type After = Option<Vec<u8>>;
    fn act(&self) -> &splat_campaign::file_batch::FileAct {
        &self.act
    }
}

/// `Deleted “<session>”.` and `Undo delete`: one session's note files with the exact words each
/// held, which the Undo puts back at their own paths. The session (`OfSession`) owns it: a
/// delete of another session keeps it, and a file that claims this session again ends it.
pub(super) struct DeletedSession {
    pub session: OfSession,
    pub stays: String,
    /// An unfinished scene belongs with the note, never with the next selection.
    pub scene: Option<super::plan::DeletedScene>,
    pub label: String,
    /// Each file the delete moved to the Trash, row first: the Trash holds the words, so a
    /// crash or a close after the delete loses none of them.
    pub trashed: Vec<splat_campaign::file_batch::Trashed>,
}

impl Kept for DeletedSession {
    type Owner = OfSession;
    const ENDS: Ends = Ends {
        // Nothing replaces the deleted session: a copy that stayed (its delete was refused)
        // claims it, and the Undo still puts back the files in the Trash.
        owner_changed: OwnerChanged::Ends,
        // Its Undo refuses a file that stands at one of the paths now, and says why.
        disk_changed: DiskChanged::Stays,
        press: Press::Undo,
    };
    fn owner(&self) -> OfSession {
        self.session.clone()
    }
}

/// A move within the note's plan. A later move in the same note replaces it. Story moves
/// belong to the Timeline, which shares each event's last act between both pages.
pub(super) struct MovedRow {
    pub session: OfSession,
    pub name: String,
    pub up: bool,
    /// The row's identity before the move, which its Undo gives back.
    pub before: super::plan_order::RowId,
    pub wrote: crate::sessions::NoteUndo,
}

impl Kept for MovedRow {
    type Owner = OfSession;
    const ENDS: Ends = Ends {
        owner_changed: OwnerChanged::Ends,
        // Its Undo checks the note at the press, and refuses with the reason.
        disk_changed: DiskChanged::Stays,
        press: Press::Undo,
    };
    fn owner(&self) -> OfSession {
        self.session.clone()
    }
}

#[derive(Clone, Copy)]
pub(super) enum LinkEdit {
    Remove,
    Plan,
    Notes,
}

/// A plan or notes insertion, or a removal. The result and its
/// checked Undo stay with that note, including while another session is open.
pub(super) struct NoteChange {
    pub edit: LinkEdit,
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

/// `Links now say “<title>”.` and `Undo link update`, or why no link changed: the page's last
/// link update, with all of its state, which is held here only. A new update replaces it; its
/// Undo, its expiry (`Sessions::expire_event_link_undo`) and a campaign switch end it.
pub(super) struct LinkUpdate {
    pub page: Page,
    pub title: String,
    /// The notes and events right after the update: an edit of them since ends it.
    pub witness: super::LinkUndoState,
    pub state: LinkState,
}

/// What one link update did.
pub(super) enum LinkState {
    /// No note was written, and why: a note was blocked, or its write failed. It has no Undo.
    Blocked(String),
    /// Notes were written. Their Undo waits, and `retry` says whether the result outlives the
    /// usual expiry.
    Written { writes: LinkWrites, retry: Retry },
}

/// Whether a written link update's result outlives the usual expiry, so the DM can retry.
pub(super) enum Retry {
    /// The whole update was written: the usual expiry ends it.
    No,
    /// The update stopped part way: the warning that names the notes it wrote. The result stays
    /// until its Undo.
    Partial(String),
    /// An Undo left notes as they were (its refusal is on the entry). The result stays, so the
    /// DM can press Undo again.
    UndoRefused,
}

/// The notes a link update wrote that its Undo has not put back: at least one. Only `new`
/// makes one, so a written update always has an Undo to do.
pub(super) struct LinkWrites(Vec<super::LinkWrite>);

impl LinkWrites {
    /// The writes, or `None` when there are none.
    pub fn new(writes: Vec<super::LinkWrite>) -> Option<Self> {
        (!writes.is_empty()).then_some(Self(writes))
    }

    pub fn as_slice(&self) -> &[super::LinkWrite] {
        &self.0
    }
}

impl LinkUpdate {
    /// A later write ends just that member, even during a partial retry.
    pub fn still_owned(&mut self) -> bool {
        match &mut self.state {
            LinkState::Blocked(_) => true,
            LinkState::Written { writes, .. } => {
                writes.0.retain(|write| !write.saved.act().superseded());
                !writes.0.is_empty()
            }
        }
    }

    /// The notes its Undo puts back, while it has an Undo.
    pub fn writes(&self) -> Option<&LinkWrites> {
        match &self.state {
            LinkState::Written { writes, .. } => Some(writes),
            LinkState::Blocked(_) => None,
        }
    }

    /// Why the update did not finish, while it says so.
    pub fn problem(&self) -> Option<&str> {
        match &self.state {
            LinkState::Blocked(why)
            | LinkState::Written {
                retry: Retry::Partial(why),
                ..
            } => Some(why),
            LinkState::Written { writes, .. } => writes
                .as_slice()
                .iter()
                .find_map(|write| write.saved.act().warning()),
        }
    }

    /// Whether the usual expiry ends it: not while notes wait for a retried Undo.
    pub fn expires(&self) -> bool {
        !matches!(
            self.state,
            LinkState::Written {
                retry: Retry::Partial(_) | Retry::UndoRefused,
                ..
            }
        )
    }
}

impl Kept for LinkUpdate {
    type Owner = Page;
    // A new update ends it. Note or Timeline edits and leaving Timeline also end it
    // unless a partial update or refused Undo still needs a retry.
    const ENDS: Ends = Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> Page {
        self.page.clone()
    }
}

/// One kind of the plan's kept result. One of each kind per campaign: a new act of a kind
/// replaces the last one's result, with its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlanKind {
    SceneAdded,
    SceneRemoved,
    DeletedRun,
}

/// Whose plan result it is: the campaign's session folder and its kind. A campaign switch hides
/// it, and ends its data (`open_campaign`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlanOwner {
    pub root: PathBuf,
    pub kind: PlanKind,
}

result_scope!(PlanOwner, root: Path);

/// A plan result in the plan's store: the campaign's session folder and the data of its act,
/// which is held here only. The entry is the result: its footer order (issued at the act), the
/// press's ticket, its words and its Undo all come from it, so a result cannot stand without
/// its data, nor its data without a result. Whatever ends the data (an Undo, the note's next
/// edit, another act of the kind, a campaign switch) ends the entry.
pub(super) struct PlanMark {
    pub root: PathBuf,
    pub held: Held,
}

/// The data of one plan result, by its kind (`Held::kind`).
pub(super) enum Held {
    /// A scene or rest reminder. The same words can come from either action.
    SceneAdded {
        undo: crate::sessions::NoteUndo,
        words: String,
        from_field: bool,
    },
    /// A scene taken out of tonight: its words and its Undo.
    SceneRemoved {
        words: String,
        undo: crate::sessions::NoteUndo,
    },
    /// A saved run the DM deleted from the plan, with the removal action it replaces in the
    /// plan (the book's removal of that run's own event when the deletion happened).
    DeletedRun {
        deleted: crate::encounter_run::DeletedRun,
        replaces: Option<u64>,
    },
}

impl Held {
    pub fn kind(&self) -> PlanKind {
        match self {
            Self::SceneAdded { .. } => PlanKind::SceneAdded,
            Self::SceneRemoved { .. } => PlanKind::SceneRemoved,
            Self::DeletedRun { .. } => PlanKind::DeletedRun,
        }
    }

    /// A scene act's Undo, for a kind that holds one.
    pub fn scene_undo(&self) -> Option<&crate::sessions::NoteUndo> {
        match self {
            Self::SceneAdded { undo, .. } | Self::SceneRemoved { undo, .. } => Some(undo),
            Self::DeletedRun { .. } => None,
        }
    }
}

impl Kept for PlanMark {
    type Owner = PlanOwner;
    // Its data was dropped (`end_plan_marks`).
    // A reload keeps the data it undoes; the data's own checks end it.
    // Its Undo puts its data back; it leaves only when that was done.
    const ENDS: Ends = Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> PlanOwner {
        PlanOwner {
            root: self.root.clone(),
            kind: self.held.kind(),
        }
    }
}

/// A refused act on a session note (a scene act, Carry over, their Undo), as its line says it:
/// the refusal's words, and the severity of its tone (R41: an unreadable note is an error).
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

/// Why a note act could not change the session note, from the act's fault, and the step that
/// lets the DM try again. `undo`: the act is an Undo, so a changed line changed after the act.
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
